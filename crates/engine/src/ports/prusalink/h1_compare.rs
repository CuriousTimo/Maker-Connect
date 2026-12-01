//! Section H1 (#254) proved by running PrusaLink: `identical_to_prusalink` runs the same cases
//! through `driver_h1.py` (PrusaLink's own commands of `command_handlers.py`, `171148ce`, with the
//! singletons a `Command` asks for replaced by fakes, as `tests/test_command_handlers.py`'s
//! `components` fixture replaces them) and through ours (`command_handlers.rs`, with the same fakes),
//! and compares the result of `run_command()` or the error, every call on the fakes in order, and
//! the state after.
//!
//! **Not covered:** `UpgradeLink` (not ported, `command_handlers.rs`), `CommandQueue`'s thread
//! (`command/tests.rs` ports `test_command_queue.py`), and the waits' timing: a state that is not
//! reached or a boot that does not come is a command whose `quit_evt` is set or whose timeout is
//! short, on both sides.

use std::sync::{Arc, Mutex};

use fancy_regex::Regex;
use maker_connect_gcode_metadata::py::PyErr;
use maker_connect_sdk::consts::{Source, State};
use maker_connect_sdk::files::File;
use serde_json::{Map, Value, json};

use super::blinker::Signal;
use super::command::{
    CommandContext, CommandError, CommandJob, CommandPrinter, CommandRun, CommandSerialAdapter,
    CommandSerialQueue, CommandStateManager, FilePrinterOps,
};
use super::command_handlers::*;
use super::helpers::SerialQueue;
use super::instruction::{Instruction, Match};
use super::model::Model;
use super::model_classes::{JobState, SDState};
use super::module_data_classes::{
    FilePrinterData, JobData, Port, SDCardData, SerialAdapterData, StateManagerData,
};
use super::regular_expressions as regexes;
use super::serial_parser::{Fired, Handler, RegexPairing, re_match};
use super::state_manager::{Parser, StateChange, StateChanged, StateSources};
use crate::ports::prusalink::python;

type Log = Arc<Mutex<Vec<Value>>>;

fn push(log: &Log, entry: Value) {
    log.lock().unwrap().push(entry);
}

fn state(name: &str) -> State {
    name.parse().unwrap()
}

fn name_of(regex: &Regex) -> &'static str {
    let names: [(&'static str, &Regex); 6] = [
        ("OPEN_RESULT_REGEX", &regexes::OPEN_RESULT_REGEX),
        ("REJECTION_REGEX", &regexes::REJECTION_REGEX),
        ("D3_OUTPUT_REGEX", &regexes::D3_OUTPUT_REGEX),
        ("PRINTER_BOOT_REGEX", &regexes::PRINTER_BOOT_REGEX),
        ("RESET_ACTIVATED_REGEX", &regexes::RESET_ACTIVATED_REGEX),
        ("RESET_DEACTIVATED_REGEX", &regexes::RESET_DEACTIVATED_REGEX),
    ];
    names
        .into_iter()
        .find(|(_, r)| r.as_str() == regex.as_str())
        .unwrap()
        .0
}

struct Fakes {
    case: Value,
    log: Log,
    signal: Signal<StateChanged>,
}

struct Queue(Arc<Fakes>);

impl SerialQueue for Queue {
    fn enqueue_one(&self, instruction: Arc<Instruction>, to_front: bool) {
        let fakes = &self.0;
        let message = instruction.message();
        push(
            &fakes.log,
            json!(["enqueue", message, to_front, instruction.to_checksum]),
        );
        instruction.sent();
        let answer = &fakes.case["answers"][&message];
        for line in answer["lines"].as_array().into_iter().flatten() {
            let line = line.as_str().unwrap();
            for regex in &instruction.capturing_regexps {
                if let Some(c) = re_match(regex, line) {
                    instruction.output_captured(Arc::new(Match::new(regex, &c)));
                }
            }
        }
        if answer["confirmed"].as_bool().unwrap_or(true) {
            instruction.confirm(false);
        }
        for to_state in fakes.case["reach"][&message]
            .as_array()
            .into_iter()
            .flatten()
        {
            fakes.signal.send(&StateChanged {
                from_state: state(fakes.case["state"].as_str().unwrap()),
                to_state: state(to_state.as_str().unwrap()),
                command_id: None,
                source: None,
                reason: None,
                ready: false,
            });
        }
    }

    fn enqueue_list(&self, instruction_list: Vec<Arc<Instruction>>, to_front: bool) {
        for instruction in instruction_list {
            self.enqueue_one(instruction, to_front);
        }
    }
}

impl CommandSerialQueue for Queue {
    fn set_message_number(&self, number: i64) {
        push(&self.0.log, json!(["message_number", number]));
    }
}

struct Adapter(Arc<Fakes>);

impl CommandSerialAdapter for Adapter {
    fn enable_dtr_resets(&self) -> Result<(), PyErr> {
        push(&self.0.log, json!(["enable_dtr_resets"]));
        Ok(())
    }
    fn disable_dtr_resets(&self) -> Result<(), PyErr> {
        push(&self.0.log, json!(["disable_dtr_resets"]));
        Ok(())
    }
    fn reset_client(&self) -> Result<(), PyErr> {
        push(&self.0.log, json!(["reset_client"]));
        Ok(())
    }
}

struct FakeParser(Arc<Fakes>);

impl Parser for FakeParser {
    fn add_decoupled_handler(&self, regexp: &Regex, handler: &Handler) -> Result<(), PyErr> {
        let name = name_of(regexp);
        push(&self.0.log, json!(["add", name]));
        if self.0.case["fire"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n == name)
        {
            handler(&Fired {
                sender: Arc::new(RegexPairing::new(regexp.clone(), 0.0)),
                r#match: None,
            });
        }
        Ok(())
    }
    fn remove_handler(&self, regexp: &Regex, _: &Handler) -> Result<(), PyErr> {
        push(&self.0.log, json!(["remove", name_of(regexp)]));
        Ok(())
    }
}

struct Printer(Arc<Fakes>);

impl CommandPrinter for Printer {
    fn fs_get(&self, path: &str) -> Option<File> {
        self.0.case["existing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p == path)
            .then(|| File::new("file", false, None, Map::new()))
    }
    fn get_os_path(&self, path: &str) -> Result<String, PyErr> {
        Ok(format!("/os{path}"))
    }
}

fn states(sources: &StateSources) -> Value {
    let mut out: Vec<Value> = sources
        .iter()
        .map(|(state, source)| json!([state.value(), source.map(|s| s.value())]))
        .collect();
    out.sort_by_key(|v| v.to_string());
    Value::Array(out)
}

struct StateManager(Arc<Fakes>);

impl CommandStateManager for StateManager {
    fn get_state(&self) -> State {
        state(self.0.case["state"].as_str().unwrap())
    }
    fn expect_change(&self, change: StateChange) {
        push(
            &self.0.log,
            json!([
                "expect",
                change.command_id,
                states(&change.to_states),
                states(&change.from_states),
                change.default_source.map(|s| s.value()),
                change.reason,
                change.ready
            ]),
        );
    }
    fn stop_expecting_change(&self) {
        push(&self.0.log, json!(["stop_expecting_change"]));
    }
    fn state_changed_signal(&self) -> &Signal<StateChanged> {
        &self.0.signal
    }
    fn printing(&self) -> Result<(), PyErr> {
        push(&self.0.log, json!(["printing"]));
        Ok(())
    }
    fn ready(&self) -> Result<(), PyErr> {
        push(&self.0.log, json!(["ready"]));
        Ok(())
    }
    fn idle(&self) -> Result<(), PyErr> {
        push(&self.0.log, json!(["idle"]));
        Ok(())
    }
}

struct FilePrinter(Arc<Fakes>);

impl FilePrinterOps for FilePrinter {
    fn stop_print(&self) {
        push(&self.0.log, json!(["stop_print"]));
    }
    fn pause(&self) {
        push(&self.0.log, json!(["pause"]));
    }
    fn print(&self, os_path: &str, from_gcode_number: Option<i64>) -> Result<(), PyErr> {
        push(&self.0.log, json!(["print", os_path, from_gcode_number]));
        Ok(())
    }
    fn pp_exists(&self) -> bool {
        self.0.case["pp_exists"].as_bool().unwrap()
    }
}

struct Job(Arc<Fakes>);

impl CommandJob for Job {
    fn set_file_path(
        &self,
        path: &str,
        path_incomplete: bool,
        prepend_sd_storage: bool,
    ) -> Result<(), PyErr> {
        push(
            &self.0.log,
            json!(["set_file_path", path, path_incomplete, prepend_sd_storage]),
        );
        Ok(())
    }
    fn get_job_info_data(&self, for_connect: bool) -> Map<String, Value> {
        push(&self.0.log, json!(["get_job_info_data", for_connect]));
        Map::from_iter([("for_connect".to_owned(), json!(for_connect))])
    }
}

fn model(m: &Value) -> Model {
    let opt_state = |v: &Value| v.as_str().map(state);
    let mut model = Model::new();
    model.state_manager = Some(Arc::new(Mutex::new(StateManagerData {
        base_state: state(m["base_state"].as_str().unwrap()),
        printing_state: opt_state(&m["printing_state"]),
        override_state: opt_state(&m["override_state"]),
        last_state: State::Idle,
        current_state: state(m["current_state"].as_str().unwrap()),
        state_history: Default::default(),
        awaiting_error_reason: false,
    })));
    model.file_printer = Some(Arc::new(Mutex::new(FilePrinterData {
        file_path: String::new(),
        pp_file_path: m["pp_file_path"].as_str().unwrap().to_owned(),
        printing: m["printing"].as_bool().unwrap(),
        recovering: m["recovering"].as_bool().unwrap(),
        paused: false,
        was_stopped: false,
        power_panic: false,
        recovery_ready: false,
        enqueued: Default::default(),
        gcode_number: 0,
    })));
    model.serial_adapter = Some(Arc::new(Mutex::new(SerialAdapterData {
        reset_disabling: m["reset_disabling"].as_bool().unwrap(),
        resets_enabled: m["resets_enabled"].as_bool(),
        using_port: m["using_port"].as_bool().map(|is_rpi_port| {
            Arc::new(Mutex::new(Port {
                is_rpi_port,
                ..Port::default()
            }))
        }),
        ..SerialAdapterData::default()
    })));
    let job = &m["job"];
    model.job = Some(Arc::new(Mutex::new(JobData {
        job_id: job["job_id"].as_i64(),
        job_id_offset: 0,
        already_sent: None,
        job_start_cmd_id: None,
        selected_file_path: job["selected_file_path"].as_str().map(str::to_owned),
        selected_file_m_timestamp: None,
        selected_file_size: None,
        printing_file_byte: None,
        path_incomplete: None,
        from_sd: None,
        inbuilt_reporting: None,
        last_job_path: job["last_job_path"].as_str().map(str::to_owned),
        job_state: match job["job_state"].as_str().unwrap() {
            "IDLE" => JobState::Idle,
            "IN_PROGRESS" => JobState::InProgress,
            "ENDING" => JobState::Ending,
            other => panic!("{other}"),
        },
    })));
    model.sd_card = Some(Arc::new(Mutex::new(SDCardData {
        expecting_insertion: false,
        invalidated: false,
        is_flash_air: false,
        last_updated: 0.0,
        last_checked_flash_air: 0.0,
        sd_state: SDState::Present,
        files: None,
        sfn_to_lfn_paths: Default::default(),
        lfn_to_sfn_paths: m["lfn_to_sfn_paths"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_owned()))
            .collect(),
        mixed_to_lfn_paths: Default::default(),
    })));
    let telemetry = &m["telemetry"];
    model.latest_telemetry.temp_nozzle = telemetry["temp_nozzle"].as_f64();
    model.latest_telemetry.time_printing = telemetry["time_printing"].as_i64();
    model.latest_telemetry.time_remaining = telemetry["time_remaining"].as_i64();
    model.latest_telemetry.progress = telemetry["progress"].as_i64();
    model
}

fn error(error: CommandError) -> Value {
    let class = match &error {
        CommandError::Failed(_) => "CommandFailed",
        CommandError::NotStateToPrint(_) => "NotStateToPrint",
        CommandError::FileNotFound(_) => "FileNotFound",
        CommandError::Py(err) => err.class_name(),
    };
    json!([class, error.message()])
}

fn run_case(case: &Value) -> Value {
    if let Some(pp) = case.get("pp") {
        let path = pp["path"].as_str().unwrap();
        std::fs::create_dir_all(std::path::Path::new(path).parent().unwrap()).unwrap();
        std::fs::write(path, pp["text"].as_str().unwrap()).unwrap();
        let gcode = pp["gcode_path"].as_str().unwrap();
        if pp["gcode_exists"].as_bool().unwrap() {
            std::fs::write(gcode, "G28").unwrap();
        } else {
            let _ = std::fs::remove_file(gcode);
        }
    }
    let fakes = Arc::new(Fakes {
        case: case.clone(),
        log: Arc::new(Mutex::new(vec![])),
        signal: Signal::new(),
    });
    let shared_model = Arc::new(Mutex::new(model(&case["model"])));
    let context = CommandContext {
        serial_queue: Arc::new(Queue(fakes.clone())),
        serial_adapter: Arc::new(Adapter(fakes.clone())),
        serial_parser: Arc::new(FakeParser(fakes.clone())),
        model: shared_model.clone(),
        printer: Arc::new(Printer(fakes.clone())),
        state_manager: Arc::new(StateManager(fakes.clone())),
        file_printer: Arc::new(FilePrinter(fakes.clone())),
        job: Arc::new(Job(fakes.clone())),
    };
    let command_id = case["command_id"].as_i64();
    let source: Source = case["source"].as_str().unwrap().parse().unwrap();
    let args = case["command"].as_array().unwrap();
    let arg = |i: usize| &args[i];
    let parameters = |i: usize| args.get(i).and_then(Value::as_object).cloned();
    let command: Result<Box<dyn CommandRun>, CommandError> = match args[0].as_str().unwrap() {
        "StopPrint" => Ok(Box::new(StopPrint::new(context, command_id, source))),
        "PausePrint" => Ok(Box::new(PausePrint::new(context, command_id, source))),
        "ResumePrint" => Ok(Box::new(ResumePrint::new(context, command_id, source))),
        "StartPrint" => Ok(Box::new(StartPrint::new(
            context,
            arg(1).as_str().unwrap(),
            command_id,
            source,
        ))),
        "ExecuteGcode" => Ok(Box::new(ExecuteGcode::new(
            context,
            arg(1).as_str().unwrap(),
            command_id,
            source,
        ))),
        "SetValue" => Ok(Box::new(SetValue::new(
            context,
            parameters(1),
            command_id,
            source,
        ))),
        "LoadFilament" => Ok(Box::new(LoadFilament::new(
            context,
            parameters(1),
            command_id,
            source,
        ))),
        "UnloadFilament" => Ok(Box::new(UnloadFilament::new(
            context,
            parameters(1),
            command_id,
            source,
        ))),
        "ResetPrinter" => {
            let mut command = ResetPrinter::new(context, command_id, source);
            if let Some(timeout) = case["timeout"].as_f64() {
                command.timeout = timeout;
            }
            Ok(Box::new(command))
        }
        "JobInfo" => Ok(Box::new(JobInfo::new(context, command_id, source))),
        "SetReady" => Ok(Box::new(SetReady::new(context, command_id, source))),
        "CancelReady" => Ok(Box::new(CancelReady::new(context, command_id, source))),
        "RePrint" => {
            RePrint::new(context, command_id, source).map(|c| Box::new(c) as Box<dyn CommandRun>)
        }
        "DisableResets" => Ok(Box::new(DisableResets::new(context, command_id, source))),
        "EnableResets" => Ok(Box::new(EnableResets::new(context, command_id, source))),
        "PPRecovery" => Ok(Box::new(PPRecovery::new(context, command_id, source))),
        other => panic!("{other}"),
    };
    let result = match command {
        Ok(command) => {
            if case["quit"].as_bool().unwrap() {
                command.base().quit_evt.set();
            }
            match command.run_command() {
                Ok(data) => Value::Object(data),
                Err(err) => error(err),
            }
        }
        Err(err) => error(err),
    };
    let resets_enabled = shared_model
        .lock()
        .unwrap()
        .serial_adapter
        .clone()
        .unwrap()
        .lock()
        .unwrap()
        .resets_enabled;
    let log = fakes.log.lock().unwrap().clone();
    json!([result, log, {"resets_enabled": resets_enabled,
                         "receivers": fakes.signal.receivers_len()}])
}

/// A case: the command and its arguments, the state, and what the fakes answer.
fn case(command: Value) -> Value {
    json!({
        "command": command, "command_id": null, "source": "CONNECT", "state": "IDLE",
        "quit": false, "answers": {}, "reach": {}, "fire": [], "existing": [],
        "pp_exists": false,
        "model": {
            "current_state": "IDLE", "base_state": "IDLE", "printing_state": null,
            "override_state": null, "printing": false, "recovering": false,
            "pp_file_path": "", "reset_disabling": false, "resets_enabled": null,
            "using_port": null, "lfn_to_sfn_paths": {},
            "job": {"job_id": null, "selected_file_path": null, "last_job_path": null,
                    "job_state": "IDLE"},
            "telemetry": {"temp_nozzle": null, "time_printing": null, "time_remaining": null,
                          "progress": null},
        },
    })
}

/// `case(command)` with these fields set (`model.x` for the model's).
fn with(command: Value, fields: Value) -> Value {
    let mut out = case(command);
    for (key, value) in fields.as_object().unwrap() {
        match key.strip_prefix("model.") {
            Some("job") => {
                for (k, v) in value.as_object().unwrap() {
                    out["model"]["job"][k] = v.clone();
                }
            }
            Some(k) => out["model"][k] = value.clone(),
            None => out[key] = value.clone(),
        }
    }
    out
}

fn cases() -> Vec<Value> {
    let dir = std::env::temp_dir().join(format!("h1-compare-{}", std::process::id()));
    let pp_path = dir.join("pp.json").to_string_lossy().into_owned();
    let gcode_path = dir.join("a.gcode").to_string_lossy().into_owned();
    let pp_text = json!({"file_path": gcode_path, "connect_path": "/local/a.gcode",
                         "message_number": 100, "gcode_number": 50})
    .to_string();
    let pp = |gcode_exists: bool| {
        json!({"path": pp_path, "text": pp_text, "gcode_path": gcode_path,
               "gcode_exists": gcode_exists})
    };
    let d3 = json!({"lines": ["0F91  05 00 00 00"]});
    let filament = json!({"bed_temperature": 60, "nozzle_temperature": 215});
    let job_ready = json!({"job_id": 7, "selected_file_path": "/local/a.gcode",
                           "job_state": "IN_PROGRESS"});
    let mut cases = vec![
        // stop, pause, resume: reached, already there, not reached, wrong state
        with(
            json!(["StopPrint"]),
            json!({"state": "PRINTING", "command_id": 3,
            "model.current_state": "PRINTING", "model.printing": true,
            "reach": {"M603": ["PAUSED", "STOPPED"]}}),
        ),
        with(json!(["StopPrint"]), json!({})),
        with(
            json!(["StopPrint"]),
            json!({"state": "PRINTING", "quit": true,
            "model.current_state": "PRINTING"}),
        ),
        with(
            json!(["PausePrint"]),
            json!({"state": "PRINTING", "command_id": 4,
            "source": "USER", "model.current_state": "PRINTING", "model.printing": true,
            "reach": {"M601": ["PAUSED"]}}),
        ),
        with(json!(["PausePrint"]), json!({"state": "IDLE"})),
        with(
            json!(["PausePrint"]),
            json!({"state": "PRINTING", "quit": true,
            "model.current_state": "PRINTING"}),
        ),
        with(
            json!(["ResumePrint"]),
            json!({"state": "PAUSED", "model.current_state": "PAUSED",
            "reach": {"M602": ["IDLE", "PRINTING"]}}),
        ),
        with(json!(["ResumePrint"]), json!({"state": "PRINTING"})),
        with(
            json!(["ResumePrint"]),
            json!({"state": "PAUSED", "model.current_state": "PAUSED",
            "answers": {"M602": {"confirmed": false}}, "quit": true}),
        ),
        // start print: refused, local, missing, SD long and short names, open failed
        with(
            json!(["StartPrint", "/local/a.gcode"]),
            json!({"model.printing_state": "PRINTING"}),
        ),
        with(
            json!(["StartPrint", "/local/a.gcode"]),
            json!({"model.override_state": "ATTENTION", "state": "ATTENTION"}),
        ),
        with(
            json!(["StartPrint", "/local/a.gcode"]),
            json!({"existing": ["/local/a.gcode"], "command_id": 9, "source": "WUI"}),
        ),
        with(json!(["StartPrint", "/local/missing.gcode"]), json!({})),
        with(
            json!(["StartPrint", "/SD Card/Dir/long name.gcode"]),
            json!({
            "model.lfn_to_sfn_paths": {"/Dir/long name.gcode": "/DIR~1/LON~1.GCO"},
            "answers": {"M23 /dir~1/lon~1.gco":
                {"lines": ["File opened: /dir~1/lon~1.gco Size: 12"]}}}),
        ),
        with(
            json!(["StartPrint", "/SD Card/SHORT.GCO"]),
            json!({
            "answers": {"M23 /short.gco": {"lines": ["File opened: short.gco Size: 3"]}}}),
        ),
        with(
            json!(["StartPrint", "/SD Card/bad.gco"]),
            json!({
            "answers": {"M23 /bad.gco": {"lines": ["open failed, File: bad.gco."]}}}),
        ),
        with(
            json!(["StartPrint", "/SD Card/none.gco"]),
            json!({
            "answers": {"M23 /none.gco": {"confirmed": false}}, "quit": true}),
        ),
        with(
            json!(["StartPrint", "/SD Card/forced.gco"]),
            json!({
            "answers": {"M23 /forced.gco": {"lines": ["something else"]}}, "quit": true}),
        ),
        // execute gcode
        with(
            json!(["ExecuteGcode", "G28\r\n\n  \nM104 S200\nG1 X1"]),
            json!({"command_id": 5, "source": "USER"}),
        ),
        with(
            json!(["ExecuteGcode", "G28"]),
            json!({"model.current_state": "PRINTING"}),
        ),
        with(
            json!(["ExecuteGcode", "G28"]),
            json!({"model.current_state": "ERROR"}),
        ),
        with(
            json!(["ExecuteGcode", "X5\nG28"]),
            json!({"answers": {"X5": {"lines": ["Unknown G code: X5"]}}}),
        ),
        with(
            json!(["ExecuteGcode", "G1 E5"]),
            json!({"answers": {"G1 E5": {"lines": ["echo: cold extrusion prevented"]}}}),
        ),
        with(
            json!(["ExecuteGcode", "M117 hi"]),
            json!({"answers": {"M117 hi": {"lines": ["echo:Unknown command: \"M117 hi\""]}}}),
        ),
        with(
            json!(["ExecuteGcode", "G28"]),
            json!({"answers": {"G28": {"confirmed": false}}, "quit": true}),
        ),
        with(json!(["ExecuteGcode", ""]), json!({})),
        // set value
        with(json!(["SetValue", {"speed": 120}]), json!({})),
        with(
            json!(["SetValue", {"flow": 999}]),
            json!({"model.current_state": "PRINTING"}),
        ),
        with(
            json!(["SetValue", {"nozzle_temperature": 210}]),
            json!({"model.current_state": "PRINTING"}),
        ),
        with(
            json!(["SetValue", {"nozzle_temperature": 100}]),
            json!({"model.current_state": "PRINTING"}),
        ),
        with(json!(["SetValue", {"nozzle_temperature": 100}]), json!({})),
        with(json!(["SetValue", {"bed_temperature": 126}]), json!({})),
        with(json!(["SetValue", {"speed": 9}]), json!({})),
        with(json!(["SetValue", {"speed": 50.5}]), json!({})),
        with(json!(["SetValue", {"speed": true}]), json!({})),
        with(json!(["SetValue", {"speed": "50"}]), json!({})),
        with(json!(["SetValue", {"fan": 50}]), json!({})),
        with(json!(["SetValue", {"speed": 50, "flow": 50}]), json!({})),
        with(json!(["SetValue", {}]), json!({})),
        with(json!(["SetValue", null]), json!({})),
        with(
            json!(["SetValue", {"speed": 50}]),
            json!({"model.current_state": "BUSY"}),
        ),
        // filament
        with(json!(["LoadFilament", filament]), json!({})),
        with(
            json!(["LoadFilament", filament]),
            json!({"model.telemetry": {"temp_nozzle": 200.0}}),
        ),
        with(
            json!(["LoadFilament", filament]),
            json!({"model.telemetry": {"temp_nozzle": 190.0}}),
        ),
        with(
            json!(["UnloadFilament", {"bed_temperature": 0, "nozzle_temperature": 230.5}]),
            json!({"model.telemetry": {"temp_nozzle": 100.0}}),
        ),
        with(
            json!(["UnloadFilament", filament]),
            json!({"model.current_state": "ATTENTION"}),
        ),
        with(json!(["LoadFilament", {"bed_temperature": 60}]), json!({})),
        // reset: boot comes, boot does not come, reset mode on the way
        with(
            json!(["ResetPrinter"]),
            json!({"fire": ["PRINTER_BOOT_REGEX"],
            "command_id": 8}),
        ),
        with(json!(["ResetPrinter"]), json!({"timeout": 0.05})),
        with(
            json!(["ResetPrinter"]),
            json!({"fire": ["PRINTER_BOOT_REGEX",
            "RESET_ACTIVATED_REGEX"], "model.reset_disabling": true,
            "model.resets_enabled": false, "model.using_port": false}),
        ),
        with(
            json!(["ResetPrinter"]),
            json!({"fire": ["PRINTER_BOOT_REGEX"],
            "model.reset_disabling": true, "model.resets_enabled": false,
            "model.using_port": false, "timeout": 0.05}),
        ),
        // reset mode
        with(json!(["DisableResets"]), json!({})),
        with(
            json!(["DisableResets"]),
            json!({"model.reset_disabling": true,
            "model.resets_enabled": false}),
        ),
        with(
            json!(["DisableResets"]),
            json!({"model.reset_disabling": true,
            "model.resets_enabled": true}),
        ),
        with(
            json!(["DisableResets"]),
            json!({"model.reset_disabling": true,
            "model.resets_enabled": true, "model.using_port": true}),
        ),
        with(
            json!(["DisableResets"]),
            json!({"model.reset_disabling": true,
            "model.resets_enabled": true, "model.using_port": false,
            "fire": ["RESET_DEACTIVATED_REGEX"]}),
        ),
        with(
            json!(["EnableResets"]),
            json!({"model.reset_disabling": true,
            "model.resets_enabled": false, "model.using_port": false,
            "fire": ["RESET_ACTIVATED_REGEX"]}),
        ),
        with(
            json!(["EnableResets"]),
            json!({"model.reset_disabling": true,
            "model.resets_enabled": null, "model.using_port": false,
            "fire": ["RESET_ACTIVATED_REGEX"]}),
        ),
        // job info
        with(json!(["JobInfo"]), json!({})),
        with(
            json!(["JobInfo"]),
            json!({"model.job": {"job_state": "IN_PROGRESS"}}),
        ),
        with(
            json!(["JobInfo"]),
            json!({"model.job": {"job_state": "ENDING", "job_id": 7}}),
        ),
        with(
            json!(["JobInfo"]),
            json!({"model.job": job_ready,
            "model.current_state": "PRINTING",
            "model.telemetry": {"time_printing": 10, "time_remaining": 20, "progress": 30}}),
        ),
        with(
            json!(["JobInfo"]),
            json!({"model.job": job_ready, "command_id": 12}),
        ),
        // ready
        with(json!(["SetReady"]), json!({"command_id": 2})),
        with(json!(["SetReady"]), json!({"state": "READY"})),
        with(json!(["SetReady"]), json!({"state": "PRINTING"})),
        with(
            json!(["CancelReady"]),
            json!({"model.base_state": "READY", "source": "USER"}),
        ),
        with(json!(["CancelReady"]), json!({})),
        // re-print
        with(
            json!(["RePrint"]),
            json!({"model.job": {"last_job_path": "/local/a.gcode"},
            "existing": ["/local/a.gcode"]}),
        ),
        with(json!(["RePrint"]), json!({})),
        with(
            json!(["RePrint"]),
            json!({"model.printing_state": "PRINTING"}),
        ),
        // power panic recovery
        with(
            json!(["PPRecovery"]),
            json!({"pp_exists": true, "pp": pp(true),
            "model.pp_file_path": pp_path, "answers": {"D3 Ax0f91 C4": d3}}),
        ),
        with(json!(["PPRecovery"]), json!({"model.recovering": true})),
        with(json!(["PPRecovery"]), json!({})),
        with(
            json!(["PPRecovery"]),
            json!({"pp_exists": true,
            "answers": {"D3 Ax0f91 C4": {"lines": ["0F91  zz"]}}, "quit": true}),
        ),
        with(
            json!(["PPRecovery"]),
            json!({"pp_exists": true, "pp": pp(false),
            "model.pp_file_path": pp_path, "answers": {"D3 Ax0f91 C4": d3}}),
        ),
    ];
    // the D-code of the position, as `get_d3_code(0x0F91, 4)` writes it
    let d3_code = crate::ports::prusalink::util::get_d3_code(0x0F91, 4).unwrap();
    for case in &mut cases {
        if let Some(answer) = case["answers"].get("D3 Ax0f91 C4").cloned() {
            case["answers"]
                .as_object_mut()
                .unwrap()
                .remove("D3 Ax0f91 C4");
            case["answers"][&d3_code] = answer;
        }
    }
    cases
}

#[test]
fn identical_to_prusalink() {
    let cases = cases();
    let Some(theirs) = python::run(include_str!("driver_h1.py"), &json!({ "cases": cases })) else {
        return;
    };
    for (number, (case, their)) in cases.iter().zip(theirs.as_array().unwrap()).enumerate() {
        assert_eq!(
            unordered(their),
            unordered(&run_case(case)),
            "case {number}: {}",
            case["command"]
        );
    }
}

/// `f"Couldn't get to any of {state_names} states."` joins a `set` of `State`s: in PrusaLink the
/// order is the set's, which follows the hash of the names and so changes with each process's
/// hash seed. The names are compared sorted.
fn unordered(value: &Value) -> Value {
    let mut value = value.clone();
    if let Some(text) = value[0][1].as_str() {
        if let Some(names) = text
            .strip_prefix("Couldn't get to any of ")
            .and_then(|rest| rest.strip_suffix(" states."))
        {
            let mut names: Vec<&str> = names.split(", ").collect();
            names.sort_unstable();
            value[0][1] = json!(format!(
                "Couldn't get to any of {} states.",
                names.join(", ")
            ));
        }
    }
    value
}
