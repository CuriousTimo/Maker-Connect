//! PrusaLink's `printer_adapter/mmu_observer.py` (`reference/Prusa-Link`, `171148ce`): Contains
//! the mmu output observing code, that compiles the readouts into telemetry values (#250,
//! section F2).
//!
//! **Differences:**
//! 1. `printer: MyPrinter` (`:30`) comes with section G2; `MMUObserver` uses only `event_cb` of
//!    it, which `MyPrinter` takes from the SDK's `Printer` ([`Printer`]).
//! 2. `telemetry_passer` is what the observer uses of it, [`SetTelemetry`]
//!    (`TelemetryPasser.set_telemetry`); the tests give their own.
//! 3. `error_changed_signal.send()`: a receiver gets `()`.
//! 4. The model is the printer module's [`Shared`] [`Model`]; the handlers hold the observer
//!    weakly (`state_manager.rs`, difference 7).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

use maker_connect_gcode_metadata::py::{PyErr, repr_str};
use maker_connect_sdk::consts::{Event, Source};
use maker_connect_sdk::models::Kwargs;
use maker_connect_sdk::printer::Printer;
use serde_json::json;

use super::blinker::Signal;
use super::consts::{MMU_ERROR_MAP, MMU_PROGRESS_MAP};
use super::heap::Shared;
use super::model::Model;
use super::model_classes::{Slot, Telemetry};
use super::module_data_classes::MMUObserverData;
use super::regular_expressions::{
    MMU_PROGRESS_REGEX, MMU_Q0_REGEX, MMU_Q0_RESPONSE_REGEX, MMU_SLOT_REGEX,
};
use super::serial_parser::{Fired, Handler};
use super::state_manager::Parser;
use super::telemetry_passer::TelemetryPasser;

/// What the observer uses of `TelemetryPasser` (difference 2).
pub trait SetTelemetry: Send + Sync {
    /// `set_telemetry(new_telemetry)`
    fn set_telemetry(&self, new_telemetry: &Telemetry) -> Result<(), PyErr>;
}

impl SetTelemetry for TelemetryPasser {
    fn set_telemetry(&self, new_telemetry: &Telemetry) -> Result<(), PyErr> {
        TelemetryPasser::set_telemetry(self, new_telemetry)
    }
}

/// `Telemetry(slot=slot)`
fn slot_telemetry(slot: Slot) -> Telemetry {
    Telemetry {
        slot: Some(slot),
        ..Telemetry::default()
    }
}

/// A match's group, `None` when it did not take part.
fn group(fired: &Fired, name: &str) -> Option<String> {
    fired
        .r#match
        .as_ref()
        .and_then(|m| m.named(name))
        .map(str::to_owned)
}

/// `MMUObserver` (`:23-132`): The class that observes the MMU output and sends passes the info
/// from it as telemetry
pub struct MMUObserver {
    pub serial_parser: Arc<dyn Parser>,
    pub model: Shared<Model>,
    pub data: Shared<MMUObserverData>,
    pub printer: Arc<Printer>,
    pub telemetry_passer: Arc<dyn SetTelemetry>,
    pub capture_q0: AtomicBool,
    pub error_changed_signal: Signal<()>,
}

impl MMUObserver {
    /// `__init__(serial_parser, model, printer, telemetry_passer)` (`:27-58`)
    pub fn new(
        serial_parser: Arc<dyn Parser>,
        model: Shared<Model>,
        printer: Arc<Printer>,
        telemetry_passer: Arc<dyn SetTelemetry>,
    ) -> Result<Arc<MMUObserver>, PyErr> {
        let data = Arc::new(Mutex::new(MMUObserverData {
            current_error_code: None,
        }));
        model.lock().unwrap().mmu_observer = Some(data.clone());

        let observer = Arc::new(MMUObserver {
            serial_parser,
            model,
            data,
            printer,
            telemetry_passer,
            capture_q0: AtomicBool::new(false),
            error_changed_signal: Signal::new(),
        });

        type Call = fn(&MMUObserver, &Fired) -> Result<(), PyErr>;
        let handlers: [(&fancy_regex::Regex, Call); 4] = [
            (&MMU_PROGRESS_REGEX, MMUObserver::handle_mmu_progress),
            (&MMU_SLOT_REGEX, MMUObserver::handle_active_slot),
            (&MMU_Q0_RESPONSE_REGEX, MMUObserver::handle_q0_response),
            (&MMU_Q0_REGEX, |observer, fired| {
                observer.prime_q0(fired);
                Ok(())
            }),
        ];
        for (regex, call) in handlers {
            let me: Weak<MMUObserver> = Arc::downgrade(&observer);
            let handler: Handler = Arc::new(move |fired: &Fired| {
                if let Some(observer) = me.upgrade() {
                    let _ = call(&observer, fired);
                }
            });
            observer
                .serial_parser
                .add_decoupled_handler(regex, &handler)?;
        }

        observer
            .telemetry_passer
            .set_telemetry(&slot_telemetry(Slot {
                active: Some(0),
                ..Slot::default()
            }))?;
        Ok(observer)
    }

    /// `_prime_q0(_, match)` (`:60-63`): Starts listening for the Q0 response
    pub fn prime_q0(&self, _fired: &Fired) {
        self.capture_q0.store(true, Ordering::SeqCst);
    }

    /// `_handle_mmu_progress(_, match)` (`:65-74`)
    pub fn handle_mmu_progress(&self, fired: &Fired) -> Result<(), PyErr> {
        let message = group(fired, "message");
        let code = MMU_PROGRESS_MAP
            .iter()
            .find(|(known, _)| Some(*known) == message.as_deref())
            .map(|(_, code)| *code);
        self.telemetry_passer.set_telemetry(&slot_telemetry(Slot {
            state: code,
            ..Slot::default()
        }))
    }

    /// `_handle_active_slot(_, match)` (`:76-88`)
    pub fn handle_active_slot(&self, fired: &Fired) -> Result<(), PyErr> {
        let text = group(fired, "slot").unwrap_or_default();
        let raw_active_slot: i64 = text.parse().map_err(|_| {
            PyErr::ValueError(format!(
                "invalid literal for int() with base 10: {}",
                repr_str(&text)
            ))
        })?;
        let active_slot = if raw_active_slot == 99 {
            0
        } else {
            raw_active_slot + 1
        };
        self.telemetry_passer.set_telemetry(&slot_telemetry(Slot {
            active: Some(active_slot),
            ..Slot::default()
        }))
    }

    /// `_handle_mmu_error(error_code)` (`:90-101`): Report an mmu error
    pub fn handle_mmu_error(&self, error_code: i64) {
        let mapped = MMU_ERROR_MAP
            .iter()
            .find(|(known, _)| *known == error_code)
            .map_or("None".to_owned(), |(_, code)| code.to_string());
        let prusa_error_code = format!("04{mapped}");
        {
            let mut data = self.data.lock().unwrap();
            if data.current_error_code.as_deref() == Some(prusa_error_code.as_str()) {
                return;
            }
            data.current_error_code = Some(prusa_error_code.clone());
        }
        let mut kwargs = Kwargs::new();
        kwargs.insert("code".to_owned(), json!(prusa_error_code));
        self.printer
            .event_cb(Event::SlotEvent, Source::Slot, None, None, kwargs);
        self.error_changed_signal.send(&());
    }

    /// `_handle_mmu_no_error()` (`:103-106`): Clear the mmu error
    pub fn handle_mmu_no_error(&self) {
        self.data.lock().unwrap().current_error_code = None;
        self.error_changed_signal.send(&());
    }

    /// `_handle_q0_response(_, match)` (`:108-132`): Parse the mmu Q0 status response
    pub fn handle_q0_response(&self, fired: &Fired) -> Result<(), PyErr> {
        if !self.capture_q0.load(Ordering::SeqCst) {
            return Ok(());
        }
        self.capture_q0.store(false, Ordering::SeqCst);

        let command_code = group(fired, "command");
        let progress_code = group(fired, "progress").unwrap_or_default();

        // Is there a command in progress? If yes, send it
        let Some(first) = progress_code.chars().next() else {
            return Err(PyErr::Other(
                "IndexError",
                "string index out of range".to_owned(),
            ));
        };
        if "PE".contains(first) {
            self.telemetry_passer.set_telemetry(&slot_telemetry(Slot {
                command: command_code,
                ..Slot::default()
            }))?;
        }

        // Figure out if there's an error being reported
        if let Some(hex) = progress_code.strip_prefix('E') {
            let error_code = i64::from_str_radix(hex, 16).map_err(|_| {
                PyErr::ValueError(format!(
                    "invalid literal for int() with base 16: {}",
                    repr_str(hex)
                ))
            })?;
            self.handle_mmu_error(error_code);
        } else {
            self.handle_mmu_no_error();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
