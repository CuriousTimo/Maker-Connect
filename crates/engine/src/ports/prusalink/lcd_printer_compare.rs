//! Section L (`link_lcd_printer.rs`) proved by running PrusaLink: `identical_to_prusalink` runs the
//! same operations through `driver_lcd_printer.py` (PrusaLink's own `LCDPrinter`,
//! `printer_adapter/lcd_printer.py`, `3eb1917`, not started; `time` a clock the case sets; the
//! model the parts it reads; the SDK's own `Transfer`; PrusaLink's own `Settings` of a file;
//! PrusaLink's and the SDK's own conditions) and through ours (the same, `with_clock`), and compares
//! per operation the result or the error and the state: the carousel, each screen with its
//! conditions, the times, `ignore`, `current_line`, the event queue and every instruction.
//!
//! `tick` is the body of `_lcd_printer`'s loop without its wait (the event, `whats_going_on`, the
//! next line printed): the thread itself, its wait and `stop` are not run here.
//!
//! The conditions are one process-wide store with the SDK's chain, and a second printer module
//! cannot be made in a process (`conditions.rs`, difference 1): the comparison runs in a test
//! process of its own (`lcd_child`), the cases one after another on one module, each starting with
//! every condition set OK.
//!
//! **Not covered:** Python's int or float of a number (a screen's `scroll_delay=5`, ours `5.0`:
//! both are compared as floats); the thread (`start`, `_lcd_printer`'s wait, `stop`, `wait_stopped`); a
//! `None` serial queue; `unidecode` beyond ASCII (its own port, `unidecode.rs`).

use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};

use maker_connect_sdk::conditions::{CHAIN, CondState, Condition};
use maker_connect_sdk::consts::{State, TransferType};
use maker_connect_sdk::printer::Printer;
use serde_json::{Value, json};

use super::carousel::LCDLine;
use super::conditions::Conditions;
use super::config::Settings;
use super::helpers::SerialQueue;
use super::instruction::Instruction;
use super::link_lcd_printer::LCDPrinter;
use super::model::Model;
use super::model_classes::JobState;
use super::module_data_classes::{FilePrinterData, IPUpdaterData, JobData, StateManagerData};
use crate::ports::prusalink::python;

#[derive(Default)]
struct Queue(Mutex<Vec<Value>>);

impl SerialQueue for Queue {
    fn enqueue_one(&self, instruction: Arc<Instruction>, to_front: bool) {
        self.0.lock().unwrap().push(json!([
            instruction.message(),
            to_front,
            instruction.to_checksum
        ]));
        instruction.sent();
        instruction.confirm(false);
    }
    fn enqueue_list(&self, _: Vec<Arc<Instruction>>, _: bool) {
        panic!("lcd_printer.py enqueues one at a time");
    }
}

fn line_json(line: Option<&LCDLine>) -> Value {
    line.map_or(Value::Null, |l| {
        json!([l.text, l.delay, l.chime_gcode, l.resets_idle, l.ends_at])
    })
}

fn by_name(module: &Conditions, name: &str) -> Condition {
    match name {
        "ROOT_COND" => module.root_cond,
        "DEVICE" => module.device,
        "PHY" => module.phy,
        "LAN" => module.lan,
        "SERIAL" => module.serial,
        "RPI_ENABLED" => module.rpi_enabled,
        "ID" => module.id,
        "UPGRADED" => module.upgraded,
        "FW" => module.fw,
        "SN" => module.sn,
        "JOB_ID" => module.job_id,
        "HW" => module.hw,
        "INTERNET" => CHAIN.internet,
        "HTTP" => CHAIN.http,
        "TOKEN" => CHAIN.token,
        "API" => CHAIN.api,
        other => panic!("{other}"),
    }
}

const NAMES: [&str; 16] = [
    "ROOT_COND",
    "DEVICE",
    "PHY",
    "LAN",
    "SERIAL",
    "RPI_ENABLED",
    "ID",
    "UPGRADED",
    "FW",
    "SN",
    "JOB_ID",
    "HW",
    "INTERNET",
    "HTTP",
    "TOKEN",
    "API",
];

fn model() -> Model {
    let mut model = Model::new();
    model.job = Some(Arc::new(Mutex::new(JobData {
        job_id: None,
        job_id_offset: 0,
        already_sent: None,
        job_start_cmd_id: None,
        selected_file_path: None,
        selected_file_m_timestamp: None,
        selected_file_size: None,
        printing_file_byte: None,
        path_incomplete: None,
        from_sd: None,
        inbuilt_reporting: None,
        last_job_path: None,
        job_state: JobState::Idle,
    })));
    model.file_printer = Some(Arc::new(Mutex::new(FilePrinterData {
        file_path: String::new(),
        pp_file_path: String::new(),
        printing: false,
        recovering: false,
        paused: false,
        was_stopped: false,
        power_panic: false,
        recovery_ready: false,
        enqueued: Default::default(),
        gcode_number: 0,
    })));
    model.state_manager = Some(Arc::new(Mutex::new(StateManagerData {
        base_state: State::Idle,
        printing_state: None,
        override_state: None,
        last_state: State::Idle,
        current_state: State::Idle,
        state_history: Default::default(),
        awaiting_error_reason: false,
    })));
    model.ip_updater = Some(Arc::new(Mutex::new(IPUpdaterData::default())));
    model
}

fn run_case(module: &Arc<Conditions>, case: &Value) -> Value {
    let now = Arc::new(Mutex::new(case["start"].as_f64().unwrap()));
    for name in NAMES {
        by_name(module, name).set_state(CondState::Ok).unwrap();
    }
    module.use_connect_errors(case["use_connect"].as_bool().unwrap());
    let queue = Arc::new(Queue::default());
    let model = Arc::new(Mutex::new(model()));
    let settings = Settings::new(std::path::Path::new(case["settings"].as_str().unwrap())).unwrap();
    let settings = Arc::new(Mutex::new(settings));
    let printer = Printer::new(None, None, None, true).unwrap();
    let clock = now.clone();
    let lcd = LCDPrinter::with_clock(
        Some(queue.clone()),
        model.clone(),
        settings,
        printer.clone(),
        case["printer_number"].as_str().map(str::to_owned),
        module.clone(),
        Arc::new(move || *clock.lock().unwrap()),
    );
    let screens = [
        lcd.print_screen,
        lcd.wizard_screen,
        lcd.wait_screen,
        lcd.error_screen,
        lcd.upload_screen,
        lcd.ready_screen,
        lcd.idle_screen,
        lcd.recovery_screen,
    ];
    let index = |id: usize| screens.iter().position(|s| *s == id).unwrap();
    let ids = |set: &mut dyn Iterator<Item = usize>| {
        let mut v: Vec<usize> = set.map(index).collect();
        v.sort();
        json!(v)
    };
    let tick = || -> Result<(), maker_connect_gcode_metadata::py::PyErr> {
        let handler = lcd.event_queue.lock().unwrap().pop_front();
        if let Some(handler) = handler {
            handler(&lcd);
        }
        lcd.whats_going_on()?;
        if lcd.should_advance_carousel() {
            let at = *now.lock().unwrap();
            let line = lcd.state().carousel.get_next(at);
            lcd.state().current_line = line.clone();
            if let Some(mut line) = line {
                lcd._print(&mut line, None)?;
                lcd.state().current_line = Some(line);
            }
        }
        Ok(())
    };
    let mut steps = vec![];
    for op in case["ops"].as_array().unwrap() {
        let s = |i: usize| op[i].as_str().unwrap();
        let mut result = Value::Null;
        let outcome: Result<(), maker_connect_gcode_metadata::py::PyErr> = (|| {
            match s(0) {
                "now" => *now.lock().unwrap() = op[1].as_f64().unwrap(),
                "model" => {
                    let m = model.lock().unwrap();
                    for (key, value) in op[1].as_object().unwrap() {
                        match key.as_str() {
                            "job_state" => {
                                m.job.as_ref().unwrap().lock().unwrap().job_state = {
                                    let v = value.as_str().unwrap();
                                    *JobState::ALL.iter().find(|j| j.value() == v).unwrap()
                                }
                            }
                            "selected_file_path" => {
                                m.job.as_ref().unwrap().lock().unwrap().selected_file_path =
                                    value.as_str().map(str::to_owned)
                            }
                            "recovering" => {
                                m.file_printer.as_ref().unwrap().lock().unwrap().recovering =
                                    value.as_bool().unwrap()
                            }
                            "recovery_ready" => {
                                m.file_printer
                                    .as_ref()
                                    .unwrap()
                                    .lock()
                                    .unwrap()
                                    .recovery_ready = value.as_bool().unwrap()
                            }
                            "current_state" => {
                                m.state_manager
                                    .as_ref()
                                    .unwrap()
                                    .lock()
                                    .unwrap()
                                    .current_state = value.as_str().unwrap().parse().unwrap()
                            }
                            "local_ip" => {
                                m.ip_updater.as_ref().unwrap().lock().unwrap().local_ip =
                                    value.as_str().map(str::to_owned)
                            }
                            "speed" => {}
                            other => panic!("{other}"),
                        }
                    }
                    drop(m);
                    if let Some(speed) = op[1].get("speed") {
                        model.lock().unwrap().latest_telemetry.speed = speed.as_i64();
                    }
                }
                "cond" => by_name(module, s(1))
                    .set_state(match s(2) {
                        "OK" => CondState::Ok,
                        _ => CondState::Nok,
                    })
                    .unwrap(),
                "transfer" => {
                    let transfer = &printer.transfer;
                    {
                        let mut data = transfer.data();
                        data.type_ = s(1).parse::<TransferType>().unwrap();
                        data.size = op[2].as_i64();
                    }
                    transfer.set_transferred(op[3].as_i64().unwrap());
                }
                "whats_going_on" => lcd.whats_going_on()?,
                "tick" => tick()?,
                "should_advance" => result = json!(lcd.should_advance_carousel()),
                "wait_interval" => result = json!(lcd.get_wait_interval()),
                "lcd_updated" => {
                    let fired = super::instruction::Match {
                        groups: vec![],
                        names: vec![],
                    };
                    lcd.lcd_updated(Some(&fired))
                }
                "print_message" => {
                    let at = *now.lock().unwrap();
                    lcd.print_message(LCDLine::plain(s(1), at))
                }
                "reset_error_grace" => lcd.reset_error_grace(),
                "progress" => {
                    result = json!(LCDPrinter::_get_progress_graphic(
                        op[1].as_f64().unwrap(),
                        s(2).parse::<TransferType>().unwrap()
                    ))
                }
                "print" => {
                    let at = *now.lock().unwrap();
                    let chime = op[4]
                        .as_array()
                        .map(|a| a.iter().map(|g| g.as_str().unwrap().to_owned()).collect());
                    let mut line = LCDLine::new(
                        s(1),
                        op[2].as_f64().unwrap(),
                        op[3].as_bool().unwrap(),
                        chime,
                        at,
                    );
                    lcd._print(&mut line, None)?
                }
                other => panic!("{other}"),
            }
            Ok(())
        })();
        if let Err(e) = outcome {
            result = json!([e.class_name(), e.message()]);
        }
        let state = lcd.state();
        let carousel = &state.carousel;
        steps.push(json!([result, {
            "enabled": ids(&mut carousel.enabled_screens.iter().copied()),
            "active_set": ids(&mut carousel.active_set.iter().copied()),
            "active_screens": carousel.active_screens.iter().map(|s| index(*s)).collect::<Vec<_>>(),
            "current": carousel.current_screen.map(index),
            "to_rewind": carousel.to_rewind,
            "messages": carousel.messages.iter().map(|m| line_json(Some(m))).collect::<Vec<_>>(),
            "screens": screens.iter().map(|&id| {
                let s = &carousel.screens[id];
                json!([s.text, s.changed, s.priority, s.to_chime, s.scroll_delay,
                       s.first_line_extra, s.scroll_amount, s.last_line_extra, s.conditions])
            }).collect::<Vec<_>>(),
            "ignore_errors_to": state.ignore_errors_to,
            "network_error_at": state.network_error_at,
            "fw_msg_end_at": state.fw_msg_end_at,
            "idle_from": state.idle_from,
            "ignore": state.ignore,
            "current_line": line_json(state.current_line.as_ref()),
            "events": lcd.event_queue.lock().unwrap().len(),
            "notified": lcd.notiff_event.is_set(),
            "log": std::mem::take(&mut *queue.0.lock().unwrap()),
        }]));
    }
    json!(steps)
}

/// The settings files: a wizard to show (no type, no user) and a set up one (MK3S with a user).
fn settings_files(directory: &std::path::Path) -> Vec<String> {
    [
        ("wizard.ini", "[printer]\n"),
        (
            "done.ini",
            "[printer]\ntype = MK3S\n\n[service::local]\nusername = maker\ndigest = abc\n",
        ),
        (
            "chime.ini",
            "[printer]\ntype = MK3S\nnetwork_error_chime = True\n\n[service::local]\nusername = maker\ndigest = abc\n",
        ),
    ]
    .iter()
    .map(|(name, text)| {
        let path = directory.join(name);
        std::fs::write(&path, text).unwrap();
        path.to_str().unwrap().to_owned()
    })
    .collect()
}

fn cases(files: &[String]) -> Vec<Value> {
    let (wizard, done, chime) = (&files[0], &files[1], &files[2]);
    let tick = || json!(["tick"]);
    let mut cases = vec![];
    // the wizard: no LAN, LAN without an IP, with one, a printer number; then set up
    cases.push(
        json!({"start": 100.0, "use_connect": false, "settings": wizard,
            "printer_number": null, "ops": [
            ["whats_going_on"], ["cond", "LAN", "NOK"], ["whats_going_on"], ["cond", "LAN", "OK"],
            ["whats_going_on"], tick(), ["model", {"local_ip": "192.168.1.20"}], ["whats_going_on"],
            tick(), ["now", 105.0], tick(), ["now", 200.0], tick(), tick(), ["should_advance"],
            ["wait_interval"],
        ]}),
    );
    cases.push(
        json!({"start": 100.0, "use_connect": false, "settings": wizard,
            "printer_number": "3", "ops": [
            ["model", {"local_ip": "10.0.0.7"}], tick(), ["now", 120.0], tick(),
        ]}),
    );
    // printing: the file name, a semicolon, recovery, the error over it, finished
    cases.push(json!({"start": 50.0, "use_connect": false, "settings": done,
        "printer_number": null, "ops": [
        ["model", {"job_state": "IN_PROGRESS", "selected_file_path": "/usb/dir/a;b long name of a print.gcode", "current_state": "PRINTING", "local_ip": "10.1.1.1"}],
        tick(), ["now", 53.0], tick(), ["now", 60.0], tick(), tick(), ["now", 80.0], tick(),
        ["model", {"recovering": true}], tick(), ["model", {"recovering": false}], tick(),
        ["model", {"job_state": "IN_PROGRESS", "selected_file_path": null}], tick(),
        ["model", {"job_state": "ENDING", "selected_file_path": "/x.gcode"}], tick(),
        ["model", {"job_state": "IDLE", "current_state": "FINISHED"}], ["now", 90.0], tick(),
    ]}));
    // errors: within the grace (the wait screen), after it, while printing, resolved, a
    // network error held back for 20 s, with and without its chime, one not in ERROR_MESSAGES
    for (settings, use_connect) in [(done, false), (chime, true)] {
        cases.push(
            json!({"start": 0.0, "use_connect": use_connect, "settings": settings,
                "printer_number": null, "ops": [
                ["model", {"local_ip": "10.2.2.2"}], ["cond", "FW", "NOK"], tick(), ["now", 5.0],
                tick(), ["now", 15.0], tick(), ["now", 16.0], tick(), ["now", 22.0], tick(),
                ["now", 40.0], tick(),
                ["model", {"current_state": "PRINTING", "job_state": "IN_PROGRESS"}], ["now", 41.0],
                tick(), ["cond", "FW", "OK"], tick(), ["now", 50.0], tick(),
                ["cond", "LAN", "NOK"], tick(), ["now", 55.0], tick(), ["now", 70.0], tick(),
                ["now", 75.0], tick(),
                ["now", 90.0], tick(), ["cond", "LAN", "OK"], tick(),
                ["cond", "HTTP", "NOK"], ["now", 100.0], tick(), ["now", 125.0], tick(),
                ["cond", "HTTP", "OK"], ["cond", "SERIAL", "NOK"], ["now", 130.0], tick(),
                ["cond", "SERIAL", "OK"], ["cond", "DEVICE", "NOK"], tick(), ["now", 160.0], tick(),
                ["reset_error_grace"], tick(), ["now", 200.0], tick(),
            ]}),
        );
    }
    // the other Connect errors' texts (679f49c): API and INTERNET, each past its 20 s
    cases.push(json!({"start": 0.0, "use_connect": true, "settings": done,
        "printer_number": null, "ops": [
        ["model", {"local_ip": "10.2.2.2"}], ["now", 16.0], tick(),
        ["cond", "API", "NOK"], tick(), ["now", 37.0], tick(), ["cond", "API", "OK"], tick(),
        ["cond", "INTERNET", "NOK"], tick(), ["now", 58.0], tick(), ["cond", "INTERNET", "OK"],
        tick(),
    ]}));
    // uploads: progress in each direction, in a printing state, finished, stopped
    cases.push(json!({"start": 0.0, "use_connect": false, "settings": done,
        "printer_number": null, "ops": [
        ["transfer", "FROM_WEB", 1000, 0], tick(), ["transfer", "FROM_WEB", 1000, 437], tick(),
        ["transfer", "TO_CONNECT", 200, 199], tick(), ["model", {"current_state": "PAUSED"}],
        tick(), ["transfer", "NO_TRANSFER", 200, 200], tick(), tick(),
        ["model", {"current_state": "IDLE"}], ["transfer", "FROM_CLIENT", null, 0], tick(),
        ["transfer", "NO_TRANSFER", 300, 10], tick(), tick(),
        ["transfer", "FROM_SLICER", 0, 0], tick(),
    ]}));
    // ready, recovery, idle (and the easter egg), firmware messages, our own messages
    cases.push(json!({"start": 0.0, "use_connect": false, "settings": done,
        "printer_number": "7", "ops": [
        ["model", {"current_state": "READY", "local_ip": "172.16.0.5"}], tick(), ["now", 3.0],
        tick(), ["model", {"current_state": "IDLE"}], tick(), ["now", 30.0], tick(),
        ["now", 45.0], tick(), ["model", {"speed": 42}], tick(), ["now", 47.0], tick(),
        ["model", {"speed": 100}], tick(), ["lcd_updated"], ["lcd_updated"], ["lcd_updated"],
        ["should_advance"], ["wait_interval"], tick(), ["now", 60.0], ["should_advance"],
        tick(), ["model", {"recovery_ready": true}], tick(),
        ["model", {"recovery_ready": false}], tick(), ["print_message", "Hello there"], tick(),
        tick(), ["cond", "LAN", "NOK"], ["now", 100.0], tick(),
    ]}));
    // _print and the progress graphic on their own
    let mut ops = vec![
        json!(["print", "Žluťoučký kůň", 3.0, true, ["M300 P1 S1"]]),
        json!(["print", "plain", 5.0, false, null]),
    ];
    for (progress, kind) in [
        (0.0, "FROM_WEB"),
        (5.0, "FROM_CONNECT"),
        (7.2, "FROM_PRINTER"),
        (49.9, "FROM_SLICER"),
        (50.0, "FROM_CLIENT"),
        (92.85, "TO_CONNECT"),
        (95.0, "TO_CLIENT"),
        (99.6, "NO_TRANSFER"),
        (100.0, "FROM_WEB"),
        (2.5, "FROM_WEB"),
        (12.5, "TO_CLIENT"),
        (7.0, "FROM_WEB"),
        (63.0, "TO_CONNECT"),
        (0.4, "FROM_WEB"),
        (100.4, "FROM_WEB"),
    ] {
        ops.push(json!(["progress", progress, kind]));
    }
    cases.push(json!({"start": 0.0, "use_connect": false, "settings": done,
        "printer_number": null, "ops": ops}));
    cases
}

/// The comparison, in this test process: the child of [`identical_to_prusalink`].
#[test]
#[ignore = "run by identical_to_prusalink in a process of its own"]
fn lcd_child() {
    let module = Arc::new(Conditions::new().expect("the one printer module of this process"));
    let directory = PathBuf::from(std::env::var("MC_LCD_DIR").unwrap());
    let files = settings_files(&directory);
    let cases = cases(&files);
    let Some(theirs) = python::run(
        include_str!("driver_lcd_printer.py"),
        &json!({ "cases": cases }),
    ) else {
        return;
    };
    for (number, (case, their)) in cases.iter().zip(theirs.as_array().unwrap()).enumerate() {
        let ours = run_case(&module, case);
        for (step, (a, b)) in their
            .as_array()
            .unwrap()
            .iter()
            .zip(ours.as_array().unwrap())
            .enumerate()
        {
            let (a, b) = (floats(a), floats(b));
            if a != b {
                let diff = field_diff(&a, &b);
                panic!("case {number} op {step}: {}\n{diff}", case["ops"][step]);
            }
        }
    }
}

/// Every number as a float: Python passes the screens' delays as ints (`scroll_delay=5`), ours
/// are `f64`; the same value.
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

/// The fields that differ, theirs then ours.
fn field_diff(theirs: &Value, ours: &Value) -> String {
    let mut out = String::new();
    if theirs[0] != ours[0] {
        out += &format!("result: {} / {}\n", theirs[0], ours[0]);
    }
    for (key, value) in theirs[1].as_object().unwrap() {
        if *value != ours[1][key] {
            out += &format!("{key}: {value}\n  ours: {}\n", ours[1][key]);
        }
    }
    out
}

#[test]
fn identical_to_prusalink() {
    let directory = std::env::temp_dir().join(format!("mc-lcd-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "ports::prusalink::lcd_printer_compare::lcd_child",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("MC_LCD_DIR", &directory)
        .output()
        .unwrap();
    std::fs::remove_dir_all(&directory).unwrap();
    let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{text}");
    assert!(text.contains("1 passed"), "{text}");
    // the child says so when it had no Python to compare with; it passes then, as `python::run` does
    if text.contains("not compared") {
        eprintln!("{text}");
    }
}
