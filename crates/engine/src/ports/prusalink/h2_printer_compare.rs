//! Section H2 (#255), FilePrinter, proved by running PrusaLink: `identical_to_prusalink` runs the
//! same operations through `driver_h2_printer.py` (PrusaLink's own
//! `printer_adapter/file_printer.py`, `171148ce`, made as `tests/test_file_printer.py`'s `printer`
//! fixture makes it, with its own PrintStats on a counting clock) and through ours
//! (`file_printer.rs` with `link_print_stats.rs`), and compares per operation the result or the
//! error, every queue call, `sleep`, thread and signal in order, and the state after.
//!
//! **Not covered:** a file with lone `\r` line ends: there CPython's `file.tell()` is its
//! `textiowrapper_tell` cookie (position, decoder flags, bytes to feed, chars to skip and EOF
//! packed up to bit 167, e.g. `2**128 + 2**96 + 4`), ours the bytes read (`file_printer.rs`,
//! difference 4); for `\n` and `\r\n` both are the byte offset (compared here). The thread itself (its target runs inline, as `_print`); the parser's
//! handlers (H1 and the unit tests); int and float compared as numbers.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::blinker::Receiver;
use super::file_printer::{FilePrinter, FilePrinterEnv, FilePrinterQueue, PrintThread, Target};
use super::helpers::SerialQueue;
use super::instruction::Instruction;
use super::link_print_stats::{Clock, LinkPrintStats};
use super::model::Model;
use super::model_classes::JobState;
use super::module_data_classes::{JobData, Port, SerialAdapterData};
use super::serial_parser::Handler;
use super::state_manager::Parser;
use crate::ports::prusalink::python;
use crate::ports::python::py_threading::RuntimeError;
use maker_connect_gcode_metadata::py::PyErr;

type Op = Value;

/// What the fakes share: the log, the held instructions, the ops to run, the printer.
struct Fakes {
    case: Value,
    log: Mutex<Vec<Value>>,
    held: Mutex<Vec<(Arc<Instruction>, i64)>>,
    on_enqueue: Mutex<Vec<Value>>,
    on_sleep: Mutex<VecDeque<Value>>,
    printer: Mutex<Option<Arc<FilePrinter>>>,
}

impl Fakes {
    fn push(&self, entry: Value) {
        self.log.lock().unwrap().push(entry);
    }
    fn printer(&self) -> Arc<FilePrinter> {
        self.printer.lock().unwrap().clone().unwrap()
    }
}

struct Queue(Arc<Fakes>);

impl SerialQueue for Queue {
    fn enqueue_one(&self, instruction: Arc<Instruction>, to_front: bool) {
        let fakes = &self.0;
        let message = instruction.message();
        fakes.push(json!([
            "enqueue",
            message,
            to_front,
            instruction.to_checksum
        ]));
        let hold = fakes.case["hold"].as_i64().unwrap();
        if instruction.to_checksum {
            let mut held = fakes.held.lock().unwrap();
            held.retain_mut(|(item, left)| {
                *left -= 1;
                if *left < 0 {
                    item.sent();
                    item.confirm(false);
                    return false;
                }
                true
            });
            if hold != 0 {
                held.push((instruction.clone(), hold - 1));
            } else {
                instruction.sent();
                instruction.confirm(false);
            }
        } else {
            instruction.sent();
            instruction.confirm(false);
        }
        let ops = {
            let mut on_enqueue = fakes.on_enqueue.lock().unwrap();
            on_enqueue
                .iter()
                .position(|item| item[0] == message)
                .map(|i| on_enqueue.remove(i)[1].clone())
        };
        for op in ops.iter().flat_map(|ops| ops.as_array().unwrap()) {
            let _ = do_op(fakes, op);
        }
    }
    fn enqueue_list(&self, _: Vec<Arc<Instruction>>, _: bool) {
        panic!("file_printer.py enqueues one at a time");
    }
}

impl FilePrinterQueue for Queue {
    fn reset_message_number(&self) {
        self.0.push(json!(["reset_message_number"]));
    }
    fn replenish_history(&self, messages: &[&str]) -> Result<(), PyErr> {
        self.0.push(json!(["replenish_history", messages]));
        Ok(())
    }
    fn flush_print_queue(&self) -> Result<(), PyErr> {
        self.0.push(json!(["flush_print_queue"]));
        Ok(())
    }
}

/// `Thread` as the fixture's `make_thread`: a `MagicMock`, not started on its own.
struct MockThread;

impl PrintThread for MockThread {
    fn start(&self) -> Result<(), RuntimeError> {
        Ok(())
    }
    fn is_alive(&self) -> bool {
        true
    }
    fn join(&self) -> Result<(), RuntimeError> {
        Ok(())
    }
}

struct Env(Arc<Fakes>);

impl FilePrinterEnv for Env {
    fn thread(&self, _: Target, from_gcode_number: Option<i64>) -> Box<dyn PrintThread> {
        self.0.push(json!(["thread", [from_gcode_number]]));
        Box::new(MockThread)
    }
    fn sleep(&self, seconds: f64) {
        self.0.push(json!(["sleep", seconds]));
        let ops = self
            .0
            .on_sleep
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| json!([["stop_print"]]));
        for op in ops.as_array().unwrap() {
            let _ = do_op(&self.0, op);
        }
    }
}

/// The parser, a `MagicMock`.
struct MockParser;

impl Parser for MockParser {
    fn add_decoupled_handler(&self, _: &fancy_regex::Regex, _: &Handler) -> Result<(), PyErr> {
        Ok(())
    }
    fn remove_handler(&self, _: &fancy_regex::Regex, _: &Handler) -> Result<(), PyErr> {
        Ok(())
    }
}

fn dir(fakes: &Fakes) -> String {
    fakes.case["dir"].as_str().unwrap().to_owned()
}

fn do_op(fakes: &Fakes, op: &Op) -> Result<Value, PyErr> {
    let printer = fakes.printer();
    let path = |i: usize| format!("{}/{}", dir(fakes), op[i].as_str().unwrap());
    match op[0].as_str().unwrap() {
        "write" => {
            let hex = op[2].as_str().unwrap();
            let bytes: Vec<u8> = (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
                .collect();
            std::fs::write(path(1), bytes).unwrap();
        }
        "remove" => std::fs::remove_file(path(1)).unwrap(),
        "print" => printer.print(&path(1), op[2].as_i64())?,
        "run" => printer.print_file(op[1].as_i64())?,
        "message_number" => printer.serial_message_number_changed(op[1].as_i64().unwrap())?,
        "write_file_stats" => printer.write_file_stats(
            op[1].as_str().unwrap(),
            op[2].as_i64().unwrap(),
            op[3].as_i64().unwrap(),
        )?,
        "pp_exists" => return Ok(json!(printer.pp_exists())),
        "read" => return Ok(std::fs::read_to_string(path(1)).map_or(Value::Null, Value::from)),
        "read_into_log" => {
            let text = std::fs::read_to_string(path(1)).map_or(Value::Null, Value::from);
            fakes.push(json!(["read", text]));
        }
        "pause" => printer.pause(),
        "resume" => printer.resume(),
        "stop_print" => printer.stop_print(),
        "power_panic" => printer.power_panic(),
        "stop" => printer.stop(),
        other => panic!("{other}"),
    }
    Ok(Value::Null)
}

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

fn run(case: &Value) -> Value {
    let directory = dir_of(case);
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    let fakes = Arc::new(Fakes {
        case: case.clone(),
        log: Mutex::default(),
        held: Mutex::default(),
        on_enqueue: Mutex::new(case["on_enqueue"].as_array().unwrap().clone()),
        on_sleep: Mutex::new(
            case["on_sleep"]
                .as_array()
                .unwrap()
                .iter()
                .cloned()
                .collect(),
        ),
        printer: Mutex::default(),
    });
    let now = Arc::new(Mutex::new(case["start"].as_f64().unwrap()));
    let step = case["step"].as_f64().unwrap();
    let clock: Clock = Arc::new(move || {
        let mut now = now.lock().unwrap();
        *now += step;
        *now
    });
    let mut model = Model::new();
    model.job = Some(Arc::new(Mutex::new(JobData {
        job_id: None,
        job_id_offset: 0,
        already_sent: None,
        job_start_cmd_id: None,
        selected_file_path: case["connect_path"].as_str().map(str::to_owned),
        selected_file_m_timestamp: None,
        selected_file_size: None,
        printing_file_byte: None,
        path_incomplete: None,
        from_sd: None,
        inbuilt_reporting: None,
        last_job_path: None,
        job_state: JobState::Idle,
    })));
    model.serial_adapter = Some(Arc::new(Mutex::new(SerialAdapterData {
        using_port: Some(Arc::new(Mutex::new(Port {
            is_rpi_port: case["rpi"].as_bool().unwrap(),
            ..Port::default()
        }))),
        ..SerialAdapterData::default()
    })));
    let model = Arc::new(Mutex::new(model));
    let stats = Arc::new(LinkPrintStats::with_clock(model.clone(), clock));
    let printer = FilePrinter::new_with(
        stats.clone(),
        Arc::new(Queue(fakes.clone())),
        &MockParser,
        model,
        &format!("{directory}/power_panic"),
        Arc::new(Env(fakes.clone())),
    )
    .unwrap();
    *fakes.printer.lock().unwrap() = Some(printer.clone());

    // a receiver per signal, logging its keyword arguments
    let mut receivers: Vec<Box<dyn std::any::Any>> = vec![];
    macro_rules! log_signal {
        ($signal:ident, $kwargs:expr) => {{
            let fakes = fakes.clone();
            let receiver: Arc<Receiver<_>> = Arc::new(move |args: &_| {
                #[allow(clippy::redundant_closure_call)]
                let kwargs: Value = ($kwargs)(args);
                fakes.push(json!(["signal", stringify!($signal), kwargs]));
            });
            printer.$signal.connect(&receiver, false);
            receivers.push(Box::new(receiver));
        }};
    }
    log_signal!(new_print_started_signal, |_: &()| json!({}));
    log_signal!(print_stopped_signal, |_: &()| json!({}));
    log_signal!(print_finished_signal, |_: &()| json!({}));
    log_signal!(time_printing_signal, |t: &i64| json!({"time_printing": t}));
    log_signal!(
        byte_position_signal,
        |(c, t): &(i64, i64)| json!({"current": c, "total": t})
    );
    log_signal!(layer_trigger_signal, |_: &()| json!({}));
    log_signal!(recovery_done_signal, |_: &()| json!({}));

    let mut steps = vec![];
    for op in case["ops"].as_array().unwrap() {
        let result =
            do_op(&fakes, op).unwrap_or_else(|err| json!([err.class_name(), err.message()]));
        let data = printer.data.lock().unwrap();
        let state = json!({"printing": data.printing, "paused": data.paused,
            "recovering": data.recovering, "was_stopped": data.was_stopped,
            "power_panic": data.power_panic, "recovery_ready": data.recovery_ready,
            "file_path": data.file_path, "pp_file_path": data.pp_file_path,
            "enqueued": data.enqueued.iter().map(|i| i.message()).collect::<Vec<_>>(),
            "gcode_number": data.gcode_number,
            "stats": stats.data.lock().unwrap().dict(false)});
        drop(data);
        let log = std::mem::take(&mut *fakes.log.lock().unwrap());
        let step = json!([result, log, state])
            .to_string()
            .replace(&directory, "DIR");
        steps.push(serde_json::from_str::<Value>(&step).unwrap());
    }
    // the printer holds the fakes through its queue and env
    *fakes.printer.lock().unwrap() = None;
    drop(receivers);
    numbers(&Value::Array(steps))
}

fn dir_of(case: &Value) -> String {
    case["dir"].as_str().unwrap().to_owned()
}

fn hex(text: &str) -> Value {
    json!(text.bytes().map(|b| format!("{b:02x}")).collect::<String>())
}

fn cases(root: &str) -> Vec<Value> {
    let mut cases: Vec<Value> = vec![];
    let mut add = |hold: i64, ops: Value, on_enqueue: Value, on_sleep: Value| {
        let n = cases.len();
        cases.push(
            json!({"dir": format!("{root}/{n}"), "start": 1000.0, "step": 1.5,
                          "hold": hold, "connect_path": "/local/a.gcode", "rpi": false,
                          "ops": ops, "on_enqueue": on_enqueue, "on_sleep": on_sleep}),
        );
    };
    let lines = |n: usize| -> String { (0..n).map(|i| format!("G1 X{i}\n")).collect() };
    let simple = "; start\nG28\n\nG1 X10 ; move\n;LAYER_CHANGE\nG1 Z0.2\nM104 S200\n";
    let with_m73 = "M73 P0 R10\nG28\nG1 X1\n";
    let print = |content: &str, from: Value| {
        // the power panic file, as `run_print` (`tests/test_file_printer.py:118-124`) writes it
        json!([
            ["write", "a.gcode", hex(content)],
            ["print", "a.gcode", from],
            ["write", "power_panic", hex("{}")],
            ["run", from],
            ["pp_exists"]
        ])
    };
    // whole prints: comments, layer changes, inbuilt stats or not, the stats every 100 gcodes and
    // before the tail, held instructions (at most 2: with 3 held and a stats instruction behind
    // them, `wait_for_queue` waits on one that only a later enqueue would confirm)
    for hold in [0, 1, 2] {
        add(hold, print(simple, json!(null)), json!([]), json!([]));
        add(hold, print(&lines(230), json!(null)), json!([]), json!([]));
    }
    add(0, print(with_m73, json!(null)), json!([]), json!([]));
    add(0, print(&lines(110), json!(null)), json!([]), json!([]));
    add(0, print(&lines(11), json!(null)), json!([]), json!([]));
    add(0, print(&lines(10), json!(null)), json!([]), json!([]));
    add(0, print("", json!(null)), json!([]), json!([]));
    add(
        0,
        print("G28\r\nG1 X1\r\nG1 X2", json!(null)),
        json!([]),
        json!([]),
    );
    add(
        0,
        print("G1 X1\nG1 \u{e9}\n", json!(null)),
        json!([]),
        json!([]),
    );
    // the power panic file: there before a print (removed), a recovery keeps it
    add(
        0,
        json!([
            ["write", "power_panic", hex("{}")],
            ["pp_exists"],
            ["write", "a.gcode", hex(simple)],
            ["print", "a.gcode", null],
            ["pp_exists"],
            ["write", "power_panic", hex("{}")],
            ["run", null],
            ["pp_exists"]
        ]),
        json!([]),
        json!([]),
    );
    // no power panic file at the end: _print_end's os.remove raises
    add(
        0,
        json!([
            ["write", "a.gcode", hex(simple)],
            ["print", "a.gcode", null],
            ["run", null]
        ]),
        json!([]),
        json!([]),
    );
    // printing twice, a missing file
    add(
        0,
        json!([
            ["write", "a.gcode", hex(simple)],
            ["print", "a.gcode", null],
            ["print", "a.gcode", null]
        ]),
        json!([]),
        json!([]),
    );
    add(
        0,
        json!([["print", "none.gcode", null]]),
        json!([]),
        json!([]),
    );
    add(
        0,
        json!([
            ["write", "a.gcode", hex(simple)],
            ["print", "a.gcode", null],
            ["remove", "a.gcode"],
            ["run", null]
        ]),
        json!([]),
        json!([]),
    );
    // pause by M601 and M25 in the file, resume on the second sleep; stop while paused
    let paused = "G28\nM601\nG1 X1\nM25\nG1 X2\n";
    add(
        0,
        print(paused, json!(null)),
        json!([]),
        json!([[], [["resume"]], [["resume"]]]),
    );
    add(
        0,
        print(paused, json!(null)),
        json!([]),
        json!([[["stop_print"]]]),
    );
    // pause, resume and stop from outside while printing
    add(
        0,
        print(&lines(30), json!(null)),
        json!([["G1 X3", [["pause"]]], ["G1 X5", [["stop_print"]]]]),
        json!([[["resume"]]]),
    );
    add(
        2,
        print(&lines(30), json!(null)),
        json!([["G1 X7", [["stop_print"]]]]),
        json!([]),
    );
    add(
        0,
        print(&lines(30), json!(null)),
        json!([["G1 X4", [["power_panic"]]]]),
        json!([]),
    );
    add(
        0,
        print(&lines(30), json!(null)),
        json!([["G1 X4", [["stop"]], ["G1 X5", [["stop"]]]]]),
        json!([]),
    );
    // the message number written while printing, with instructions held or not
    for hold in [0, 1, 2] {
        add(
            hold,
            json!([
                ["write", "a.gcode", hex(&lines(12))],
                ["print", "a.gcode", null],
                ["write", "power_panic", hex("{}")],
                ["run", null],
                ["read", "power_panic"]
            ]),
            json!([
                [
                    "G1 X2",
                    [["message_number", 100], ["read_into_log", "power_panic"]]
                ],
                [
                    "G1 X9",
                    [["message_number", 107], ["read_into_log", "power_panic"]]
                ]
            ]),
            json!([]),
        );
    }
    // power panic recovery: from a gcode number, history, pause until resumed
    for from in [0, 1, 5, 150, 300] {
        add(
            0,
            print(&format!("; header\n{}", lines(220)), json!(from)),
            json!([]),
            json!([[["resume"]]]),
        );
    }
    add(
        0,
        print(&lines(5), json!(3)),
        json!([]),
        json!([[["stop_print"]]]),
    );
    // write_file_stats on its own; pause and resume outside a print
    add(
        0,
        json!([
            ["write_file_stats", "/home/a.gcode", 100, 25],
            ["read", "power_panic"],
            ["pause"],
            ["pause"],
            ["resume"],
            ["stop_print"],
            ["power_panic"],
            ["resume"],
            ["stop"]
        ]),
        json!([]),
        json!([]),
    );
    cases
}

#[test]
fn identical_to_prusalink() {
    let root = std::env::temp_dir().join(format!("h2-printer-{}", std::process::id()));
    let root = root.to_string_lossy().into_owned();
    let their_cases = cases(&format!("{root}-py"));
    let our_cases = cases(&format!("{root}-rs"));
    let Some(theirs) = python::run(
        include_str!("driver_h2_printer.py"),
        &json!({ "cases": their_cases }),
    ) else {
        return;
    };
    for (number, (case, their)) in our_cases.iter().zip(theirs.as_array().unwrap()).enumerate() {
        assert_eq!(numbers(their), run(case), "case {number}: {case}");
    }
    let _ = std::fs::remove_dir_all(format!("{root}-py"));
    let _ = std::fs::remove_dir_all(format!("{root}-rs"));
}
