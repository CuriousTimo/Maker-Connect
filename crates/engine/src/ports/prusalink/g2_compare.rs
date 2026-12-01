//! Section G2 (#252) proved by running PrusaLink: `identical_to_prusalink` sends the same cases
//! through `driver_g2.py` (PrusaLink's own `MyPrinter`, `171148ce`, made as the `printer` fixture
//! of `tests/test_sdk_printer.py:30-39` makes it) and through ours (`my_printer.rs`), and compares
//! after each operation the result or the error, the queued events and the state (the nozzle
//! diameter and each storage's tree as `file_to_dict_legacy`).
//!
//! The SDK's `Printer` makes an `InotifyHandler` when it is made, so the comparison runs on Linux
//! only (`scripts/linux-test.sh ports::prusalink::g2_compare`).
//!
//! **Not covered:** `connection_from_settings` (`my_printer/tests.rs` ports its test), the threads
//! (`start`, `indicate_stop`, `wait_stopped`, the loops: `my_printer/tests.rs`), and
//! `CommandHandler` (threads, `my_printer/tests.rs`).

use std::sync::{Arc, Mutex};

use maker_connect_sdk::command::{Command, Finish, HandlerError};
use maker_connect_sdk::consts::{PrinterType, StorageType};
use maker_connect_sdk::files::File;
use maker_connect_sdk::models::LoopObject;
use maker_connect_sdk::printer::Printer;
use serde_json::{Map, Value, json};

use super::consts::SD_STORAGE_NAME;
use super::helpers::SerialQueue;
use super::instruction::Instruction;
use super::keepalive::Keepalive;
use super::model::Model;
use super::my_printer::{MyPrinter, file_to_dict_legacy};
use super::sd_card::{PurePath, add_directory, add_file};
use crate::ports::prusalink::python;

struct NoQueue;

impl SerialQueue for NoQueue {
    fn enqueue_one(&self, _: Arc<Instruction>, _: bool) {}
    fn enqueue_list(&self, _: Vec<Arc<Instruction>>, _: bool) {}
}

fn tree(spec: &Value) -> File {
    let root = File::new(SD_STORAGE_NAME, true, None, Map::new());
    for node in spec.as_array().unwrap() {
        let path = PurePath::new(node[1].as_str().unwrap());
        let (name, sfn) = (node[2].as_str().unwrap(), node[3].as_str().unwrap());
        let attrs: Vec<(&str, Value)> = node[4]
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.as_str(), v.clone()))
            .collect();
        if node[0] == "dir" {
            add_directory(&root, &path, name, sfn, attrs).unwrap();
        } else {
            add_file(&root, &path, name, sfn, attrs).unwrap();
        }
    }
    root
}

fn drain(printer: &MyPrinter) -> Value {
    let mut out = vec![];
    while let Some(item) = printer.printer.queue.get(0.0) {
        match item {
            LoopObject::Event(event) => out.push(event.to_payload()),
            other => panic!("not an event: {other:?}"),
        }
    }
    Value::Array(out)
}

fn state(printer: &MyPrinter) -> Value {
    let trees: Map<String, Value> = printer
        .printer
        .fs
        .storage_dict()
        .iter()
        .map(|(name, storage)| {
            (
                name.clone(),
                Value::Object(file_to_dict_legacy(&storage.tree())),
            )
        })
        .collect();
    json!({"nozzle_diameter": printer.nozzle_diameter(), "trees": trees})
}

/// The dict a handler returns as JSON, as the driver's `jsonable(...)`.
fn finish(result: Result<Finish, HandlerError>) -> Value {
    match result {
        Ok(finish) => {
            let mut data = json!({
                "source": finish.source.value(),
                "event": finish.event.map(|e| e.value()),
            });
            for (key, value) in finish.kwargs {
                data[key] = value;
            }
            data
        }
        Err(HandlerError::Rejected(reason)) => json!(["Rejected", reason]),
        Err(HandlerError::Failed(repr)) => json!(["Failed", repr]),
    }
}

/// A command with these kwargs, as the driver's `SimpleNamespace(kwargs=...)`.
fn caller(kwargs: &Value) -> Command {
    let command = Command::new(Arc::new(|_, _, _, _, _| {}));
    if command.check_state(1, "SEND_FILE_INFO") {
        command.accept(
            1,
            "SEND_FILE_INFO",
            None,
            (!kwargs.is_null()).then(|| kwargs.clone()),
            false,
        );
    }
    command
}

fn run_case(case: &Value) -> Vec<Value> {
    let type_ = match case["type"].as_str().unwrap() {
        "I3MK3S" => PrinterType::I3Mk3S,
        "I3MK3" => PrinterType::I3Mk3,
        "SL1" => PrinterType::Sl1,
        other => panic!("{other}"),
    };
    let sdk = Printer::new(Some(type_), Some("CZPX1234X567XK89012"), None, true).unwrap();
    sdk.set_connection("http://server:8000", "token");
    let printer = MyPrinter::new(
        sdk,
        Keepalive::new(Arc::new(NoQueue)),
        Arc::new(Mutex::new(Model::new())),
        false,
    )
    .unwrap();
    let mut attached = None;
    let mut steps = vec![json!([null, drain(&printer), state(&printer)])];
    for op in case["ops"].as_array().unwrap() {
        let result = match op[0].as_str().unwrap() {
            "nozzle" => {
                printer.set_nozzle_diameter(op[1].as_f64());
                Value::Null
            }
            "attach" => {
                let root = tree(&op[1]);
                attached = Some(root.clone());
                let storage_type = op[2].as_str().unwrap().parse::<StorageType>().unwrap();
                printer
                    .printer
                    .fs
                    .attach(SD_STORAGE_NAME, root, "", false, storage_type, None)
                    .unwrap();
                Value::Null
            }
            "get_info" => finish(printer.get_info()),
            "file_info" => finish(printer.get_file_info(&caller(&op[1]))),
            "replace" => {
                let new = if op[2] == "same" {
                    attached.clone().unwrap()
                } else {
                    tree(&op[2])
                };
                match printer.replace_sd_tree(op[1].as_str().unwrap(), &new) {
                    Ok(()) => Value::Null,
                    Err(err) => finish(Err(err)),
                }
            }
            "from_path" => finish(MyPrinter::from_path(
                &PurePath::new(op[1].as_str().unwrap()),
                op[2].as_object().cloned(),
            )),
            "type_string" => printer
                .type_string()
                .map_or_else(|repr| json!(["Failed", repr]), |name| json!(name)),
            other => panic!("unknown operation {other}"),
        };
        steps.push(json!([result, drain(&printer), state(&printer)]));
    }
    steps
}

/// `sd_tree()` of `tests/test_sdk_printer.py:21-27`.
fn sd_tree() -> Value {
    json!([
        ["file", "/", "a.gcode", "A~1.GCO", {"size": 5}],
        ["dir", "/", "folder", "FOLDER~1", {}],
        ["file", "/folder", "b.gcode", "B~1.GCO", {"size": 7}],
    ])
}

fn cases() -> Vec<Value> {
    let new_tree = json!([["file", "/", "new.gcode", "NEW~1.GCO", {"size": 1}]]);
    let named = json!([
        ["file", "/", "box_0.2mm_PLA_MK3S_1h2m.gcode", "BOX_02~1.GCO", {"size": 9}],
        ["file", "/", "a.gcode", "A~1.GCO", {"size": 5, "m_timestamp": 1700000000}],
    ]);
    vec![
        // get_info before and after a card, with and without a nozzle diameter
        json!({"type": "I3MK3S", "ops": [
            ["get_info"],
            ["nozzle", 0.4],
            ["attach", sd_tree(), "SD_CARD"],
            ["get_info"],
            ["nozzle", null],
            ["get_info"],
            ["type_string"],
        ]}),
        // file info: no kwargs, empty kwargs, no path, files, folders, missing, forbidden, local
        json!({"type": "I3MK3S", "ops": [
            ["file_info", null],
            ["file_info", {}],
            ["file_info", {"other": 1}],
            ["file_info", {"path": "/SD Card/a.gcode"}],
            ["attach", sd_tree(), "LOCAL"],
            ["file_info", {"path": "/SD Card/a.gcode"}],
            ["file_info", {"path": "/SD Card"}],
            ["file_info", {"path": "/SD Card/"}],
            ["file_info", {"path": "/SD Card/folder"}],
            ["file_info", {"path": "/SD Card/folder/b.gcode"}],
            ["file_info", {"path": "/SD Card/missing.gcode"}],
            ["file_info", {"path": "/SD Card/folder/missing.gcode"}],
            ["file_info", {"path": "/SD Card/../etc"}],
            ["file_info", {"path": "/local/a.gcode"}],
            ["file_info", {"path": "SD Card/a.gcode"}],
        ]}),
        // the metadata of a name
        json!({"type": "I3MK3", "ops": [
            ["attach", named, "SD_CARD"],
            ["file_info", {"path": "/SD Card/box_0.2mm_PLA_MK3S_1h2m.gcode"}],
            ["file_info", {"path": "/SD Card/a.gcode"}],
            ["from_path", "/SD Card/a.gcode", {"size": 5}],
            ["from_path", "/SD Card/missing.gcode", null],
            ["from_path", "/SD Card/x_0.15mm_PETG_MK3_2h.gcode", {}],
            ["type_string"],
        ]}),
        // replace_sd_tree: no card, the same tree, an unchanged copy, a changed one, back
        json!({"type": "I3MK3S", "ops": [
            ["replace", SD_STORAGE_NAME, sd_tree()],
            ["attach", sd_tree(), "LOCAL"],
            ["replace", "Other", new_tree],
            ["replace", SD_STORAGE_NAME, "same"],
            ["replace", SD_STORAGE_NAME, sd_tree()],
            ["replace", SD_STORAGE_NAME, new_tree],
            ["file_info", {"path": "/SD Card"}],
            ["replace", SD_STORAGE_NAME, sd_tree()],
            ["file_info", {"path": "/SD Card/folder"}],
        ]}),
        json!({"type": "SL1", "ops": [["type_string"]]}),
    ]
}

#[test]
fn identical_to_prusalink() {
    let cases = cases();
    let Some(theirs) = python::run(include_str!("driver_g2.py"), &json!({ "cases": cases })) else {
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
