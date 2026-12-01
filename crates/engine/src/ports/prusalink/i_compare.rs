//! Section I (#253) proved by running PrusaLink: `identical_to_prusalink` sends the same requests
//! through `driver_i.py` (PrusaLink's own endpoints of `web/controls.py`, `171148ce`, past
//! `check_api_digest`, with a fake daemon) and through ours (`controls.rs`), and compares the
//! status or the error and each enqueued instruction (message, `to_checksum`, `to_front`).
//!
//! **Not covered:** the web layer (`app.route`, `check_api_digest`, `JSONResponse`: difference 1
//! of `controls.rs`).

use std::sync::{Arc, Mutex};

use maker_connect_sdk::consts::State;
use serde_json::{Value, json};

use super::controls::{ControlError, api_bed, api_printhead, api_tool};
use super::helpers::SerialQueue;
use super::instruction::Instruction;
use crate::ports::prusalink::python;

#[derive(Default)]
struct Queue {
    log: Mutex<Vec<Value>>,
}

impl SerialQueue for Queue {
    fn enqueue_one(&self, instruction: Arc<Instruction>, to_front: bool) {
        self.log.lock().unwrap().push(json!([
            instruction.message(),
            instruction.to_checksum,
            to_front
        ]));
    }
    fn enqueue_list(&self, _: Vec<Arc<Instruction>>, _: bool) {
        panic!("controls.py enqueues one at a time");
    }
}

fn run(item: &Value) -> Value {
    let queue = Queue::default();
    let json = item["json"].as_object().unwrap();
    let state = item["state"].as_str().unwrap().parse::<State>().unwrap();
    let result = match item["endpoint"].as_str().unwrap() {
        "printhead" => api_printhead(json, state, &queue),
        "tool" => api_tool(json, item["temp_nozzle"].as_f64(), state, &queue),
        "bed" => api_bed(json, &queue),
        other => panic!("{other}"),
    };
    let result = match result {
        Ok(status) => json!(status),
        Err(ControlError::Link(class)) => json!(["Link", class.name]),
        Err(ControlError::Py(err)) => json!([err.class_name(), err.message()]),
    };
    let log = queue.log.lock().unwrap().clone();
    json!([result, log])
}

fn cases() -> Vec<Value> {
    let mut cases = vec![];
    let mut add = |endpoint: &str, state: &str, temp_nozzle: Value, body: Value| {
        cases.push(
            json!({"endpoint": endpoint, "state": state, "temp_nozzle": temp_nozzle,
                          "json": body}),
        );
    };
    // printhead: jog in every state, with and without z, relative and absolute, the limits,
    // feedrate and speed, floats and ints
    for state in [
        "IDLE",
        "READY",
        "FINISHED",
        "STOPPED",
        "PAUSED",
        "PRINTING",
        "BUSY",
        "ATTENTION",
        "ERROR",
    ] {
        add(
            "printhead",
            state,
            json!(null),
            json!({"command": "jog", "x": 10}),
        );
        add(
            "printhead",
            state,
            json!(null),
            json!({"command": "jog", "z": 1}),
        );
        add("printhead", state, json!(null), json!({"command": "home"}));
    }
    for body in [
        json!({"command": "jog", "x": 10, "y": -5.5, "z": 0}),
        json!({"command": "jog", "x": 10, "absolute": true}),
        json!({"command": "jog", "x": 256, "absolute": true}),
        json!({"command": "jog", "x": -1, "absolute": true}),
        json!({"command": "jog", "y": -4, "absolute": true}),
        json!({"command": "jog", "y": 212.5, "absolute": true}),
        json!({"command": "jog", "y": 212.6, "absolute": true}),
        json!({"command": "jog", "z": 0.1, "absolute": true}),
        json!({"command": "jog", "z": 0.15, "absolute": true}),
        json!({"command": "jog", "z": 210.5, "absolute": true}),
        json!({"command": "jog", "x": 300, "absolute": false}),
        json!({"command": "jog", "x": 1, "absolute": 1}),
        json!({"command": "jog", "x": 1, "absolute": 0}),
        json!({"command": "jog", "x": 1, "feedrate": 1000}),
        json!({"command": "jog", "x": 1, "feedrate": 0, "speed": 500}),
        json!({"command": "jog", "x": 1, "speed": 2700}),
        json!({"command": "jog", "x": 1, "speed": 2701}),
        json!({"command": "jog", "x": 1, "feedrate": -1}),
        json!({"command": "jog", "x": 1, "feedrate": 12.5}),
        json!({"command": "jog", "x": 1.0, "y": 1e-5, "z": 2.50}),
        json!({"command": "jog", "x": null, "y": 3}),
        json!({"command": "jog"}),
        json!({"command": "jog", "x": true}),
        json!({"command": "jog", "x": "5"}),
        json!({"command": "jog", "x": "5", "absolute": true}),
        json!({"command": "jog", "z": "5", "absolute": true}),
        json!({"command": "jog", "y": [1], "absolute": true}),
        json!({"command": "jog", "x": 1, "feedrate": "100"}),
        json!({"command": "jog", "x": 1, "feedrate": null, "speed": null}),
        json!({"command": "home", "axes": ["x", "z"]}),
        json!({"command": "home", "axes": ["Y"]}),
        json!({"command": "home", "axes": []}),
        json!({"command": "home", "axes": "xy"}),
        json!({"command": "home", "axes": null}),
        json!({"command": "speed", "factor": 50}),
        json!({"command": "feedrate", "factor": 999}),
        json!({"command": "speed", "factor": 1000}),
        json!({"command": "speed", "factor": 9}),
        json!({"command": "speed"}),
        json!({"command": "speed", "factor": 50.5}),
        json!({"command": "speed", "factor": null}),
        json!({"command": "disable_steppers"}),
        json!({"command": "nothing"}),
        json!({}),
    ] {
        add("printhead", "IDLE", json!(null), body);
    }
    // tool: target, extrude in states and temperatures, flowrate
    for body in [
        json!({"command": "target", "targets": {"tool0": 215}}),
        json!({"command": "target", "targets": {"tool0": 0}}),
        json!({"command": "target", "targets": {"tool0": 305}}),
        json!({"command": "target", "targets": {"tool0": 306}}),
        json!({"command": "target", "targets": {"tool0": -1}}),
        json!({"command": "target", "targets": {"tool0": 210.5}}),
        json!({"command": "target", "targets": {"tool1": 200}}),
        json!({"command": "flowrate", "factor": 95}),
        json!({"command": "flowrate", "factor": 9}),
        json!({"command": "flowrate", "factor": 1000}),
        json!({"command": "flowrate"}),
        json!({"command": "extrude", "amount": 10}),
        json!({"command": "extrude", "amount": -5, "speed": 50}),
        json!({"command": "extrude", "amount": 5, "feedrate": 101}),
        json!({"command": "extrude"}),
        json!({"command": "other"}),
    ] {
        add("tool", "IDLE", json!(200.0), body);
    }
    for (state, temp) in [
        ("IDLE", json!(169.9)),
        ("IDLE", json!(170.0)),
        ("PRINTING", json!(200.0)),
        ("PRINTING", json!(100.0)),
        ("PAUSED", json!(200.0)),
        ("IDLE", json!(null)),
    ] {
        add(
            "tool",
            state,
            temp,
            json!({"command": "extrude", "amount": 1}),
        );
    }
    // bed
    for body in [
        json!({"command": "target", "target": 60}),
        json!({"command": "target", "target": 0}),
        json!({"command": "target", "target": 125}),
        json!({"command": "target", "target": 126}),
        json!({"command": "target", "target": -1}),
        json!({"command": "target", "target": 60.5}),
        json!({"command": "target"}),
        json!({"command": "other"}),
    ] {
        add("bed", "PRINTING", json!(null), body);
    }
    cases
}

#[test]
fn identical_to_prusalink() {
    let cases = cases();
    let Some(theirs) = python::run(include_str!("driver_i.py"), &json!({ "cases": cases })) else {
        return;
    };
    for (number, (case, their)) in cases.iter().zip(theirs.as_array().unwrap()).enumerate() {
        assert_eq!(their, &run(case), "case {number}: {case}");
    }
}
