//! PrusaLink's `tests/test_auto_telemetry.py` (`171148ce`), test by test. The passer records each
//! `set_telemetry`; the queue records what is enqueued and confirms it, where the source patches
//! `enqueue_instruction` and `wait_for_instruction`.

use fancy_regex::Regex;

use super::*;
use crate::ports::prusalink::instruction::Instruction;
use crate::ports::prusalink::serial_parser::{RegexPairing, re_match};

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
struct Queue {
    sent: Mutex<Vec<(String, bool)>>,
}

impl SerialQueue for Queue {
    fn enqueue_one(&self, instruction: Arc<Instruction>, to_front: bool) {
        self.sent
            .lock()
            .unwrap()
            .push((instruction.message(), to_front));
        // what the real queue does before the printer's answer arrives
        instruction.sent();
        instruction.confirm(true);
    }
    fn enqueue_list(&self, instruction_list: Vec<Arc<Instruction>>, to_front: bool) {
        for instruction in instruction_list {
            self.enqueue_one(instruction, to_front);
        }
    }
}

#[derive(Default)]
struct FakeParser {
    added: Mutex<Vec<String>>,
}

impl Parser for FakeParser {
    fn add_decoupled_handler(&self, regexp: &Regex, _: &Handler) -> Result<(), PyErr> {
        self.added.lock().unwrap().push(regexp.as_str().to_owned());
        Ok(())
    }
    fn remove_handler(&self, _: &Regex, _: &Handler) -> Result<(), PyErr> {
        Ok(())
    }
}

struct Fixture {
    auto: Arc<AutoTelemetry>,
    passer: Arc<Passer>,
    queue: Arc<Queue>,
}

/// The `telemetry` fixture (`:23-27`)
fn telemetry() -> Fixture {
    let passer = Arc::new(Passer::default());
    let queue = Arc::new(Queue::default());
    let auto = AutoTelemetry::new(
        &FakeParser::default(),
        queue.clone(),
        Arc::new(Mutex::new(Model::new())),
        passer.clone(),
    )
    .unwrap();
    Fixture {
        auto,
        passer,
        queue,
    }
}

impl Fixture {
    /// `written(auto)` (`:30-32`): The telemetry given to the passer
    fn written(&self) -> Telemetry {
        self.passer.sent.lock().unwrap().last().unwrap().clone()
    }
}

/// `regex.match(line)` (or `search` with `search`) as a handler's call.
fn fired(regex: &Regex, line: &str, search: bool) -> Fired {
    let r#match = if search {
        regex
            .captures(line)
            .unwrap()
            .map(|c| Arc::new(Match::new(regex, &c)))
    } else {
        re_match(regex, line).map(|c| Arc::new(Match::new(regex, &c)))
    };
    assert!(r#match.is_some(), "{line:?}");
    Fired {
        sender: Arc::new(RegexPairing::new(regex.clone(), 0.0)),
        r#match,
    }
}

/// Every kind of the report is listened to (`:35-45`)
#[test]
fn test_handlers_registered() {
    let parser = FakeParser::default();
    AutoTelemetry::new(
        &parser,
        Arc::new(Queue::default()),
        Arc::new(Mutex::new(Model::new())),
        Arc::new(Passer::default()),
    )
    .unwrap();
    assert_eq!(
        *parser.added.lock().unwrap(),
        [
            &*TEMPERATURE_REGEX,
            &*HEATING_REGEX,
            &*HEATING_HOTEND_REGEX,
            &*POSITION_REGEX,
            &*FAN_REGEX
        ]
        .iter()
        .map(|r| r.as_str().to_owned())
        .collect::<Vec<_>>()
    );
}

/// Temperatures with their targets (`:48-57`)
#[test]
fn test_full_temperatures() {
    let f = telemetry();
    f.auto
        .temps_recorded(&fired(
            &TEMPERATURE_REGEX,
            "T:215.0 /216.0 B:60.0 /61.0 T0:215.0 /216.0 @:30 B@:40",
            false,
        ))
        .unwrap();
    let written = f.written();
    assert_eq!(
        (written.temp_nozzle, written.temp_bed),
        (Some(215.0), Some(60.0))
    );
    assert_eq!(
        (written.target_nozzle, written.target_bed),
        (Some(216.0), Some(61.0))
    );
    assert!(f.auto.last_seen_temps() > 0.0);
}

/// The heating report has no targets (`:60-65`)
#[test]
fn test_heating_temperatures() {
    let f = telemetry();
    f.auto
        .temps_recorded(&fired(&HEATING_REGEX, "T:200.5 E:0 B:55.2", false))
        .unwrap();
    assert_eq!(f.written().temp_bed, Some(55.2));
    assert_eq!(f.written().target_nozzle, None);
}

/// Only the nozzle temperature is known (`:68-73`)
#[test]
fn test_hotend_only_temperatures() {
    let f = telemetry();
    f.auto
        .temps_recorded(&fired(&HEATING_HOTEND_REGEX, "T:200.5 E:? W:?", false))
        .unwrap();
    assert_eq!(f.written().temp_nozzle, Some(200.5));
    assert_eq!(f.written().temp_bed, None);
}

/// Positions of the axes (`:76-83`)
#[test]
fn test_positions() {
    let f = telemetry();
    f.auto
        .positions_recorded(&fired(
            &POSITION_REGEX,
            "X:1.00 Y:2.00 Z:3.00 E:0.00 Count X: 1.00 Y:2.00 Z:3.00 E:0.00",
            false,
        ))
        .unwrap();
    let written = f.written();
    assert_eq!(
        (written.axis_x, written.axis_y, written.axis_z),
        (Some(1.0), Some(2.0), Some(3.0))
    );
    assert!(f.auto.last_seen_positions() > 0.0);
}

/// Speeds and the power of the fans (`:86-94`)
#[test]
fn test_fans() {
    let f = telemetry();
    f.auto
        .fans_recorded(&fired(
            &FAN_REGEX,
            "E0:4000 RPM PRN1:3000 RPM E0@:255 PRN1@:128",
            true,
        ))
        .unwrap();
    let sent = f.written();
    assert_eq!(
        (sent.fan_extruder, sent.fan_hotend, sent.fan_print),
        (Some(4000), Some(4000), Some(3000))
    );
    assert_eq!(
        (sent.target_fan_hotend, sent.target_fan_print),
        (Some(255), Some(128))
    );
    assert!(f.auto.last_seen_fans() > 0.0);
}

/// Recent reports mean nothing to do (`:97-102`)
#[test]
fn test_update_when_reporting_works() {
    let f = telemetry();
    f.auto.reset_last_seen();
    let turned_on = Mutex::new(0);
    f.auto
        .update_reporting_with(&|| {
            *turned_on.lock().unwrap() += 1;
            Ok(())
        })
        .unwrap();
    assert_eq!(*turned_on.lock().unwrap(), 0);
}

/// One missing kind of report turns the reporting on (`:105-111`)
#[test]
fn test_update_when_one_report_is_missing() {
    let f = telemetry();
    f.auto.reset_last_seen();
    f.auto
        .set_last_seen_fans(time() - REPORTING_TIMEOUT as f64 - 1.0);
    let turned_on = Mutex::new(0);
    f.auto
        .update_reporting_with(&|| {
            *turned_on.lock().unwrap() += 1;
            Ok(())
        })
        .unwrap();
    assert_eq!(*turned_on.lock().unwrap(), 1);
}

/// The M155 instruction is sent and the timers restart (`:114-121`)
#[test]
fn test_turn_reporting_on() {
    let f = telemetry();
    f.auto.turn_reporting_on().unwrap();
    assert_eq!(
        *f.queue.sent.lock().unwrap(),
        vec![("M155 S2 C7".to_owned(), false)]
    );
    assert!(f.auto.last_seen_temps() > 0.0);
}

/// The reporting is switched off on the way out (`:124-131`)
#[test]
fn test_proper_stop() {
    let f = telemetry();
    f.auto.proper_stop().unwrap();
    assert_eq!(
        *f.queue.sent.lock().unwrap(),
        vec![("M155 S0 C0".to_owned(), false)]
    );
    assert!(f.auto.updatable.quit_evt.is_set());
}
