//! PrusaLink's `printer_adapter/lcd_printer.py` (`reference/Prusa-Link`, `3eb1917`): Should
//! inform the user about everything important in PrusaLink while nod obstructing anything else
//! the printer wrote. Ported to the letter as the class itself, for the MK3 port (section L).
//!
//! `lcd_printer.rs` is another port of the same file, for the OctoPrint port's Marlin printers
//! (#189), with the owner's differences there ("Maker Connect" texts, the registration code
//! screen, no thread); it stays as it is. This module is the class itself, with PrusaLink's own
//! texts. Both use the same [`Carousel`] port (`carousel.rs`).
//!
//! **Differences:**
//! 1. `metaclass=MCSingleton`: one LCD printer per printer module, held by the module's top edge
//!    (as `state_manager.rs`, difference 1), not per process.
//! 2. The conditions of `conditions.py` (`DEVICE`, `FW`, `ID`, `JOB_ID`, `LAN`, `NET_TRACKER`,
//!    `PHY`, `SN`, `UPGRADED`) are the printer module's own [`Conditions`] (`conditions.rs`,
//!    difference 1), given to [`LCDPrinter::new`]; the SDK's (`API`, `COND_TRACKER`, `HTTP`,
//!    `INTERNET`, `TOKEN`) are its [`CHAIN`].
//! 3. The model and the settings are the printer module's [`Shared`] [`Model`] and
//!    [`Shared`] [`Settings`]; `printer.transfer` is the SDK [`Printer`]'s.
//! 4. `time()` is a [`Clock`] (`link_print_stats.rs`); the carousel's `time()` is the `now` it is
//!    given (`carousel.rs`), read from the same clock.
//! 5. `event_queue` holds the handlers as closures over the LCD printer; `through_queue`'s
//!    `print_message` puts one there.
//! 6. One lock over the state the source keeps as attributes (the carousel, the times, `ignore`,
//!    `current_line`): `lcd_updated` runs on the serial parser's thread, the rest on the LCD
//!    printer's own. It is not held while `_print` waits for the printer's confirmation.
//! 7. An exception (a missing model part, `ZeroDivisionError` of `transfer.progress`, no serial
//!    queue in `_print`) is the `Err` the method returns; in the thread it ends the thread, as an
//!    uncaught exception ends the source's.
//! 8. `Screen.conditions` is a dict; here the values' text (`carousel.rs`, difference 2): a
//!    condition by its name, `LAN.state` by its state's name, `None` as `"None"`.
//!
//! **Not covered:** `prctl_name()` (the system thread name, nothing the printer sees), logging
//! (`log.warning`, `log.debug`): kept as comments.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use maker_connect_gcode_metadata::py::PyErr;
use maker_connect_sdk::conditions::{CHAIN, Condition};
use maker_connect_sdk::consts::{State, TransferType};
use maker_connect_sdk::printer::Printer;

use super::carousel::{Carousel, LCDLine, Screen, ScreenId};
use super::conditions::Conditions;
use super::config::{Settings, Value as ConfigValue};
use super::consts::{FW_MESSAGE_TIMEOUT, PRINTING_STATES, QUIT_INTERVAL, SLEEP_SCREEN_TIMEOUT};
use super::heap::Shared;
use super::helpers::{SerialQueue, enqueue_instruction, wait_for_instruction};
use super::instruction::Match;
use super::link_print_stats::Clock;
use super::model::Model;
use super::model_classes::JobState;
use super::unidecode::unidecode;
use super::util::time;
use crate::ports::python::py_threading::{Event, Thread};

/// `WELCOME_CHIME` (`:54-57`)
pub fn welcome_chime() -> Vec<String> {
    [
        "M300 P100 S3200",
        "M300 P25 S0",
        "M300 P25 S4800",
        "M300 P75 S0",
        "M300 P25 S4800",
    ]
    .map(String::from)
    .to_vec()
}

/// `ERROR_CHIME` (`:59`)
pub fn error_chime() -> Vec<String> {
    vec!["M300 P600 S5".to_owned()]
}

/// `UPLOAD_CHIME` (`:60`)
pub fn upload_chime() -> Vec<String> {
    vec!["M300 P14 S50".to_owned()]
}

/// `FROM_TRANSFER_TYPES` (`:79-83`)
pub const FROM_TRANSFER_TYPES: [TransferType; 5] = [
    TransferType::FromPrinter,
    TransferType::FromWeb,
    TransferType::FromConnect,
    TransferType::FromClient,
    TransferType::FromSlicer,
];

/// `TO_TRANSFER_TYPES` (`:85`)
pub const TO_TRANSFER_TYPES: [TransferType; 2] = [TransferType::ToConnect, TransferType::ToClient];

/// `ERROR_GRACE` (`:87`)
pub const ERROR_GRACE: f64 = 15.0;

/// `LINE_LENGTH` (`:89-90`): Characters of one display line PrusaLink writes to
pub const LINE_LENGTH: usize = 19;

pub const RECOVERY_PRIORITY: i64 = 60;
pub const PRINT_PRIORITY: i64 = 50;
pub const WIZARD_PRIORITY: i64 = 40;
pub const ERROR_PRIORITY: i64 = 30;
pub const ERROR_WAIT_PRIORITY: i64 = 31;
pub const UPLOAD_PRIORITY: i64 = 20;
pub const READY_PRIORITY: i64 = 11;
pub const IDLE_PRIORITY: i64 = 10;

/// `NETWORK_ERROR_GRACE` (`:101`)
pub const NETWORK_ERROR_GRACE: f64 = 20.0;

/// A handler of `event_queue` (difference 5)
pub type EventHandler = Box<dyn FnOnce(&LCDPrinter) + Send>;

/// Python `str.ljust(width)`
fn ljust(s: &str, width: usize) -> String {
    let len = s.chars().count();
    if len >= width {
        s.to_owned()
    } else {
        format!("{s}{}", " ".repeat(width - len))
    }
}

/// Python `str.center(width)`
fn center(s: &str, width: usize) -> String {
    let len = s.chars().count();
    if len >= width {
        return s.to_owned();
    }
    let marg = width - len;
    let left = marg / 2 + (marg & width & 1);
    format!("{}{s}{}", " ".repeat(left), " ".repeat(marg - left))
}

/// `Path(x).name`
fn path_name(path: &str) -> String {
    path.split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .next_back()
        .unwrap_or("")
        .to_owned()
}

/// `f"{value}"` of an optional string
fn py_str(value: &Option<String>) -> String {
    value.clone().unwrap_or_else(|| "None".to_owned())
}

/// A dict of conditions (difference 8)
fn conditions(pairs: &[(&str, String)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), value.clone()))
        .collect()
}

/// `AttributeError` of a model part that is not there (difference 7)
fn missing(name: &str) -> PyErr {
    PyErr::Other(
        "AttributeError",
        format!("'Model' object has no attribute '{name}'"),
    )
}

/// The attributes the source keeps on `self` that change (difference 6)
pub struct LcdState {
    pub carousel: Carousel,
    pub ignore_errors_to: f64,
    pub network_error_at: Option<f64>,
    pub fw_msg_end_at: f64,
    pub idle_from: f64,
    /// Used for ignoring LCD status updated that we generate
    pub ignore: i64,
    pub current_line: Option<LCDLine>,
}

/// `LCDPrinter` (`:116-591`): Reports PrusaLink status on the printer LCD whenever possible
pub struct LCDPrinter {
    pub serial_queue: Option<Arc<dyn SerialQueue + Send + Sync>>,
    pub model: Shared<Model>,
    pub settings: Shared<Settings>,
    pub printer: Arc<Printer>,
    pub printer_number: Option<String>,

    pub event_queue: Mutex<VecDeque<EventHandler>>,

    pub quit_evt: Event,
    pub display_thread: Thread,

    pub notiff_event: Event,

    pub error_screen: ScreenId,
    pub upload_screen: ScreenId,
    pub wizard_screen: ScreenId,
    pub print_screen: ScreenId,
    pub wait_screen: ScreenId,
    pub ready_screen: ScreenId,
    pub idle_screen: ScreenId,
    pub recovery_screen: ScreenId,

    state: Mutex<LcdState>,
    conditions: Arc<Conditions>,
    time: Clock,
    me: Weak<LCDPrinter>,
}

impl LCDPrinter {
    /// `__init__(serial_queue, model, settings, printer, printer_number)` (`:120-203`)
    pub fn new(
        serial_queue: Option<Arc<dyn SerialQueue + Send + Sync>>,
        model: Shared<Model>,
        settings: Shared<Settings>,
        printer: Arc<Printer>,
        printer_number: Option<String>,
        conditions: Arc<Conditions>,
    ) -> Arc<LCDPrinter> {
        LCDPrinter::with_clock(
            serial_queue,
            model,
            settings,
            printer,
            printer_number,
            conditions,
            Arc::new(time),
        )
    }

    /// [`LCDPrinter::new`] with its `time()` (difference 4)
    pub fn with_clock(
        serial_queue: Option<Arc<dyn SerialQueue + Send + Sync>>,
        model: Shared<Model>,
        settings: Shared<Settings>,
        printer: Arc<Printer>,
        printer_number: Option<String>,
        conditions: Arc<Conditions>,
        time: Clock,
    ) -> Arc<LCDPrinter> {
        // self.error_screen = Screen(chime_gcode=ERROR_CHIME) ... in the carousel's order
        let screens = vec![
            // print_screen = Screen(order=1)
            Screen::new(true, None, 1),
            // wizard_screen = Screen(chime_gcode=WELCOME_CHIME)
            Screen::new(true, Some(welcome_chime()), 0),
            // wait_screen = Screen(resets_idle=False)
            Screen::new(false, None, 0),
            // error_screen = Screen(chime_gcode=ERROR_CHIME)
            Screen::new(true, Some(error_chime()), 0),
            // upload_screen = Screen(chime_gcode=UPLOAD_CHIME)
            Screen::new(true, Some(upload_chime()), 0),
            // ready_screen = Screen(resets_idle=False)
            Screen::new(false, None, 0),
            // idle_screen = Screen(resets_idle=False)
            Screen::new(false, None, 0),
            // recovery_screen = Screen(resets_idle=False)
            Screen::new(false, None, 0),
        ];
        let (print_screen, wizard_screen, wait_screen, error_screen) = (0, 1, 2, 3);
        let (upload_screen, ready_screen, idle_screen, recovery_screen) = (4, 5, 6, 7);
        let mut carousel = Carousel::new(screens);

        carousel.set_priority(print_screen, PRINT_PRIORITY);
        carousel.set_priority(wizard_screen, WIZARD_PRIORITY);
        carousel.set_priority(error_screen, ERROR_PRIORITY);
        carousel.set_priority(upload_screen, UPLOAD_PRIORITY);
        carousel.set_priority(ready_screen, READY_PRIORITY);
        carousel.set_priority(idle_screen, IDLE_PRIORITY);
        carousel.set_priority(recovery_screen, RECOVERY_PRIORITY);

        // wait_zip = zip(["Please wait"] * 7, ["." * i for i in range(1, 8)])
        let wait_text: String = (1..8)
            .map(|i| ljust(&format!("Please wait{}", ".".repeat(i)), LINE_LENGTH))
            .collect();
        carousel.set_text(wait_screen, &wait_text, 1.5, 0.0, LINE_LENGTH, 0.0);

        carousel.set_text(ready_screen, "Ready to print", 5.0, 0.0, 10, 0.0);

        carousel.set_text(recovery_screen, "Ready to recover", 5.0, 0.0, 10, 0.0);

        let now = time();
        Arc::new_cyclic(|me| LCDPrinter {
            serial_queue,
            model,
            settings,
            printer,
            printer_number,
            event_queue: Mutex::new(VecDeque::new()),
            quit_evt: Event::new(),
            display_thread: Thread::new(false),
            notiff_event: Event::new(),
            error_screen,
            upload_screen,
            wizard_screen,
            print_screen,
            wait_screen,
            ready_screen,
            idle_screen,
            recovery_screen,
            state: Mutex::new(LcdState {
                carousel,
                // Need to implement this in state manager. Only problem is, it's driven
                // Cannot update itself. For now, this is the workaround
                // self.reset_error_grace()
                ignore_errors_to: now + ERROR_GRACE,
                // The error reporting for connection problems is too eager
                // and cannot be turned off. Let's put a rug over the intermittent
                // issues here.
                // THIS HAS TO GO! FIXME!!!!
                network_error_at: None,
                fw_msg_end_at: time(),
                idle_from: time(),
                ignore: 0,
                current_line: None,
            }),
            conditions,
            time,
            me: me.clone(),
        })
    }

    /// `self.<attribute>` (difference 6)
    pub fn state(&self) -> MutexGuard<'_, LcdState> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn now(&self) -> f64 {
        (self.time)()
    }

    /// `start()` (`:205-207`): Starts the module
    pub fn start(&self) -> Result<(), PyErr> {
        let me = self.me.clone();
        self.display_thread
            .start(move || {
                if let Some(me) = me.upgrade() {
                    me._lcd_printer();
                }
            })
            .map_err(|e| PyErr::Other("RuntimeError", e.0.to_owned()))
    }

    /// `lcd_updated(sender, match)` (`:209-224`): Gets called each time the firmware prints out
    /// "LCD status changed. The ignore parameter counts how many messages have we sent, so we
    /// don't misrecognize our messages as FW printing something by itself
    pub fn lcd_updated(&self, r#match: Option<&Match>) {
        // assert sender is not None
        assert!(r#match.is_some());

        let mut state = self.state();
        if state.ignore > 0 {
            state.ignore -= 1;
        } else {
            let now = self.now();
            state.idle_from = now; // self._reset_idle()
            state.fw_msg_end_at = self.now() + FW_MESSAGE_TIMEOUT as f64;
            drop(state);
            self.add_event(Box::new(|lcd: &LCDPrinter| {
                lcd.state().carousel.set_rewind()
            }));
        }
    }

    /// `_message_and_disable(screen, message)` (`:226-231`): If the screen is enabled, disable
    /// it, and print out a message
    fn _message_and_disable(&self, state: &mut LcdState, screen: ScreenId, message: &str) {
        if !state.carousel.is_enabled(screen) {
            return;
        }
        let line = LCDLine::plain(message, self.now());
        state.carousel.add_message(line);
        state.carousel.disable(screen);
    }

    /// `whats_going_on()` (`:233-242`): Get a grip on the situation and set up the screens and
    /// carousel accordingly
    pub fn whats_going_on(&self) -> Result<(), PyErr> {
        let mut state = self.state();
        self._check_printing(&mut state)?;
        self._check_errors(&mut state)?;
        self._check_wizard(&mut state)?;
        self._check_upload(&mut state)?;
        self._check_ready(&mut state)?;
        self._check_idle(&mut state)?;
        self._check_recovery(&mut state)?;
        Ok(())
    }

    /// `self.model.job`: (job_state, selected_file_path)
    fn job(&self) -> Result<(JobState, Option<String>), PyErr> {
        let job = self
            .model
            .lock()
            .unwrap()
            .job
            .clone()
            .ok_or_else(|| missing("job"))?;
        let job = job.lock().unwrap();
        Ok((job.job_state, job.selected_file_path.clone()))
    }

    /// `self.model.file_printer`: (recovering, recovery_ready)
    fn file_printer(&self) -> Result<(bool, bool), PyErr> {
        let data = self
            .model
            .lock()
            .unwrap()
            .file_printer
            .clone()
            .ok_or_else(|| missing("file_printer"))?;
        let data = data.lock().unwrap();
        Ok((data.recovering, data.recovery_ready))
    }

    /// `self.model.state_manager.current_state`
    fn current_state(&self) -> Result<State, PyErr> {
        let data = self
            .model
            .lock()
            .unwrap()
            .state_manager
            .clone()
            .ok_or_else(|| missing("state_manager"))?;
        let current_state = data.lock().unwrap().current_state;
        Ok(current_state)
    }

    /// `self.model.ip_updater.local_ip`
    fn local_ip(&self) -> Result<Option<String>, PyErr> {
        let data = self
            .model
            .lock()
            .unwrap()
            .ip_updater
            .clone()
            .ok_or_else(|| missing("ip_updater"))?;
        let local_ip = data.lock().unwrap().local_ip.clone();
        Ok(local_ip)
    }

    /// `_check_printing()` (`:244-264`): Should a printing display be activated? And what
    /// should it say?
    fn _check_printing(&self, state: &mut LcdState) -> Result<(), PyErr> {
        let (job_state, selected_file_path) = self.job()?;
        if let (JobState::InProgress, Some(selected_file_path)) = (job_state, selected_file_path) {
            // We're printing! Display the file name
            state.carousel.enable(self.print_screen, false);

            let filename = path_name(&selected_file_path);
            // MK3 cannot print semicolons, replace them with an approximation
            let safe_filename = filename.replace(';', ",:");
            let (rewinding, _) = self.file_printer()?;
            let conditions = conditions(&[
                ("filename", safe_filename.clone()),
                ("rewinding", rewinding.to_string()),
            ]);
            if state.carousel.screens[self.print_screen].conditions != conditions {
                state.carousel.screens[self.print_screen].conditions = conditions;
                if rewinding {
                    state
                        .carousel
                        .set_text_default(self.print_screen, "Preparing recovery");
                } else {
                    state
                        .carousel
                        .set_text_default(self.print_screen, &safe_filename);
                }
            }
        } else {
            state.carousel.disable(self.print_screen);
        }
        Ok(())
    }

    /// `NET_TRACKER.is_tracked(error)`
    fn net_tracked(&self, error: Condition) -> bool {
        self.conditions.net_tracker.is_tracked(error)
    }

    /// `_filter_http(error)` (`:266-280`): Filter any network errors for the first X seconds
    fn _filter_http(&self, state: &mut LcdState, error: Option<Condition>) -> Option<Condition> {
        if error.is_none() {
            state.network_error_at = None;
        }

        if let Some(condition) = error
            && self.net_tracked(condition)
        {
            // Silence the error until timeout
            let Some(network_error_at) = state.network_error_at else {
                state.network_error_at = Some(self.now());
                return None;
            };

            let time_since_error = self.now() - network_error_at;
            if time_since_error < NETWORK_ERROR_GRACE {
                return None;
            }
        }

        error
    }

    /// `ERROR_MESSAGES[error]` (`:62-77`); `None`: `error not in ERROR_MESSAGES`
    fn error_message(&self, error: Condition) -> Option<&'static str> {
        let c = &self.conditions;
        let messages: [(Condition, &'static str); 12] = [
            (c.id, "Unsupported printer"),
            (c.fw, "Err unsupported FW"),
            (c.sn, "Err obtaining S/N"),
            (c.upgraded, "Upgraded - re-reg."),
            (c.job_id, "Err reading job id"),
            // Connect is reached, but it does not answer in time or answers 5xx
            (CHAIN.http, "Connect no response"),
            (CHAIN.token, "Error bad token"),
            (CHAIN.api, "Connect error 4xx"),
            // Link cannot tell a missing Internet from an unreachable Connect
            (CHAIN.internet, "Connect unreachable"),
            (c.lan, "No LAN access"),
            (c.phy, "No usable NIC"),
            (c.device, "No network hardware"),
        ];
        messages
            .iter()
            .find(|(condition, _)| *condition == error)
            .map(|(_, message)| *message)
    }

    /// `_check_errors()` (`:282-337`): Should an error display be activated? And what should
    /// it say?
    fn _check_errors(&self, state: &mut LcdState) -> Result<(), PyErr> {
        let unfiltered_error = CHAIN.tracker.get_worst();
        let error_grace_ended = self.now() - state.ignore_errors_to > 0.0;

        let error = self._filter_http(state, unfiltered_error);

        if error.is_some() && !error_grace_ended {
            state.carousel.enable(self.wait_screen, false);
        } else {
            self._message_and_disable(state, self.wait_screen, "PrusaLink OK");
        }

        let Some(error) = error else {
            self._message_and_disable(state, self.error_screen, "Errors resolved");
            return Ok(());
        };
        let Some(message) = self.error_message(error) else {
            state.carousel.disable(self.error_screen);
            return Ok(());
        };
        if error_grace_ended {
            // An error has been discovered, tell the user what it is
            let current_state = self.current_state()?;

            let network_error_chime = {
                let settings = self.settings.lock().unwrap();
                matches!(
                    settings.printer.attr("network_error_chime"),
                    Ok(ConfigValue::Bool(true))
                )
            };
            let silence_because_network = self.net_tracked(error) && !network_error_chime;
            let silence_because_printing = current_state == State::Printing;

            state.carousel.enable(
                self.error_screen,
                silence_because_network || silence_because_printing,
            );

            let conditions = conditions(&[
                ("lan", self.conditions.lan.state().name().to_owned()),
                ("error", error.name()),
            ]);
            if state.carousel.screens[self.error_screen].conditions != conditions {
                state.carousel.screens[self.error_screen].conditions = conditions;

                // No scrolling errors, just a screen worth of explanations
                // and another one for the IP address
                let mut text = ljust(
                    &message.chars().take(LINE_LENGTH).collect::<String>(),
                    LINE_LENGTH,
                );
                // log.warning("Displaying an error message %s", text)

                let ip = self.local_ip()?;
                if let Some(ip) = ip {
                    text += &ljust(&format!("see {ip}"), LINE_LENGTH);
                }
                state
                    .carousel
                    .set_text(self.error_screen, &text, 2.0, 2.0, LINE_LENGTH, 8.0);
            }

            if self.job()?.0 == JobState::InProgress {
                state.carousel.set_priority(self.error_screen, 50);
            } else {
                state
                    .carousel
                    .set_priority(self.error_screen, ERROR_PRIORITY);
            }
        }
        Ok(())
    }

    /// `_check_wizard()` (`:339-363`): Should a welcome display be shown? What should it say?
    fn _check_wizard(&self, state: &mut LcdState) -> Result<(), PyErr> {
        let wizard_needed = self.settings.lock().unwrap().is_wizard_needed();
        if wizard_needed && self.conditions.lan.is_ok() {
            state.carousel.enable(self.wizard_screen, false);
            let ip = self.local_ip()?;
            let conditions = conditions(&[
                ("lan", self.conditions.lan.state().name().to_owned()),
                ("wizard_needed", wizard_needed.to_string()),
                ("ip", py_str(&ip)),
            ]);
            if state.carousel.screens[self.wizard_screen].conditions != conditions {
                state.carousel.screens[self.wizard_screen].conditions = conditions;
                let local_ip = py_str(&self.local_ip()?);
                let text = if let Some(printer_number) = &self.printer_number {
                    format!("{local_ip}/{printer_number}")
                } else {
                    // Can't have a capital G because old FW doesn't understand
                    // What's a print command and what's not. It differentiated
                    // between them using `"G" in command` condition
                    format!("Go: {local_ip}")
                };
                state
                    .carousel
                    .set_text(self.wizard_screen, &text, 2.0, 2.0, 10, 10.0);
            }
        } else {
            self._message_and_disable(state, self.wizard_screen, "Setup completed");
        }
        Ok(())
    }

    /// `_get_progress_graphic(progress, sync_type)` (`:365-399`)
    pub fn _get_progress_graphic(progress: f64, sync_type: TransferType) -> String {
        let bar_length: i64 = 12;
        // Have 12 characters for the load bar,
        // increased to 14 by the arrow visibility
        // [Sync|->:     0%     ]
        // [Sync|->:>    5%     ]
        // [Sync|->:=====95%===>]
        // [Sync|->:====100%====]

        // index of 0 and 13 means a hidden arrow
        let rough_index = progress / (100.0 / (bar_length + 2) as f64);
        let index = (rough_index.floor() as i64).min(bar_length + 1);
        let display_arrow = 0 < index && index < 13;

        let mut progress_background = "=".repeat(0.max(index - 1) as usize);
        if display_arrow {
            progress_background += ">";
        }
        let progress_background: Vec<char> = ljust(&progress_background, bar_length as usize)
            .chars()
            .collect();

        // Put percentage over the background
        let int_progress = progress.round_ties_even() as i64;
        let string_progress = format!("{int_progress}%");
        let centered_progress = center(&string_progress, bar_length as usize);
        let centering_index = centered_progress
            .find(&string_progress)
            .map(|byte| centered_progress[..byte].chars().count())
            .unwrap_or(0);

        let mut progress_graphic = "Sync  :".to_owned();
        if FROM_TRANSFER_TYPES.contains(&sync_type) {
            progress_graphic = "Sync\x7E|:".to_owned();
        }
        if TO_TRANSFER_TYPES.contains(&sync_type) {
            progress_graphic = "Sync|\x7E:".to_owned();
        }
        let slice = |from: usize, to: usize| -> String {
            let to = to.min(progress_background.len());
            let from = from.min(to);
            progress_background[from..to].iter().collect()
        };
        progress_graphic += &slice(0, centering_index);
        progress_graphic += &string_progress;
        progress_graphic += &slice(
            centering_index + string_progress.chars().count(),
            progress_background.len(),
        );
        progress_graphic
    }

    /// `_check_upload()` (`:401-428`): Should an upload display be visible? And what should it
    /// say?
    fn _check_upload(&self, state: &mut LcdState) -> Result<(), PyErr> {
        let current_state = self.current_state()?;
        if PRINTING_STATES.contains(&current_state) && current_state != State::Printing {
            state
                .carousel
                .set_priority(self.upload_screen, PRINT_PRIORITY + 10);
        } else {
            state
                .carousel
                .set_priority(self.upload_screen, PRINT_PRIORITY);
        }
        let transfer = &self.printer.transfer;
        if transfer.in_progress() {
            state.carousel.enable(self.upload_screen, false);
            let progress = transfer.progress().map_err(|e| match e {
                // the property's own exception (`ZeroDivisionError` of a size of 0)
                maker_connect_sdk::download::Exception::Other(class, message) => {
                    PyErr::Other(class, message)
                }
                maker_connect_sdk::download::Exception::Value(message) => {
                    PyErr::ValueError(message)
                }
                maker_connect_sdk::download::Exception::Os(err) => {
                    PyErr::Other(err.class_name(), err.repr())
                }
            })?;
            let sync_type = transfer.data().type_;
            let progress_graphic = Self::_get_progress_graphic(progress, sync_type);
            state
                .carousel
                .set_text(self.upload_screen, &progress_graphic, 0.5, 0.0, 10, 0.0);
        } else if state.carousel.is_enabled(self.upload_screen) {
            let transferred = transfer.transferred();
            let size = transfer.data().size;
            let finished = size == Some(transferred);
            if finished {
                self._message_and_disable(state, self.upload_screen, "Transfer finished");
            } else {
                self._message_and_disable(state, self.upload_screen, "Transfer stopped");
            }
        } else {
            state.carousel.disable(self.upload_screen);
        }
        Ok(())
    }

    /// `_check_ready()` (`:430-445`): Should the ready screen be shown?
    fn _check_ready(&self, state: &mut LcdState) -> Result<(), PyErr> {
        if self.current_state()? == State::Ready && self.conditions.lan.is_ok() {
            state.carousel.enable(self.ready_screen, false);
            let ip = self.local_ip()?;
            let conditions = conditions(&[("ip", py_str(&ip))]);
            if state.carousel.screens[self.ready_screen].conditions != conditions {
                state.carousel.screens[self.ready_screen].conditions = conditions;
                let text = ljust("Ready to print", LINE_LENGTH) + &ljust(&py_str(&ip), LINE_LENGTH);
                state
                    .carousel
                    .set_text(self.ready_screen, &text, 4.0, 2.0, LINE_LENGTH, 5.0);
            }
        } else {
            state.carousel.disable(self.ready_screen);
        }
        Ok(())
    }

    /// `_check_recovery()` (`:447-452`): Should the ready screen be shown?
    fn _check_recovery(&self, state: &mut LcdState) -> Result<(), PyErr> {
        let (_, recovery_ready) = self.file_printer()?;
        if recovery_ready {
            state.carousel.enable(self.recovery_screen, false);
        } else {
            state.carousel.disable(self.recovery_screen);
        }
        Ok(())
    }

    /// `_check_idle()` (`:454-483`): Should the idle screen be shown? And what should it say?
    fn _check_idle(&self, state: &mut LcdState) -> Result<(), PyErr> {
        if self.now() - state.idle_from > SLEEP_SCREEN_TIMEOUT as f64 && self.conditions.lan.is_ok()
        {
            state.carousel.enable(self.idle_screen, false);
            let local_ip = self.local_ip()?;
            let ip_text = if let Some(printer_number) = &self.printer_number {
                format!("{}/{printer_number}", py_str(&local_ip))
            } else {
                py_str(&local_ip)
            };
            let speed = self.model.lock().unwrap().latest_telemetry.speed;
            let conditions = conditions(&[
                ("ip", py_str(&local_ip)),
                (
                    "speed",
                    speed.map_or_else(|| "None".to_owned(), |s| s.to_string()),
                ),
            ]);
            if state.carousel.screens[self.idle_screen].conditions != conditions {
                state.carousel.screens[self.idle_screen].conditions = conditions;
                if speed != Some(42) {
                    let text = ljust("PrusaLink OK.", LINE_LENGTH) + &ljust(&ip_text, LINE_LENGTH);
                    state
                        .carousel
                        .set_text(self.idle_screen, &text, 2.0, 2.0, LINE_LENGTH, 12.0);
                } else {
                    state.carousel.set_text(
                        self.idle_screen,
                        "The Answer to the Great Question... Of Life, the Universe and \
                         Everything... Is... Forty-Two.",
                        0.3,
                        2.0,
                        1,
                        5.0,
                    );
                }
            }
        } else {
            state.carousel.disable(self.idle_screen);
        }
        Ok(())
    }

    /// `get_wait_interval()` (`:485-493`): How long to wait until the next line might want to be
    /// shown
    pub fn get_wait_interval(&self) -> f64 {
        let current_time = self.now();
        let state = self.state();

        let mut wait_for = QUIT_INTERVAL;
        wait_for = wait_for.max(state.fw_msg_end_at - current_time);
        if let Some(current_line) = &state.current_line {
            wait_for = wait_for.max(current_line.ends_at - current_time);
        }
        wait_for
    }

    /// `should_advance_carousel()` (`:495-504`): Should we get a new line from the carousel?
    pub fn should_advance_carousel(&self) -> bool {
        let mut to_advance_carousel = true;
        let state = self.state();
        let line = &state.current_line;
        if self.now() < state.fw_msg_end_at {
            to_advance_carousel = false;
        } else if let Some(line) = line
            && self.now() < line.ends_at
            && !state.carousel.to_rewind
        {
            to_advance_carousel = false;
        }
        to_advance_carousel
    }

    /// `_lcd_printer()` (`:506-525`): This is the thread controlling what gets displayed
    fn _lcd_printer(&self) {
        // prctl_name() (not covered)
        let mut started = LCDLine::plain("PrusaLink started", self.now());
        if self._print(&mut started, None).is_err() {
            return; // difference 7
        }
        while !self.quit_evt.is_set() {
            self.notiff_event.wait(Some(self.get_wait_interval()));
            self.notiff_event.clear();

            let handler = self.event_queue.lock().unwrap().pop_front();
            if let Some(handler) = handler {
                handler(self);
            }

            // Lets update our state
            if self.whats_going_on().is_err() {
                // the exception ends the thread (difference 7)
                return;
            }

            if self.should_advance_carousel() {
                let now = self.now();
                let line = self.state().carousel.get_next(now);
                self.state().current_line = line.clone();
                // Get the line and send it to the printer
                if let Some(mut line) = line {
                    let printed = self._print(&mut line, None);
                    self.state().current_line = Some(line);
                    if printed.is_err() {
                        return; // difference 7
                    }
                }
            }
        }
    }

    /// `_print(line, to_wait=None)` (`:527-554`): Sends the given message using M117 gcode and
    /// waits for its confirmation
    ///
    /// :param line: Text to be shown in the status portion of the printer LCD
    pub fn _print(
        &self,
        line: &mut LCDLine,
        to_wait: Option<&dyn Fn() -> bool>,
    ) -> Result<(), PyErr> {
        if line.resets_idle {
            self._reset_idle();
        }
        let ascii_text = unidecode(&line.text);
        self.state().ignore += 1;
        // `enqueue_instruction(None, ...)` raises AttributeError, as in the source
        let serial_queue = self.serial_queue.as_ref().ok_or_else(|| {
            PyErr::Other(
                "AttributeError",
                "'NoneType' object has no attribute 'enqueue_one'".to_owned(),
            )
        })?;
        let instruction = enqueue_instruction(
            serial_queue.as_ref(),
            &format!("M117 \x7E{ascii_text}"),
            true,
            false,
        )?;

        // Play a sound accompanying the newly shown thing
        for command in &line.chime_gcode {
            enqueue_instruction(serial_queue.as_ref(), command, false, false)?;
        }

        let _success = match to_wait {
            None => {
                wait_for_instruction(instruction.as_ref(), &|| true, Some(&self.quit_evt), None)
            }
            Some(to_wait) => wait_for_instruction(instruction.as_ref(), to_wait, None, None),
        };
        // if success: log.debug("Printed: '%s' on the LCD.", line.text)
        line.reset_end(self.now());
        Ok(())
    }

    /// `_reset_idle()` (`:556-558`): Reset the idle time form to the current time
    fn _reset_idle(&self) {
        let now = self.now();
        self.state().idle_from = now;
    }

    /// `stop(fast=False)` (`:560-569`): Stops the module, if not required to go fast, prints a
    /// goodbye message
    pub fn stop(&self, fast: bool) -> Result<(), PyErr> {
        self.quit_evt.set();
        if !fast {
            let time_out_at = self.now() + 5.0;
            self.wait_stopped();
            let mut line = LCDLine::plain("PrusaLink stopped", self.now());
            self._print(&mut line, Some(&|| self.now() < time_out_at))?;
        }
        Ok(())
    }

    /// `wait_stopped()` (`:571-573`): Waits for LCD Printer to quit
    pub fn wait_stopped(&self) {
        let _ = self.display_thread.join(None);
    }

    /// `add_event(handler)` (`:575-578`): Adds a handler to the LCDPrinter event queue
    pub fn add_event(&self, handler: EventHandler) {
        self.event_queue.lock().unwrap().push_back(handler);
        self.notify();
    }

    /// `notify()` (`:580-582`): Wakes up the LCD printer, so it checks its state
    pub fn notify(&self) {
        self.notiff_event.set();
    }

    /// `reset_error_grace()` (`:584-586`): Resets the grace period for errors to clear
    pub fn reset_error_grace(&self) {
        let now = self.now();
        self.state().ignore_errors_to = now + ERROR_GRACE;
    }

    /// `@through_queue print_message(line)` (`:588-591`, `through_queue` `:104-113`): Print a message at most LINE_LENGTH chars long
    pub fn print_message(&self, line: LCDLine) {
        self.add_event(Box::new(move |lcd: &LCDPrinter| {
            lcd.state().carousel.add_message(line)
        }));
    }
}
