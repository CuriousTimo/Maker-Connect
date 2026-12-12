//! Tests of `comm.rs`, the port of OctoPrint 2.0.2 `src/octoprint/plugins/serial_connector/serial_comm.py`.
//! Ports of `tests/plugins/serial_connector/test_serial_comm_helpers.py` (`TestSerialCommHelpers`) for the functions above.
//! Each `@data` table is one test looping over the same cases.
use super::*;

fn s(x: &str) -> String {
    x.to_string()
}

fn offs(items: &[(&str, f64)]) -> TemperatureOffsets {
    items.iter().map(|(k, v)| (k.to_string(), *v)).collect()
}

#[test]
fn test_strip_comment() {
    let cases = [
        ("M117 Test", "M117 Test"),
        ("M117 Test ; foo", "M117 Test "),
        ("M117 Test \\; foo", "M117 Test \\; foo"),
        ("M117 Test \\\\; foo", "M117 Test \\\\"),
        ("M117 Test \\\\\\; foo", "M117 Test \\\\\\; foo"),
        ("; foo", ""),
    ];
    for (input, expected) in cases {
        assert_eq!(expected, strip_comment(input), "{input:?}");
    }
}

#[test]
fn test_process_gcode_line() {
    let empty = offs(&[]);
    let cases: [(&str, Option<&TemperatureOffsets>, Option<i64>, Option<&str>); 4] = [
        ("M117 Test", None, None, Some("M117 Test")),
        ("", None, None, None),
        ("  \t \r    \n", None, None, None),
        ("M117 Test", Some(&empty), Some(0), Some("M117 Test")),
    ];
    for (input, offsets, current_tool, expected) in cases {
        assert_eq!(
            expected.map(s),
            process_gcode_line(input, offsets, current_tool),
            "{input:?}"
        );
    }
}

#[test]
fn test_apply_temperature_offsets() {
    let t = offs(&[("tool0", 10.0), ("tool1", 20.0), ("bed", 30.0)]);
    let tc = offs(&[
        ("tool0", 10.0),
        ("tool1", 20.0),
        ("bed", 30.0),
        ("chamber", 40.0),
    ]);
    let empty = offs(&[]);
    let t0 = offs(&[("tool0", 0.0)]);
    let t20 = offs(&[("tool0", 20.0)]);
    let cases: Vec<(&str, Option<&TemperatureOffsets>, Option<i64>, Option<f64>)> = vec![
        ("M104 S200", None, None, None),
        ("M117 Test", Some(&empty), None, None),
        ("M104 T0", Some(&empty), None, None),
        ("M104 S220", Some(&t), Some(0), Some(230.0)),
        ("M104 T1 S220", Some(&t), Some(0), Some(240.0)),
        ("M104 S220", Some(&t), Some(1), Some(240.0)),
        ("M140 S100", Some(&t), Some(1), Some(130.0)),
        ("M190 S100", Some(&t), Some(1), Some(130.0)),
        ("M109 S220", Some(&t), Some(0), Some(230.0)),
        ("M141 S100", Some(&tc), Some(0), Some(140.0)),
        ("M191 S100", Some(&tc), Some(0), Some(140.0)),
        ("M109 S220", Some(&empty), Some(0), None),
        ("M104 S220", Some(&t0), Some(0), None),
        ("M104 S220", Some(&t20), None, None),
        ("M104 S0", Some(&t20), Some(0), None),
        ("M140 S100", Some(&empty), Some(0), None),
        ("M141 S100", Some(&empty), Some(0), None),
    ];
    let search = Regex::new(r"S(\d+(\.\d+)?)").unwrap();
    for (input, offsets, current_tool, expected) in cases {
        let actual = apply_temperature_offsets(input, offsets, current_tool);

        match expected {
            None => assert_eq!(input, actual, "{input:?}"),
            Some(expected) => {
                let m = search
                    .captures(&actual)
                    .unwrap()
                    .expect("No temperature found");
                let g1 = m.get(1).unwrap();
                let temperature: f64 = g1.as_str().parse().unwrap();
                assert_eq!(expected, temperature, "{input:?}");
                assert_eq!(
                    input.get(..g1.start()).unwrap_or(input),
                    &actual[..g1.start()]
                );
                // (Python slicing past the end gives "")
                assert_eq!(input.get(g1.end()..).unwrap_or(""), &actual[g1.end()..]);
            }
        }
    }
}

// Not in the Python tests: the case of a repeated group (`S220 T1`), where Python keeps
// the value of `temperature` from an earlier iteration.
#[test]
fn apply_temperature_offsets_repeated_group_keeps_earlier_value() {
    let t = offs(&[("tool0", 10.0), ("tool1", 20.0)]);
    assert_eq!(
        "M104 S240.000000 T1",
        apply_temperature_offsets("M104 S220 T1", Some(&t), Some(0))
    );
}

fn trigger(items: &[(&str, &str)]) -> BTreeMap<String, String> {
    items
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[test]
fn test_convert_pause_triggers() {
    let configured_triggers = vec![
        trigger(&[("regex", "pause1"), ("type", "enable")]),
        trigger(&[("regex", "pause2"), ("type", "enable")]),
        trigger(&[("regex", "resume"), ("type", "disable")]),
        trigger(&[("regex", "toggle"), ("type", "toggle")]),
        trigger(&[("type", "enable")]),
        trigger(&[("regex", "regex")]),
        trigger(&[("regex", "regex"), ("type", "unknown")]),
    ];

    let trigger_matchers = convert_pause_triggers(&configured_triggers).unwrap();

    assert!(trigger_matchers.contains_key("enable"));
    assert_eq!("(pause1)|(pause2)", trigger_matchers["enable"].as_str());

    assert!(trigger_matchers.contains_key("disable"));
    assert_eq!("(resume)", trigger_matchers["disable"].as_str());

    assert!(trigger_matchers.contains_key("toggle"));
    assert_eq!("(toggle)", trigger_matchers["toggle"].as_str());

    assert!(!trigger_matchers.contains_key("unknown"));
}

/// `hashlib.md5(input).hexdigest()`, for the test below (the `md-5` crate).
fn md5sum(input: &[u8]) -> String {
    use md5::{Digest, Md5};
    Md5::digest(input)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[test]
fn md5sum_known_vectors() {
    assert_eq!("d41d8cd98f00b204e9800998ecf8427e", md5sum(b""));
    assert_eq!("900150983cd24fb0d6963f7d28e17f72", md5sum(b"abc"));
}

#[test]
fn test_convert_feedback_controls() {
    // rb'' doesn't exist in Python2
    let temp_regex: &[u8] = br"T:((\d*\.)\d+)";
    let temp_template: &[u8] = b"Temp: {}";
    let temp2_template: &[u8] = b"Temperature: {}";
    let temp_key = md5sum(temp_regex);
    let temp_template_key = md5sum(temp_template);
    let temp2_template_key = md5sum(temp2_template);

    let x_regex: &[u8] = br"X:(?P<x>\d+)";
    let x_template: &[u8] = b"X: {x}";
    let x_key = md5sum(x_regex);
    let x_template_key = md5sum(x_template);

    let bytes = |b: &[u8]| Some(PyText::Bytes(b.to_vec()));

    let configured_controls = vec![
        FeedbackControl {
            key: Some(temp_key.clone()),
            regex: bytes(temp_regex),
            template: bytes(temp_template),
            template_key: Some(temp_template_key.clone()),
            children: None,
        },
        // {"command": "M117 Hello World", "name": "Test"}
        FeedbackControl::default(),
        FeedbackControl {
            children: Some(vec![
                FeedbackControl {
                    key: Some(x_key.clone()),
                    regex: bytes(x_regex),
                    template: bytes(x_template),
                    template_key: Some(x_template_key.clone()),
                    children: None,
                },
                FeedbackControl {
                    key: Some(temp_key.clone()),
                    regex: bytes(temp_regex),
                    template: bytes(temp2_template),
                    template_key: Some(temp2_template_key.clone()),
                    children: None,
                },
            ]),
            ..Default::default()
        },
    ];

    let (controls, matcher) = convert_feedback_controls(&configured_controls).unwrap();
    let matcher = matcher.unwrap();

    assert_eq!(2, controls.len());

    // temp_regex is used twice, so we should have two templates for it
    assert!(controls.contains_key(&temp_key));
    let temp = controls.get(&temp_key).unwrap();

    assert!(temp.matcher.is_some());
    assert_eq!(
        temp_regex,
        temp.matcher.as_ref().unwrap().as_str().as_bytes()
    );
    assert_eq!(Some(PyText::Bytes(temp_regex.to_vec())), temp.pattern);

    assert_eq!(2, temp.templates.len());
    assert!(temp.templates.contains_key(&temp_template_key));
    assert_eq!(
        PyText::Bytes(temp_template.to_vec()),
        *temp.templates.get(&temp_template_key).unwrap()
    );
    assert!(temp.templates.contains_key(&temp2_template_key));
    assert_eq!(
        PyText::Bytes(temp2_template.to_vec()),
        *temp.templates.get(&temp2_template_key).unwrap()
    );

    // x_regex is used once, so we should have only one template for it
    assert!(controls.contains_key(&x_key));
    let x = controls.get(&x_key).unwrap();

    assert!(x.matcher.is_some());
    assert_eq!(x_regex, x.matcher.as_ref().unwrap().as_str().as_bytes());
    assert_eq!(Some(PyText::Bytes(x_regex.to_vec())), x.pattern);

    assert_eq!(1, x.templates.len());
    assert!(x.templates.contains_key(&x_template_key));
    assert_eq!(
        PyText::Bytes(x_template.to_vec()),
        *x.templates.get(&x_template_key).unwrap()
    );

    // f"(?P<group{temp_key}>{temp_regex})|(?P<group{x_key}>{x_regex})": in Python an
    // f-string puts the repr of a bytes object into the text, spelled out here.
    assert_eq!(
        format!(r"(?P<group{temp_key}>b'T:((\\d*\\.)\\d+)')|(?P<group{x_key}>b'X:(?P<x>\\d+)')"),
        matcher.as_str()
    );
}

#[test]
fn test_parameter_regexes() {
    let cases: [(&str, &str, bool, Option<&str>); 10] = [
        ("G4 P2.0", "floatP", true, Some("2.0")),
        ("M109 S220.0", "floatS", true, Some("220.0")),
        ("G1 X10.0 Y10.0 Z0.2", "floatZ", true, Some("0.2")),
        ("G1X10.0Y10.0Z0.2", "floatZ", true, Some("0.2")),
        ("g1x10.0y10.0z0.2", "floatZ", true, Some("0.2")),
        ("M110 N0", "intN", true, Some("0")),
        ("M104 S220.0 T1", "intT", true, Some("1")),
        ("M104 T1 S220.0", "intT", true, Some("1")),
        ("N100 M110", "intN", true, Some("100")),
        ("NP100", "floatP", false, None),
    ];
    for (line, parameter, should_match, expected_value) in cases {
        let regex = &regexes_parameters[parameter];
        let m = regex.captures(line).unwrap();

        if should_match {
            let m = m.unwrap_or_else(|| panic!("no match for {line:?}"));
            assert_eq!(
                expected_value,
                Some(m.name("value").unwrap().as_str()),
                "{line:?}"
            );
        } else {
            assert!(m.is_none(), "{line:?}");
        }
    }
}

#[test]
fn test_gcode_command_for_cmd() {
    let cases: [(Option<&str>, Option<&str>); 8] = [
        (Some("G0 X0"), Some("G0")),
        (Some("G28 X0 Y0"), Some("G28")),
        (Some("M109 S220.0 T1"), Some("M109")),
        (Some("M117 Hello World"), Some("M117")),
        (Some("T0"), Some("T")),
        (Some("T3"), Some("T")),
        (None, None),
        (Some("No match"), None),
    ];
    for (cmd, expected) in cases {
        assert_eq!(expected.map(s), gcode_command_for_cmd(cmd), "{cmd:?}");
    }
}

#[test]
fn test_gcode_and_subcode_for_cmd() {
    let cases: [(Option<&str>, Option<&str>, Option<&str>); 9] = [
        (Some("G0 X0"), Some("G0"), None),
        (Some("M105"), Some("M105"), None),
        (Some("T2"), Some("T"), None),
        (Some("M80.1"), Some("M80"), Some("1")),
        (Some("G28.2"), Some("G28"), Some("2")),
        (Some("T0.3"), Some("T"), None),
        (Some("M80.nosubcode"), Some("M80"), None),
        (None, None, None),
        (Some("No match"), None, None),
    ];
    for (cmd, expected_gcode, expected_subcode) in cases {
        let (actual_gcode, actual_subcode) = gcode_and_subcode_for_cmd(cmd);
        assert_eq!(expected_gcode.map(s), actual_gcode, "{cmd:?}");
        assert_eq!(expected_subcode.map(s), actual_subcode, "{cmd:?}");
    }
}

fn temps(items: &[(&str, f64, Option<f64>)]) -> Temperatures {
    items
        .iter()
        .map(|(k, a, t)| (k.to_string(), (*a, *t)))
        .collect()
}

#[test]
fn test_process_temperature_line() {
    let cases: Vec<(&str, i64, Temperatures, i64)> = vec![
        (
            "T:23.0 B:60.0",
            0,
            temps(&[("T0", 23.0, None), ("B", 60.0, None)]),
            0,
        ),
        (
            "T:23.0 B:60.0",
            1,
            temps(&[("T1", 23.0, None), ("B", 60.0, None)]),
            1,
        ),
        (
            "T:23.0/220.0 B:60.0/70.0",
            0,
            temps(&[("T0", 23.0, Some(220.0)), ("B", 60.0, Some(70.0))]),
            0,
        ),
        (
            "ok T:23.0/220.0 T0:23.0/220.0 T1:50.2/210.0 T2:39.4/220.0 B:60.0",
            0,
            temps(&[
                ("T0", 23.0, Some(220.0)),
                ("T1", 50.2, Some(210.0)),
                ("T2", 39.4, Some(220.0)),
                ("B", 60.0, None),
            ]),
            2,
        ),
        (
            "ok T:50.2/210.0 T0:23.0/220.0 T1:50.2/210.0 T2:39.4/220.0 B:60.0",
            1,
            temps(&[
                ("T0", 23.0, Some(220.0)),
                ("T1", 50.2, Some(210.0)),
                ("T2", 39.4, Some(220.0)),
                ("B", 60.0, None),
            ]),
            2,
        ),
        (
            "ok T:-55.7/0 T0:-55.7/0 T1:150.0/210.0",
            0,
            temps(&[("T0", -55.7, Some(0.0)), ("T1", 150.0, Some(210.0))]),
            1,
        ),
        (
            "ok T:150.0/210.0 T0:-55.7/0 T1:150.0/210.0",
            1,
            temps(&[("T0", -55.7, Some(0.0)), ("T1", 150.0, Some(210.0))]),
            1,
        ),
        (
            "T:210.04 /210.00 B:52.00 /52.00 @:85 B@:31pS_XYZ:5",
            0,
            temps(&[("T0", 210.04, Some(210.0)), ("B", 52.00, Some(52.0))]),
            0,
        ),
        (
            "T:210.04 /210.00 B:52.00 /52.00 @:85 31pS_XYZ:5",
            0,
            temps(&[
                ("T0", 210.04, Some(210.0)),
                ("B", 52.00, Some(52.0)),
                ("31pS_XYZ", 5.0, None),
            ]),
            0,
        ),
        (
            "T:210.04 /210.00 B:52.00 /52.00 @:85 F0:255.0 /255.0",
            0,
            temps(&[
                ("T0", 210.04, Some(210.0)),
                ("B", 52.00, Some(52.0)),
                ("F0", 255.0, Some(255.0)),
            ]),
            0,
        ),
        (
            "T:210.04 /210.00 @B:52.00 /52.00",
            0,
            temps(&[("T0", 210.04, Some(210.0))]),
            0,
        ),
        (
            "T:210.04 /210.00 @B:52.00 /52.00 TXYZ:2",
            0,
            temps(&[("T0", 210.04, Some(210.0)), ("TXYZ", 2.0, None)]),
            0,
        ),
        (
            // Only first occurrence of a sensor should be used, second B gets ignored
            "T:210.04 /210.00 B:52.00 /52.00 @:85 B:1234.0 /1234.0",
            0,
            temps(&[("T0", 210.04, Some(210.0)), ("B", 52.00, Some(52.0))]),
            0,
        ),
    ];
    for (line, current, expected_result, expected_max) in cases {
        let (maxtool, result) = parse_temperature_line(line, current);
        assert_eq!(expected_result, result, "{line:?}");
        assert_eq!(expected_max, maxtool, "{line:?}");
    }
}

#[test]
fn test_canonicalize_temperatures() {
    let cases: Vec<(Temperatures, i64, Temperatures)> = vec![
        // T => T0
        (temps(&[("T", 23.0, None)]), 0, temps(&[("T0", 23.0, None)])),
        // T => T1
        (temps(&[("T", 23.0, None)]), 1, temps(&[("T1", 23.0, None)])),
        // T and Tn present => Tn wins
        (
            temps(&[("T", 23.0, None), ("T0", 23.0, None), ("T1", 42.0, None)]),
            0,
            temps(&[("T0", 23.0, None), ("T1", 42.0, None)]),
        ),
        (
            temps(&[("T", 42.0, None), ("T0", 23.0, None), ("T1", 42.0, None)]),
            1,
            temps(&[("T0", 23.0, None), ("T1", 42.0, None)]),
        ),
        (
            temps(&[("T", 21.0, None), ("T0", 23.0, None), ("T1", 42.0, None)]),
            0,
            temps(&[("T0", 23.0, None), ("T1", 42.0, None)]),
        ),
        (
            temps(&[("T", 41.0, None), ("T0", 23.0, None), ("T1", 42.0, None)]),
            1,
            temps(&[("T0", 23.0, None), ("T1", 42.0, None)]),
        ),
        // T and no T0 => Smoothieware, T = T0
        (
            temps(&[("T", 23.0, None), ("T1", 42.0, None)]),
            1,
            temps(&[("T0", 23.0, None), ("T1", 42.0, None)]),
        ),
        // no T => as-is
        (
            temps(&[("T0", 23.0, None), ("T1", 42.0, None)]),
            1,
            temps(&[("T0", 23.0, None), ("T1", 42.0, None)]),
        ),
    ];
    for (parsed, current, expected) in cases {
        let result = canonicalize_temperatures(&parsed, current);
        assert_eq!(expected, result, "{parsed:?}");
    }
}

#[test]
fn test_parse_firmware_line() {
    let d = |items: &[(&str, &str)]| -> PyDict<String> {
        items
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    };
    let cases: Vec<(&str, PyDict<String>)> = vec![
        (
            "KEY1:Value 1 FIRMWARE_NAME:Some Firmware With Spaces KEY2:Value 2",
            d(&[
                ("KEY1", "Value 1"),
                ("KEY2", "Value 2"),
                ("FIRMWARE_NAME", "Some Firmware With Spaces"),
            ]),
        ),
        (
            "NAME: Malyan VER: 2.9 MODEL: M200 HW: HA02",
            d(&[
                ("NAME", "Malyan"),
                ("VER", "2.9"),
                ("MODEL", "M200"),
                ("HW", "HA02"),
            ]),
        ),
        (
            "NAME. Malyan\tVER: 3.8\tMODEL: M100\tHW: HB02",
            d(&[
                ("NAME", "Malyan"),
                ("VER", "3.8"),
                ("MODEL", "M100"),
                ("HW", "HB02"),
            ]),
        ),
        (
            "NAME. Malyan VER: 3.7 MODEL: M300 HW: HG01",
            d(&[
                ("NAME", "Malyan"),
                ("VER", "3.7"),
                ("MODEL", "M300"),
                ("HW", "HG01"),
            ]),
        ),
        (
            "FIRMWARE_NAME:Marlin 1.1.0 From Archive SOURCE_CODE_URL:http:// ... PROTOCOL_VERSION:1.0 MACHINE_TYPE:www.cxsw3d.com EXTRUDER_COUNT:1 UUID:00000000-0000-0000-0000-000000000000",
            d(&[
                ("FIRMWARE_NAME", "Marlin 1.1.0 From Archive"),
                ("SOURCE_CODE_URL", "http:// ..."),
                ("PROTOCOL_VERSION", "1.0"),
                ("MACHINE_TYPE", "www.cxsw3d.com"),
                ("EXTRUDER_COUNT", "1"),
                ("UUID", "00000000-0000-0000-0000-000000000000"),
            ]),
        ),
        // Test firmware name with time created
        (
            "FIRMWARE_NAME:Marlin 2.0.7.2 (Nov 27 2020 14:30:11) SOURCE_CODE_URL:https://github.com/MarlinFirmware/Marlin PROTOCOL_VERSION:1.0 MACHINE_TYPE:Ender 5 Pro EXTRUDER_COUNT:1 UUID:cede2a2f-41a2-4748-9b12-c55c62f367ff",
            d(&[
                ("FIRMWARE_NAME", "Marlin 2.0.7.2 (Nov 27 2020 14:30:11)"),
                (
                    "SOURCE_CODE_URL",
                    "https://github.com/MarlinFirmware/Marlin",
                ),
                ("PROTOCOL_VERSION", "1.0"),
                ("MACHINE_TYPE", "Ender 5 Pro"),
                ("EXTRUDER_COUNT", "1"),
                ("UUID", "cede2a2f-41a2-4748-9b12-c55c62f367ff"),
            ]),
        ),
        // Test that keys beginning with _ or number are ignored
        (
            "KEY1:VALUE1 _KEY2:INVALID 123:INVALID 1KEY:INVALID KEY2:VALUE2",
            d(&[
                ("KEY1", "VALUE1 _KEY2:INVALID 123:INVALID 1KEY:INVALID"),
                ("KEY2", "VALUE2"),
            ]),
        ),
    ];
    for (line, expected) in cases {
        assert_eq!(expected, parse_firmware_line(line), "{line:?}");
    }
}

#[test]
fn test_parse_capability_line() {
    let cases: [(&str, Option<(&str, bool)>); 8] = [
        ("Cap:EEPROM:1", Some(("EEPROM", true))),
        ("Cap:EEPROM:0", Some(("EEPROM", false))),
        ("AUTOREPORT_TEMP:1", Some(("AUTOREPORT_TEMP", true))),
        ("AUTOREPORT_TEMP:0", Some(("AUTOREPORT_TEMP", false))),
        ("TOO:MANY:FIELDS", None),
        ("Cap:", None),
        ("TOOLITTLEFIELDS", None),
        ("WRONG:FLAG", None),
    ];
    for (line, expected) in cases {
        assert_eq!(
            expected.map(|(a, b)| (s(a), b)),
            parse_capability_line(line),
            "{line:?}"
        );
    }
}

#[test]
fn test_parse_resend_line() {
    let cases = [
        ("Resend:23", 23),
        ("Resend: N23", 23),
        ("Resend: N:23", 23),
        ("rs 23", 23),
        ("rs N23", 23),
        ("rs N:23", 23),
        ("rs N23 expected checksum 109", 23), // teacup, see #300
    ];
    for (line, expected) in cases {
        assert_eq!(Some(expected), parse_resend_line(line), "{line:?}");
    }
}

#[test]
fn test_parse_position_line() {
    let p = |items: &[(&str, f64)]| -> Option<BTreeMap<String, f64>> {
        Some(items.iter().map(|(k, v)| (k.to_string(), *v)).collect())
    };
    let cases: Vec<(&str, Option<BTreeMap<String, f64>>)> = vec![
        // Marlin
        (
            "ok X:62.417 Y:64.781 Z:0.2 E:2.72328 Count: A:6241 B:6478 C:20",
            p(&[("x", 62.417), ("y", 64.781), ("z", 0.2), ("e", 2.72328)]),
        ),
        (
            "X:62.417 Y:64.781 Z:0.2 E:2.72328 Count: A:6241 B:6478 C:20",
            p(&[("x", 62.417), ("y", 64.781), ("z", 0.2), ("e", 2.72328)]),
        ),
        // RepRapFirmware
        (
            "X:96.99 Y:88.31 Z:0.30 E0:0.0 E1:0.0 E2:0.0 E3:0.0 E4:0.0 E5:0.0",
            p(&[
                ("x", 96.99),
                ("y", 88.31),
                ("z", 0.3),
                ("e0", 0.0),
                ("e1", 0.0),
                ("e2", 0.0),
                ("e3", 0.0),
                ("e4", 0.0),
                ("e5", 0.0),
            ]),
        ),
        // whitespace after the :, e.g. AlfaWise U20, see #2839
        (
            "X:150.0 Y:150.0 Z:  0.7 E:  0.0",
            p(&[("x", 150.0), ("y", 150.0), ("z", 0.7), ("e", 0.0)]),
        ),
        // invalid
        ("", None),
        ("X:62.417 Y:64.781 Z:0.2", None),
    ];
    for (line, expected) in cases {
        assert_eq!(expected, parse_position_line(line), "{line:?}");
    }
}

// --- Not in test_serial_comm_helpers.py: the examples from the docstring of
// --- _normalize_command_handler_result (serial_comm.py:6957-6982), which are Python doctests.

type Plain = (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<Vec<String>>,
);

fn plain(r: Vec<NormalizedCommand>) -> Vec<Plain> {
    r.into_iter()
        .map(|(c, ct, g, sc, t)| {
            (
                c,
                ct,
                g,
                sc,
                t.map(|t| t.borrow().iter().cloned().collect()),
            )
        })
        .collect()
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|x| x.to_string()).collect()
}

fn tags_of(items: &[&str]) -> Option<Tags> {
    Some(Rc::new(RefCell::new(set(items))))
}

fn pl(c: &str, ct: Option<&str>, g: &str, t: Option<&[&str]>) -> Plain {
    (
        Some(s(c)),
        ct.map(s),
        Some(s(g)),
        None,
        t.map(|t| {
            let mut v: Vec<String> = t.iter().map(|x| x.to_string()).collect();
            v.sort();
            v
        }),
    )
}

fn st(x: &str) -> HandlerResultEntry {
    HandlerResultEntry::Str(x.to_string())
}

fn t1(x: &str) -> HandlerResultEntry {
    HandlerResultEntry::Tuple(HandlerTuple::One(Some(s(x))))
}

fn t2(x: Option<&str>, y: &str) -> HandlerResultEntry {
    HandlerResultEntry::Tuple(HandlerTuple::Two(x.map(s), Some(s(y))))
}

fn norm(
    tags: Option<Tags>,
    results: Option<HandlerResults>,
    add: Option<&BTreeSet<String>>,
) -> Vec<Plain> {
    plain(_normalize_command_handler_result(
        Some(s("M105")),
        None,
        Some(s("M105")),
        None,
        tags,
        results,
        add,
    ))
}

fn list(l: Vec<HandlerResultEntry>) -> Option<HandlerResults> {
    Some(HandlerResults::List(l))
}

#[test]
fn normalize_command_handler_result_docstring_examples() {
    use HandlerResultEntry as E;
    let m105 = || pl("M105", None, "M105", None);
    assert_eq!(vec![m105()], norm(None, None, None));
    assert_eq!(
        vec![pl("M110", None, "M110", None)],
        norm(None, Some(HandlerResults::Entry(st("M110"))), None)
    );
    assert_eq!(
        vec![pl("M110", None, "M110", None)],
        norm(None, list(vec![st("M110")]), None)
    );
    assert_eq!(
        vec![
            pl("M110", None, "M110", None),
            pl("M117 Foobar", None, "M117", None)
        ],
        norm(None, list(vec![st("M110"), st("M117 Foobar")]), None)
    );
    assert_eq!(
        vec![
            pl("M110", None, "M110", None),
            pl("M117 Foobar", None, "M117", None)
        ],
        norm(None, list(vec![t1("M110"), st("M117 Foobar")]), None)
    );
    assert_eq!(
        vec![
            pl("M110", Some("lineno_reset"), "M110", None),
            pl("M117 Foobar", None, "M117", None)
        ],
        norm(
            None,
            list(vec![t2(Some("M110"), "lineno_reset"), st("M117 Foobar")]),
            None
        )
    );
    assert_eq!(Vec::<Plain>::new(), norm(None, list(vec![]), None));
    assert_eq!(
        vec![pl("M110", None, "M110", None)],
        norm(None, list(vec![st("M110"), E::None]), None)
    );
    assert_eq!(
        vec![pl("M110", None, "M110", None)],
        norm(None, list(vec![t1("M110"), t2(None, "ignored")]), None)
    );
    assert_eq!(
        vec![
            pl("M110", None, "M110", None),
            pl("M117 Foobar", Some("display_message"), "M117", None),
            pl("M110", Some("lineno_reset"), "M110", None)
        ],
        norm(
            None,
            list(vec![
                t1("M110"),
                t2(Some("M117 Foobar"), "display_message"),
                E::Tuple(HandlerTuple::Other),
                t2(Some("M110"), "lineno_reset"),
            ]),
            None
        )
    );
    let tg = Some(&["tag1", "tag2"][..]);
    assert_eq!(
        vec![
            pl("M110", None, "M110", tg),
            pl("M117 Foobar", None, "M117", tg)
        ],
        norm(
            tags_of(&["tag1", "tag2"]),
            list(vec![st("M110"), st("M117 Foobar")]),
            None
        )
    );
    let tg3 = Some(&["tag1", "tag2", "tag3"][..]);
    let add = set(&["tag3"]);
    assert_eq!(
        vec![
            pl("M110", None, "M110", tg3),
            pl("M105", None, "M105", tg),
            pl("M117 Foobar", None, "M117", tg3)
        ],
        norm(
            tags_of(&["tag1", "tag2"]),
            list(vec![st("M110"), st("M105"), st("M117 Foobar")]),
            Some(&add)
        )
    );
    assert_eq!(
        vec![
            pl("M110", None, "M110", tg3),
            pl("M105", Some("temperature_poll"), "M105", tg3),
            pl("M117 Foobar", None, "M117", tg3)
        ],
        norm(
            tags_of(&["tag1", "tag2"]),
            list(vec![
                st("M110"),
                t2(Some("M105"), "temperature_poll"),
                st("M117 Foobar")
            ]),
            Some(&add)
        )
    );
}

// --- Checks of the helpers standing in for Python built-ins and of the m20 conversion.

#[test]
fn py_helpers() {
    assert_eq!(vec!["a", "b", "c  d  "], py_split_none("  a b  c  d  ", 2));
    assert_eq!(vec!["a"], py_split_none("a ", 1));
    assert_eq!(Vec::<&str>::new(), py_split_none("   ", 3));
    assert_eq!(Some(42), py_int(" +4_2 "));
    assert_eq!(None, py_int("4__2"));
    assert_eq!(None, py_int("-"));
    assert_eq!(Some(5.0), py_float("5."));
    assert_eq!(None, py_float("-"));
    assert_eq!("b\"a'b\"", py_bytes_repr(b"a'b"));
    assert_eq!("b'a\\\\b\\x00'", py_bytes_repr(b"a\\b\0"));
}

/// `tests/plugins/serial_connector/test_serial_comm.py:479 test__validate_m20_timestamp` (pytest, parametrized), all 5 cases
#[test]
#[allow(non_snake_case)] // the reference's name
fn test__validate_m20_timestamp() {
    for (val, expected) in [
        ("aaa", false),
        ("1234", false),
        ("0x21bf7d", true),
        ("0xghijk", false),
        ("0x28210800", true),
    ] {
        assert_eq!(expected, _validate_m20_timestamp(val), "{val}");
    }
}

/// `tests/plugins/serial_connector/test_serial_comm.py:564 test_parse_file_list_line` (pytest, parametrized), all 13 cases
#[test]
fn test_parse_file_list_line() {
    use super::super::files::m20_timestamp_to_unix_timestamp;
    let ts = || Some(m20_timestamp_to_unix_timestamp("0x21bf7d").expect("a valid timestamp"));
    let s = |x: &str| x.to_string();
    let cases: Vec<(&str, (String, Option<i64>, Option<i64>, Option<String>))> = vec![
        (
            "line that makes little sense",
            (s("line that makes little sense"), None, None, None),
        ),
        ("name.gco", (s("name.gco"), None, None, None)),
        (
            "name.gco invalid-size",
            (s("name.gco invalid-size"), None, None, None),
        ),
        (
            "name.gco 3424324",
            (s("name.gco"), Some(3424324), None, None),
        ),
        (
            "name.gco 3424324 longname.gcode",
            (
                s("name.gco"),
                Some(3424324),
                None,
                Some(s("longname.gcode")),
            ),
        ),
        (
            "name.gco 3424324 0x21bf7d",
            (s("name.gco"), Some(3424324), ts(), None),
        ),
        (
            "name.gco 3424324 0xinvalid_timestamp_as_longname",
            (
                s("name.gco"),
                Some(3424324),
                None,
                Some(s("0xinvalid_timestamp_as_longname")),
            ),
        ),
        (
            "longname.gcode 3424324 0x21bf7d",
            (s("longname.gcode"), Some(3424324), ts(), None),
        ),
        (
            "longname.gcode 3424324 longname.gcode",
            (
                s("longname.gcode"),
                Some(3424324),
                None,
                Some(s("longname.gcode")),
            ),
        ),
        (
            "name.gco 32424 0x21bf7d long name without quoting",
            (
                s("name.gco"),
                Some(32424),
                ts(),
                Some(s("long name without quoting")),
            ),
        ),
        (
            "name.gco 32424 0x21bf7d long   name   without   quoting",
            (
                s("name.gco"),
                Some(32424),
                ts(),
                Some(s("long   name   without   quoting")),
            ),
        ),
        (
            "name.gco 32424 0x21bf7d \"long name with quoting\"",
            (
                s("name.gco"),
                Some(32424),
                ts(),
                Some(s("long name with quoting")),
            ),
        ),
        (
            "name.gco 32424 0x21bf7d \"long   name   with   quoting\"",
            (
                s("name.gco"),
                Some(32424),
                ts(),
                Some(s("long   name   with   quoting")),
            ),
        ),
    ];
    for (val, expected) in cases {
        assert_eq!(expected, parse_file_list_line(val), "{val}");
    }
}

#[test]
fn m20_timestamp_validation() {
    assert!(!_validate_m20_timestamp("12345678"));
    assert!(!_validate_m20_timestamp("0x"));
    // month 0
    assert!(!_validate_m20_timestamp("0x00000000"));
    // 2021-01-01 00:00:00 = 0x52210000
    assert!(_validate_m20_timestamp("0x52210000"));
    // hour 31
    assert!(!_validate_m20_timestamp("0x5221F800"));
}

#[test]
fn parse_file_list_line_shapes() {
    assert_eq!(
        ("a.gco".to_string(), None, None, None),
        parse_file_list_line("a.gco")
    );
    assert_eq!(
        ("a.gco".to_string(), Some(123), None, None),
        parse_file_list_line("a.gco 123")
    );
    assert_eq!(
        (
            "a.gco".to_string(),
            Some(123),
            None,
            Some("Long  Name.gcode".to_string())
        ),
        parse_file_list_line("a.gco 123 Long  Name.gcode")
    );
    assert_eq!(
        ("a.gco 12x".to_string(), None, None, None),
        parse_file_list_line("a.gco 12x")
    );
    assert_eq!(
        (
            "a.gco".to_string(),
            Some(5),
            None,
            Some("Quoted".to_string())
        ),
        parse_file_list_line("a.gco 5 \"Quoted\"")
    );
}

/// Every regex of comm.py as Python itself builds it (`scripts/octoprint-patterns.py`
/// writes `comm_patterns.txt` from the source): the same pattern, character for character.
#[test]
fn every_pattern_is_comm_pys() {
    let lookup = |name: &str| -> Option<&'static Regex> {
        Some(match name {
            "regex_command" => &regex_command,
            "regex_float" => &regex_float,
            "regex_minMaxError" => &regex_minMaxError,
            "regex_marlinKillError" => &regex_marlinKillError,
            "regex_sdPrintingByte" => &regex_sdPrintingByte,
            "regex_sdFileOpened" => &regex_sdFileOpened,
            "regex_temp" => &regex_temp,
            "regex_repetierTempExtr" => &regex_repetierTempExtr,
            "regex_repetierTempBed" => &regex_repetierTempBed,
            "regex_position" => &regex_position,
            "regex_e_positions" => &regex_e_positions,
            "regex_firmware_splitter" => &regex_firmware_splitter,
            "regex_resend_linenumber" => &regex_resend_linenumber,
            "regex_serial_devices" => &regex_serial_devices,
            "_temp_command_regex" => &_temp_command_regex,
            other => {
                return other
                    .strip_prefix("regexes_parameters.")
                    .map(|k| &regexes_parameters[k]);
            }
        })
    };
    let mut checked = 0;
    for line in include_str!("../comm_patterns.txt").lines() {
        let (name, pattern) = line.split_once('\t').unwrap();
        let pattern: String = serde_json::from_str(pattern).unwrap();
        let regex = lookup(name).unwrap_or_else(|| panic!("{name}: not ported"));
        assert_eq!(regex.as_str(), pattern, "{name}");
        checked += 1;
    }
    assert_eq!(checked, 28);
}

/// Python reads Unicode decimal digits: `int('٣') == 3`, `float('٣.٥') == 3.5`; a resend
/// request `Resend: N٣` is line 3, not a crash.
#[test]
fn unicode_digits_read_as_python_reads_them() {
    assert_eq!(py_int("٣"), Some(3));
    assert_eq!(py_float("٣.٥"), Some(3.5));
    assert_eq!(parse_resend_line("Resend: N٣"), Some(3));
}
