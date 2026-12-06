//! PrusaLink has no unit tests of `printer_polling.py`, `auto_telemetry.py`'s update loop or
//! `keepalive.py`'s loop beyond what the other test files port. Section F1 is proved here by
//! running PrusaLink: `identical_to_prusalink` sends the same cases through `driver_f1.py`
//! (PrusaLink's own `PrinterPolling`, `AutoTelemetry`, `PrintStatDoubler` and `Keepalive`, one
//! per case) and through ours, and compares, after each operation, the result or the error, the
//! log (what is enqueued, the handlers, the telemetry, the printer's info events) and the state
//! (every watched item's value and validity, the printer's attributes, the conditions).

use std::collections::VecDeque;

use maker_connect_sdk::files::File;
use serde_json::json;

use super::*;
use crate::ports::prusalink::auto_telemetry::AutoTelemetry;
use crate::ports::prusalink::instruction::Instruction;
use crate::ports::prusalink::job::JobPrinter;
use crate::ports::prusalink::keepalive::Keepalive;
use crate::ports::prusalink::module_data_classes::{
    IPUpdaterData, Port, SerialAdapterData, StateManagerData,
};
use crate::ports::prusalink::print_stat_doubler::{PrintInfoHandler, PrintStatDoubler};
use crate::ports::prusalink::python;
use crate::ports::prusalink::regular_expressions as regexes;
use crate::ports::prusalink::serial_parser::{Fired, Handler, RegexPairing};
use crate::ports::prusalink::state_manager::Parser;
use crate::ports::prusalink::updatable::Update;

type Log = Arc<Mutex<Vec<Value>>>;

fn push(log: &Log, entry: Value) {
    log.lock().unwrap().push(entry);
}

const NAMES: [&str; 9] = [
    "TEMPERATURE_REGEX",
    "HEATING_REGEX",
    "HEATING_HOTEND_REGEX",
    "POSITION_REGEX",
    "FAN_REGEX",
    "PRINT_INFO_REGEX",
    "CONFIRMATION_REGEX",
    "SD_PRESENT_REGEX",
    "SD_EJECTED_REGEX",
];

fn named(name: &str) -> &'static Regex {
    match name {
        "TEMPERATURE_REGEX" => &regexes::TEMPERATURE_REGEX,
        "HEATING_REGEX" => &regexes::HEATING_REGEX,
        "HEATING_HOTEND_REGEX" => &regexes::HEATING_HOTEND_REGEX,
        "POSITION_REGEX" => &regexes::POSITION_REGEX,
        "FAN_REGEX" => &regexes::FAN_REGEX,
        "PRINT_INFO_REGEX" => &regexes::PRINT_INFO_REGEX,
        "CONFIRMATION_REGEX" => &regexes::CONFIRMATION_REGEX,
        "SD_PRESENT_REGEX" => &regexes::SD_PRESENT_REGEX,
        "SD_EJECTED_REGEX" => &regexes::SD_EJECTED_REGEX,
        other => panic!("pattern {other}"),
    }
}

fn found(regex: &Regex, line: &str) -> Option<Arc<Match>> {
    re_match(regex, line).map(|c| Arc::new(Match::new(regex, &c)))
}

struct AnsweringQueue {
    log: Log,
    answers: Mutex<VecDeque<Vec<String>>>,
    /// The keepalive's events: set when something is enqueued, so one turn of its loop ends
    stop: Mutex<Option<Weak<Keepalive>>>,
}

impl SerialQueue for AnsweringQueue {
    fn enqueue_one(&self, instruction: Arc<Instruction>, to_front: bool) {
        push(
            &self.log,
            json!(["enqueue", instruction.message(), to_front]),
        );
        instruction.sent();
        let answer = self.answers.lock().unwrap().pop_front().unwrap_or_default();
        for line in answer {
            for regex in &instruction.capturing_regexps {
                if let Some(m) = found(regex, &line) {
                    instruction.output_captured(m);
                }
            }
        }
        instruction.confirm(true);
        if let Some(keepalive) = self.stop.lock().unwrap().as_ref().and_then(Weak::upgrade) {
            keepalive.quit_evt.set();
            keepalive.wait_evt.set();
        }
    }

    fn enqueue_list(&self, instruction_list: Vec<Arc<Instruction>>, to_front: bool) {
        for instruction in instruction_list {
            self.enqueue_one(instruction, to_front);
        }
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
            r#match: found(regex, text),
        });
    }
}

struct LoggedPasser(Log);

impl SetTelemetry for LoggedPasser {
    fn set_telemetry(&self, new_telemetry: &Telemetry) -> Result<(), PyErr> {
        push(&self.0, json!(["set_telemetry", new_telemetry.dict(true)]));
        Ok(())
    }
}

impl ResetValue for LoggedPasser {
    fn reset_value(&self, key_path: &[String]) -> Result<(), PyErr> {
        push(&self.0, json!(["reset_value", key_path]));
        Ok(())
    }
}

#[derive(Default)]
struct Attrs {
    type_: Option<PrinterType>,
    sn: Option<String>,
    fingerprint: Option<String>,
    firmware: Option<String>,
    network_info: Option<Map<String, Value>>,
    nozzle_diameter: Option<f64>,
}

struct WorldPrinter {
    log: Log,
    attrs: Mutex<Attrs>,
}

impl PollingPrinter for WorldPrinter {
    fn type_(&self) -> Option<PrinterType> {
        self.attrs.lock().unwrap().type_
    }
    fn set_type(&self, value: PrinterType) -> Result<(), String> {
        self.attrs.lock().unwrap().type_ = Some(value);
        Ok(())
    }
    fn sn(&self) -> Option<String> {
        self.attrs.lock().unwrap().sn.clone()
    }
    fn set_sn(&self, value: &str) -> Result<(), String> {
        self.attrs.lock().unwrap().sn = Some(value.to_owned());
        Ok(())
    }
    fn set_fingerprint(&self, value: &str) -> Result<(), String> {
        self.attrs.lock().unwrap().fingerprint = Some(value.to_owned());
        Ok(())
    }
    fn set_firmware(&self, value: &str) {
        self.attrs.lock().unwrap().firmware = Some(value.to_owned());
    }
    fn set_network_info(&self, value: Map<String, Value>) {
        self.attrs.lock().unwrap().network_info = Some(value);
    }
    fn set_nozzle_diameter(&self, value: f64) {
        self.attrs.lock().unwrap().nozzle_diameter = Some(value);
    }
    fn send_info(&self) -> Result<(), PyErr> {
        push(&self.log, json!(["send_info"]));
        Ok(())
    }
}

impl JobPrinter for WorldPrinter {
    fn fs_get(&self, _: &str) -> Option<File> {
        None
    }
    fn mbl(&self) -> Option<Vec<f64>> {
        None
    }
}

struct LoggedPolling(Log);

impl PrintInfoHandler for LoggedPolling {
    fn print_info_handler(&self, matches: &[Arc<Match>]) -> Result<(), PyErr> {
        let found: Vec<Value> = matches
            .iter()
            .map(|m| json!([m.named("mode"), m.named("progress")]))
            .collect();
        push(&self.0, json!(["print_info", found]));
        Ok(())
    }
}

fn error(error: &PyErr) -> Value {
    json!([error.class_name(), error.message()])
}

fn sheets(value: &[Sheet]) -> Value {
    json!(
        value
            .iter()
            .map(
                |s| json!({"name": s.name, "z_offset": s.z_offset, "bed_temp": s.bed_temp,
                "pinda_temp": s.pinda_temp})
            )
            .collect::<Vec<_>>()
    )
}

fn item<V: WatchedValue>(item: &WatchedItem<V>, json: impl Fn(V) -> Value) -> Value {
    json!([item.value().map(json), item.state.lock().unwrap().valid])
}

fn items(p: &PrinterPolling) -> Value {
    let int = |v: i64| json!(v);
    let boolean = |v: bool| json!(v);
    json!({
        "network_info": item(&p.network_info, |v| v),
        "printer_type": item(&p.printer_type, int),
        "firmware_version": item(&p.firmware_version, |v| json!(v)),
        "nozzle_diameter": item(&p.nozzle_diameter, |v| json!(v)),
        "serial_number": item(&p.serial_number, |v| json!(v)),
        "sheet_settings": item(&p.sheet_settings, |v| sheets(&v)),
        "active_sheet": item(&p.active_sheet, int),
        "mmu_connected": item(&p.mmu_connected, boolean),
        "mmu_version": item(&p.mmu_version, |v| json!(v)),
        "job_id": item(&p.job_id, int),
        "print_mode": item(&p.print_mode, |v| json!(v.value())),
        "mbl": item(&p.mbl, |v| v),
        "flash_air": item(&p.flash_air, boolean),
        "speed_multiplier": item(&p.speed_multiplier, int),
        "flow_multiplier": item(&p.flow_multiplier, int),
        "print_progress": item(&p.print_progress, int),
        "progress_broken": item(&p.progress_broken, boolean),
        "time_remaining": item(&p.time_remaining, int),
        "time_broken": item(&p.time_broken, boolean),
        "filament_change_in": item(&p.filament_change_in, int),
        "inaccurate_estimates": item(&p.inaccurate_estimates, boolean),
        "print_state": item(&p.print_state, |v| json!(v.map(|s| s.value()))),
        "mixed_path": item(&p.mixed_path, |v| json!(v)),
        "byte_position": item(&p.byte_position, |(a, b)| json!([a, b])),
        "progress_from_bytes": item(&p.progress_from_bytes, int),
        "sd_seconds_printing": item(&p.sd_seconds_printing, int),
        "time_remaining_guesstimate": item(&p.time_remaining_guesstimate, |v| json!(v)),
        "total_filament": item(&p.total_filament, int),
        "total_print_time": item(&p.total_print_time, int),
    })
}

fn run_polling(case: &Value, log: &Log, queue: Arc<AnsweringQueue>) -> Vec<Value> {
    let conditions = PollingConditions {
        fw: Condition::new("FW", "FW", None, None, 1).unwrap(),
        id: Condition::new("ID", "ID", None, None, 1).unwrap(),
        job_id: Condition::new("JOB_ID", "JOB_ID", None, None, 1).unwrap(),
        sn: Condition::new("SN", "SN", None, None, 1).unwrap(),
    };
    let printer = Arc::new(WorldPrinter {
        log: log.clone(),
        attrs: Mutex::new(Attrs::default()),
    });
    let mut model = Model::new();
    model.ip_updater = Some(Arc::new(Mutex::new(IPUpdaterData {
        local_ip: None,
        local_ip6: None,
        mac: None,
        is_wireless: false,
        update_ip_on: 0.0,
        ssid: None,
        hostname: None,
        username: None,
        digest: None,
    })));
    model.serial_adapter = Some(Arc::new(Mutex::new(SerialAdapterData::default())));
    model.state_manager = Some(Arc::new(Mutex::new(StateManagerData {
        base_state: maker_connect_sdk::consts::State::Idle,
        printing_state: None,
        override_state: None,
        last_state: maker_connect_sdk::consts::State::Idle,
        current_state: maker_connect_sdk::consts::State::Idle,
        state_history: Default::default(),
        awaiting_error_reason: false,
    })));
    let model = Arc::new(Mutex::new(model));
    let job = Arc::new(Job::new(queue.clone(), model.clone(), printer.clone()));
    let parser = Arc::new(NamedParser {
        log: log.clone(),
        handlers: Mutex::new(vec![]),
    });
    let sd_card = SDCard::new(queue.clone(), parser, model.clone()).unwrap();
    let p = PrinterPolling::new(
        queue.clone(),
        printer.clone(),
        model.clone(),
        Arc::new(LoggedPasser(log.clone())),
        job,
        sd_card,
        conditions,
    )
    .unwrap();

    let state = || {
        let attrs = printer.attrs.lock().unwrap();
        let model = model.lock().unwrap();
        json!({
            "items": items(&p),
            "printer": {
                "type": attrs.type_.map(|t| { let (a, b, c) = t.value(); json!([a, b, c]) }),
                "sn": attrs.sn, "fingerprint": attrs.fingerprint, "firmware": attrs.firmware,
                "nozzle_diameter": attrs.nozzle_diameter, "network_info": attrs.network_info,
            },
            "conditions": {
                "FW": p.conditions.fw.state().name(), "ID": p.conditions.id.state().name(),
                "JOB_ID": p.conditions.job_id.state().name(), "SN": p.conditions.sn.state().name(),
            },
            "job_id": model.job.as_ref().unwrap().lock().unwrap().job_id,
            "is_flash_air": model.sd_card.as_ref().unwrap().lock().unwrap().is_flash_air,
        })
    };
    let take = || std::mem::take(&mut *log.lock().unwrap());
    let mut steps = vec![json!([null, take(), state()])];
    for op in case["ops"].as_array().unwrap() {
        let kind = op[0].as_str().unwrap();
        let result: Result<Value, PyErr> = (|| {
            match kind {
                "answer" => {
                    let lines = op[1]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|l| l.as_str().unwrap().to_owned())
                        .collect();
                    queue.answers.lock().unwrap().push_back(lines);
                }
                "gather" => {
                    return Ok(match op[1].as_str().unwrap() {
                        "_get_network_info" => p.get_network_info()?,
                        "_get_printer_type" => json!(p.get_printer_type()?),
                        "_get_firmware_version" => json!(p.get_firmware_version()?),
                        "_get_nozzle_diameter" => json!(p.get_nozzle_diameter()?),
                        "_get_serial_number" => json!(p.get_serial_number()?),
                        "_get_sheet_settings" => sheets(&p.get_sheet_settings()?),
                        "get_active_sheet" => json!(p.get_active_sheet()?),
                        "_get_mmu_version" => json!(p.get_mmu_version()?),
                        "_get_job_id" => json!(p.get_job_id()?),
                        "_get_mbl" => p.get_mbl()?,
                        "_get_flash_air" => json!(p.get_flash_air()?),
                        "_get_print_mode" => json!(p.get_print_mode()?.value()),
                        "_get_speed_multiplier" => json!(p.get_speed_multiplier()?),
                        "_get_flow_multiplier" => json!(p.get_flow_multiplier()?),
                        "_get_print_info" => match p.get_print_info() {
                            Ok(v) => json!(v),
                            Err(GatherError::SideEffectOnly) => json!(["SideEffectOnly", ""]),
                            Err(GatherError::Raised(e)) => return Err(e),
                        },
                        "_get_m27" => json!(p.get_m27()?.map(|s| s.value())),
                        "_get_total_filament" => json!(p.get_total_filament()?),
                        "_get_total_print_time" => json!(p.get_total_print_time()?),
                        other => panic!("gatherer {other}"),
                    });
                }
                "validate" => {
                    let value = &op[3];
                    return Ok(json!(match op[1].as_str().unwrap() {
                        "_validate_serial_number" => {
                            p.validate_serial_number(value.as_str().unwrap())?
                        }
                        "_validate_printer_type" => {
                            p.validate_printer_type(&value.as_i64().unwrap())?
                        }
                        "_validate_fw_version" => PrinterPolling::validate_fw_version(
                            &value.as_str().unwrap().to_owned(),
                        )?,
                        "_validate_mbl" => PrinterPolling::validate_mbl(value)?,
                        "_validate_percent" => {
                            PrinterPolling::validate_percent(&value.as_i64().unwrap())?
                        }
                        "_validate_progress" => {
                            PrinterPolling::validate_progress(&value.as_i64().unwrap())?
                        }
                        "_validate_time_till" => {
                            PrinterPolling::validate_time_till(&value.as_i64().unwrap())?
                        }
                        other => panic!("validator {other}"),
                    }));
                }
                "set" => {
                    let u = &p.item_updater;
                    let v = &op[2];
                    match op[1].as_str().unwrap() {
                        "speed_multiplier" => {
                            u.set_value(&p.speed_multiplier, v.as_i64().unwrap())?
                        }
                        "print_progress" => u.set_value(&p.print_progress, v.as_i64().unwrap())?,
                        "progress_broken" => {
                            u.set_value(&p.progress_broken, v.as_bool().unwrap())?
                        }
                        "time_broken" => u.set_value(&p.time_broken, v.as_bool().unwrap())?,
                        "sd_seconds_printing" => {
                            u.set_value(&p.sd_seconds_printing, v.as_i64().unwrap())?
                        }
                        "byte_position" => u.set_value(
                            &p.byte_position,
                            (v[0].as_i64().unwrap(), v[1].as_i64().unwrap()),
                        )?,
                        "print_mode" => u.set_value(
                            &p.print_mode,
                            [PrintMode::Silent, PrintMode::Normal, PrintMode::Auto]
                                .into_iter()
                                .find(|m| m.value() == v.as_str().unwrap())
                                .unwrap(),
                        )?,
                        "mmu_connected" => u.set_value(&p.mmu_connected, v.as_bool().unwrap())?,
                        "job_id" => u.set_value(&p.job_id, v.as_i64().unwrap())?,
                        "flash_air" => u.set_value(&p.flash_air, v.as_bool().unwrap())?,
                        "printer_type" => u.set_value(&p.printer_type, v.as_i64().unwrap())?,
                        "firmware_version" => {
                            u.set_value(&p.firmware_version, v.as_str().unwrap().to_owned())?
                        }
                        "serial_number" => {
                            u.set_value(&p.serial_number, v.as_str().unwrap().to_owned())?
                        }
                        other => panic!("set {other}"),
                    }
                }
                "print_info" => {
                    let matches: Vec<Arc<Match>> = op[1]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|l| found(&regexes::PRINT_INFO_REGEX, l.as_str().unwrap()).unwrap())
                        .collect();
                    p.print_info_handler(&matches)?;
                }
                "printer_type" => {
                    printer.attrs.lock().unwrap().type_ = op[1].as_i64().map(|code| {
                        PRINTER_TYPES
                            .iter()
                            .find(|(c, _)| *c == code)
                            .map(|(_, t)| *t)
                            .unwrap()
                    });
                }
                "printer_sn" => {
                    printer.attrs.lock().unwrap().sn = op[1].as_str().map(str::to_owned);
                }
                "speed" => model.lock().unwrap().latest_telemetry.speed = op[1].as_i64(),
                "ip" => {
                    let model = model.lock().unwrap();
                    let mut ip = model.ip_updater.as_ref().unwrap().lock().unwrap();
                    for (key, value) in op[1].as_object().unwrap() {
                        let text = value.as_str().map(str::to_owned);
                        match key.as_str() {
                            "local_ip" => ip.local_ip = text,
                            "local_ip6" => ip.local_ip6 = text,
                            "mac" => ip.mac = text,
                            "ssid" => ip.ssid = text,
                            "hostname" => ip.hostname = text,
                            "username" => ip.username = text,
                            "digest" => ip.digest = text,
                            "is_wireless" => ip.is_wireless = value.as_bool().unwrap(),
                            other => panic!("ip {other}"),
                        }
                    }
                }
                "port_sn" => {
                    let model = model.lock().unwrap();
                    model
                        .serial_adapter
                        .as_ref()
                        .unwrap()
                        .lock()
                        .unwrap()
                        .using_port = op[1].as_str().map(|sn| {
                        Arc::new(Mutex::new(Port {
                            sn: Some(sn.to_owned()),
                            ..Port::default()
                        }))
                    });
                }
                "polling_ok" => p.polling_ok()?,
                "polling_not_ok" => p.polling_not_ok()?,
                other => panic!("unknown operation {other}"),
            }
            Ok(Value::Null)
        })();
        let result = match result {
            Ok(value) => value,
            Err(e) => error(&e),
        };
        steps.push(json!([result, take(), state()]));
    }
    steps
}

fn run_case(case: &Value) -> Vec<Value> {
    let log: Log = Arc::new(Mutex::new(vec![]));
    let queue = Arc::new(AnsweringQueue {
        log: log.clone(),
        answers: Mutex::new(VecDeque::new()),
        stop: Mutex::new(None),
    });
    let take = || std::mem::take(&mut *log.lock().unwrap());
    let parser = Arc::new(NamedParser {
        log: log.clone(),
        handlers: Mutex::new(vec![]),
    });
    let mut steps = vec![];
    match case["module"].as_str().unwrap() {
        "polling" => return run_polling(case, &log, queue),
        "auto" => {
            let model = Arc::new(Mutex::new(Model::new()));
            let module = AutoTelemetry::new(
                parser.as_ref(),
                queue.clone(),
                model,
                Arc::new(LoggedPasser(log.clone())),
            )
            .unwrap();
            steps.push(json!([null, take(), {}]));
            for op in case["ops"].as_array().unwrap() {
                let result = match op[0].as_str().unwrap() {
                    "line" => {
                        parser.line(op[1].as_str().unwrap(), op[2].as_str().unwrap());
                        Ok(())
                    }
                    "turn_reporting_on" => module.turn_reporting_on(),
                    "proper_stop" => module.proper_stop(),
                    "update" => module.update(),
                    other => panic!("unknown operation {other}"),
                };
                let result = result.map_or_else(|e| error(&e), |()| Value::Null);
                steps.push(json!([result, take(), {}]));
            }
        }
        "doubler" => {
            let module =
                PrintStatDoubler::new(parser.as_ref(), Arc::new(LoggedPolling(log.clone())))
                    .unwrap();
            let state = || json!({"matches": module.matches.lock().unwrap().len()});
            steps.push(json!([null, take(), state()]));
            for op in case["ops"].as_array().unwrap() {
                match op[0].as_str().unwrap() {
                    "line" => parser.line(op[1].as_str().unwrap(), op[2].as_str().unwrap()),
                    other => panic!("unknown operation {other}"),
                }
                steps.push(json!([null, take(), state()]));
            }
        }
        _ => {
            let module = Keepalive::new(queue.clone());
            *queue.stop.lock().unwrap() = Some(Arc::downgrade(&module));
            let state = || json!({"mode": module.mode().value()});
            steps.push(json!([null, take(), state()]));
            for op in case["ops"].as_array().unwrap() {
                let result = match op[0].as_str().unwrap() {
                    "set_use_connect" => {
                        module.set_use_connect(op[1].as_bool().unwrap());
                        Ok(())
                    }
                    "keepalive" => {
                        module.quit_evt.clear();
                        module.keepalive()
                    }
                    other => panic!("unknown operation {other}"),
                };
                let result = result.map_or_else(|e| error(&e), |()| Value::Null);
                steps.push(json!([result, take(), state()]));
            }
        }
    }
    steps
}

/// D3 output lines of `bytes` from `address` (16 bytes a line), as `D3_OUTPUT_REGEX` reads them
/// (`tests/test_regular_expressions.py:301`, `"0d0e  00 01 02 ff"`).
fn d3_lines(address: u32, bytes: &[u8]) -> Vec<String> {
    bytes
        .chunks(16)
        .enumerate()
        .map(|(i, chunk)| {
            let data: Vec<String> = chunk.iter().map(|b| format!("{b:02x}")).collect();
            format!("{:04x}  {}", address as usize + i * 16, data.join(" "))
        })
        .collect()
}

/// The cases: every gatherer with the answers of `test_regular_expressions.py`, wrong answers,
/// the validators, the values that set off other items (byte position, SD time, broken progress
/// and time, the print mode), print info from both modes, and the other three modules.
fn cases() -> Vec<Value> {
    let mut sheets_data = vec![];
    for (i, name) in [
        "Smooth1", "Smooth2", "Textur1", "Textur2", "Satin  ", "NylonPA", "Custom1", "Custom2",
    ]
    .iter()
    .enumerate()
    {
        sheets_data.extend_from_slice(name.as_bytes());
        let z: u16 = if i == 0 {
            0
        } else if i == 1 {
            0xffff
        } else {
            65000 - i as u16 * 100
        };
        sheets_data.extend_from_slice(&z.to_le_bytes());
        sheets_data.push(60 + i as u8);
        sheets_data.push(35);
    }
    let sheets_lines = d3_lines(0x0d49, &sheets_data);
    let normal =
        "NORMAL MODE: Percent done: 42; print time remaining in mins: 17; Change in mins: -1";
    let silent =
        "SILENT MODE: Percent done: 41; print time remaining in mins: 20; Change in mins: 5";
    let wrong =
        "NORMAL MODE: Percent done: 142; print time remaining in mins: 17; Change in mins: -1";
    let type_codes: Vec<Value> = [
        "250", "20250", "252", "20252", "300", "20300", "30300", "302", "20302", "30302", "10302",
    ]
    .iter()
    .flat_map(|code| {
        [
            json!(["answer", [code]]),
            json!(["gather", "_get_printer_type"]),
        ]
    })
    .collect();
    vec![
        {
            let mut ops = vec![];
            for part in [
                json!([
                    ["answer", ["302"]],
                    ["gather", "_get_printer_type"],
                    ["answer", ["20300"]],
                    ["gather", "_get_printer_type"],
                    ["answer", ["abc"]],
                    ["gather", "_get_printer_type"],
                    ["answer", ["3.13.2-6046"]],
                    ["gather", "_get_firmware_version"],
                    ["answer", ["0.4"]],
                    ["gather", "_get_nozzle_diameter"],
                    ["answer", ["4"]],
                    ["gather", "_get_nozzle_diameter"],
                    ["gather", "_get_serial_number"],
                    ["printer_type", 302],
                    ["answer", ["CZPX1234X567XK89012"]],
                    ["gather", "_get_serial_number"],
                    ["port_sn", "CZPX1234X567XK89013"],
                    ["gather", "_get_serial_number"],
                    ["printer_sn", "CZPX1234X567XK89012"],
                    ["gather", "_get_serial_number"]
                ]),
                json!([
                    [
                        "answer",
                        [
                            sheets_lines[0],
                            sheets_lines[1],
                            sheets_lines[2],
                            sheets_lines[3],
                            sheets_lines[4],
                            sheets_lines[5]
                        ]
                    ],
                    ["gather", "_get_sheet_settings"],
                    ["answer", ["0d48  03"]],
                    ["gather", "get_active_sheet"],
                    ["answer", ["echo:MMU2:<R0 A1f*3a."]],
                    ["answer", ["echo:MMU3:<R1 A2*3."]],
                    ["answer", ["echo:MMU2:<R2 A3*3."]],
                    ["answer", ["echo:MMU2:<R3 A4*3."]],
                    ["gather", "_get_mmu_version"],
                    ["answer", ["0d05  00 00 01 2c"]],
                    ["gather", "_get_job_id"],
                    [
                        "answer",
                        [
                            "Num X,Y: 3,2",
                            "   0.01  -0.02   0.03",
                            "   0.04   0.05  -0.06"
                        ]
                    ],
                    ["gather", "_get_mbl"],
                    ["answer", ["Mesh bed leveling not active."]],
                    ["gather", "_get_mbl"]
                ]),
                json!([["answer", ["0bbb  01"]], ["gather", "_get_flash_air"],
            ["answer", ["0bbb  00"]], ["gather", "_get_flash_air"],
            ["answer", ["0fff  01"]], ["gather", "_get_print_mode"],
            ["answer", ["85%"]], ["gather", "_get_speed_multiplier"],
            ["answer", ["110%"]], ["gather", "_get_flow_multiplier"],
            ["answer", [normal, silent]], ["gather", "_get_print_info"],
            ["answer", ["0ff1  10 27 00 00"]], ["gather", "_get_total_filament"],
            ["answer", ["0ff1  40 00 00 00"]], ["gather", "_get_total_print_time"],
            ["gather", "_get_network_info"],
            ["ip", {"local_ip": "192.168.1.5", "local_ip6": "fe80::1", "mac": "aa:bb",
                "is_wireless": true, "ssid": "home", "hostname": "pi", "username": "u",
                "digest": "d"}],
            ["gather", "_get_network_info"], ["ip", {"is_wireless": false}],
            ["gather", "_get_network_info"]]),
            ] {
                ops.extend(part.as_array().unwrap().clone());
            }
            json!({"module": "polling", "ops": ops})
        },
        json!({"module": "polling", "ops": [
            ["answer", ["/dir/file.gco", "SD printing byte 123/4567", "12:05"]],
            ["gather", "_get_m27"],
            ["answer", ["Not SD printing"]], ["gather", "_get_m27"],
            ["answer", ["SD print paused", "SD printing byte 4000/4567"]], ["gather", "_get_m27"],
            ["answer", ["Print saved"]], ["gather", "_get_m27"],
            ["answer", []], ["gather", "_get_m27"],
            ["set", "progress_broken", true], ["set", "byte_position", [2283, 4567]],
            ["set", "time_broken", true], ["set", "sd_seconds_printing", 600],
            ["set", "progress_broken", false], ["set", "print_progress", 25],
            ["set", "sd_seconds_printing", 900], ["set", "time_broken", false],
            ["speed", 50], ["print_info", [normal, silent]], ["set", "print_mode", "SILENT"],
            ["print_info", [normal, silent]], ["print_info", [wrong]], ["speed", 200],
            ["print_info", [silent]], ["set", "speed_multiplier", 100],
            ["set", "flash_air", true], ["set", "job_id", 300]]}),
        json!({"module": "polling", "ops": [
            ["validate", "_validate_serial_number", "serial_number", "CZPX1234X567XK89012"],
            ["validate", "_validate_serial_number", "serial_number", "rubbish"],
            ["printer_sn", "CZPX1234X567XK89013"],
            ["validate", "_validate_serial_number", "serial_number", "CZPX1234X567XK89012"],
            ["validate", "_validate_printer_type", "printer_type", 302],
            ["validate", "_validate_printer_type", "printer_type", 999],
            ["printer_type", 300],
            ["validate", "_validate_printer_type", "printer_type", 302],
            ["validate", "_validate_fw_version", "firmware_version", "3.13.2-6046"],
            ["validate", "_validate_fw_version", "firmware_version", "3.9.0-1000"],
            ["validate", "_validate_mbl", "mbl", {"shape": [2, 2], "data": [1.0, 2.0, 3.0, 4.0]}],
            ["validate", "_validate_mbl", "mbl", {"shape": [2, 2], "data": [1.0]}],
            ["validate", "_validate_percent", "speed_multiplier", 999],
            ["validate", "_validate_percent", "speed_multiplier", 1000],
            ["validate", "_validate_progress", "print_progress", 100],
            ["validate", "_validate_progress", "print_progress", -1],
            ["validate", "_validate_time_till", "time_remaining", 0],
            ["validate", "_validate_time_till", "time_remaining", -5]]}),
        // M862.2 Q of every printer type code, with and without the MMU (PrusaLink's
        // `tests/test_printer_polling.py` `PRINTERS`, a437557/862fcd1): `mmu_connected` and the
        // type
        json!({"module": "polling", "ops": type_codes}),
        // The MMU switched on and off at runtime (`test_mmu_switched_at_runtime`): its version is
        // read, then forgotten
        json!({"module": "polling", "ops": [
            ["set", "mmu_connected", false], ["set", "mmu_connected", true],
            ["set", "mmu_connected", true], ["set", "mmu_connected", false],
            ["set", "mmu_connected", true]]}),
        json!({"module": "polling", "ops": [
            ["set", "printer_type", 302], ["set", "mmu_connected", false],
            ["set", "firmware_version", "3.14.1-8237"],
            ["set", "serial_number", "CZPX1234X567XK89012"], ["polling_not_ok"],
            ["polling_ok"]]}),
        json!({"module": "auto", "ops": [
            ["line", "TEMPERATURE_REGEX",
                "T:215.0 /215.0 B:60.0 /60.0 T0:215.0 /215.0 @:30 B@:40 P:35.5 A:36.1"],
            ["line", "TEMPERATURE_REGEX", "T:-1.0 /0.0 B:20.0 /0.0 T0:-1.0 /0.0 @:0 B@:0"],
            ["line", "HEATING_REGEX", "T:200.5 E:0 B:55.2"],
            ["line", "HEATING_HOTEND_REGEX", "T:200.5 E:0 W:12"],
            ["line", "POSITION_REGEX",
                "X:10.00 Y:20.50 Z:0.30 E:-1.00 Count X: 800.00 Y:1640.00 Z:120.00 E:-5.00"],
            ["line", "FAN_REGEX", "E0:4590 RPM PRN1:0 RPM E0@:255 PRN1@:128"],
            ["update"], ["turn_reporting_on"], ["update"], ["proper_stop"]]}),
        json!({"module": "doubler", "ops": [
            ["line", "PRINT_INFO_REGEX", normal], ["line", "CONFIRMATION_REGEX", "ok"],
            ["line", "PRINT_INFO_REGEX", normal], ["line", "PRINT_INFO_REGEX", silent],
            ["line", "PRINT_INFO_REGEX", silent]]}),
        json!({"module": "keepalive", "ops": [
            ["keepalive"], ["set_use_connect", true], ["keepalive"], ["set_use_connect", false],
            ["keepalive"]]}),
    ]
}

#[test]
fn identical_to_prusalink() {
    let cases = cases();
    let Some(theirs) = python::run(include_str!("../driver_f1.py"), &json!({ "cases": cases }))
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
