//! Tests of `comm.rs`, the port of OctoPrint 1.11.8 `src/octoprint/util/comm.py` (parts at 2.0.2 `plugins/serial_connector/serial_comm.py`, as each names).
//! `tests/` of OctoPrint 1.11.8 has no test of `_monitor` (`tests/util/test_comm.py` tests
//! `_handle_errors` and the module-level parsers, which are ported above). All tests here are
//! OURS: `_monitor` reaches a stub (`_open_serial`, `_perform_detection_step`) before it reads
//! a single line, so it cannot be driven by a fake transport yet; the pieces are tested.
use super::*;

#[test]
fn ours_monitor_with_port_and_baudrate_opens_the_serial_port() {
    // a port that does not exist: `_open_serial` fails (the default factory returns `None`),
    // `_monitor` returns with the state of the opening still set
    let c = MachineCom::new(
        Value::Null,
        Some("/dev/maker-connect-test-does-not-exist".to_string()),
        Some(115200),
        None,
    );
    c._monitor();
    assert_eq!(c.get_state(), MachineCom::STATE_OPEN_SERIAL);
    assert!(c._serial.get().is_none());
}

#[test]
fn ours_py_try_catches_exceptions_but_not_stubs() {
    assert_eq!(py_try(|| 1), Ok(1));
    assert_eq!(
        py_try(|| -> i32 { panic!("TypeError: boom") }),
        Err("TypeError: boom".to_string())
    );
    let r = std::panic::catch_unwind(|| py_try(|| -> i32 { unimplemented!("comm.py:1, test") }));
    assert!(r.is_err());
}

#[test]
fn ours_re_match_is_anchored_at_the_start() {
    let m = re_match(&regex_repetierTempExtr, "TargetExtr1:200.5").unwrap();
    assert_eq!(m.get(1).unwrap().as_str(), "1");
    assert_eq!(m.get(2).unwrap().as_str(), "200.5");
    assert!(re_match(&regex_repetierTempExtr, " TargetExtr1:200.5").is_none());
    assert!(re_match(&regex_repetierTempBed, "TargetBed:60").is_some());
    assert!(re_search(&regex_repetierTempBed, "x TargetBed:60"));
}

#[test]
fn ours_filter_non_ascii_and_utf8() {
    assert!(!filter_non_ascii("abc.gco"));
    assert!(filter_non_ascii("äbc.gco"));
    assert!(!filter_non_utf8("äbc.gco"));
}

#[test]
fn ours_settings_to_controls_and_triggers() {
    let controls = serde_json::json!([
        {"name": "g", "children": [{"key": "k1", "regex": "a(b)", "template": "t", "template_key": "x"}]}
    ]);
    let c = feedback_controls_from_value(&Some(controls));
    assert_eq!(c.len(), 1);
    let child = &c[0].children.as_ref().unwrap()[0];
    assert_eq!(child.key.as_deref(), Some("k1"));
    assert_eq!(child.regex, Some(PyText::Str("a(b)".to_string())));
    assert!(feedback_controls_from_value(&None).is_empty());

    let t = pause_triggers_from_value(&Some(
        serde_json::json!([{"regex": "pause", "type": "enable"}]),
    ));
    assert_eq!(t[0]["regex"], "pause");
    assert!(pause_triggers_from_value(&None).is_empty());
}

#[test]
fn ours_position_record_valid_is_set_never_copied() {
    let mut a = PositionRecord::new(&[]);
    assert_eq!(a.valid, None);
    a.valid = Some(true);
    let mut b = PositionRecord::new(&[]);
    b.copy_from(&a);
    assert_eq!(b.valid, None);
}

#[test]
fn ours_sd_file_information_size() {
    let f = PrintingSdFileInformation::new("a.gco", Some(0), None);
    let f: &dyn PrintingFileInformation = &f;
    assert_eq!(f.size(), Some(0));
    f.set_size(Some(5));
    assert_eq!(f.size(), Some(5));
}
