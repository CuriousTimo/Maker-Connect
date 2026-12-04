//! PrusaLink's `tests/test_state_manager.py` (`1424f4a`), test by test. The parser is a [`Parser`]
//! that remembers the handlers; `Timer`, `Thread`, `monotonic` and `ERROR_REASON_TIMEOUT` are a
//! [`Fake`] [`Env`]. `SERIAL` and `HW` are conditions of their own, not mocks: `SERIAL` starts OK
//! (the fixture's `successors_ok.return_value = True`), and setting its state runs the broke and
//! fixed handlers the state manager registered, as PrusaLink's own conditions would.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use maker_connect_sdk::conditions::Condition;

use super::*;
use crate::ports::prusalink::blinker::Receiver;
use crate::ports::prusalink::module_data_classes::{FilePrinterData, MMUObserverData};
use crate::ports::prusalink::serial_parser::RegexPairing;

/// The `parser` fixture (`:29-32`): remembers the handlers.
#[derive(Default)]
struct FakeParser {
    added: Mutex<Vec<(String, Handler)>>,
    removed: Mutex<Vec<(String, Handler)>>,
}

impl Parser for FakeParser {
    fn add_decoupled_handler(&self, regexp: &Regex, handler: &Handler) -> Result<(), PyErr> {
        self.added
            .lock()
            .unwrap()
            .push((regexp.as_str().to_owned(), handler.clone()));
        Ok(())
    }

    fn remove_handler(&self, regexp: &Regex, handler: &Handler) -> Result<(), PyErr> {
        self.removed
            .lock()
            .unwrap()
            .push((regexp.as_str().to_owned(), handler.clone()));
        Ok(())
    }
}

/// A `Timer` that is a `MagicMock`.
#[derive(Default)]
struct FakeTimer {
    started: AtomicBool,
    cancelled: AtomicBool,
}

impl PyTimer for Arc<FakeTimer> {
    fn start(&self) {
        self.started.store(true, Ordering::SeqCst);
    }
    fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }
    fn is_alive(&self) -> bool {
        self.started.load(Ordering::SeqCst) && !self.cancelled.load(Ordering::SeqCst)
    }
}

#[derive(Default)]
struct Fake {
    now: Mutex<f64>,
    timers: Mutex<Vec<Arc<FakeTimer>>>,
    threads: AtomicUsize,
    error_reason_timeout: Mutex<Option<f64>>,
}

impl Env for Fake {
    fn monotonic(&self) -> f64 {
        *self.now.lock().unwrap()
    }

    fn timer(&self, _: f64, _: Box<dyn FnOnce() + Send>) -> Box<dyn PyTimer> {
        let timer = Arc::new(FakeTimer::default());
        self.timers.lock().unwrap().push(timer.clone());
        Box::new(timer)
    }

    fn start_thread(&self, _: Box<dyn FnOnce() + Send>) {
        self.threads.fetch_add(1, Ordering::SeqCst);
    }

    fn error_reason_timeout(&self) -> f64 {
        self.error_reason_timeout
            .lock()
            .unwrap()
            .unwrap_or(ERROR_REASON_TIMEOUT as f64)
    }
}

struct Fixture {
    manager: Arc<StateManager>,
    parser: Arc<FakeParser>,
    env: Arc<Fake>,
    serial: Condition,
    hw: Condition,
    changes: Arc<Mutex<Vec<StateChanged>>>,
    _receiver: Arc<Receiver<StateChanged>>,
}

/// The `manager` and `changes` fixtures (`:35-61`)
fn manager() -> Fixture {
    let mut model = Model::new();
    model.file_printer = Some(Arc::new(Mutex::new(FilePrinterData {
        file_path: String::new(),
        pp_file_path: String::new(),
        printing: false,
        recovering: false,
        paused: false,
        was_stopped: false,
        power_panic: false,
        recovery_ready: false,
        enqueued: Default::default(),
        gcode_number: 0,
    })));
    model.mmu_observer = Some(Arc::new(Mutex::new(MMUObserverData::default())));
    let model = Arc::new(Mutex::new(model));

    let serial = Condition::new("Port", "Serial device does not exist", None, None, 0).unwrap();
    serial.set_state(CondState::Ok).unwrap();
    let hw = Condition::new("HW", "Firmware detected a hardware issue", None, None, 0).unwrap();
    let parser = Arc::new(FakeParser::default());
    let env = Arc::new(Fake::default());
    let manager = StateManager::new(env.clone(), parser.clone(), model, serial, hw).unwrap();

    let changes = Arc::new(Mutex::new(vec![]));
    let into = changes.clone();
    let receiver: Arc<Receiver<StateChanged>> = Arc::new(move |change: &StateChanged| {
        into.lock().unwrap().push(change.clone());
    });
    manager.state_changed_signal.connect(&receiver, false);
    Fixture {
        manager,
        parser,
        env,
        serial,
        hw,
        changes,
        _receiver: receiver,
    }
}

impl Fixture {
    fn data(&self) -> std::sync::MutexGuard<'_, StateManagerData> {
        self.manager.data.lock().unwrap()
    }

    fn changes(&self) -> Vec<StateChanged> {
        self.changes.lock().unwrap().clone()
    }

    fn mmu_error(&self, code: Option<&str>) {
        let model = self.manager.model.lock().unwrap();
        model
            .mmu_observer
            .as_ref()
            .unwrap()
            .lock()
            .unwrap()
            .current_error_code = code.map(str::to_owned);
    }

    /// `handler_for(parser, regex)` (`:64-69`), called with `(None, None)`.
    fn fire(&self, regex: &Regex) {
        let handler = self
            .parser
            .added
            .lock()
            .unwrap()
            .iter()
            .find(|(pattern, _)| pattern == regex.as_str())
            .map(|(_, handler)| handler.clone())
            .unwrap_or_else(|| panic!("No handler for {regex}"));
        handler(&fired(regex, None));
    }
}

/// What a handler gets for `regex` and a match.
fn fired(regex: &Regex, r#match: Option<Match>) -> Fired {
    Fired {
        sender: Arc::new(RegexPairing::new(regex.clone(), 0.0)),
        r#match: r#match.map(Arc::new),
    }
}

/// `regex.search(line)` as a [`Match`].
fn search(regex: &Regex, line: &str) -> Match {
    let captures = regex.captures(line).unwrap().unwrap();
    Match::new(regex, &captures)
}

/// A match whose `groupdict()` is `groups`.
fn groups(groups: &[(&str, Option<&str>)]) -> Match {
    let mut all = vec![None];
    let mut names = vec![None];
    for (name, value) in groups {
        names.push(Some((*name).to_owned()));
        all.push(value.map(str::to_owned));
    }
    Match { groups: all, names }
}

/// `settle(manager)` (`:72-76`): Makes the printer idle
fn settle(f: &Fixture) {
    f.data().base_state = State::Idle;
    f.manager.set_unsure_whether_printing(false);
    f.manager.state_may_have_changed();
}

// --- basics ---

/// The printer starts busy and unsure about printing (`:78-82`)
#[test]
fn test_initial_state() {
    let f = manager();
    assert_eq!(f.manager.get_state(), State::Busy);
    assert_eq!(f.data().current_state, State::Busy);
    assert!(f.manager.unsure_whether_printing());
}

/// Override beats printing beats the base state (`:85-92`)
#[test]
fn test_state_priorities() {
    let f = manager();
    f.data().base_state = State::Idle;
    assert_eq!(f.manager.get_state(), State::Idle);
    f.data().printing_state = Some(State::Printing);
    assert_eq!(f.manager.get_state(), State::Printing);
    f.data().override_state = Some(State::Attention);
    assert_eq!(f.manager.get_state(), State::Attention);
}

/// All the serial lines of interest are listened to (`:95-101`)
#[test]
fn test_handlers_are_registered() {
    let f = manager();
    let registered: Vec<String> = f
        .parser
        .added
        .lock()
        .unwrap()
        .iter()
        .map(|(pattern, _)| pattern.clone())
        .collect();
    for regex in [
        &*BUSY_REGEX,
        &*ATTENTION_REGEX,
        &*PAUSED_REGEX,
        &*RESUMED_REGEX,
        &*CANCEL_REGEX,
        &*ERROR_REGEX,
        &*ERROR_REASON_REGEX,
        &*FAN_ERROR_REGEX,
    ] {
        assert!(registered.contains(&regex.as_str().to_owned()), "{regex}");
    }
}

/// The change comes with the expected details (`:104-118`)
#[test]
fn test_state_change_is_announced() {
    let f = manager();
    settle(&f);
    f.changes.lock().unwrap().clear();
    f.manager.expect_change(StateChange::new(
        Some(7),
        Some(vec![(State::Printing, Some(Source::Connect))]),
        None,
        None,
        Some("because".to_owned()),
        true,
    ));
    f.data().printing_state = Some(State::Printing);
    f.manager.state_may_have_changed();
    assert_eq!(
        f.changes(),
        vec![StateChanged {
            from_state: State::Idle,
            to_state: State::Printing,
            command_id: Some(7),
            source: Some(Source::Connect),
            reason: Some("because".to_owned()),
            ready: true,
        }]
    );
    assert_eq!(f.manager.expected_state_change(), None);
    assert_eq!(f.data().state_history.back(), Some(&State::Printing));
}

/// A change nobody expected has no source (`:121-128`)
#[test]
fn test_unexpected_change() {
    let f = manager();
    settle(&f);
    f.changes.lock().unwrap().clear();
    f.data().printing_state = Some(State::Printing);
    f.manager.state_may_have_changed();
    assert_eq!(f.changes()[0].source, None);
    assert_eq!(f.changes()[0].command_id, None);
}

/// Nothing is sent, when the reported state stays the same (`:131-136`)
#[test]
fn test_no_change_no_signal() {
    let f = manager();
    settle(&f);
    f.changes.lock().unwrap().clear();
    f.manager.state_may_have_changed();
    assert!(f.changes().is_empty());
}

/// The signals around the change are sent in order (`:139-149`)
#[test]
fn test_pre_and_post_signals() {
    let f = manager();
    let order = Arc::new(Mutex::new(vec![]));
    let (a, b, c) = (order.clone(), order.clone(), order.clone());
    let pre: Arc<Receiver<Option<i64>>> = Arc::new(move |_| a.lock().unwrap().push("pre"));
    let changed: Arc<Receiver<StateChanged>> = Arc::new(move |_| b.lock().unwrap().push("changed"));
    let post: Arc<Receiver<()>> = Arc::new(move |_| c.lock().unwrap().push("post"));
    f.manager.pre_state_change_signal.connect(&pre, false);
    f.manager.state_changed_signal.connect(&changed, false);
    f.manager.post_state_change_signal.connect(&post, false);
    settle(&f);
    assert_eq!(*order.lock().unwrap(), vec!["pre", "changed", "post"]);
}

/// The change is expected when it matches any of the conditions (`:152-162`)
#[test]
fn test_is_expected() {
    for (change, expected) in [
        (Some(StateChange::to(vec![(State::Idle, None)], None)), true),
        (
            Some(StateChange::from(vec![(State::Busy, None)], None)),
            true,
        ),
        (
            Some(StateChange::new(
                None,
                None,
                None,
                Some(Source::User),
                None,
                false,
            )),
            true,
        ),
        (
            Some(StateChange::to(vec![(State::Printing, None)], None)),
            false,
        ),
        (None, false),
    ] {
        let f = manager();
        settle(&f);
        f.manager.flags().expected_state_change = change.clone();
        assert_eq!(f.manager.is_expected(), expected, "{change:?}");
    }
}

/// The source is chosen from the states or from the default (`:166-183`)
#[test]
fn test_expected_source() {
    let f = manager();
    f.data().last_state = State::Attention;
    f.data().current_state = State::Idle;
    assert_eq!(f.manager.get_expected_source(), None);
    f.manager.expect_change(StateChange::new(
        None,
        Some(vec![(State::Idle, Some(Source::Marlin))]),
        Some(vec![(State::Attention, Some(Source::User))]),
        None,
        None,
        false,
    ));
    assert_eq!(f.manager.get_expected_source(), Some(Source::User)); // leaving wins
    f.manager.expect_change(StateChange::to(
        vec![(State::Idle, Some(Source::Marlin))],
        None,
    ));
    assert_eq!(f.manager.get_expected_source(), Some(Source::Marlin));
    f.manager.expect_change(StateChange::new(
        None,
        None,
        None,
        Some(Source::Wui),
        None,
        false,
    ));
    assert_eq!(f.manager.get_expected_source(), Some(Source::Wui));
    f.manager.expect_change(StateChange::default());
    assert_eq!(f.manager.get_expected_source(), None);
    f.manager.stop_expecting_change();
    assert_eq!(f.manager.get_expected_source(), None);
}

// --- printing ---

/// Printing, pausing, resuming and finishing (`:187-202`)
#[test]
fn test_print_lifecycle() {
    let f = manager();
    settle(&f);
    f.manager.printing().unwrap();
    assert_eq!(f.manager.get_state(), State::Printing);
    f.manager.paused().unwrap();
    assert_eq!(f.manager.get_state(), State::Paused);
    f.manager.resumed().unwrap();
    assert_eq!(f.manager.get_state(), State::Printing);
    f.manager.finished().unwrap();
    assert_eq!(f.manager.get_state(), State::Finished);
    assert!(f.manager.print_ended_at().is_some());
    let to_states: Vec<State> = f.changes().iter().map(|c| c.to_state).collect();
    assert_eq!(
        to_states,
        vec![
            State::Idle,
            State::Printing,
            State::Paused,
            State::Printing,
            State::Finished
        ]
    );
    assert_eq!(f.changes()[1].source, Some(Source::User)); // the default of printing()
}

/// Finished print does not become printing again (`:205-209`)
#[test]
fn test_printing_is_ignored_when_stopped() {
    let f = manager();
    f.data().printing_state = Some(State::Finished);
    f.manager.printing().unwrap();
    assert_eq!(f.data().printing_state, Some(State::Finished));
}

/// Nothing to finish (`:212-215`)
#[test]
fn test_finished_only_when_printing() {
    let f = manager();
    f.manager.finished().unwrap();
    assert_eq!(f.data().printing_state, None);
}

/// Stop works while printing or paused (`:218-224`)
#[test]
fn test_stopped() {
    let f = manager();
    f.manager.stopped().unwrap();
    assert_eq!(f.data().printing_state, None);
    f.data().printing_state = Some(State::Paused);
    f.manager.stopped().unwrap();
    assert_eq!(f.data().printing_state, Some(State::Stopped));
}

/// The user has to confirm FINISHED and STOPPED (`:227-234`)
#[test]
fn test_not_printing_keeps_the_end_states() {
    let f = manager();
    f.data().printing_state = Some(State::Finished);
    f.manager.not_printing().unwrap();
    assert_eq!(f.data().printing_state, Some(State::Finished));
    f.data().printing_state = Some(State::Printing);
    f.manager.not_printing().unwrap();
    assert_eq!(f.data().printing_state, None);
}

/// READY is only toggled from IDLE and back (`:237-245`)
#[test]
fn test_ready_and_idle() {
    let f = manager();
    f.manager.ready().unwrap();
    assert_eq!(f.data().base_state, State::Busy);
    f.data().base_state = State::Idle;
    f.manager.ready().unwrap();
    assert_eq!(f.data().base_state, State::Ready);
    f.manager.idle().unwrap();
    assert_eq!(f.data().base_state, State::Idle);
}

/// Idle printer becomes busy (`:248-252`)
#[test]
fn test_busy() {
    let f = manager();
    f.data().base_state = State::Ready;
    f.manager.busy().unwrap();
    assert_eq!(f.data().base_state, State::Busy);
}

/// The file printer printing makes us print (`:255-262`). The second call's `printing()` not
/// being called is seen as no new state change.
#[test]
fn test_file_printer_started_printing() {
    let f = manager();
    f.manager
        .model
        .lock()
        .unwrap()
        .file_printer
        .as_ref()
        .unwrap()
        .lock()
        .unwrap()
        .printing = true;
    f.manager.file_printer_started_printing().unwrap();
    assert_eq!(f.data().printing_state, Some(State::Printing));
    let before = f.changes().len();
    f.manager.file_printer_started_printing().unwrap();
    assert_eq!(f.changes().len(), before);
}

/// The first cancel only makes us believe, the second does the stop (`:265-272`)
#[test]
fn test_cancel_needs_two_messages() {
    let f = manager();
    f.data().printing_state = Some(State::Printing);
    f.manager.stopped_or_not_printing().unwrap();
    assert!(f.manager.believe_not_printing());
    assert_eq!(f.data().printing_state, Some(State::Printing));
    f.manager.stopped_or_not_printing().unwrap();
    assert_eq!(f.data().printing_state, Some(State::Stopped));
}

/// Without a print the second cancel clears the printing state (`:275-279`)
#[test]
fn test_cancel_when_not_printing() {
    let f = manager();
    f.manager.flags().believe_not_printing = true;
    f.manager.stopped_or_not_printing().unwrap();
    assert_eq!(f.data().printing_state, None);
}

/// The reset makes the printer busy and not printing (`:282-288`)
#[test]
fn test_reset() {
    let f = manager();
    f.data().base_state = State::Idle;
    f.manager.reset().unwrap();
    assert_eq!(f.hw.state(), CondState::Ok);
    assert_eq!(f.data().base_state, State::Busy);
    assert!(f.manager.believe_not_printing());
}

// --- confirmations ---

/// The first confirmed instruction ends the BUSY state (`:293-298`)
#[test]
fn test_confirmation_makes_idle() {
    let f = manager();
    f.manager.set_unsure_whether_printing(false);
    f.manager.instruction_confirmed().unwrap();
    assert_eq!(f.data().base_state, State::Idle);
    assert_eq!(f.changes().last().unwrap().to_state, State::Idle);
}

/// At the start we do not go IDLE until sure (`:301-304`)
#[test]
fn test_confirmation_when_unsure() {
    let f = manager();
    f.manager.instruction_confirmed().unwrap();
    assert_eq!(f.data().base_state, State::Busy);
}

/// The FINISHED state stays long enough for the photo (`:307-318`)
#[test]
fn test_confirmation_clears_finished_after_a_timeout() {
    let f = manager();
    settle(&f);
    *f.env.now.lock().unwrap() = 1000.0;
    f.data().base_state = State::Ready;
    f.data().printing_state = Some(State::Finished);
    f.manager.set_print_ended_at(Some(f.env.monotonic()));
    f.manager.instruction_confirmed().unwrap();
    assert_eq!(f.data().printing_state, Some(State::Finished));
    let ended = f.manager.print_ended_at().unwrap();
    f.manager
        .set_print_ended_at(Some(ended - (PRINT_END_TIMEOUT + 1) as f64));
    f.manager.instruction_confirmed().unwrap();
    assert_eq!(f.data().printing_state, None);
    assert_eq!(f.data().base_state, State::Idle);
}

/// The ATTENTION blocks leaving of the end states (`:321-328`)
#[test]
fn test_confirmation_keeps_ended_print_in_attention() {
    let f = manager();
    settle(&f);
    f.data().printing_state = Some(State::Stopped);
    f.data().override_state = Some(State::Attention);
    f.manager.set_print_ended_at(Some(0.0));
    f.manager.instruction_confirmed().unwrap();
    assert_eq!(f.data().printing_state, Some(State::Stopped));
}

// --- attention ---

/// The ATTENTION is an override, which can be cleared (`:333-340`)
#[test]
fn test_attention_and_clear() {
    let f = manager();
    settle(&f);
    f.manager.attention().unwrap();
    assert_eq!(f.manager.get_state(), State::Attention);
    f.manager.clear_attention().unwrap();
    assert_eq!(f.manager.get_state(), State::Idle);
    let changes = f.changes();
    let before_last = &changes[changes.len() - 2];
    assert_eq!(before_last.to_state, State::Attention);
    assert_eq!(before_last.source, Some(Source::User));
}

/// Fan and MMU errors keep the ATTENTION (`:343-356`)
#[test]
fn test_attention_not_cleared_for_fan_or_mmu() {
    let f = manager();
    f.data().override_state = Some(State::Attention);
    f.manager.flags().fan_error_name = Some("Print".to_owned());
    f.manager.clear_attention_inner().unwrap();
    assert_eq!(f.data().override_state, Some(State::Attention));
    f.manager.flags().fan_error_name = None;
    f.mmu_error(Some("04101"));
    f.manager.clear_attention_inner().unwrap();
    assert_eq!(f.data().override_state, Some(State::Attention));
    f.mmu_error(None);
    f.manager.clear_attention_inner().unwrap();
    assert_eq!(f.data().override_state, None);
}

/// The state expires when the printer stops reporting it (`:359-364`)
#[test]
fn test_attention_timer_clears_attention() {
    let f = manager();
    settle(&f);
    f.manager.attention().unwrap();
    f.manager.run_attention_timer_out().unwrap();
    assert_eq!(f.manager.get_state(), State::Idle);
}

/// Resuming from a fan error is probably a false positive (`:367-372`)
#[test]
fn test_attention_false_positive_after_fan_error() {
    let f = manager();
    settle(&f);
    f.manager.set_resuming_from_fan_error(true);
    f.manager.attention().unwrap();
    let reason = f.changes().last().unwrap().reason.clone().unwrap();
    assert!(reason.contains("false positive"));
}

/// Timers are replaced and cancelled (`:375-381`)
#[test]
fn test_attention_timer_lifecycle() {
    let f = manager();
    f.manager.start_attention_timer();
    let timer = f.env.timers.lock().unwrap().last().unwrap().clone();
    assert!(timer.started.load(Ordering::SeqCst));
    f.manager.stop_attention_timer();
    assert!(timer.cancelled.load(Ordering::SeqCst));
}

/// The MMU error causes the ATTENTION, its end clears it (`:384-392`)
#[test]
fn test_mmu_error_changed() {
    let f = manager();
    settle(&f);
    f.mmu_error(Some("04101"));
    f.manager.mmu_error_changed().unwrap();
    assert_eq!(f.manager.get_state(), State::Attention);
    f.mmu_error(None);
    f.manager.mmu_error_changed().unwrap();
    assert_eq!(f.manager.get_state(), State::Idle);
}

/// Each message explains the ATTENTION (`:395-411`)
#[test]
fn test_attention_reasons() {
    let f = manager();
    let reason = |given: &[(&str, &str)]| {
        let names = ["mbl_didnt_trigger", "mbl_too_high", "tm_error"];
        let all: Vec<(&str, Option<&str>)> = names
            .iter()
            .map(|name| {
                (
                    *name,
                    given.iter().find(|(n, _)| n == name).map(|(_, v)| *v),
                )
            })
            .collect();
        f.manager
            .attention_reason_handler(&fired(&ATTENTION_REASON_REGEX, Some(groups(&all))))
            .unwrap();
        f.manager.expected_state_change().unwrap().reason.unwrap()
    };

    assert!(reason(&[("mbl_didnt_trigger", "x")]).contains("didn't trigger"));
    assert!(reason(&[("mbl_too_high", "x")]).contains("too high"));
    assert_eq!(reason(&[]), "unknown");
    assert!(reason(&[("tm_error", "x")]).contains("Resolve the error"));
    assert!(f.manager.tm_ignore_pause());
    f.data().printing_state = Some(State::Printing);
    assert!(reason(&[("tm_error", "x")]).contains("Print paused"));
}

/// Pause caused by the temperature error is ignored (`:414-427`)
#[test]
fn test_pause_filtering() {
    let f = manager();
    let paused = Arc::new(AtomicUsize::new(0));
    let count = paused.clone();
    let receiver: Arc<Receiver<()>> = Arc::new(move |_| {
        count.fetch_add(1, Ordering::SeqCst);
    });
    f.manager.pause_signal.connect(&receiver, false);
    f.manager.flags().tm_ignore_pause = true;
    f.manager.filter_pause_events().unwrap();
    assert_eq!(paused.load(Ordering::SeqCst), 0);
    f.manager.clear_tm_error(&fired(&TM_ERROR_CLEARED, None));
    f.data().printing_state = Some(State::Printing);
    f.manager.filter_pause_events().unwrap();
    assert_eq!(paused.load(Ordering::SeqCst), 1);
    assert_eq!(f.data().printing_state, Some(State::Paused));
}

// --- fan errors ---

/// `FAN_LINE = re.compile(r"(?P<fan_name>\w+) fan")` (`:430`), matched on `line`.
fn fan_line(line: &str) -> Fired {
    let regex = Regex::new(r"(?P<fan_name>\w+) fan").unwrap();
    fired(&FAN_ERROR_REGEX, Some(search(&regex, line)))
}

fn fan_report(line: &str) -> Fired {
    fired(&FAN_REGEX, Some(search(&FAN_REGEX, line)))
}

/// A fan error is an ATTENTION until the fan spins again (`:433-449`)
#[test]
fn test_fan_error_and_resolution() {
    let f = manager();
    settle(&f);
    f.manager.fan_error(&fan_line("Print fan error")).unwrap();
    assert_eq!(f.manager.fan_error_name().as_deref(), Some("Print"));
    assert_eq!(f.manager.get_state(), State::Attention);

    f.manager
        .fan_error_resolver(&fan_report("E0:4000 RPM PRN1:0 RPM E0@:255 PRN1@:128"))
        .unwrap();
    assert_eq!(f.manager.fan_error_name().as_deref(), Some("Print"));

    f.manager
        .fan_error_resolver(&fan_report("E0:4000 RPM PRN1:3000 RPM E0@:255 PRN1@:128"))
        .unwrap();
    assert_eq!(f.manager.fan_error_name(), None);
    assert_eq!(f.manager.get_state(), State::Idle);
    let removed = f.parser.removed.lock().unwrap();
    assert_eq!(removed.len(), 1);
    assert_eq!(removed[0].0, FAN_ERROR_REGEX.as_str());
    assert!(Arc::ptr_eq(&removed[0].1, &f.manager.fan_error_resolver));
}

/// The printing continues, the ATTENTION comes with the pause (`:452-459`)
#[test]
fn test_fan_error_while_printing_does_not_change_state() {
    let f = manager();
    settle(&f);
    f.manager.printing().unwrap();
    f.manager
        .fan_error(&fan_line("Extruder fan error"))
        .unwrap();
    assert_eq!(f.manager.get_state(), State::Printing);
    f.manager.paused().unwrap();
    assert_eq!(f.manager.get_state(), State::Attention);
}

/// Resuming after the fan was fixed is a possible false positive (`:462-472`)
#[test]
fn test_fan_error_resolved_while_paused() {
    let f = manager();
    settle(&f);
    f.manager.printing().unwrap();
    f.manager.fan_error(&fan_line("Hotend fan error")).unwrap();
    f.manager.paused().unwrap();
    f.manager
        .fan_error_resolver(&fan_report("E0:4000 RPM PRN1:3000 RPM E0@:255 PRN1@:128"))
        .unwrap();
    assert!(f.manager.resuming_from_fan_error());
    f.manager.resumed().unwrap();
    assert!(!f.manager.resuming_from_fan_error());
}

/// Stopping the print forgets the fan error (`:475-481`)
#[test]
fn test_fan_error_is_cancelled_by_stop() {
    let f = manager();
    settle(&f);
    f.manager.printing().unwrap();
    f.manager.fan_error(&fan_line("Print fan error")).unwrap();
    f.manager.stopped().unwrap();
    assert_eq!(f.manager.fan_error_name(), None);
}

// --- errors ---

/// The ERROR override ends when the conditions are fine (`:486-496`). `successors_ok` is
/// `SERIAL`'s state; setting it back to OK runs the fixed handler, which resolves the error too.
#[test]
fn test_error_and_resolution() {
    let f = manager();
    settle(&f);
    f.manager.error().unwrap();
    assert_eq!(f.manager.get_state(), State::Error);
    f.serial.set_state(CondState::Nok).unwrap();
    f.manager.error_resolved().unwrap();
    assert_eq!(f.manager.get_state(), State::Error);
    f.serial.set_state(CondState::Ok).unwrap();
    f.manager.error_resolved().unwrap();
    assert_eq!(f.manager.get_state(), State::Idle);
}

/// The serial error has its own reason and its end (`:499-507`)
#[test]
fn test_serial_error() {
    let f = manager();
    settle(&f);
    f.manager.serial_error().unwrap();
    let last = f.changes().last().unwrap().clone();
    assert_eq!(
        last.reason.as_deref(),
        Some("Communication with the printer has failed")
    );
    assert_eq!(last.source, Some(Source::Serial));
    f.manager.serial_error_resolved().unwrap();
    assert_eq!(f.manager.get_state(), State::Idle);
    f.manager.serial_error_resolved().unwrap(); // nothing to resolve
}

/// A broken condition causes the error with its message (`:510-518`)
#[test]
fn test_link_error_detected() {
    let f = manager();
    settle(&f);
    let condition = Condition::new("Test", "a test condition", None, Some("No serial"), 0).unwrap();
    f.manager
        .link_error_detected(condition, CondState::Nok)
        .unwrap();
    assert_eq!(f.manager.get_state(), State::Idle); // it was broken already
    f.manager
        .link_error_detected(condition, CondState::Ok)
        .unwrap();
    assert_eq!(f.manager.get_state(), State::Error);
    assert_eq!(
        f.changes().last().unwrap().reason.as_deref(),
        Some("No serial")
    );
}

/// The error ends after all the conditions are fixed (`:521-533`). `SERIAL` broken is
/// `successors_ok` false; putting it back to OK is the last step, through its fixed handler.
#[test]
fn test_link_error_resolved() {
    let f = manager();
    settle(&f);
    f.manager.error().unwrap();
    let condition = Condition::new("Test", "a test condition", None, None, 0).unwrap();
    f.serial.set_state(CondState::Nok).unwrap();
    f.manager
        .link_error_resolved(condition, CondState::Nok)
        .unwrap();
    assert_eq!(f.manager.get_state(), State::Error);
    f.manager
        .link_error_resolved(condition, CondState::Ok)
        .unwrap(); // was not broken
    assert_eq!(f.manager.get_state(), State::Error);
    f.serial.set_state(CondState::Ok).unwrap();
    assert_eq!(f.manager.get_state(), State::Idle);
}

/// The generic error starts waiting for an explanation (`:536-543`)
#[test]
fn test_error_handler_waits_for_a_reason() {
    let f = manager();
    f.manager.error_handler();
    f.data().override_state = Some(State::Error);
    f.manager.error_handler(); // already in the error
    assert!(f.data().awaiting_error_reason);
    assert_eq!(f.env.threads.load(Ordering::SeqCst), 1);
}

/// The reason is parsed and expected with the error (`:546-563`)
#[test]
fn test_error_reason_arrives() {
    let f = manager();
    let r#match = groups(&[
        ("temp", None),
        ("runaway", Some("x")),
        ("hotend_runaway", None),
        ("heatbed_runaway", Some("x")),
        ("preheat_hotend", None),
        ("preheat_heatbed", None),
    ]);
    f.manager
        .error_reason_handler(&fired(&ERROR_REASON_REGEX, Some(r#match)))
        .unwrap();
    let expected = f.manager.expected_state_change().unwrap();
    assert_eq!(
        expected.to_states,
        vec![(State::Error, Some(Source::Marlin))]
    );
    assert!(
        expected
            .reason
            .unwrap()
            .ends_with("Manual restart required!")
    );
    assert_eq!(f.hw.state(), CondState::Nok);
}

/// The explanation is made of the matched groups (`:566-584`)
#[test]
fn test_parse_error_reason() {
    let x = Some("x");
    for (given, reason) in [
        (
            vec![("temp", x), ("mintemp", x), ("maxtemp", None), ("bed", x)],
            "Mintemp triggered by the heatbed thermistor. Manual restart required!",
        ),
        (
            vec![
                ("temp", x),
                ("mintemp", None),
                ("maxtemp", x),
                ("bed", None),
            ],
            "Maxtemp triggered by the hotend thermistor. Manual restart required!",
        ),
        (
            vec![("temp", None), ("runaway", x), ("hotend_runaway", x)],
            "Hotend thermal runaway. Manual restart required!",
        ),
        (
            vec![
                ("temp", None),
                ("runaway", x),
                ("hotend_runaway", None),
                ("heatbed_runaway", x),
            ],
            "Heatbed thermal runaway. Manual restart required!",
        ),
        (
            vec![
                ("temp", None),
                ("runaway", x),
                ("hotend_runaway", None),
                ("heatbed_runaway", None),
                ("preheat_hotend", x),
            ],
            "Hotend preheat thermal runaway. Manual restart required!",
        ),
        (
            vec![
                ("temp", None),
                ("runaway", x),
                ("hotend_runaway", None),
                ("heatbed_runaway", None),
                ("preheat_hotend", None),
                ("preheat_heatbed", x),
            ],
            "Heatbed preheat thermal runaway. Manual restart required!",
        ),
        (
            vec![("temp", None), ("runaway", None)],
            " Manual restart required!",
        ),
    ] {
        assert_eq!(
            StateManager::parse_error_reason(Some(&groups(&given))),
            reason
        );
    }
}

/// Without an explanation, a generic reason is used (`:587-594`)
#[test]
fn test_error_reason_waiter_times_out() {
    let f = manager();
    f.data().awaiting_error_reason = true;
    *f.env.error_reason_timeout.lock().unwrap() = Some(0.01);
    f.manager.error_reason_waiter();
    assert_eq!(
        f.manager.expected_state_change().unwrap().reason.as_deref(),
        Some("404 Reason not found")
    );
    assert!(!f.data().awaiting_error_reason);
}

/// When the reason comes, nothing else is done (`:597-601`)
#[test]
fn test_error_reason_waiter_gets_the_reason() {
    let f = manager();
    f.manager.error_reason_event.set();
    f.manager.error_reason_waiter();
    assert_eq!(f.manager.expected_state_change(), None);
}

/// The power panic flag is set and reset (`:604-609`)
#[test]
fn test_power_panic_flag() {
    let f = manager();
    f.manager.power_panic_observed();
    assert!(f.manager.in_power_panic());
    f.manager.reset_power_panic();
    assert!(!f.manager.in_power_panic());
}

// --- decorators and serial lines ---

/// An expected change set by someone else is not replaced (`:614-622`)
#[test]
fn test_state_influencer_respects_an_existing_expectation() {
    let f = manager();
    settle(&f);
    f.changes.lock().unwrap().clear();
    f.manager.expect_change(StateChange::new(
        Some(3),
        Some(vec![(State::Printing, Some(Source::Wui))]),
        None,
        None,
        None,
        false,
    ));
    f.manager.printing().unwrap();
    assert_eq!(f.changes()[0].command_id, Some(3));
    assert_eq!(f.changes()[0].source, Some(Source::Wui));
}

/// The registered handlers lead to the right changes (`:625-643`). `error_handler` being called
/// is seen as the error reason thread it starts.
#[test]
fn test_serial_lines_drive_the_states() {
    let f = manager();
    settle(&f);
    f.fire(&ATTENTION_REGEX);
    assert_eq!(f.manager.get_state(), State::Attention);
    f.manager.clear_attention().unwrap();
    f.fire(&BUSY_REGEX);
    assert_eq!(f.manager.get_state(), State::Busy);
    settle(&f);
    f.fire(&PAUSED_REGEX);
    assert_eq!(f.manager.get_state(), State::Paused);
    f.fire(&RESUMED_REGEX);
    assert_eq!(f.manager.get_state(), State::Printing);
    f.fire(&CANCEL_REGEX);
    f.fire(&CANCEL_REGEX);
    assert_eq!(f.manager.get_state(), State::Stopped);
    f.fire(&ERROR_REGEX);
    assert_eq!(f.env.threads.load(Ordering::SeqCst), 1);
}

/// Section E (`state_manager.py`) proved by running PrusaLink: `identical_to_prusalink` sends the
/// same cases through `driver_state_manager.py` (PrusaLink's own `StateManager` with what its
/// tests patch) and through ours with a [`World`] `Env`, and compares, after each operation, the
/// result or the error, the log (handlers added and removed, timers, threads, the four signals)
/// and the state (the data, the expected change, the flags, `HW`, `SERIAL`).
mod compare {
    use std::collections::VecDeque;

    use fancy_regex::Regex;
    use maker_connect_sdk::conditions::Condition;
    use serde_json::{Value, json};

    use super::*;
    use crate::ports::prusalink::instruction::Match;
    use crate::ports::prusalink::module_data_classes::{FilePrinterData, MMUObserverData};
    use crate::ports::prusalink::python;
    use crate::ports::prusalink::regular_expressions as regexes;
    use crate::ports::prusalink::serial_parser::{RegexPairing, re_match};

    type Log = Arc<Mutex<Vec<Value>>>;

    fn push(log: &Log, entry: Value) {
        log.lock().unwrap().push(entry);
    }

    fn named(name: &str) -> &'static Regex {
        match name {
            "BUSY_REGEX" => &regexes::BUSY_REGEX,
            "ATTENTION_REGEX" => &regexes::ATTENTION_REGEX,
            "PAUSED_REGEX" => &regexes::PAUSED_REGEX,
            "RESUMED_REGEX" => &regexes::RESUMED_REGEX,
            "CANCEL_REGEX" => &regexes::CANCEL_REGEX,
            "ERROR_REGEX" => &regexes::ERROR_REGEX,
            "ERROR_REASON_REGEX" => &regexes::ERROR_REASON_REGEX,
            "ATTENTION_REASON_REGEX" => &regexes::ATTENTION_REASON_REGEX,
            "FAN_ERROR_REGEX" => &regexes::FAN_ERROR_REGEX,
            "TM_ERROR_CLEARED" => &regexes::TM_ERROR_CLEARED,
            "FAN_REGEX" => &regexes::FAN_REGEX,
            other => panic!("pattern {other}"),
        }
    }

    fn name_of(regex: &Regex) -> &'static str {
        [
            "BUSY_REGEX",
            "ATTENTION_REGEX",
            "PAUSED_REGEX",
            "RESUMED_REGEX",
            "CANCEL_REGEX",
            "ERROR_REGEX",
            "ERROR_REASON_REGEX",
            "ATTENTION_REASON_REGEX",
            "FAN_ERROR_REGEX",
            "TM_ERROR_CLEARED",
            "FAN_REGEX",
        ]
        .into_iter()
        .find(|name| named(name).as_str() == regex.as_str())
        .expect("a pattern of the state manager")
    }

    struct WorldParser {
        log: Log,
        handlers: Mutex<Vec<(&'static str, Handler)>>,
    }

    impl Parser for WorldParser {
        fn add_decoupled_handler(&self, regexp: &Regex, handler: &Handler) -> Result<(), PyErr> {
            let name = name_of(regexp);
            push(&self.log, json!(["add", name]));
            self.handlers.lock().unwrap().push((name, handler.clone()));
            Ok(())
        }

        fn remove_handler(&self, regexp: &Regex, handler: &Handler) -> Result<(), PyErr> {
            let name = name_of(regexp);
            push(&self.log, json!(["remove", name]));
            let mut handlers = self.handlers.lock().unwrap();
            if let Some(index) = handlers
                .iter()
                .position(|(n, h)| *n == name && Arc::ptr_eq(h, handler))
            {
                handlers.remove(index);
            }
            Ok(())
        }
    }

    struct WorldTimer {
        index: usize,
        started: AtomicBool,
        cancelled: AtomicBool,
        log: Log,
    }

    impl PyTimer for Arc<WorldTimer> {
        fn start(&self) {
            push(&self.log, json!(["timer_start", self.index]));
            self.started.store(true, Ordering::SeqCst);
        }
        fn cancel(&self) {
            push(&self.log, json!(["timer_cancel", self.index]));
            self.cancelled.store(true, Ordering::SeqCst);
        }
        fn is_alive(&self) -> bool {
            self.started.load(Ordering::SeqCst) && !self.cancelled.load(Ordering::SeqCst)
        }
    }

    type Function = Box<dyn FnOnce() + Send>;

    struct World {
        log: Log,
        clock: Mutex<f64>,
        timers: Mutex<Vec<Option<Function>>>,
        threads: Mutex<VecDeque<Function>>,
    }

    impl Env for World {
        fn monotonic(&self) -> f64 {
            *self.clock.lock().unwrap()
        }

        fn timer(&self, interval: f64, function: Function) -> Box<dyn PyTimer> {
            push(&self.log, json!(["timer", interval]));
            let mut timers = self.timers.lock().unwrap();
            timers.push(Some(function));
            Box::new(Arc::new(WorldTimer {
                index: timers.len() - 1,
                started: AtomicBool::new(false),
                cancelled: AtomicBool::new(false),
                log: self.log.clone(),
            }))
        }

        fn start_thread(&self, target: Function) {
            push(&self.log, json!(["thread"]));
            self.threads.lock().unwrap().push_back(target);
        }

        fn error_reason_timeout(&self) -> f64 {
            0.0
        }
    }

    fn sources(states: &StateSources) -> Value {
        json!(
            states
                .iter()
                .map(|(state, source)| json!([state.value(), source.map(Source::value)]))
                .collect::<Vec<_>>()
        )
    }

    fn change_state(change: Option<StateChange>) -> Value {
        match change {
            None => Value::Null,
            Some(change) => json!({
                "to": sources(&change.to_states), "from": sources(&change.from_states),
                "command_id": change.command_id,
                "default_source": change.default_source.map(Source::value),
                "reason": change.reason, "ready": change.ready,
            }),
        }
    }

    fn states(spec: &Value) -> StateSources {
        spec.as_array()
            .unwrap()
            .iter()
            .map(|pair| {
                (
                    pair[0].as_str().unwrap().parse().unwrap(),
                    pair[1].as_str().map(|s| s.parse().unwrap()),
                )
            })
            .collect()
    }

    fn error(error: &PyErr) -> Value {
        json!([error.class_name(), error.message()])
    }

    fn run_case(case: &Value) -> Vec<Value> {
        let log: Log = Arc::new(Mutex::new(vec![]));
        let world = Arc::new(World {
            log: log.clone(),
            clock: Mutex::new(0.0),
            timers: Mutex::new(vec![]),
            threads: Mutex::new(VecDeque::new()),
        });
        let serial = Condition::new(
            "Port",
            "Serial device does not exist",
            None,
            Some("No serial"),
            570,
        )
        .unwrap();
        let child = Condition::new(
            "RPIenabled",
            "RPi port is not enabled",
            Some(serial),
            Some("RPi port off"),
            560,
        )
        .unwrap();
        serial.set_state(CondState::Ok).unwrap();
        child.set_state(CondState::Ok).unwrap();
        let hw =
            Condition::new("HW", "Firmware detected a hardware issue", None, None, 510).unwrap();
        let parser = Arc::new(WorldParser {
            log: log.clone(),
            handlers: Mutex::new(vec![]),
        });
        let mut model = Model::new();
        model.file_printer = Some(Arc::new(Mutex::new(FilePrinterData {
            file_path: String::new(),
            pp_file_path: String::new(),
            printing: false,
            recovering: false,
            paused: false,
            was_stopped: false,
            power_panic: false,
            recovery_ready: false,
            enqueued: Default::default(),
            gcode_number: 0,
        })));
        model.mmu_observer = Some(Arc::new(Mutex::new(MMUObserverData::default())));
        let model = Arc::new(Mutex::new(model));
        let manager =
            StateManager::new(world.clone(), parser.clone(), model.clone(), serial, hw).unwrap();

        let l = log.clone();
        let pre: Arc<Receiver<Option<i64>>> =
            Arc::new(move |command_id: &Option<i64>| push(&l, json!(["pre", command_id])));
        manager.pre_state_change_signal.connect(&pre, false);
        let l = log.clone();
        let changed: Arc<Receiver<StateChanged>> = Arc::new(move |c: &StateChanged| {
            push(
                &l,
                json!([
                    "changed",
                    c.from_state.value(),
                    c.to_state.value(),
                    c.command_id,
                    c.source.map(Source::value),
                    c.reason,
                    c.ready
                ]),
            )
        });
        manager.state_changed_signal.connect(&changed, false);
        let l = log.clone();
        let post: Arc<Receiver<()>> = Arc::new(move |_: &()| push(&l, json!(["post"])));
        manager.post_state_change_signal.connect(&post, false);
        let l = log.clone();
        let pause: Arc<Receiver<()>> = Arc::new(move |_: &()| push(&l, json!(["pause"])));
        manager.pause_signal.connect(&pause, false);

        let state = || {
            let data = manager.data.lock().unwrap().clone();
            json!({
                "base_state": data.base_state.value(),
                "printing_state": data.printing_state.map(State::value),
                "override_state": data.override_state.map(State::value),
                "last_state": data.last_state.value(),
                "current_state": data.current_state.value(),
                "state_history":
                    data.state_history.iter().map(|s| s.value()).collect::<Vec<_>>(),
                "awaiting_error_reason": data.awaiting_error_reason,
                "expected": change_state(manager.expected_state_change()),
                "fan_error_name": manager.fan_error_name(),
                "resuming_from_fan_error": manager.resuming_from_fan_error(),
                "unsure_whether_printing": manager.unsure_whether_printing(),
                "believe_not_printing": manager.believe_not_printing(),
                "tm_ignore_pause": manager.tm_ignore_pause(),
                "print_ended_at": manager.print_ended_at(),
                "in_power_panic": manager.in_power_panic(),
                "attention_timer_alive": manager.attention_clearing_timer().is_alive(),
                "hw": hw.state().name(), "serial": serial.state().name(),
            })
        };
        let take = || std::mem::take(&mut *log.lock().unwrap());
        let mut steps = vec![json!([null, take(), state()])];
        for op in case["ops"].as_array().unwrap() {
            let kind = op[0].as_str().unwrap();
            let unit = |r: Result<(), PyErr>| r.map(|()| Value::Null);
            let result: Result<Value, PyErr> = match kind {
                "line" => {
                    let regex = named(op[1].as_str().unwrap());
                    let handler = parser
                        .handlers
                        .lock()
                        .unwrap()
                        .iter()
                        .rev()
                        .find(|(n, _)| *n == op[1].as_str().unwrap())
                        .map(|(_, h)| h.clone())
                        .unwrap();
                    let line = op[2].as_str().unwrap();
                    let r#match = re_match(regex, line).map(|c| Arc::new(Match::new(regex, &c)));
                    handler(&Fired {
                        sender: Arc::new(RegexPairing::new(regex.clone(), 0.0)),
                        r#match,
                    });
                    Ok(Value::Null)
                }
                "expect" => {
                    let spec = &op[1];
                    manager.expect_change(StateChange::new(
                        spec["command_id"].as_i64(),
                        Some(states(&spec["to"])),
                        Some(states(&spec["from"])),
                        spec["default_source"].as_str().map(|s| s.parse().unwrap()),
                        spec["reason"].as_str().map(str::to_owned),
                        spec["ready"].as_bool().unwrap(),
                    ));
                    Ok(Value::Null)
                }
                "fire_timer" => {
                    let function = world.timers.lock().unwrap().last_mut().unwrap().take();
                    function.expect("a timer fired once")();
                    Ok(Value::Null)
                }
                "run_thread" => {
                    let target = world.threads.lock().unwrap().pop_front().unwrap();
                    target();
                    Ok(Value::Null)
                }
                "clock" => {
                    *world.clock.lock().unwrap() = op[1].as_f64().unwrap();
                    Ok(Value::Null)
                }
                "printing_file" => {
                    model
                        .lock()
                        .unwrap()
                        .file_printer
                        .as_ref()
                        .unwrap()
                        .lock()
                        .unwrap()
                        .printing = op[1].as_bool().unwrap();
                    Ok(Value::Null)
                }
                "mmu_error" => {
                    model
                        .lock()
                        .unwrap()
                        .mmu_observer
                        .as_ref()
                        .unwrap()
                        .lock()
                        .unwrap()
                        .current_error_code = op[1].as_str().map(str::to_owned);
                    Ok(Value::Null)
                }
                "serial" | "child" => {
                    let condition = if kind == "serial" { serial } else { child };
                    let to = match op[1].as_str().unwrap() {
                        "OK" => CondState::Ok,
                        "NOK" => CondState::Nok,
                        _ => CondState::Unknown,
                    };
                    condition.set_state(to).unwrap();
                    Ok(Value::Null)
                }
                "get_state" => Ok(json!(manager.get_state().value())),
                "get_expected_source" => {
                    Ok(json!(manager.get_expected_source().map(Source::value)))
                }
                "is_expected" => Ok(json!(manager.is_expected())),
                "busy" => unit(manager.busy()),
                "attention" => unit(manager.attention()),
                "resumed" => unit(manager.resumed()),
                "stopped" => unit(manager.stopped()),
                "stopped_or_not_printing" => unit(manager.stopped_or_not_printing()),
                "error_handler" => {
                    manager.error_handler();
                    Ok(Value::Null)
                }
                "printing" => unit(manager.printing()),
                "not_printing" => unit(manager.not_printing()),
                "finished" => unit(manager.finished()),
                "ready" => unit(manager.ready()),
                "idle" => unit(manager.idle()),
                "paused" => unit(manager.paused()),
                "instruction_confirmed" => unit(manager.instruction_confirmed()),
                "clear_attention" => unit(manager.clear_attention()),
                "error" => unit(manager.error()),
                "error_resolved" => unit(manager.error_resolved()),
                "serial_error" => unit(manager.serial_error()),
                "serial_error_resolved" => unit(manager.serial_error_resolved()),
                "reset" => unit(manager.reset()),
                "file_printer_started_printing" => unit(manager.file_printer_started_printing()),
                "mmu_error_changed" => unit(manager.mmu_error_changed()),
                "filter_pause_events" => unit(manager.filter_pause_events()),
                "stop_expecting_change" => {
                    manager.stop_expecting_change();
                    Ok(Value::Null)
                }
                "power_panic_observed" => {
                    manager.power_panic_observed();
                    Ok(Value::Null)
                }
                "reset_power_panic" => {
                    manager.reset_power_panic();
                    Ok(Value::Null)
                }
                other => panic!("unknown operation {other}"),
            };
            let result = match result {
                Ok(value) => value,
                Err(e) => error(&e),
            };
            steps.push(json!([result, take(), state()]));
        }
        steps
    }

    fn expect(to: Value, from: Value, default_source: Value, reason: Value) -> Value {
        json!(["expect", {"to": to, "from": from, "command_id": 12, "default_source": default_source,
            "reason": reason, "ready": true}])
    }

    /// The cases: PrusaLink's own tests (`tests/test_state_manager.py`) as operations, and a
    /// printer's life: start-up, prints from the host and SD, pause and resume, attention with
    /// its timer, fan errors, the MMU, errors with and without a reason, link errors, power panic.
    fn cases() -> Vec<Value> {
        let ops = |ops: Value| json!({ "ops": ops });
        vec![
            // start-up: BUSY until sure about not printing, then IDLE, READY and back
            ops(json!([
                ["instruction_confirmed"],
                ["stopped_or_not_printing"],
                ["stopped_or_not_printing"],
                ["instruction_confirmed"],
                ["get_state"],
                ["ready"],
                ["busy"],
                ["instruction_confirmed"],
                ["idle"],
                ["ready"],
                ["idle"]
            ])),
            // a host print: printing, a pause from the printer, resume, finished, the end timeout
            ops(json!([
                ["stopped_or_not_printing"],
                ["stopped_or_not_printing"],
                ["instruction_confirmed"],
                ["printing"],
                ["line", "PAUSED_REGEX", "// action:paused"],
                ["line", "RESUMED_REGEX", "// action:resumed"],
                ["clock", 100.0],
                ["finished"],
                ["instruction_confirmed"],
                ["clock", 200.0],
                ["instruction_confirmed"],
                ["printing"],
                ["stopped"],
                ["clock", 1000.0],
                ["ready"],
                ["instruction_confirmed"]
            ])),
            // an SD print seen by the telemetry, expected changes with their sources
            ops(json!([
                ["printing_file", true],
                ["file_printer_started_printing"],
                expect(
                    json!([["PAUSED", "CONNECT"]]),
                    json!([["PRINTING", "FIRMWARE"]]),
                    Value::Null,
                    json!("asked")
                ),
                ["is_expected"],
                ["get_expected_source"],
                ["paused"],
                expect(
                    json!([["PRINTING", "CONNECT"]]),
                    json!([["PAUSED", "CONNECT"]]),
                    json!("WUI"),
                    Value::Null
                ),
                ["resumed"],
                ["line", "CANCEL_REGEX", "// action:cancel"],
                ["line", "CANCEL_REGEX", "// action:cancel"],
                ["stop_expecting_change"]
            ])),
            // attention: the line, the timer that clears it, a reason, clearing by confirmation
            ops(json!([
                ["stopped_or_not_printing"],
                ["stopped_or_not_printing"],
                ["instruction_confirmed"],
                ["line", "ATTENTION_REGEX", "echo:busy: paused for user"],
                ["fire_timer"],
                ["line", "ATTENTION_REGEX", "echo:busy: paused for user"],
                ["instruction_confirmed"],
                ["attention"],
                ["clear_attention"],
                [
                    "line",
                    "ATTENTION_REASON_REGEX",
                    "Bed leveling failed. Sensor triggered too high"
                ],
                ["attention"]
            ])),
            // fan errors: the error, its resolver, a pause and resume while it holds
            ops(json!([
                ["stopped_or_not_printing"],
                ["stopped_or_not_printing"],
                ["instruction_confirmed"],
                ["printing"],
                [
                    "line",
                    "FAN_ERROR_REGEX",
                    "Hotend fan speed is lower than expected"
                ],
                ["paused"],
                [
                    "line",
                    "FAN_REGEX",
                    "E0:3000 RPM PRN1:0 RPM E0@:255 PRN1@:0"
                ],
                ["line", "FAN_REGEX", "E0:0 RPM PRN1:0 RPM E0@:255 PRN1@:0"],
                ["get_state"],
                ["resumed"],
                [
                    "line",
                    "FAN_ERROR_REGEX",
                    "Print fan speed is lower than expected"
                ],
                ["stopped"],
                [
                    "line",
                    "FAN_ERROR_REGEX",
                    "Extruder fan speed is lower than expected"
                ],
                [
                    "line",
                    "FAN_REGEX",
                    "E0:5000 RPM PRN1:0 RPM E0@:200 PRN1@:0"
                ]
            ])),
            // the MMU's error code
            ops(json!([
                ["stopped_or_not_printing"],
                ["stopped_or_not_printing"],
                ["instruction_confirmed"],
                ["mmu_error", "04101"],
                ["mmu_error_changed"],
                ["instruction_confirmed"],
                ["mmu_error", null],
                ["mmu_error_changed"]
            ])),
            // errors: no reason in time, a reason, kill, temperature model, reset
            ops(json!([
                [
                    "line",
                    "ERROR_REGEX",
                    "Error:Printer halted. kill() called!"
                ],
                ["run_thread"],
                ["error"],
                ["error_resolved"],
                ["reset"],
                [
                    "line",
                    "ERROR_REGEX",
                    "Error:Printer halted. kill() called!"
                ],
                [
                    "line",
                    "ERROR_REASON_REGEX",
                    "Error:0: Heaters switched off. MINTEMP BED triggered!"
                ],
                ["run_thread"],
                ["error"],
                ["reset"]
            ])),
            ops(json!([
                ["printing"],
                ["line", "ATTENTION_REASON_REGEX", "TM: error triggered!"],
                ["line", "PAUSED_REGEX", "// action:paused"],
                ["filter_pause_events"],
                ["line", "TM_ERROR_CLEARED", "TM: error cleared"],
                ["filter_pause_events"]
            ])),
            // link errors through SERIAL and its child, serial errors
            ops(json!([
                ["stopped_or_not_printing"],
                ["stopped_or_not_printing"],
                ["instruction_confirmed"],
                ["child", "NOK"],
                ["child", "OK"],
                ["serial", "NOK"],
                ["serial", "OK"],
                ["serial_error"],
                ["serial_error_resolved"],
                ["error"],
                ["serial", "NOK"],
                ["error_resolved"],
                ["serial", "OK"],
                ["error_resolved"]
            ])),
            // power panic flags, finished without a print, not printing keeps FINISHED
            ops(json!([
                ["power_panic_observed"],
                ["reset_power_panic"],
                ["finished"],
                ["printing"],
                ["finished"],
                ["not_printing"],
                ["stopped"],
                ["paused"],
                ["clock", 999.0],
                ["stopped_or_not_printing"],
                ["stopped_or_not_printing"],
                ["instruction_confirmed"]
            ])),
        ]
    }

    #[test]
    fn identical_to_prusalink() {
        let cases = cases();
        let Some(theirs) = python::run(
            include_str!("../driver_state_manager.py"),
            &json!({ "cases": cases }),
        ) else {
            return;
        };
        for (number, (case, their)) in cases.iter().zip(theirs.as_array().unwrap()).enumerate() {
            let ours = run_case(case);
            let their = their.as_array().unwrap();
            assert_eq!(their.len(), ours.len(), "case {number}");
            // `serial` NOK breaks its child `RPIenabled` too; which of the two reasons PrusaLink keeps
            // follows the order of the SDK's handler sets (`conditions.py:45-46`, `:137-140`: `set()`),
            // which changes with PYTHONHASHSEED (seeds 8 and 9 give "No serial", 0-7 and 10-11 "RPi
            // port off"; owner 2026-12-04 "b"). Either is PrusaLink's: at each `serial` NOK, the reasons may
            // come swapped, and then they are compared swapped up to the next one.
            let swap = |t: &Value| -> Value {
                let text = t
                    .to_string()
                    .replace("No serial", "\u{0}")
                    .replace("RPi port off", "No serial")
                    .replace("\u{0}", "RPi port off");
                serde_json::from_str(&text).unwrap()
            };
            let mut swapped = false;
            for (step, (t, o)) in their.iter().zip(&ours).enumerate() {
                let op = if step == 0 {
                    json!("__init__")
                } else {
                    case["ops"][step - 1].clone()
                };
                if op == json!(["serial", "NOK"]) {
                    swapped = floats(t) != floats(o) && floats(&swap(t)) == floats(o);
                }
                let t = if swapped { swap(t) } else { t.clone() };
                assert_eq!(floats(&t), floats(o), "case {number} step {step}: {op}");
            }
        }
    }

    /// Numbers as floats on both sides: Python's `5` and our `5.0` are the same value.
    fn floats(value: &Value) -> Value {
        match value {
            Value::Number(n) => json!(n.as_f64().unwrap()),
            Value::Array(items) => Value::Array(items.iter().map(floats).collect()),
            Value::Object(map) => {
                Value::Object(map.iter().map(|(k, v)| (k.clone(), floats(v))).collect())
            }
            other => other.clone(),
        }
    }
}
