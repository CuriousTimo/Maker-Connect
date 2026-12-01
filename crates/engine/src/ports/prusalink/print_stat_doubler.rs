//! PrusaLink's `printer_adapter/print_stat_doubler.py` (`reference/Prusa-Link`, `171148ce`):
//! Implements the print stat line doubling (#251, section F1).
//!
//! **Differences:**
//! 1. `printer_polling` is what the module uses of it, [`PrintInfoHandler`]
//!    (`print_info_handler`); its `sender` argument is not passed.
//! 2. The handlers hold the module weakly (`state_manager.rs`, difference 7).

use std::sync::{Arc, Mutex, Weak};

use maker_connect_gcode_metadata::py::PyErr;

use super::instruction::Match;
use super::printer_polling::PrinterPolling;
use super::regular_expressions::{CONFIRMATION_REGEX, PRINT_INFO_REGEX};
use super::serial_parser::{Fired, Handler};
use super::state_manager::Parser;

/// What the module uses of `PrinterPolling` (difference 1).
pub trait PrintInfoHandler: Send + Sync {
    /// `print_info_handler(sender, matches)`
    fn print_info_handler(&self, matches: &[Arc<Match>]) -> Result<(), PyErr>;
}

impl PrintInfoHandler for PrinterPolling {
    fn print_info_handler(&self, matches: &[Arc<Match>]) -> Result<(), PyErr> {
        PrinterPolling::print_info_handler(self, matches)
    }
}

/// `PrintStatDoubler` (`:13-48`): The print stats are coming automatically, as we read a line at
/// a time, we lose the info of which one is valid and so cannot decide on which one to use. With
/// this, we can handle both lines at the same time without heavily modifying the underlying
/// serial communication layers
pub struct PrintStatDoubler {
    pub printer_polling: Arc<dyn PrintInfoHandler>,
    pub matches: Mutex<Vec<Arc<Match>>>,
}

impl PrintStatDoubler {
    /// `__init__(serial_parser, printer_polling)` (`:22-32`)
    pub fn new(
        serial_parser: &dyn Parser,
        printer_polling: Arc<dyn PrintInfoHandler>,
    ) -> Result<Arc<PrintStatDoubler>, PyErr> {
        let doubler = Arc::new(PrintStatDoubler {
            printer_polling,
            matches: Mutex::new(vec![]),
        });

        type Call = fn(&PrintStatDoubler, &Fired);
        let handlers: [(&fancy_regex::Regex, Call); 2] = [
            (&PRINT_INFO_REGEX, PrintStatDoubler::matched),
            (&CONFIRMATION_REGEX, PrintStatDoubler::reset),
        ];
        for (regex, call) in handlers {
            let me: Weak<PrintStatDoubler> = Arc::downgrade(&doubler);
            let handler: Handler = Arc::new(move |fired: &Fired| {
                if let Some(doubler) = me.upgrade() {
                    call(&doubler, fired);
                }
            });
            serial_parser.add_decoupled_handler(regex, &handler)?;
        }
        Ok(doubler)
    }

    /// `reset(sender, match)` (`:34-38`): Resets the accumulated stat lines from the list
    pub fn reset(&self, _fired: &Fired) {
        self.matches.lock().unwrap().clear();
    }

    /// `matched(sender, match)` (`:40-48`): A print stat line was matched, add it to the list.
    /// If we have both, send them along to the handler
    pub fn matched(&self, fired: &Fired) {
        let mut matches = self.matches.lock().unwrap();
        if let Some(r#match) = &fired.r#match {
            matches.push(r#match.clone());
        }

        if matches.len() >= 2 {
            let both = matches.clone();
            drop(matches);
            let _ = self.printer_polling.print_info_handler(&both);
            self.matches.lock().unwrap().clear();
        }
    }
}

#[cfg(test)]
mod tests;
