//! Fakes of the components a command uses, as PrusaLink's command tests mock them
//! (`tests/test_command_handlers.py`'s `components` fixture).

use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use fancy_regex::Regex;
use maker_connect_gcode_metadata::py::PyErr;
use maker_connect_sdk::consts::State;
use maker_connect_sdk::files::File;
use serde_json::{Map, Value};

use super::*;
use crate::ports::prusalink::instruction::{Instruction, Match};
use crate::ports::prusalink::model_classes::JobState;
use crate::ports::prusalink::module_data_classes::{
    FilePrinterData, JobData, SerialAdapterData, StateManagerData,
};
use crate::ports::prusalink::serial_parser::{Fired, Handler, RegexPairing};

/// An answer to one enqueued instruction: its matches and whether it is confirmed.
pub struct Answer {
    pub matches: Vec<Arc<Match>>,
    pub confirmed: bool,
}

type Hook = Box<dyn Fn(&str) + Send + Sync>;

/// `MonitoredSerialQueue`: records each message (and `to_front`), answers and confirms it.
#[derive(Default)]
pub struct FakeQueue {
    pub sent: Mutex<Vec<(String, bool)>>,
    pub answers: Mutex<VecDeque<Answer>>,
    pub message_numbers: Mutex<Vec<i64>>,
    pub on_enqueue: Mutex<Option<Hook>>,
}

impl FakeQueue {
    pub fn messages(&self) -> Vec<String> {
        self.sent
            .lock()
            .unwrap()
            .iter()
            .map(|(m, _)| m.clone())
            .collect()
    }

    pub fn answer(&self, matches: Vec<Arc<Match>>, confirmed: bool) {
        self.answers
            .lock()
            .unwrap()
            .push_back(Answer { matches, confirmed });
    }
}

impl SerialQueue for FakeQueue {
    fn enqueue_one(&self, instruction: Arc<Instruction>, to_front: bool) {
        let message = instruction.message();
        self.sent.lock().unwrap().push((message.clone(), to_front));
        let answer = self.answers.lock().unwrap().pop_front();
        let confirmed = match answer {
            Some(answer) => {
                for r#match in answer.matches {
                    instruction.output_captured(r#match);
                }
                answer.confirmed
            }
            None => true,
        };
        if confirmed {
            // what the real queue does before the printer's answer arrives
            instruction.sent();
            instruction.confirm(true);
        }
        if let Some(hook) = self.on_enqueue.lock().unwrap().as_ref() {
            hook(&message);
        }
    }

    fn enqueue_list(&self, instruction_list: Vec<Arc<Instruction>>, to_front: bool) {
        for instruction in instruction_list {
            self.enqueue_one(instruction, to_front);
        }
    }
}

impl CommandSerialQueue for FakeQueue {
    fn set_message_number(&self, number: i64) {
        self.message_numbers.lock().unwrap().push(number);
    }
}

/// `SerialAdapter`: counts its calls.
#[derive(Default)]
pub struct FakeAdapter {
    pub enabled: AtomicUsize,
    pub disabled: AtomicUsize,
    pub resets: AtomicUsize,
}

impl CommandSerialAdapter for FakeAdapter {
    fn enable_dtr_resets(&self) -> Result<(), PyErr> {
        self.enabled.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn disable_dtr_resets(&self) -> Result<(), PyErr> {
        self.disabled.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn reset_client(&self) -> Result<(), PyErr> {
        self.resets.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

/// `ThreadedSerialParser`: records the handlers; calls a handler at once when its pattern is
/// in `fire_on_add` (the tests' `add_decoupled_handler.side_effect`).
#[derive(Default)]
pub struct FakeParser {
    pub added: Mutex<Vec<String>>,
    pub removed: Mutex<Vec<String>>,
    pub fire_on_add: Mutex<HashSet<String>>,
}

impl FakeParser {
    pub fn fire_on(&self, regex: &Regex) {
        self.fire_on_add
            .lock()
            .unwrap()
            .insert(regex.as_str().to_owned());
    }
}

impl Parser for FakeParser {
    fn add_decoupled_handler(&self, regexp: &Regex, handler: &Handler) -> Result<(), PyErr> {
        self.added.lock().unwrap().push(regexp.as_str().to_owned());
        if self.fire_on_add.lock().unwrap().contains(regexp.as_str()) {
            handler(&Fired {
                sender: Arc::new(RegexPairing::new(regexp.clone(), 0.0)),
                r#match: None,
            });
        }
        Ok(())
    }
    fn remove_handler(&self, regexp: &Regex, _: &Handler) -> Result<(), PyErr> {
        self.removed
            .lock()
            .unwrap()
            .push(regexp.as_str().to_owned());
        Ok(())
    }
}

/// `MyPrinter`: the paths that exist and the OS path of every path.
#[derive(Default)]
pub struct FakePrinter {
    pub existing: Mutex<HashSet<String>>,
    pub os_path: Mutex<String>,
}

impl CommandPrinter for FakePrinter {
    fn fs_get(&self, path: &str) -> Option<File> {
        self.existing
            .lock()
            .unwrap()
            .contains(path)
            .then(|| File::new("file", false, None, Map::new()))
    }
    fn get_os_path(&self, _: &str) -> Result<String, PyErr> {
        Ok(self.os_path.lock().unwrap().clone())
    }
}

/// `StateManager`: its state, what it was asked to expect and its calls.
pub struct FakeStateManager {
    pub state: Mutex<State>,
    pub expected: Mutex<Vec<StateChange>>,
    pub stops: AtomicUsize,
    pub signal: Signal<StateChanged>,
    pub printing: AtomicUsize,
    pub ready: AtomicUsize,
    pub idle: AtomicUsize,
}

impl Default for FakeStateManager {
    fn default() -> Self {
        FakeStateManager {
            state: Mutex::new(State::Idle),
            expected: Mutex::new(vec![]),
            stops: AtomicUsize::new(0),
            signal: Signal::new(),
            printing: AtomicUsize::new(0),
            ready: AtomicUsize::new(0),
            idle: AtomicUsize::new(0),
        }
    }
}

impl CommandStateManager for FakeStateManager {
    fn get_state(&self) -> State {
        *self.state.lock().unwrap()
    }
    fn expect_change(&self, change: StateChange) {
        self.expected.lock().unwrap().push(change);
    }
    fn stop_expecting_change(&self) {
        self.stops.fetch_add(1, Ordering::SeqCst);
    }
    fn state_changed_signal(&self) -> &Signal<StateChanged> {
        &self.signal
    }
    fn printing(&self) -> Result<(), PyErr> {
        self.printing.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn ready(&self) -> Result<(), PyErr> {
        self.ready.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn idle(&self) -> Result<(), PyErr> {
        self.idle.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

/// `FilePrinter`: records its calls.
#[derive(Default)]
pub struct FakeFilePrinter {
    pub stops: AtomicUsize,
    pub pauses: AtomicUsize,
    pub printed: Mutex<Vec<(String, Option<i64>)>>,
    pub pp_exists: AtomicBool,
}

impl FilePrinterOps for FakeFilePrinter {
    fn stop_print(&self) {
        self.stops.fetch_add(1, Ordering::SeqCst);
    }
    fn pause(&self) {
        self.pauses.fetch_add(1, Ordering::SeqCst);
    }
    fn print(&self, os_path: &str, from_gcode_number: Option<i64>) -> Result<(), PyErr> {
        self.printed
            .lock()
            .unwrap()
            .push((os_path.to_owned(), from_gcode_number));
        Ok(())
    }
    fn pp_exists(&self) -> bool {
        self.pp_exists.load(Ordering::SeqCst)
    }
}

/// `Job`: records `set_file_path`, answers `get_job_info_data`.
#[derive(Default)]
pub struct FakeJob {
    pub paths: Mutex<Vec<(String, bool, bool)>>,
    pub info: Mutex<Map<String, Value>>,
    pub for_connect: Mutex<Vec<bool>>,
}

impl CommandJob for FakeJob {
    fn set_file_path(
        &self,
        path: &str,
        path_incomplete: bool,
        prepend_sd_storage: bool,
    ) -> Result<(), PyErr> {
        self.paths
            .lock()
            .unwrap()
            .push((path.to_owned(), path_incomplete, prepend_sd_storage));
        Ok(())
    }
    fn get_job_info_data(&self, for_connect: bool) -> Map<String, Value> {
        self.for_connect.lock().unwrap().push(for_connect);
        self.info.lock().unwrap().clone()
    }
}

/// The `components` fixture (`test_command_handlers.py:44-68`).
pub struct Components {
    pub queue: Arc<FakeQueue>,
    pub adapter: Arc<FakeAdapter>,
    pub parser: Arc<FakeParser>,
    pub model: Shared<Model>,
    pub printer: Arc<FakePrinter>,
    pub state_manager: Arc<FakeStateManager>,
    pub file_printer: Arc<FakeFilePrinter>,
    pub job: Arc<FakeJob>,
}

impl Components {
    pub fn new() -> Components {
        let mut model = Model::new();
        model.state_manager = Some(Arc::new(Mutex::new(StateManagerData {
            base_state: State::Idle,
            printing_state: None,
            override_state: None,
            last_state: State::Idle,
            current_state: State::Idle,
            state_history: Default::default(),
            awaiting_error_reason: false,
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
        model.serial_adapter = Some(Arc::new(Mutex::new(SerialAdapterData {
            reset_disabling: false,
            ..SerialAdapterData::default()
        })));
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
        Components {
            queue: Arc::new(FakeQueue::default()),
            adapter: Arc::new(FakeAdapter::default()),
            parser: Arc::new(FakeParser::default()),
            model: Arc::new(Mutex::new(model)),
            printer: Arc::new(FakePrinter::default()),
            state_manager: Arc::new(FakeStateManager::default()),
            file_printer: Arc::new(FakeFilePrinter::default()),
            job: Arc::new(FakeJob::default()),
        }
    }

    pub fn context(&self) -> CommandContext {
        CommandContext {
            serial_queue: self.queue.clone(),
            serial_adapter: self.adapter.clone(),
            serial_parser: self.parser.clone(),
            model: self.model.clone(),
            printer: self.printer.clone(),
            state_manager: self.state_manager.clone(),
            file_printer: self.file_printer.clone(),
            job: self.job.clone(),
        }
    }

    /// `model.state_manager` (the data)
    pub fn state_data(&self) -> Shared<StateManagerData> {
        self.model.lock().unwrap().state_manager.clone().unwrap()
    }

    /// `model.file_printer`
    pub fn file_printer_data(&self) -> Shared<FilePrinterData> {
        self.model.lock().unwrap().file_printer.clone().unwrap()
    }

    /// `model.serial_adapter`
    pub fn serial_adapter_data(&self) -> Shared<SerialAdapterData> {
        self.model.lock().unwrap().serial_adapter.clone().unwrap()
    }

    /// `model.job`
    pub fn job_data(&self) -> Shared<JobData> {
        self.model.lock().unwrap().job.clone().unwrap()
    }
}

/// A match with these named groups.
pub fn groups(groups: &[(&str, Option<&str>)]) -> Arc<Match> {
    let mut all = vec![None];
    let mut names = vec![None];
    for (name, value) in groups {
        names.push(Some((*name).to_owned()));
        all.push(value.map(str::to_owned));
    }
    Arc::new(Match { groups: all, names })
}
