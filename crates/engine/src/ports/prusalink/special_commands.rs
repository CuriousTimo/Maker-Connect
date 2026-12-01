//! PrusaLink's `printer_adapter/special_commands.py` (`reference/Prusa-Link`, `171148ce`): An
//! implementation of a hidden menu logic (#250, section F2).
//!
//! **Differences:**
//! 1. `command_queue.do_command(SetReady())` (`:108`): the command queue and its `SetReady` come
//!    with section H1; until then the module takes what it uses of them, [`SetReadyQueue`].
//! 2. `self.commands` (`:32`), a dict of bound methods, is [`SpecialCommand`]; `self.current` is
//!    one of them.
//! 3. A signal's receiver gets the `match` keyword argument; `menu_folder_found(_, menu_sfn)` and
//!    `menu_folder_gone(_)` take no sender.
//! 4. The handlers hold the module weakly (`state_manager.rs`, difference 7).
//!
//! **Not covered:** logging (`log.debug`, `log.exception`) and
//! `InterestingLogRotator.trigger(...)` (`:110`, a log rotation): kept as comments.

use std::sync::{Arc, Mutex, Weak};

use maker_connect_gcode_metadata::py::PyErr;

use super::blinker::Signal;
use super::instruction::Match;
use super::regular_expressions::{OPEN_RESULT_REGEX, PRINT_DONE_REGEX, START_PRINT_REGEX};
use super::serial_parser::{Fired, Handler};
use super::state_manager::Parser;
use super::util::time;

/// `CMD_TIMEOUT` (`:21`)
pub const CMD_TIMEOUT: i64 = 1;

/// What the module uses of the command queue (difference 1): `do_command(SetReady())`; `Err` is
/// `CommandFailed`'s message.
pub trait SetReadyQueue: Send + Sync {
    fn do_set_ready(&self) -> Result<(), String>;
}

/// The values of `self.commands` (difference 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpecialCommand {
    /// `self.set_ready`
    SetReady,
}

/// `self.commands = {"setready.g": self.set_ready}` (`:32`)
fn command_for(name: &str) -> Option<SpecialCommand> {
    match name {
        "setready.g" => Some(SpecialCommand::SetReady),
        _ => None,
    }
}

/// `path.rsplit("/", 2)`
fn rsplit2(path: &str) -> Vec<String> {
    let mut parts: Vec<String> = path.rsplitn(3, '/').map(str::to_owned).collect();
    parts.reverse();
    parts
}

struct Fields {
    detected_at: f64,
    menu_folder_sfn: Option<String>,
    current: Option<SpecialCommand>,
}

/// `SpecialCommands` (`:24-111`): Filter print start related serial output and catch special
/// menu item related ones
pub struct SpecialCommands {
    pub command_queue: Arc<dyn SetReadyQueue>,
    fields: Mutex<Fields>,
    pub open_result_signal: Signal<Option<Arc<Match>>>, // kwargs - match: re.Match
    pub start_print_signal: Signal<Option<Arc<Match>>>,
    pub print_done_signal: Signal<Option<Arc<Match>>>,
}

impl SpecialCommands {
    /// `__init__(serial_parser, command_queue)` (`:28-46`)
    pub fn new(
        serial_parser: &dyn Parser,
        command_queue: Arc<dyn SetReadyQueue>,
    ) -> Result<Arc<SpecialCommands>, PyErr> {
        let commands = Arc::new(SpecialCommands {
            command_queue,
            fields: Mutex::new(Fields {
                detected_at: 0.0,
                menu_folder_sfn: None,
                current: None,
            }),
            open_result_signal: Signal::new(),
            start_print_signal: Signal::new(),
            print_done_signal: Signal::new(),
        });

        type Call = fn(&SpecialCommands, &Fired);
        let handlers: [(&fancy_regex::Regex, Call); 3] = [
            (&OPEN_RESULT_REGEX, SpecialCommands::handle_file),
            (&START_PRINT_REGEX, SpecialCommands::handle_start),
            (&PRINT_DONE_REGEX, SpecialCommands::handle_done),
        ];
        for (regex, call) in handlers {
            let me: Weak<SpecialCommands> = Arc::downgrade(&commands);
            let handler: Handler = Arc::new(move |fired: &Fired| {
                if let Some(commands) = me.upgrade() {
                    call(&commands, fired);
                }
            });
            serial_parser.add_decoupled_handler(regex, &handler)?;
        }
        Ok(commands)
    }

    fn fields(&self) -> std::sync::MutexGuard<'_, Fields> {
        self.fields.lock().unwrap()
    }

    /// `self.menu_folder_sfn`
    pub fn menu_folder_sfn(&self) -> Option<String> {
        self.fields().menu_folder_sfn.clone()
    }

    /// `self.current`
    pub fn current(&self) -> Option<SpecialCommand> {
        self.fields().current
    }

    /// `self.detected_at`
    pub fn detected_at(&self) -> f64 {
        self.fields().detected_at
    }

    /// `self.detected_at = value`
    pub fn set_detected_at(&self, value: f64) {
        self.fields().detected_at = value;
    }

    /// `menu_folder_found(_, menu_sfn)` (`:48-51`): An SD with the special menu has been
    /// inserted
    pub fn menu_folder_found(&self, menu_sfn: &str) {
        // log.debug("Registered a menu folder %s", menu_sfn)
        self.fields().menu_folder_sfn = Some(menu_sfn.to_owned());
    }

    /// `menu_folder_gone(_)` (`:53-56`): The special menu was ejected with its SD card
    pub fn menu_folder_gone(&self) {
        // log.debug("De-registered a menu folder %s", self.menu_folder_sfn)
        self.fields().menu_folder_sfn = None;
    }

    /// `_open_is_special(match)` (`:58-71`): Does this match correspond to one of our special
    /// menu item files?
    pub fn open_is_special(&self, r#match: Option<&Match>) -> bool {
        let Some(sdn_lfn) = r#match.and_then(|m| m.named("sdn_lfn")) else {
            return false;
        };
        let Some(menu_folder_sfn) = self.menu_folder_sfn() else {
            return false;
        };
        let path = sdn_lfn.to_lowercase();
        let parts = rsplit2(&path);
        if parts.len() < 2 {
            return false;
        }
        if parts[parts.len() - 2] != menu_folder_sfn {
            return false;
        }
        command_for(&parts[parts.len() - 1]).is_some()
    }

    /// `handle_file(_, match)` (`:73-82`): A file has been opened, should we pass along that
    /// info, or should we prepare our special command
    pub fn handle_file(&self, fired: &Fired) {
        let r#match = fired.r#match.as_deref();
        if self.open_is_special(r#match) {
            let path = r#match
                .and_then(|m| m.named("sdn_lfn"))
                .unwrap_or_default()
                .to_lowercase();
            let parts = rsplit2(&path);
            let mut fields = self.fields();
            fields.current = command_for(&parts[parts.len() - 1]);
            fields.detected_at = time();
        } else {
            self.open_result_signal.send(&fired.r#match);
        }
    }

    /// `handle_start(_, match)` (`:84-93`): If a command is prepared, prolong it's lifetime,
    /// otherwise pass through
    pub fn handle_start(&self, fired: &Fired) {
        let pass = {
            let mut fields = self.fields();
            let since_detected = time() - fields.detected_at;
            if fields.current.is_some() && since_detected < CMD_TIMEOUT as f64 {
                fields.detected_at = time();
                false
            } else {
                fields.current = None;
                true
            }
        };
        if pass {
            self.start_print_signal.send(&fired.r#match);
        }
    }

    /// `handle_done(_, match)` (`:95-103`): If a command is prepared and the placeholder file
    /// print has been done, execute the command
    pub fn handle_done(&self, fired: &Fired) {
        let (current, since_detected) = {
            let fields = self.fields();
            (fields.current, time() - fields.detected_at)
        };
        match current {
            Some(SpecialCommand::SetReady) if since_detected < CMD_TIMEOUT as f64 => {
                self.set_ready();
            }
            _ => self.print_done_signal.send(&fired.r#match),
        }
        self.fields().current = None;
    }

    /// `set_ready()` (`:105-111`): A command handler to set the printer into READY
    pub fn set_ready(&self) {
        if self.command_queue.do_set_ready().is_err() {
            // InterestingLogRotator.trigger("Attempt to set the printer ready")
            // log.exception("Setting the printer to READY has failed")
        }
    }
}

#[cfg(test)]
mod tests;
