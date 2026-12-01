//! Section G1 (#248) proved by running the SDK: `identical_to_prusalink` sends the same cases
//! through `driver_g1.py` (the SDK's own `Printer`, `c0d7d233`, one per case, no socket) and
//! through ours (`maker_connect_sdk::printer::Printer`), and compares after each operation the
//! result or the error, what the printer queued (each payload with its class) and the state.
//!
//! The SDK's `Printer` makes an `InotifyHandler` when it is made (`__init__.py:159`), so the
//! comparison runs on Linux only (`scripts/linux-test.sh ports::prusalink::g1_compare`).
//!
//! **Not covered:** `loop`/`loop_step` and `register` (they send over HTTP and the WebSocket),
//! the download handlers (`START_URL_DOWNLOAD`, `START_CONNECT_DOWNLOAD`, the transfer's
//! commands: over the network, `download_reference.rs` compares the download itself), the file
//! handlers (`SEND_FILE_INFO`, `DELETE_*`, `CREATE_FOLDER`: `files_reference.rs` compares the
//! filesystem), and `make_headers`' `Clock-Adjusted` (the clock).

use maker_connect_sdk::command::Finish;
use maker_connect_sdk::consts::{self, MmuType, PrinterType, Source, State};
use maker_connect_sdk::models::{Kwargs, LoopObject, Sheet};
use maker_connect_sdk::printer::Printer;
use serde_json::{Value, json};

use crate::ports::prusalink::python;

fn printer_type(name: &str) -> PrinterType {
    match name {
        "I3MK3S" => PrinterType::I3Mk3S,
        "I3MK3" => PrinterType::I3Mk3,
        "SL1" => PrinterType::Sl1,
        other => panic!("{other}"),
    }
}

fn kwargs(value: &Value) -> Kwargs {
    value.as_object().cloned().unwrap_or_default()
}

fn drain(printer: &Printer) -> Value {
    let mut out = vec![];
    while let Some(item) = printer.queue.get(0.0) {
        out.push(match item {
            LoopObject::Event(event) => json!(["Event", event.to_payload()]),
            LoopObject::Telemetry(telemetry) => json!(["Telemetry", telemetry.to_payload()]),
            other => panic!("not an event or telemetry: {other:?}"),
        });
    }
    Value::Array(out)
}

fn state(printer: &Printer) -> Value {
    json!({
        "state": printer.state().value(),
        "ready": printer.ready(),
        "sn": printer.sn(),
        "fingerprint": printer.fingerprint(),
        "type": printer.type_().map(|t| t.name()),
        "is_initialised": printer.is_initialised(),
        "command_state": printer.command.state().map(|s| s.value()),
        "command_last_state": printer.command.last_state().value(),
        "command_id": printer.command.command_id(),
    })
}

/// `[type(err).__name__, str(err)]` of a `RuntimeError`.
fn runtime_error(message: String) -> Value {
    json!(["RuntimeError", message])
}

/// `get_info()`'s dict as JSON, as the driver's `jsonable(printer.get_info())`.
fn info(finish: Finish) -> Value {
    let mut data = json!({
        "source": finish.source.value(),
        "event": finish.event.map(|e| e.value()),
    });
    for (key, value) in finish.kwargs {
        data[key] = value;
    }
    data
}

fn run_case(case: &Value) -> Vec<Value> {
    let printer = Printer::new(
        case["type"].as_str().map(printer_type),
        case["sn"].as_str(),
        case["fingerprint"].as_str(),
        case.get("mmu_supported")
            .and_then(Value::as_bool)
            .unwrap_or(true),
    )
    .unwrap();
    if let Some(token) = case.get("token").and_then(Value::as_str) {
        printer.set_connection("http://server:8000", token);
    }
    let mut steps = vec![json!([null, drain(&printer), state(&printer)])];
    for op in case["ops"].as_array().unwrap() {
        let arg = |i: usize| &op[i];
        let result = match op[0].as_str().unwrap() {
            "frame" => {
                printer.handle_ws_message(arg(1).as_str().unwrap());
                Value::Null
            }
            "run" => {
                printer.command.run();
                Value::Null
            }
            "set_state" => {
                printer.set_state(
                    arg(1).as_str().unwrap().parse::<State>().unwrap(),
                    arg(2).as_str().unwrap().parse::<Source>().unwrap(),
                    arg(3).as_bool(),
                    kwargs(arg(4)),
                );
                Value::Null
            }
            "telemetry" => {
                printer.telemetry(None, Some(1.0), kwargs(arg(1)));
                Value::Null
            }
            "event" => {
                printer.event_cb(
                    arg(1).as_str().unwrap().parse::<consts::Event>().unwrap(),
                    arg(2).as_str().unwrap().parse::<Source>().unwrap(),
                    None,
                    arg(3).as_i64(),
                    kwargs(arg(4)),
                );
                Value::Null
            }
            "attr" => {
                let mut attrs = printer.attrs();
                let value = arg(2).clone();
                match arg(1).as_str().unwrap() {
                    "firmware" => attrs.firmware = value.as_str().map(str::to_owned),
                    "software" => attrs.software = value.as_str().map(str::to_owned),
                    "api_key" => attrs.api_key = value.as_str().map(str::to_owned),
                    "job_id" => attrs.job_id = value.as_i64(),
                    "mbl" => attrs.mbl = serde_json::from_value(value).unwrap(),
                    "active_sheet" => attrs.active_sheet = value.as_i64(),
                    "sheet_settings" => {
                        attrs.sheet_settings =
                            Some(serde_json::from_value::<Vec<Sheet>>(value).unwrap())
                    }
                    "mmu_enabled" => attrs.mmu_enabled = value.as_bool(),
                    "mmu_fw" => attrs.mmu_fw = value.as_str().map(str::to_owned),
                    "mmu_type" => {
                        attrs.mmu_type = value.as_str().map(|v| v.parse::<MmuType>().unwrap())
                    }
                    "network_info" => attrs.network_info = kwargs(&value),
                    other => panic!("attr {other}"),
                }
                Value::Null
            }
            "set_sn" => printer
                .set_sn(arg(1).as_str().unwrap())
                .map_or_else(runtime_error, |()| Value::Null),
            "set_fingerprint" => printer
                .set_fingerprint(arg(1).as_str().unwrap())
                .map_or_else(runtime_error, |()| Value::Null),
            "set_type" => printer
                .set_type(printer_type(arg(1).as_str().unwrap()))
                .map_or_else(runtime_error, |()| Value::Null),
            "set_connection" => {
                printer.set_connection(arg(1).as_str().unwrap(), arg(2).as_str().unwrap());
                Value::Null
            }
            "headers" => Value::Array(
                printer
                    .make_headers(arg(1).as_f64())
                    .into_iter()
                    .map(|(key, value)| json!([key, value]))
                    .collect(),
            ),
            "get_info" => info(printer.get_info().unwrap()),
            "connect_url" => json!(Printer::connect_url(
                arg(1).as_str().unwrap(),
                arg(2).as_bool().unwrap(),
                arg(3).as_i64().unwrap(),
            )),
            other => panic!("unknown operation {other}"),
        };
        steps.push(json!([result, drain(&printer), state(&printer)]));
    }
    steps
}

/// `J{command_id:08x}{json}` (`tests/util.py:21-23`), with the SDK's `json.dumps` spacing.
fn j(command_id: i64, data: Value) -> Value {
    json!([
        "frame",
        format!(
            "J{command_id:08x}{}",
            maker_connect_sdk::util::py_json_dumps(&data)
        )
    ])
}

const SN: &str = "SN001002XP003";
const FP: &str = "__fingerprint__";
const TOKEN: &str = "a44b552a12d96d3155cb";

fn cases() -> Vec<Value> {
    let ready = |ops: Vec<Value>| json!({"type": "I3MK3S", "sn": SN, "fingerprint": FP, "token": TOKEN, "ops": ops});
    vec![
        // the commands the printer handles itself, one after another, and their resends
        ready(vec![
            j(42, json!({"command": "SEND_INFO"})),
            json!(["run"]),
            j(42, json!({"command": "SEND_INFO"})),
            j(43, json!({"command": "SEND_STATE_INFO"})),
            j(44, json!({"command": "SEND_INFO"})),
            json!(["run"]),
            json!(["run"]),
            j(45, json!({"command": "SET_PRINTER_READY"})),
            json!(["run"]),
            j(46, json!({"command": "CANCEL_PRINTER_READY"})),
            json!(["run"]),
            j(47, json!({"command": "CANCEL_PRINTER_READY"})),
            json!(["run"]),
            j(48, json!({"command": "DIALOG_ACTION"})),
            json!(["run"]),
            j(
                49,
                json!({"command": "DIALOG_ACTION", "kwargs": {"dialog_id": 3, "button": "Ok"}}),
            ),
            json!(["run"]),
            j(
                50,
                json!({"command": "START_PRINT", "kwargs": {"path": "/a.gcode"}}),
            ),
            json!(["run"]),
            j(51, json!({"command": "NO_SUCH"})),
            json!(["run"]),
            j(52, json!({"command": "SEND_STATE_INFO"})),
            json!(["run"]),
        ]),
        // frames: G and F code, T, too short, a bad id, bad JSON, a body that is no object,
        // no command, args
        ready(vec![
            json!(["frame", "G0000000aG28"]),
            json!(["run"]),
            json!(["frame", "F0000000bM112"]),
            json!(["run"]),
            json!(["frame", "T0000000cxyz"]),
            json!(["frame", "J0000"]),
            json!(["frame", "Jzzzzzzzz{}"]),
            json!(["frame", "J0000000d{not json"]),
            json!(["frame", "J0000000e[1, 2]"]),
            json!(["frame", "J0000000f{}"]),
            json!(["run"]),
            j(16, json!({"command": "SEND_INFO", "args": [1]})),
            json!(["run"]),
            json!(["frame", "X00000011{}"]),
            json!(["frame", "J 0000012{\"command\": \"SEND_INFO\"}"]),
            json!(["run"]),
        ]),
        // states, events and telemetry, a job id, the ready flag
        ready(vec![
            json!(["set_state", "IDLE", "MARLIN", null, {}]),
            json!(["set_state", "READY", "CONNECT", true, {}]),
            json!(["set_state", "PRINTING", "MARLIN", true, {"job_id": 5}]),
            json!(["set_state", "ATTENTION", "FIRMWARE", null, {"reason": "fan", "dialog_id": 2}]),
            json!(["telemetry", {"temp_nozzle": 210.5, "temp_bed": 60, "axis_z": null}]),
            json!(["attr", "job_id", 77]),
            json!(["telemetry", {"progress": 12}]),
            json!(["event", "JOB_INFO", "CONNECT", 9, {"path": "/a.gcode", "start": null}]),
            json!(["attr", "job_id", 0]),
            json!(["event", "INFO", "WUI", null, {}]),
            j(60, json!({"command": "SEND_INFO"})),
            json!(["telemetry", {"temp_bed": 61}]),
            json!(["run"]),
            json!(["telemetry", {"temp_bed": 62}]),
        ]),
        // get_info, its MMU and sheets, the headers
        ready(vec![
            json!(["get_info"]),
            json!(["attr", "firmware", "3.14.1-8237"]),
            json!(["attr", "api_key", "key"]),
            json!(["attr", "mbl", [0.1, -0.2, 0.0]]),
            json!(["attr", "sheet_settings", [{"name": "Smooth", "z_offset": -0.8}]]),
            json!(["attr", "active_sheet", 0]),
            json!(["attr", "mmu_enabled", true]),
            json!(["attr", "mmu_fw", "3.0.3"]),
            json!(["attr", "mmu_type", "MMU3"]),
            json!(["attr", "network_info", {"lan_ipv4": "192.168.1.5", "hostname": "mk3"}]),
            json!(["get_info"]),
            json!(["attr", "mmu_enabled", false]),
            json!(["get_info"]),
            json!(["headers", 1.5]),
            json!(["attr", "software", "0.8.1"]),
            json!(["headers", 2.0]),
            json!(["attr", "software", ""]),
            json!(["headers", 3.0]),
            json!(["connect_url", "connect.prusa3d.com", true, 0]),
            json!(["connect_url", "192.168.1.7", false, 8460]),
        ]),
        // no MMU support
        json!({"type": "I3MK3", "sn": SN, "fingerprint": FP, "token": TOKEN,
               "mmu_supported": false, "ops": [["get_info"], ["attr", "mmu_enabled", true],
               ["get_info"]]}),
        // not initialised: nothing without a token, then rejected until SN, fingerprint, type
        json!({"type": null, "sn": null, "fingerprint": null, "ops": [
            ["telemetry", {"temp_bed": 1}],
            ["set_state", "IDLE", "MARLIN", null, {}],
            ["set_connection", "http://server:8000", TOKEN],
            ["telemetry", {"temp_bed": 2}],
            ["frame", "J00000001{\"command\": \"SEND_INFO\"}"],
            ["headers", 1.0],
            ["get_info"],
            ["set_sn", SN],
            ["set_sn", "other"],
            ["frame", "J00000002{\"command\": \"SEND_INFO\"}"],
            ["set_fingerprint", FP],
            ["set_fingerprint", "x"],
            ["set_type", "SL1"],
            ["set_type", "I3MK3"],
            ["telemetry", {"temp_bed": 3}],
            ["frame", "J00000003{\"command\": \"SEND_INFO\"}"],
            ["run"],
        ]}),
        // an empty SN and fingerprint count as not set
        json!({"type": "I3MK3S", "sn": "", "fingerprint": "", "token": TOKEN, "ops": [
            ["frame", "J00000001{\"command\": \"SEND_INFO\"}"],
            ["telemetry", {"temp_bed": 1}],
        ]}),
    ]
}

#[test]
fn identical_to_prusalink() {
    let cases = cases();
    let Some(theirs) = python::run(include_str!("driver_g1.py"), &json!({ "cases": cases })) else {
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
