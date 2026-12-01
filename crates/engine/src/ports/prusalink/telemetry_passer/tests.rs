//! PrusaLink's `tests/test_telemetry_passer.py` (`171148ce`), test by test, without the thread
//! except in `test_start_and_stop`. The SDK printer is a [`FakePrinter`] that records each
//! `telemetry(**kwargs)`; a model `Telemetry` in a path test is its tree (difference 3).
//!
//! **Not covered:** `test_is_singleton` (difference 2; `mc_singleton.rs` has its own tests);
//! `test_update_by_path_type_mismatch` and `_set_multi`/`_get_correct_path` of
//! `test_unsupported_structures`: a dict and a model are not mixed here, the types keep them apart.

use std::sync::atomic::AtomicUsize;

use maker_connect_sdk::consts::State;
use serde_json::json;

use super::*;
use crate::ports::prusalink::model_classes::{IndividualSlot, Slot};
use crate::ports::prusalink::module_data_classes::StateManagerData;

/// The `printer` fixture (`:40-47`): initialised, an empty queue, the MMU on.
struct FakePrinter {
    initialised: AtomicBool,
    qsize: AtomicUsize,
    mmu_enabled: AtomicBool,
    calls: Mutex<Vec<Map<String, Value>>>,
}

impl Default for FakePrinter {
    fn default() -> Self {
        FakePrinter {
            initialised: AtomicBool::new(true),
            qsize: AtomicUsize::new(0),
            mmu_enabled: AtomicBool::new(true),
            calls: Mutex::new(vec![]),
        }
    }
}

impl TelemetryPrinter for FakePrinter {
    fn is_initialised(&self) -> bool {
        self.initialised.load(Ordering::SeqCst)
    }
    fn qsize(&self) -> usize {
        self.qsize.load(Ordering::SeqCst)
    }
    fn telemetry(&self, telemetry: Map<String, Value>) {
        self.calls.lock().unwrap().push(telemetry);
    }
    fn mmu_enabled(&self) -> bool {
        self.mmu_enabled.load(Ordering::SeqCst)
    }
}

impl FakePrinter {
    fn reset_mock(&self) {
        self.calls.lock().unwrap().clear();
    }

    fn call_count(&self) -> usize {
        self.calls.lock().unwrap().len()
    }
}

struct Fixture {
    passer: Arc<TelemetryPasser>,
    printer: Arc<FakePrinter>,
    model: Shared<Model>,
    settings: Arc<FakeSettings>,
}

impl Fixture {
    /// `sent(printer)` (`:62-64`): What was passed to the SDK by the last call
    fn sent(&self) -> Value {
        Value::Object(self.printer.calls.lock().unwrap().last().unwrap().clone())
    }

    fn set_state(&self, state: State) {
        self.model
            .lock()
            .unwrap()
            .state_manager
            .as_ref()
            .unwrap()
            .lock()
            .unwrap()
            .current_state = state;
    }

    fn latest(&self) -> Telemetry {
        self.model.lock().unwrap().latest_telemetry.clone()
    }
}

/// The `settings` fixture (`:28-35`): settings which allow sending the telemetry
struct FakeSettings {
    use_connect: AtomicBool,
    wizard_needed: AtomicBool,
}

impl Default for FakeSettings {
    fn default() -> Self {
        FakeSettings {
            use_connect: AtomicBool::new(true),
            wizard_needed: AtomicBool::new(false),
        }
    }
}

impl PasserSettings for FakeSettings {
    fn use_connect(&self) -> bool {
        self.use_connect.load(Ordering::SeqCst)
    }
    fn is_wizard_needed(&self) -> bool {
        self.wizard_needed.load(Ordering::SeqCst)
    }
}

/// The `model` and `passer` fixtures (`:50-59`): the passer in the idle state
fn passer() -> Fixture {
    let mut model = Model::new();
    model.state_manager = Some(Arc::new(Mutex::new(StateManagerData {
        base_state: State::Idle,
        printing_state: None,
        override_state: None,
        last_state: State::Idle,
        current_state: State::Idle,
        state_history: Default::default(),
        awaiting_error_reason: false,
    })));
    let model = Arc::new(Mutex::new(model));
    let printer = Arc::new(FakePrinter::default());
    let settings = Arc::new(FakeSettings::default());
    let passer = TelemetryPasser::new(model.clone(), printer.clone(), settings.clone());
    passer.state_changed().unwrap();
    printer.reset_mock();
    Fixture {
        passer,
        printer,
        model,
        settings,
    }
}

fn path(keys: &[&str]) -> Vec<String> {
    keys.iter().map(|key| (*key).to_owned()).collect()
}

// --- lifecycle ---

/// The thread runs until stopped (`:76-84`)
#[test]
fn test_start_and_stop() {
    let f = passer();
    f.passer.start().unwrap();
    f.passer.stop();
    f.passer.wait_stopped().unwrap();
    assert!(!f.passer.running());
    assert!(f.passer.notify_evt.is_set());
}

// --- intervals ---

/// Awake passer sends faster while printing (`:89-101`)
#[test]
fn test_interval_by_state() {
    for (state, interval) in [
        (State::Idle, TELEMETRY_IDLE_INTERVAL),
        (State::Ready, TELEMETRY_IDLE_INTERVAL),
        (State::Printing, TELEMETRY_PRINTING_INTERVAL as f64),
        (State::Paused, TELEMETRY_PRINTING_INTERVAL as f64),
    ] {
        let f = passer();
        f.set_state(state);
        f.passer.set_last_activity_at(time());
        f.passer.update().unwrap();
        assert!(!f.passer.sleeping());
        assert_eq!(f.passer.telemetry_interval(), interval, "{state:?}");
    }
}

/// After a time without any activity the passer slows down (`:104-110`)
#[test]
fn test_interval_when_sleeping() {
    let f = passer();
    f.passer
        .set_last_activity_at(time() - TELEMETRY_SLEEP_AFTER as f64 - 1.0);
    f.passer.update().unwrap();
    assert!(f.passer.sleeping());
    assert_eq!(
        f.passer.telemetry_interval(),
        TELEMETRY_SLEEPING_INTERVAL as f64
    );
}

/// The activity wakes up the sleeping passer at once (`:113-117`)
#[test]
fn test_activity_wakes_up() {
    let f = passer();
    f.passer.set_sleeping(true);
    f.passer.activity_observed();
    assert!(f.passer.notify_evt.is_set());
}

/// The awake passer only remembers the time (`:120-126`)
#[test]
fn test_activity_awake() {
    let f = passer();
    f.passer.set_sleeping(false);
    f.passer.set_last_activity_at(0.0);
    f.passer.activity_observed();
    assert!(f.passer.last_activity_at() > 0.0);
    assert!(!f.passer.notify_evt.is_set());
}

// --- passing ---

/// There are reasons not to send anything (`:136-151`)
#[test]
fn test_nothing_sent_when() {
    for what in ["connect", "initialised", "wizard", "queue"] {
        let f = passer();
        if what == "connect" {
            f.settings.use_connect.store(false, Ordering::SeqCst);
        } else if what == "initialised" {
            f.printer.initialised.store(false, Ordering::SeqCst);
        } else if what == "wizard" {
            f.settings.wizard_needed.store(true, Ordering::SeqCst);
        } else {
            f.printer.qsize.store(4, Ordering::SeqCst);
        }
        f.passer
            .set_telemetry(&Telemetry {
                axis_z: Some(1.0),
                ..Telemetry::default()
            })
            .unwrap();
        f.passer.pass_telemetry();
        assert_eq!(f.printer.call_count(), 0, "{what}");
        assert!(!f.passer.to_send().is_empty()); // kept for later
    }
}

/// Only the new values are sent (`:149-160`)
#[test]
fn test_changes_are_sent_once() {
    let f = passer();
    f.passer
        .set_telemetry(&Telemetry {
            axis_z: Some(1.0),
            fan_hotend: Some(5),
            ..Telemetry::default()
        })
        .unwrap();
    f.passer.pass_telemetry();
    assert_eq!(f.sent(), json!({"axis_z": 1.0, "fan_hotend": 5}));
    f.printer.reset_mock();

    f.passer
        .set_telemetry(&Telemetry {
            axis_z: Some(1.0),
            fan_hotend: Some(6),
            ..Telemetry::default()
        })
        .unwrap();
    f.passer.pass_telemetry();
    assert_eq!(f.sent(), json!({"fan_hotend": 6}));
    assert_eq!(f.latest().fan_hotend, Some(6));
}

/// The SDK is still called, so it knows we are alive (`:163-166`)
#[test]
fn test_nothing_new_sends_empty() {
    let f = passer();
    f.passer.pass_telemetry();
    assert_eq!(f.printer.call_count(), 1);
    assert_eq!(f.sent(), json!({}));
}

/// Small temperature changes are not worth sending (`:169-180`)
#[test]
fn test_jitter_of_temperatures_is_ignored() {
    let f = passer();
    let nozzle = |temp: f64| Telemetry {
        temp_nozzle: Some(temp),
        ..Telemetry::default()
    };
    f.passer.set_telemetry(&nozzle(200.0)).unwrap();
    f.passer.pass_telemetry();
    f.printer.reset_mock();

    f.passer
        .set_telemetry(&nozzle(200.0 + JITTER_THRESHOLD))
        .unwrap();
    f.passer.pass_telemetry();
    assert_eq!(f.sent(), json!({}));

    f.passer
        .set_telemetry(&nozzle(200.0 + 2.0 * JITTER_THRESHOLD))
        .unwrap();
    f.passer.pass_telemetry();
    assert_eq!(
        f.sent(),
        json!({"temp_nozzle": 200.0 + 2.0 * JITTER_THRESHOLD})
    );
}

fn slot_with_temp(temp: f64) -> Telemetry {
    Telemetry {
        slot: Some(Slot {
            active: Some(1),
            slots: Some(vec![(
                "1".to_owned(),
                IndividualSlot {
                    temp: Some(temp),
                    ..IndividualSlot::default()
                },
            )]),
            ..Slot::default()
        }),
        ..Telemetry::default()
    }
}

/// The MMU slots have a different structure in the model (`:183-195`)
#[test]
fn test_slot_values_are_sent_by_path() {
    let f = passer();
    f.passer.set_telemetry(&slot_with_temp(200.0)).unwrap();
    f.passer.pass_telemetry();
    assert_eq!(f.sent()["slot"]["1"]["temp"], 200.0);
    f.printer.reset_mock();

    f.passer.set_telemetry(&slot_with_temp(200.1)).unwrap();
    f.passer.pass_telemetry();
    assert!(f.sent().get("slot").is_none());
}

// --- filters ---

/// The print progress means nothing when idle (`:200-206`)
#[test]
fn test_idle_filters() {
    let f = passer();
    f.passer
        .set_telemetry(&Telemetry {
            progress: Some(50),
            axis_z: Some(2.0),
            ..Telemetry::default()
        })
        .unwrap();
    f.passer.pass_telemetry();
    assert_eq!(f.sent(), json!({"axis_z": 2.0}));
    assert_eq!(f.latest().progress, None);
    assert_eq!(f.passer.latest_full().progress, Some(50));
}

/// When the printing starts, the remembered progress is sent (`:209-215`)
#[test]
fn test_state_change_releases_filtered_values() {
    let f = passer();
    f.passer
        .set_telemetry(&Telemetry {
            progress: Some(50),
            ..Telemetry::default()
        })
        .unwrap();
    f.set_state(State::Printing);
    f.passer.state_changed().unwrap();
    f.passer.pass_telemetry();
    assert_eq!(f.sent()["progress"], 50);
}

/// Axes x and y are hidden while printing (`:218-231`)
#[test]
fn test_printing_filters_axes() {
    let f = passer();
    f.set_state(State::Printing);
    f.passer.state_changed().unwrap();
    f.printer.reset_mock();
    f.passer
        .set_telemetry(&Telemetry {
            axis_x: Some(1.0),
            axis_z: Some(3.0),
            ..Telemetry::default()
        })
        .unwrap();
    f.passer.pass_telemetry();
    assert_eq!(f.sent(), json!({"axis_z": 3.0}));

    f.set_state(State::Paused);
    f.passer.state_changed().unwrap();
    assert!(
        !f.passer
            .active_filters()
            .contains(&Modifier::FilterPrinting)
    );
    assert!(!f.passer.active_filters().contains(&Modifier::FilterIdle));
}

/// Slots are filtered while the MMU is off (`:234-244`)
#[test]
fn test_mmu_filter() {
    let f = passer();
    f.printer.mmu_enabled.store(false, Ordering::SeqCst);
    f.passer.state_changed().unwrap();
    assert!(f.passer.active_filters().contains(&Modifier::FilterMmuOff));
    f.passer
        .set_telemetry(&Telemetry {
            slot: Some(Slot {
                active: Some(1),
                ..Slot::default()
            }),
            ..Telemetry::default()
        })
        .unwrap();
    assert_eq!(f.latest().slot, None);

    f.printer.mmu_enabled.store(true, Ordering::SeqCst);
    f.passer.state_changed().unwrap();
    assert!(!f.passer.active_filters().contains(&Modifier::FilterMmuOff));
}

/// Filtered paths depend on the state (`:247-253`)
#[test]
fn test_filtered_paths() {
    let f = passer();
    assert!(
        f.passer
            .get_filtered_paths()
            .unwrap()
            .contains(&path(&["progress"]))
    );
    f.set_state(State::Printing);
    assert!(
        f.passer
            .get_filtered_paths()
            .unwrap()
            .contains(&path(&["axis_x"]))
    );
    f.set_state(State::Paused);
    assert!(f.passer.get_filtered_paths().unwrap().is_empty());
}

/// Slot temperatures are jittering, the slot is MMU dependent (`:256-259`)
#[test]
fn test_modifiers_of_a_path() {
    let modifiers = TelemetryPasser::get_modifiers(&path(&["slot", "1", "temp"]));
    assert_eq!(
        modifiers,
        HashSet::from([Modifier::FilterMmuOff, Modifier::JitterTemp])
    );
}

// --- waking up ---

/// Only the interesting changes wake the passer up (`:264-275`)
#[test]
fn test_should_wake_up() {
    use Modifier::*;
    for (state, modifiers, wake) in [
        (State::Idle, vec![ActivateIdle], true),
        (State::Idle, vec![], false),
        (State::Printing, vec![ActivateIdle], false),
        (State::Printing, vec![ActivatePrinting], false),
        (
            State::Printing,
            vec![ActivatePrinting, FilterPrinting],
            true,
        ),
    ] {
        let f = passer();
        f.set_state(state);
        let modifiers: HashSet<Modifier> = modifiers.into_iter().collect();
        assert_eq!(f.passer.should_wake_up(&modifiers).unwrap(), wake);
    }
}

/// A moving axis in idle wakes the passer up (`:278-284`)
#[test]
fn test_interesting_change_is_activity() {
    let f = passer();
    f.passer.set_sleeping(true);
    f.passer.set_last_activity_at(0.0);
    f.passer
        .set_telemetry(&Telemetry {
            axis_z: Some(5.0),
            ..Telemetry::default()
        })
        .unwrap();
    assert!(f.passer.last_activity_at() > 0.0);
    assert!(f.passer.notify_evt.is_set());
}

// --- resending, wiping, resetting ---

fn axis_z(value: f64) -> Telemetry {
    Telemetry {
        axis_z: Some(value),
        ..Telemetry::default()
    }
}

/// Everything known is sent again (`:289-295`)
#[test]
fn test_resend_latest() {
    let f = passer();
    f.passer.set_telemetry(&axis_z(1.0)).unwrap();
    f.passer.pass_telemetry();
    f.printer.reset_mock();
    f.passer.resend_latest_telemetry();
    assert_eq!(f.sent(), json!({"axis_z": 1.0}));
}

/// Full refresh happens after the interval (`:298-307`)
#[test]
fn test_resend_on_timer() {
    let f = passer();
    f.passer.set_telemetry(&axis_z(1.0)).unwrap();
    f.passer.pass_telemetry();
    f.printer.reset_mock();
    f.passer
        .set_full_refresh_at(time() - TELEMETRY_REFRESH_INTERVAL as f64 - 1.0);
    f.passer.set_telemetry(&axis_z(1.0)).unwrap();
    assert_eq!(f.sent(), json!({"axis_z": 1.0}));
    assert!(f.passer.full_refresh_at() > 0.0);
}

/// The wiped telemetry is sent again when it comes back (`:310-320`)
#[test]
fn test_wipe() {
    let f = passer();
    f.passer.set_telemetry(&axis_z(1.0)).unwrap();
    f.passer.pass_telemetry();
    f.passer.wipe_telemetry();
    assert_eq!(f.latest(), Telemetry::default());
    assert!(f.passer.last_sent().is_empty());
    f.printer.reset_mock();
    f.passer.set_telemetry(&axis_z(1.0)).unwrap();
    f.passer.pass_telemetry();
    assert_eq!(f.sent(), json!({"axis_z": 1.0}));
}

/// Single value is removed from the telemetry (`:323-329`)
#[test]
fn test_reset_value() {
    let f = passer();
    f.passer
        .set_telemetry(&Telemetry {
            axis_z: Some(1.0),
            axis_y: Some(2.0),
            ..Telemetry::default()
        })
        .unwrap();
    f.passer.reset_value(&path(&["axis_z"])).unwrap();
    assert_eq!(f.latest().axis_z, None);
    assert_eq!(f.passer.latest_full().axis_z, None);
    assert_eq!(f.latest().axis_y, Some(2.0));
}

// --- path helpers ---

/// Dict paths are mapped to the model paths (`:334-338`)
#[test]
fn test_path_to_model() {
    assert_eq!(
        path_to_model(&path(&["axis_z"])).unwrap(),
        path(&["axis_z"])
    );
    assert_eq!(
        path_to_model(&path(&["slot", "2", "temp"])).unwrap(),
        path(&["slot", "slots", "2", "temp"])
    );
}

/// Mapping which ends on a dict is invalid (`:341-344`)
#[test]
fn test_path_to_model_invalid_mapping() {
    let error = path_to_model(&path(&["slot"])).unwrap_err();
    assert!(error.is_value_error());
}

fn object(value: Value) -> Map<String, Value> {
    value.as_object().unwrap().clone()
}

/// Values are read from dicts and from models (`:347-355`)
#[test]
fn test_get_by_path() {
    let data = object(json!({"a": {"b": 1}}));
    assert_eq!(
        get_by_path(Kind::Dict, &data, &path(&["a", "b"])).unwrap(),
        Some(json!(1))
    );
    assert_eq!(
        get_by_path(Kind::Dict, &data, &path(&["a", "x"])).unwrap(),
        None
    );
    assert_eq!(
        get_by_path(Kind::Dict, &data, &path(&["x", "b"])).unwrap(),
        None
    );
    let model = Telemetry {
        slot: Some(Slot {
            slots: Some(vec![(
                "1".to_owned(),
                IndividualSlot {
                    temp: Some(1.5),
                    ..IndividualSlot::default()
                },
            )]),
            ..Slot::default()
        }),
        ..Telemetry::default()
    };
    assert_eq!(
        get_by_path(Kind::Model, &model.to_tree(), &path(&["slot", "1", "temp"])).unwrap(),
        Some(json!(1.5))
    );
    assert_eq!(
        get_by_path(
            Kind::Model,
            &Telemetry::default().to_tree(),
            &path(&["slot", "1", "temp"])
        )
        .unwrap(),
        None
    );
}

/// Only the end of the path is reset (`:358-364`)
#[test]
fn test_reset_by_path() {
    let mut data = object(json!({"a": {"b": 1, "c": 2}}));
    reset_by_path(Kind::Dict, &mut data, &path(&["a", "b"])).unwrap();
    assert_eq!(
        Value::Object(data.clone()),
        json!({"a": {"b": null, "c": 2}})
    );
    reset_by_path(Kind::Dict, &mut data, &path(&["x", "y"])).unwrap(); // missing parent is fine
    assert!(!data.contains_key("x"));
}

/// Values are copied, the subtrees too (`:367-377`)
#[test]
fn test_update_by_path_models() {
    let mut target = Telemetry::default().to_tree();
    let source = Telemetry {
        axis_z: Some(1.0),
        slot: Some(Slot {
            slots: Some(vec![(
                "1".to_owned(),
                IndividualSlot {
                    temp: Some(2.0),
                    ..IndividualSlot::default()
                },
            )]),
            ..Slot::default()
        }),
        ..Telemetry::default()
    }
    .to_tree();
    update_by_path(Kind::Model, &mut target, &source, &path(&["axis_z"]), false).unwrap();
    update_by_path(
        Kind::Model,
        &mut target,
        &source,
        &path(&["slot", "1", "temp"]),
        false,
    )
    .unwrap();
    let target = Telemetry::from_tree(&target);
    assert_eq!(target.axis_z, Some(1.0));
    let slots = target.slot.unwrap().slots.unwrap();
    assert_eq!(slots[0].1.temp, Some(2.0));
}

/// None is set only when asked for (`:380-387`)
#[test]
fn test_update_by_path_set_none() {
    let mut target = axis_z(1.0).to_tree();
    let source = Telemetry::default().to_tree();
    update_by_path(Kind::Model, &mut target, &source, &path(&["axis_z"]), false).unwrap();
    assert_eq!(Telemetry::from_tree(&target).axis_z, Some(1.0));
    update_by_path(Kind::Model, &mut target, &source, &path(&["axis_z"]), true).unwrap();
    assert_eq!(Telemetry::from_tree(&target).axis_z, None);
}

/// The source has no such subtree (`:390-397`)
#[test]
fn test_update_by_path_shallow_source() {
    let mut target = Telemetry {
        slot: Some(Slot {
            active: Some(1),
            ..Slot::default()
        }),
        ..Telemetry::default()
    }
    .to_tree();
    let source = Telemetry::default().to_tree();
    update_by_path(
        Kind::Model,
        &mut target,
        &source,
        &path(&["slot", "active"]),
        false,
    )
    .unwrap();
    assert_eq!(Telemetry::from_tree(&target).slot.unwrap().active, Some(1));
    update_by_path(
        Kind::Model,
        &mut target,
        &source,
        &path(&["slot", "active"]),
        true,
    )
    .unwrap();
    assert_eq!(Telemetry::from_tree(&target).slot, None);
}

/// Only dicts and models can be traversed (`:405-415`): `_get_multi` of a list
#[test]
fn test_unsupported_structures() {
    let error = get_multi(&json!([]), "a").unwrap_err();
    assert_eq!(error.class_name(), "TypeError");
}

/// Section F2 proved by running PrusaLink: `identical_to_prusalink` sends the same cases through
/// `driver_f2.py` (PrusaLink's own `SpecialCommands`, `MMUObserver` and `TelemetryPasser`, one per
/// case) and through ours, and compares, after each operation, the result or the error, the log
/// (handlers, what is called on the command queue, the passer and the printer, the signals) and
/// the module's state.
mod compare {
    use fancy_regex::Regex;
    use maker_connect_sdk::consts::PrinterType;
    use maker_connect_sdk::models::LoopObject;
    use serde_json::{Value, json};

    use super::*;
    use crate::ports::prusalink::blinker::Receiver;
    use crate::ports::prusalink::instruction::Match;
    use crate::ports::prusalink::mmu_observer::{MMUObserver, SetTelemetry};
    use crate::ports::prusalink::python;
    use crate::ports::prusalink::regular_expressions as regexes;
    use crate::ports::prusalink::serial_parser::{Fired, Handler, RegexPairing, re_match};
    use crate::ports::prusalink::special_commands::{
        SetReadyQueue, SpecialCommand, SpecialCommands,
    };
    use crate::ports::prusalink::state_manager::Parser;

    type Log = Arc<Mutex<Vec<Value>>>;

    fn push(log: &Log, entry: Value) {
        log.lock().unwrap().push(entry);
    }

    const NAMES: [&str; 7] = [
        "OPEN_RESULT_REGEX",
        "START_PRINT_REGEX",
        "PRINT_DONE_REGEX",
        "MMU_PROGRESS_REGEX",
        "MMU_SLOT_REGEX",
        "MMU_Q0_RESPONSE_REGEX",
        "MMU_Q0_REGEX",
    ];

    fn named(name: &str) -> &'static Regex {
        match name {
            "OPEN_RESULT_REGEX" => &regexes::OPEN_RESULT_REGEX,
            "START_PRINT_REGEX" => &regexes::START_PRINT_REGEX,
            "PRINT_DONE_REGEX" => &regexes::PRINT_DONE_REGEX,
            "MMU_PROGRESS_REGEX" => &regexes::MMU_PROGRESS_REGEX,
            "MMU_SLOT_REGEX" => &regexes::MMU_SLOT_REGEX,
            "MMU_Q0_RESPONSE_REGEX" => &regexes::MMU_Q0_RESPONSE_REGEX,
            "MMU_Q0_REGEX" => &regexes::MMU_Q0_REGEX,
            other => panic!("pattern {other}"),
        }
    }

    struct NamedParser {
        log: Log,
        handlers: Mutex<Vec<(&'static str, Handler)>>,
    }

    impl Parser for NamedParser {
        fn add_decoupled_handler(&self, regexp: &Regex, handler: &Handler) -> Result<(), PyErr> {
            let name = NAMES
                .into_iter()
                .find(|n| named(n).as_str() == regexp.as_str())
                .unwrap();
            push(&self.log, json!(["add", name]));
            self.handlers.lock().unwrap().push((name, handler.clone()));
            Ok(())
        }

        fn remove_handler(&self, _: &Regex, _: &Handler) -> Result<(), PyErr> {
            Ok(())
        }
    }

    impl NamedParser {
        fn line(&self, name: &str, text: &str) {
            let regex = named(name);
            let handler = self
                .handlers
                .lock()
                .unwrap()
                .iter()
                .rev()
                .find(|(n, _)| *n == name)
                .map(|(_, h)| h.clone())
                .unwrap();
            handler(&Fired {
                sender: Arc::new(RegexPairing::new(regex.clone(), 0.0)),
                r#match: re_match(regex, text).map(|c| Arc::new(Match::new(regex, &c))),
            });
        }
    }

    struct Queue {
        log: Log,
        fail: AtomicBool,
    }

    impl SetReadyQueue for Queue {
        fn do_set_ready(&self) -> Result<(), String> {
            push(&self.log, json!(["do_command", "SetReady"]));
            if self.fail.load(Ordering::SeqCst) {
                return Err("failed".to_owned());
            }
            Ok(())
        }
    }

    struct LoggedPasser(Log);

    impl SetTelemetry for LoggedPasser {
        fn set_telemetry(&self, new_telemetry: &Telemetry) -> Result<(), PyErr> {
            push(&self.0, json!(["set_telemetry", new_telemetry.dict(true)]));
            Ok(())
        }
    }

    struct WorldPrinter {
        log: Log,
        initialised: AtomicBool,
        qsize: AtomicUsize,
        mmu_enabled: AtomicBool,
    }

    impl TelemetryPrinter for WorldPrinter {
        fn is_initialised(&self) -> bool {
            self.initialised.load(Ordering::SeqCst)
        }
        fn qsize(&self) -> usize {
            self.qsize.load(Ordering::SeqCst)
        }
        fn telemetry(&self, telemetry: Map<String, Value>) {
            push(&self.log, json!(["telemetry", telemetry]));
        }
        fn mmu_enabled(&self) -> bool {
            self.mmu_enabled.load(Ordering::SeqCst)
        }
    }

    struct WorldSettings {
        use_connect: AtomicBool,
        wizard_needed: AtomicBool,
    }

    impl PasserSettings for WorldSettings {
        fn use_connect(&self) -> bool {
            self.use_connect.load(Ordering::SeqCst)
        }
        fn is_wizard_needed(&self) -> bool {
            self.wizard_needed.load(Ordering::SeqCst)
        }
    }

    fn modifier(modifier: &Modifier) -> &'static str {
        match modifier {
            Modifier::FilterIdle => "FILTER_IDLE",
            Modifier::FilterPrinting => "FILTER_PRINTING",
            Modifier::FilterMmuOff => "FILTER_MMU_OFF",
            Modifier::JitterTemp => "JITTER_TEMP",
            Modifier::ActivateIdle => "ACTIVATE_IDLE",
            Modifier::ActivatePrinting => "ACTIVATE_PRINTING",
        }
    }

    fn error(error: &PyErr) -> Value {
        json!([error.class_name(), error.message()])
    }

    fn run_case(case: &Value) -> Vec<Value> {
        let log: Log = Arc::new(Mutex::new(vec![]));
        let world = case["world"].clone();
        let flag = |key: &str| world[key].as_bool().unwrap_or(false);
        let parser = Arc::new(NamedParser {
            log: log.clone(),
            handlers: Mutex::new(vec![]),
        });
        let take = || std::mem::take(&mut *log.lock().unwrap());
        let mut steps = vec![];

        match case["module"].as_str().unwrap() {
            "special" => {
                let queue = Arc::new(Queue {
                    log: log.clone(),
                    fail: AtomicBool::new(flag("fail")),
                });
                let module = SpecialCommands::new(parser.as_ref(), queue.clone()).unwrap();
                let l = log.clone();
                let open: Arc<Receiver<Option<Arc<Match>>>> =
                    Arc::new(move |m: &Option<Arc<Match>>| {
                        let sdn_lfn = m.as_ref().and_then(|m| m.named("sdn_lfn"));
                        push(&l, json!(["open_result", sdn_lfn]))
                    });
                module.open_result_signal.connect(&open, false);
                let l = log.clone();
                let start: Arc<Receiver<Option<Arc<Match>>>> =
                    Arc::new(move |_: &Option<Arc<Match>>| push(&l, json!(["start_print"])));
                module.start_print_signal.connect(&start, false);
                let l = log.clone();
                let done: Arc<Receiver<Option<Arc<Match>>>> =
                    Arc::new(move |_: &Option<Arc<Match>>| push(&l, json!(["print_done"])));
                module.print_done_signal.connect(&done, false);
                let state = || {
                    json!({
                        "menu_folder_sfn": module.menu_folder_sfn(),
                        "current": module.current().map(|c| match c {
                            SpecialCommand::SetReady => "set_ready",
                        }),
                    })
                };
                steps.push(json!([null, take(), state()]));
                for op in case["ops"].as_array().unwrap() {
                    match op[0].as_str().unwrap() {
                        "line" => parser.line(op[1].as_str().unwrap(), op[2].as_str().unwrap()),
                        "menu_found" => module.menu_folder_found(op[1].as_str().unwrap()),
                        "menu_gone" => module.menu_folder_gone(),
                        "expire" => module.set_detected_at(0.0),
                        "world" => queue.fail.store(op[2].as_bool().unwrap(), Ordering::SeqCst),
                        other => panic!("unknown operation {other}"),
                    }
                    steps.push(json!([null, take(), state()]));
                }
            }
            "mmu" => {
                let printer =
                    Printer::new(Some(PrinterType::I3Mk3S), Some("SN"), Some("FP"), true).unwrap();
                printer.set_connection("http://server:8000", "token");
                let model = Arc::new(Mutex::new(Model::new()));
                let module = MMUObserver::new(
                    parser.clone(),
                    model,
                    printer.clone(),
                    Arc::new(LoggedPasser(log.clone())),
                )
                .unwrap();
                // what is queued so far is logged before the signal, so the log has both in the
                // order they happened (the queue is read only after each operation otherwise)
                fn drain(printer: &Printer, log: &Log) {
                    while let Some(item) = printer.queue.get(0.0) {
                        if let LoopObject::Event(event) = item {
                            let payload = event.to_payload();
                            push(
                                log,
                                json!([
                                    "event",
                                    payload["event"],
                                    payload["source"],
                                    payload["data"]
                                ]),
                            );
                        }
                    }
                }
                let l = log.clone();
                let p = printer.clone();
                let changed: Arc<Receiver<()>> = Arc::new(move |_: &()| {
                    drain(&p, &l);
                    push(&l, json!(["error_changed"]))
                });
                module.error_changed_signal.connect(&changed, false);
                let events = || drain(&printer, &log);
                let state = || json!({"current_error_code": module.data.lock().unwrap().current_error_code});
                events();
                steps.push(json!([null, take(), state()]));
                for op in case["ops"].as_array().unwrap() {
                    match op[0].as_str().unwrap() {
                        "line" => parser.line(op[1].as_str().unwrap(), op[2].as_str().unwrap()),
                        other => panic!("unknown operation {other}"),
                    }
                    events();
                    steps.push(json!([null, take(), state()]));
                }
            }
            _ => {
                let printer = Arc::new(WorldPrinter {
                    log: log.clone(),
                    initialised: AtomicBool::new(flag("initialised")),
                    qsize: AtomicUsize::new(world["qsize"].as_u64().unwrap() as usize),
                    mmu_enabled: AtomicBool::new(flag("mmu_enabled")),
                });
                let settings = Arc::new(WorldSettings {
                    use_connect: AtomicBool::new(flag("use_connect")),
                    wizard_needed: AtomicBool::new(flag("wizard_needed")),
                });
                let mut model = Model::new();
                model.state_manager = Some(Arc::new(Mutex::new(StateManagerData {
                    base_state: State::Idle,
                    printing_state: None,
                    override_state: None,
                    last_state: State::Idle,
                    current_state: State::Idle,
                    state_history: Default::default(),
                    awaiting_error_reason: false,
                })));
                let model = Arc::new(Mutex::new(model));
                let module = TelemetryPasser::new(model.clone(), printer.clone(), settings.clone());
                let state = || {
                    let mut filters: Vec<&str> =
                        module.active_filters().iter().map(modifier).collect();
                    filters.sort();
                    json!({
                        "last_sent": module.last_sent(), "to_send": module.to_send(),
                        "active_filters": filters,
                        "latest_full": module.latest_full().dict(true),
                        "latest": model.lock().unwrap().latest_telemetry.dict(true),
                        "telemetry_interval": module.telemetry_interval(),
                        "sleeping": module.sleeping(),
                    })
                };
                steps.push(json!([null, take(), state()]));
                for op in case["ops"].as_array().unwrap() {
                    let result: Result<(), PyErr> = match op[0].as_str().unwrap() {
                        "world" => {
                            let value = &op[2];
                            match op[1].as_str().unwrap() {
                                "use_connect" => settings
                                    .use_connect
                                    .store(value.as_bool().unwrap(), Ordering::SeqCst),
                                "wizard_needed" => settings
                                    .wizard_needed
                                    .store(value.as_bool().unwrap(), Ordering::SeqCst),
                                "initialised" => printer
                                    .initialised
                                    .store(value.as_bool().unwrap(), Ordering::SeqCst),
                                "qsize" => printer
                                    .qsize
                                    .store(value.as_u64().unwrap() as usize, Ordering::SeqCst),
                                "mmu_enabled" => printer
                                    .mmu_enabled
                                    .store(value.as_bool().unwrap(), Ordering::SeqCst),
                                other => panic!("world {other}"),
                            }
                            Ok(())
                        }
                        "current_state" => {
                            model
                                .lock()
                                .unwrap()
                                .state_manager
                                .as_ref()
                                .unwrap()
                                .lock()
                                .unwrap()
                                .current_state = op[1].as_str().unwrap().parse().unwrap();
                            Ok(())
                        }
                        "set_telemetry" => {
                            module.set_telemetry(&Telemetry::from_tree(op[1].as_object().unwrap()))
                        }
                        "reset_value" => {
                            let path: Vec<String> = op[1]
                                .as_array()
                                .unwrap()
                                .iter()
                                .map(|p| p.as_str().unwrap().to_owned())
                                .collect();
                            module.reset_value(&path)
                        }
                        "update" => module.update(),
                        "state_changed" => module.state_changed(),
                        "pass_telemetry" => {
                            module.pass_telemetry();
                            Ok(())
                        }
                        "activity_observed" => {
                            module.activity_observed();
                            Ok(())
                        }
                        "wipe_telemetry" => {
                            module.wipe_telemetry();
                            Ok(())
                        }
                        "resend_latest_telemetry" => {
                            module.resend_latest_telemetry();
                            Ok(())
                        }
                        other => panic!("unknown operation {other}"),
                    };
                    let result = match result {
                        Ok(()) => Value::Null,
                        Err(e) => error(&e),
                    };
                    steps.push(json!([result, take(), state()]));
                }
            }
        }
        steps
    }

    /// The cases: PrusaLink's own tests (`test_special_commands.py`, `test_mmu_observer.py`,
    /// `test_telemetry_passer.py`) as operations, with the printer lines of
    /// `test_regular_expressions.py`.
    fn cases() -> Vec<Value> {
        let opened = |path: &str| format!("File opened: {path} Size: 5");
        let passer = json!({"use_connect": true, "wizard_needed": false, "initialised": true,
            "qsize": 0, "mmu_enabled": true});
        vec![
            // the special menu: setready.g run, timed out, other files passed through
            json!({"module": "special", "world": {}, "ops": [
                ["line", "OPEN_RESULT_REGEX", opened("/menu/setready.g")],
                ["menu_found", "menu"],
                ["line", "OPEN_RESULT_REGEX", opened("/menu/setready.g")],
                ["line", "START_PRINT_REGEX", "echo:enqueing \"M24\""],
                ["line", "PRINT_DONE_REGEX", "Done printing file"],
                ["line", "OPEN_RESULT_REGEX", opened("/menu/setready.g")], ["expire"],
                ["line", "START_PRINT_REGEX", "echo:enqueing \"M24\""],
                ["line", "PRINT_DONE_REGEX", "Done printing file"],
                ["line", "OPEN_RESULT_REGEX", opened("/other/setready.g")],
                ["line", "OPEN_RESULT_REGEX", opened("setready.g")],
                ["line", "OPEN_RESULT_REGEX", opened("A~1.GCO")],
                ["line", "OPEN_RESULT_REGEX", "open failed, File: a.gco."],
                ["line", "OPEN_RESULT_REGEX", opened("/MENU/SETREADY.G")],
                ["expire"], ["line", "PRINT_DONE_REGEX", "Done printing file"],
                ["menu_gone"], ["line", "OPEN_RESULT_REGEX", opened("/menu/setready.g")]]}),
            json!({"module": "special", "world": {"fail": true}, "ops": [
                ["menu_found", "menu"], ["line", "OPEN_RESULT_REGEX", opened("/menu/setready.g")],
                ["line", "PRINT_DONE_REGEX", "Done printing file"]]}),
            // the MMU: progress, the active slot, Q0 and its answers, an error reported once
            json!({"module": "mmu", "world": {}, "ops": [
                ["line", "MMU_PROGRESS_REGEX", "echo:MMU2:Engaging idler"],
                ["line", "MMU_SLOT_REGEX", "echo:MMU2:MMU2tool=3"],
                ["line", "MMU_SLOT_REGEX", "echo:MMU2:MMU2tool=99"],
                ["line", "MMU_Q0_RESPONSE_REGEX", "echo:MMU2:<T1 P1b*cd."],
                ["line", "MMU_Q0_REGEX", "echo:MMU2:>Q0*cd."],
                ["line", "MMU_Q0_RESPONSE_REGEX", "echo:MMU2:<T1 P1b*cd."],
                ["line", "MMU_Q0_REGEX", "echo:MMU2:>Q0*cd."],
                ["line", "MMU_Q0_RESPONSE_REGEX", "echo:MMU2:<T1 F0*cd."],
                ["line", "MMU_Q0_REGEX", "echo:MMU2:>Q0*cd."],
                ["line", "MMU_Q0_RESPONSE_REGEX", "echo:MMU2:<T1 E8001*cd."],
                ["line", "MMU_Q0_REGEX", "echo:MMU2:>Q0*cd."],
                ["line", "MMU_Q0_RESPONSE_REGEX", "echo:MMU2:<T1 E8001*cd."],
                ["line", "MMU_Q0_REGEX", "echo:MMU2:>Q0*cd."],
                ["line", "MMU_Q0_RESPONSE_REGEX", "echo:MMU2:<T1 F0*cd."]]}),
            // the passer: filters by state and MMU, jitter, what is sent once, the checks
            json!({"module": "passer", "world": passer, "ops": [
                ["state_changed"],
                ["set_telemetry", {"temp_nozzle": 200.0, "target_nozzle": 210.0,
                    "axis_z": 1.0, "time_printing": 5, "speed": 100}],
                ["pass_telemetry"], ["set_telemetry", {"temp_nozzle": 200.1}],
                ["set_telemetry", {"temp_nozzle": 201.0, "axis_x": 10.0}], ["pass_telemetry"],
                ["current_state", "PRINTING"], ["state_changed"],
                ["set_telemetry", {"axis_x": 11.0, "time_printing": 6, "progress": 1}],
                ["update"], ["current_state", "PAUSED"], ["state_changed"], ["update"],
                ["reset_value", ["axis_x"]], ["wipe_telemetry"], ["resend_latest_telemetry"],
                ["set_telemetry", {"axis_z": 2.0}], ["activity_observed"], ["pass_telemetry"]]}),
            json!({"module": "passer", "world": passer, "ops": [
                ["set_telemetry", {"slot": {"active": 1, "slots": {"1": {"temp": 30.0,
                    "material": "PLA"}}}}],
                ["world", "mmu_enabled", false], ["state_changed"], ["pass_telemetry"],
                ["set_telemetry", {"slot": {"active": 2, "slots": {"1": {"temp": 30.1}}}}],
                ["world", "mmu_enabled", true], ["state_changed"], ["pass_telemetry"],
                ["set_telemetry", {"slot": {"slots": {"1": {"temp": 35.0}}}}], ["pass_telemetry"],
                ["reset_value", ["slot", "1", "temp"]], ["resend_latest_telemetry"]]}),
            json!({"module": "passer", "world": passer, "ops": [
                ["set_telemetry", {"temp_bed": 60.0}], ["world", "use_connect", false],
                ["pass_telemetry"], ["world", "use_connect", true],
                ["world", "initialised", false], ["pass_telemetry"],
                ["world", "initialised", true], ["world", "wizard_needed", true],
                ["pass_telemetry"], ["world", "wizard_needed", false], ["world", "qsize", 4],
                ["pass_telemetry"], ["world", "qsize", 3], ["pass_telemetry"]]}),
        ]
    }

    #[test]
    fn identical_to_prusalink() {
        let cases = cases();
        let Some(theirs) = python::run(include_str!("../driver_f2.py"), &json!({ "cases": cases }))
        else {
            return;
        };
        for (number, (case, their)) in cases.iter().zip(theirs.as_array().unwrap()).enumerate() {
            let ours = run_case(case);
            let their = their.as_array().unwrap();
            assert_eq!(their.len(), ours.len(), "case {number}");
            for (step, (t, o)) in their.iter().zip(&ours).enumerate() {
                let op = if step == 0 {
                    json!("__init__")
                } else {
                    case["ops"][step - 1].clone()
                };
                assert_eq!(floats(t), floats(o), "case {number} step {step}: {op}");
            }
        }
    }

    /// Numbers as floats on both sides: Python's `100` and our `100.0` are the same value.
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
