//! Section H2 (#255), PrintStats, proved by running PrusaLink: `identical_to_prusalink` runs the
//! same operations through `driver_h2_stats.py` (PrusaLink's own `printer_adapter/print_stats.py`,
//! `171148ce`, with `time` patched as `tests/test_print_stats.py` patches it) and through ours
//! (`link_print_stats.rs`, the same times as its [`Clock`]), and compares each result or error and
//! the stats' data after it.
//!
//! **Not covered:** int and float are compared as numbers (`print_time` starts as Python's `0`,
//! ours `0.0`: an `f64` field).

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::link_print_stats::{Clock, LinkPrintStats};
use super::model::Model;
use crate::ports::prusalink::python;

/// Numbers as `f64`, so `0` and `0.0` compare equal (not covered).
fn numbers(value: &Value) -> Value {
    match value {
        Value::Number(n) => json!(n.as_f64().unwrap()),
        Value::Array(items) => Value::Array(items.iter().map(numbers).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, item)| (key.clone(), numbers(item)))
                .collect(),
        ),
        other => other.clone(),
    }
}

fn run(number: usize, case: &Value) -> Value {
    let times: VecDeque<f64> = case["times"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t.as_f64().unwrap())
        .collect();
    let times = Arc::new(Mutex::new(times));
    let clock: Clock = Arc::new(move || {
        let mut times = times.lock().unwrap();
        if times.len() > 1 {
            times.pop_front().unwrap()
        } else {
            times[0]
        }
    });
    let dir = std::env::temp_dir().join(format!("h2-stats-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{number}.gcode"));
    let _ = std::fs::remove_file(&path);
    if let Some(hex) = case["file"].as_str() {
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        std::fs::write(&path, bytes).unwrap();
    }
    let path = path.to_string_lossy().into_owned();
    let stats = LinkPrintStats::with_clock(Arc::new(Mutex::new(Model::new())), clock);
    let mut steps = vec![];
    for op in case["ops"].as_array().unwrap() {
        let err = |e: maker_connect_gcode_metadata::py::PyErr| {
            json!([e.class_name(), e.message().replace(&path, "PATH")])
        };
        let result = match op[0].as_str().unwrap() {
            "track" => stats
                .track_new_print(&path, op[1].as_i64())
                .map_or_else(err, |()| Value::Null),
            "get_stats" => stats
                .get_stats(op[1].as_i64().unwrap())
                .map_or_else(err, |(p, m)| json!([p, m])),
            "end" => {
                stats.end_time_segment();
                Value::Null
            }
            "start" => {
                stats.start_time_segment();
                Value::Null
            }
            "reset" => {
                stats.reset_stats();
                Value::Null
            }
            "time_printing" => stats.get_time_printing().map_or_else(err, |t| json!(t)),
            "set" => {
                let mut data = stats.data.lock().unwrap();
                match op[1].as_str().unwrap() {
                    "segment_start" => data.segment_start = op[2].as_f64(),
                    "print_time" => data.print_time = op[2].as_f64().unwrap(),
                    "total_gcode_count" => data.total_gcode_count = op[2].as_i64().unwrap(),
                    "start_gcode_number" => data.start_gcode_number = op[2].as_i64().unwrap(),
                    other => panic!("{other}"),
                }
                Value::Null
            }
            other => panic!("{other}"),
        };
        let data = Value::Object(stats.data.lock().unwrap().dict(false));
        steps.push(json!([result, data]));
    }
    numbers(&Value::Array(steps))
}

fn hex(text: &[u8]) -> Value {
    json!(text.iter().map(|b| format!("{b:02x}")).collect::<String>())
}

fn cases() -> Vec<Value> {
    let mut cases = vec![];
    let all = |n: i64| {
        json!([
            ["track", null],
            ["get_stats", n],
            ["time_printing"],
            ["end"],
            ["end"],
            ["time_printing"],
            ["start"],
            ["get_stats", n + 1],
            ["reset"]
        ])
    };
    // the files: gcodes, comments, blank lines, M73 first, in the middle, in a comment, line ends,
    // bytes that are not UTF-8, empty, missing
    for file in [
        &b"G28\nG1 X10\n; comment\n\nG1 Y10 ; move\nM104 S200\n"[..],
        b"M73 P0 R10\nG28\n",
        b"G28\nG1 X1\nM73 P10 R5\nG1 X2\n",
        b"G28\n; M73 P0\nG1 X1\n",
        b"G28\r\nG1 X1\r\nG1 X2\r\n",
        b"G28\rG1 X1\rG1 X2\r",
        b"G28\r\rG1\n\rM73\r\n",
        b"G28\nG1 X1",
        b"   \n\t\n;only\n",
        b"",
        b"G28\nG1 \xff\n",
        b"\xc3\xa9G28\n",
        b"N10 G28*12\nN11 M73 P1*3\n",
        b"m73 P1\nG28\n",
        b"A\n\xc3",
        b"A\n\xe2\x82",
        b"A\n\xc3A\n",
        b"A\n\xed\xa0\x80\n",
        b"A\n\xf4\x90\x80\x80\n",
        b"A\n\xc0\x80",
        b"G1\rM73\r",
    ] {
        cases.push(
            json!({"times": [100.0, 130.0, 160.0, 200.0, 260.0, 300.0, 400.0],
                          "file": hex(file), "ops": all(2)}),
        );
    }
    // around the 8192-byte chunks of Python's text files
    let x = |n: usize| "x".repeat(n).into_bytes();
    for (head, tail) in [
        (x(8190), &b"\n\nB\n\xff\n"[..]),
        (x(8191), b"\r\nA\n"),
        (x(8191), b"\rA\n"),
        (x(8191), b"\r\xff\n"),
        (x(8191), b"\xc3\xa9\n"),
        (x(8191), b"\xc3A\n"),
        (x(8190), b"\xe2\x82\xac\nG1\n"),
        (x(8190), b"\xe2\x82"),
        (x(8000), b"\nG1\nG1\nG1\n"),
        (x(100), b"\nG1\n"),
    ] {
        let mut file = head;
        file.extend(tail);
        file.extend(b"G1\nG1\n".repeat(3000));
        file.extend(b"\xff\n");
        cases.push(json!({"times": [0.0], "file": hex(&file), "ops": [["track", null]]}));
    }
    // a byte that is not UTF-8 within the first chunk, past the lines in front of it
    for at in [100, 4095, 4096, 6000, 8190, 8191, 8192, 9000] {
        let mut file = b"G1\n".repeat(at / 3);
        file.extend(x(at % 3));
        file.extend(b"\xffG1\nG1\n");
        cases.push(json!({"times": [0.0], "file": hex(&file), "ops": [["track", null]]}));
    }
    cases.push(json!({"times": [1.0], "file": null, "ops": [["track", null]]}));
    cases.push(json!({"times": [1.0], "file": null, "ops": [["track", 5]]}));
    // the tail, power panic recovery, the zero divisions, the rounding
    let twenty: String = (0..20).map(|i| format!("G1 X{i}\n")).collect();
    for (from, n, times) in [
        (json!(null), 10, json!([0.0, 60.0])),
        (json!(null), 9, json!([0.0, 60.0])),
        (json!(null), 20, json!([0.0, 60.0])),
        (json!(null), 1, json!([0.0, 600.0])),
        (json!(null), 0, json!([0.0, 60.0])),
        (json!(5), 5, json!([0.0, 60.0])),
        (json!(5), 15, json!([0.0, 300.0])),
        (json!(0), 3, json!([0.0, 45.0])),
        (json!(null), 8, json!([0.0, 50.0])),
        (json!(null), 7, json!([0.0, 210.0])),
        (json!(null), 40, json!([0.0, 90.0])),
        (json!(null), -3, json!([0.0, 90.0])),
    ] {
        cases.push(json!({"times": times, "file": hex(twenty.as_bytes()),
                          "ops": [["track", from], ["get_stats", n], ["get_stats", n]]}));
    }
    cases.push(json!({"times": [0.0, 30.0], "file": hex(b""),
                      "ops": [["track", null], ["get_stats", 1]]}));
    cases.push(json!({"times": [0.0, 30.0], "file": hex(b"G1\nG1\n"),
                      "ops": [["track", null], ["get_stats", 1], ["get_stats", 2]]}));
    // the segments by hand, a segment of None, data set as PrusaLink's file printer sets it
    cases.push(json!({"times": [100.0, 110.0, 200.0, 250.0],
                      "file": null, "ops": [["end"], ["time_printing"], ["start"], ["end"],
                      ["start"], ["time_printing"]]}));
    cases.push(json!({"times": [0.0, 12.5, 30.25],
                      "file": null, "ops": [["set", "segment_start", null], ["end"],
                      ["time_printing"], ["get_stats", 1]]}));
    cases.push(json!({"times": [0.0, 90.0],
                      "file": null, "ops": [["set", "total_gcode_count", 100],
                      ["set", "print_time", 30.0], ["set", "start_gcode_number", 10],
                      ["get_stats", 40], ["get_stats", 90], ["get_stats", 10]]}));
    cases
}

#[test]
fn identical_to_prusalink() {
    let cases = cases();
    let Some(theirs) = python::run(
        include_str!("driver_h2_stats.py"),
        &json!({ "cases": cases }),
    ) else {
        return;
    };
    for (number, (case, their)) in cases.iter().zip(theirs.as_array().unwrap()).enumerate() {
        assert_eq!(numbers(their), run(number, case), "case {number}: {case}");
    }
}
