//! PrusaLink's `tests/test_mmu_observer.py` (`171148ce`), test by test. The passer is a
//! [`Passer`] that records each `set_telemetry`; the printer is the SDK's own [`Printer`], whose
//! queue holds what `event_cb` puts there; the parser remembers the handlers.

use std::sync::atomic::AtomicUsize;

use fancy_regex::Regex;
use maker_connect_sdk::consts::PrinterType;
use maker_connect_sdk::models::LoopObject;

use super::*;
use crate::ports::prusalink::blinker::Receiver;
use crate::ports::prusalink::instruction::Match;
use crate::ports::prusalink::serial_parser::RegexPairing;

#[derive(Default)]
struct Passer {
    sent: Mutex<Vec<Telemetry>>,
}

impl SetTelemetry for Passer {
    fn set_telemetry(&self, new_telemetry: &Telemetry) -> Result<(), PyErr> {
        self.sent.lock().unwrap().push(new_telemetry.clone());
        Ok(())
    }
}

#[derive(Default)]
struct FakeParser {
    added: AtomicUsize,
}

impl Parser for FakeParser {
    fn add_decoupled_handler(&self, _: &Regex, _: &Handler) -> Result<(), PyErr> {
        self.added.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn remove_handler(&self, _: &Regex, _: &Handler) -> Result<(), PyErr> {
        Ok(())
    }
}

struct Fixture {
    observer: Arc<MMUObserver>,
    passer: Arc<Passer>,
    printer: Arc<Printer>,
    parser: Arc<FakeParser>,
}

/// The `observer` fixture (`:24-27`)
fn observer() -> Fixture {
    let passer = Arc::new(Passer::default());
    let parser = Arc::new(FakeParser::default());
    let printer = Printer::new(Some(PrinterType::I3Mk3S), Some("SN"), Some("FP"), true).unwrap();
    // events reach the queue only with a token (the SDK's `event_cb`, `__init__.py:319-321`)
    printer.set_connection("http://server:8000", "token");
    let observer = MMUObserver::new(
        parser.clone(),
        Arc::new(Mutex::new(Model::new())),
        printer.clone(),
        passer.clone(),
    )
    .unwrap();
    Fixture {
        observer,
        passer,
        printer,
        parser,
    }
}

impl Fixture {
    /// `telemetry_sent(observer)` (`:30-33`): The last telemetry passed to the passer
    fn telemetry_sent(&self) -> Telemetry {
        self.passer.sent.lock().unwrap().last().unwrap().clone()
    }

    fn calls(&self) -> usize {
        self.passer.sent.lock().unwrap().len()
    }

    /// `q0_response(observer, line)` (`:36-40`): Primes the observer and passes the response
    fn q0_response(&self, line: &str) {
        self.observer
            .prime_q0(&fired(&MMU_Q0_REGEX, "echo:MMU2:>Q0*cd."));
        self.observer
            .handle_q0_response(&fired(&MMU_Q0_RESPONSE_REGEX, line))
            .unwrap();
    }

    fn events(&self) -> Vec<serde_json::Value> {
        let mut out = vec![];
        while let Some(item) = self.printer.queue.get(0.0) {
            if let LoopObject::Event(event) = item {
                out.push(event.to_payload());
            }
        }
        out
    }
}

/// What a handler gets for `line` (`search`, as `MMU_PROGRESS_REGEX.search`).
fn fired(regex: &Regex, line: &str) -> Fired {
    let captures = regex.captures(line).unwrap().unwrap();
    Fired {
        sender: Arc::new(RegexPairing::new(regex.clone(), 0.0)),
        r#match: Some(Arc::new(Match::new(regex, &captures))),
    }
}

fn counter(signal: &Signal<()>) -> (Arc<AtomicUsize>, Arc<Receiver<()>>) {
    let count = Arc::new(AtomicUsize::new(0));
    let into = count.clone();
    let receiver: Arc<Receiver<()>> = Arc::new(move |_| {
        into.fetch_add(1, Ordering::SeqCst);
    });
    signal.connect(&receiver, false);
    (count, receiver)
}

/// The first telemetry says nothing is active (`:43-47`)
#[test]
fn test_starts_with_no_active_slot() {
    let f = observer();
    assert_eq!(
        f.telemetry_sent(),
        slot_telemetry(Slot {
            active: Some(0),
            ..Slot::default()
        })
    );
    assert_eq!(f.observer.data.lock().unwrap().current_error_code, None);
}

/// All the interesting lines are listened to (`:50-54`)
#[test]
fn test_handlers_registered() {
    let f = observer();
    assert_eq!(f.parser.added.load(Ordering::SeqCst), 4);
}

/// The progress message is mapped to a code (`:57-62`)
#[test]
fn test_progress() {
    let f = observer();
    let message = "Engaging idler";
    f.observer
        .handle_mmu_progress(&fired(&MMU_PROGRESS_REGEX, &format!("echo:MMU2:{message}")))
        .unwrap();
    let code = MMU_PROGRESS_MAP
        .iter()
        .find(|(known, _)| *known == message)
        .map(|(_, code)| *code);
    assert_eq!(f.telemetry_sent().slot.unwrap().state, code);
}

/// The slot is numbered from one, 99 means none (`:65-71`)
#[test]
fn test_active_slot() {
    for (raw, active) in [(0, 1), (4, 5), (99, 0)] {
        let f = observer();
        f.observer
            .handle_active_slot(&fired(
                &MMU_SLOT_REGEX,
                &format!("echo:MMU2:MMU2tool={raw}"),
            ))
            .unwrap();
        assert_eq!(f.telemetry_sent().slot.unwrap().active, Some(active));
    }
}

/// Only the answer to our question is interesting (`:74-79`)
#[test]
fn test_q0_response_ignored_without_query() {
    let f = observer();
    let calls = f.calls();
    f.observer
        .handle_q0_response(&fired(&MMU_Q0_RESPONSE_REGEX, "echo:MMU2:<T1 P1b*cd."))
        .unwrap();
    assert_eq!(f.calls(), calls);
}

/// The running command is reported once (`:82-87`)
#[test]
fn test_q0_command_in_progress() {
    let f = observer();
    f.q0_response("echo:MMU2:<T1 P1b*cd.");
    assert_eq!(
        f.telemetry_sent().slot.unwrap().command.as_deref(),
        Some("T1")
    );
    assert!(!f.observer.capture_q0.load(Ordering::SeqCst));
    assert_eq!(f.observer.data.lock().unwrap().current_error_code, None);
}

/// Finished command is not reported (`:90-94`)
#[test]
fn test_q0_finished_has_no_command() {
    let f = observer();
    let calls = f.calls();
    f.q0_response("echo:MMU2:<T1 F0*cd.");
    assert_eq!(f.calls(), calls);
}

/// The error is reported as an event, once (`:97-108`)
#[test]
fn test_q0_error() {
    let f = observer();
    let (changed, _receiver) = counter(&f.observer.error_changed_signal);
    f.q0_response("echo:MMU2:<T1 E8001*cd.");
    assert_eq!(
        f.observer
            .data
            .lock()
            .unwrap()
            .current_error_code
            .as_deref(),
        Some("04101")
    );
    let events = f.events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["event"], "SLOT_EVENT");
    assert_eq!(events[0]["source"], "SLOT");
    assert_eq!(events[0]["data"]["code"], "04101");
    assert_eq!(changed.load(Ordering::SeqCst), 1);

    f.q0_response("echo:MMU2:<T1 E8001*cd.");
    assert!(f.events().is_empty());
    assert_eq!(changed.load(Ordering::SeqCst), 1);
}

/// The error disappears with a normal answer (`:111-117`)
#[test]
fn test_error_cleared() {
    let f = observer();
    f.q0_response("echo:MMU2:<T1 E8001*cd.");
    let (changed, _receiver) = counter(&f.observer.error_changed_signal);
    f.q0_response("echo:MMU2:<T1 F0*cd.");
    assert_eq!(f.observer.data.lock().unwrap().current_error_code, None);
    assert_eq!(changed.load(Ordering::SeqCst), 1);
}
