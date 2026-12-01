//! PrusaLink's `printer_adapter/command.py` and `printer_adapter/command_queue.py`
//! (`reference/Prusa-Link`, `171148ce`): the Command class and the CommandQueue (#254,
//! section H1).
//!
//! **Differences:**
//! 1. `Command.__init__` takes the module singletons (`MonitoredSerialQueue.get_instance()`, ...,
//!    `:48-57`); here they are a [`CommandContext`] given to each command, one per printer module
//!    (section A). Each component is what the commands use of it, a trait: the real component
//!    implements it ([`StateManager`], [`Job`], [`SerialAdapter`], [`MyPrinter`], the serial
//!    queue), PrusaLink's tests give mocks, ours fakes.
//! 2. `FilePrinter` (section H2) is [`FilePrinterOps`], what the commands use of it.
//! 3. A command is a [`CommandRun`]: `command_name`, `_run_command` and the `Command` base's
//!    methods. `CommandFailed` and its subclasses `NotStateToPrint` and `FileNotFound` are
//!    [`CommandError`]; any other exception is [`CommandError::Py`].
//! 4. A command's result (`Dict[str, Any]`) is a JSON object: an enum value (`Source.CONNECT`,
//!    `State.IDLE`) is its `.value`.
//! 5. `TelemetryPasser.get_instance().activity_observed()` (`command_queue.py:74`): the queue's
//!    [`ActivityObserver`].
//!
//! **Not covered:** logging (`log.warning`): kept as comments; `prctl_name()`.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};

use fancy_regex::Regex;
use maker_connect_gcode_metadata::py::PyErr;
use maker_connect_sdk::consts::{Source, State};
use maker_connect_sdk::files::File;
use serde_json::{Map, Value, json};

use super::blinker::{Receiver, Signal};
use super::consts::QUIT_INTERVAL;
use super::heap::Shared;
use super::helpers::{SerialQueue, enqueue_instruction, enqueue_matchable, wait_for_instruction};
use super::instruction::Instruction;
use super::job::Job;
use super::model::Model;
use super::my_printer::MyPrinter;
use super::state_manager::{Parser, StateChange, StateChanged, StateManager};
use super::telemetry_passer::TelemetryPasser;
use crate::ports::python::py_threading::{Event, RuntimeError, Thread};

/// `CommandFailed(Exception)` and its subclasses (`command.py:27-37`), or another exception.
#[derive(Debug, Clone, PartialEq)]
pub enum CommandError {
    /// `CommandFailed`: Exception class for signalling that a command has failed
    Failed(String),
    /// `NotStateToPrint(CommandFailed)`: printer is not in state to print
    NotStateToPrint(String),
    /// `FileNotFound(CommandFailed)`: files that have not been found
    FileNotFound(String),
    /// Any other exception
    Py(PyErr),
}

impl CommandError {
    /// `isinstance(error, CommandFailed)`
    pub fn is_command_failed(&self) -> bool {
        !matches!(self, CommandError::Py(_))
    }

    /// `str(error)`
    pub fn message(&self) -> String {
        match self {
            CommandError::Failed(message)
            | CommandError::NotStateToPrint(message)
            | CommandError::FileNotFound(message) => message.clone(),
            CommandError::Py(error) => error.message().to_owned(),
        }
    }
}

impl From<PyErr> for CommandError {
    fn from(error: PyErr) -> Self {
        CommandError::Py(error)
    }
}

/// What the commands use of `MonitoredSerialQueue` (difference 1).
pub trait CommandSerialQueue: SerialQueue + Send + Sync {
    /// `set_message_number(number)`
    fn set_message_number(&self, number: i64);
}

impl CommandSerialQueue for super::serial_queue::SerialQueue {
    fn set_message_number(&self, number: i64) {
        super::serial_queue::SerialQueue::set_message_number(self, number);
    }
}

/// What the commands use of `SerialAdapter` (difference 1).
pub trait CommandSerialAdapter: Send + Sync {
    fn enable_dtr_resets(&self) -> Result<(), PyErr>;
    fn disable_dtr_resets(&self) -> Result<(), PyErr>;
    fn reset_client(&self) -> Result<(), PyErr>;
}

impl CommandSerialAdapter for super::serial_adapter::SerialAdapter {
    fn enable_dtr_resets(&self) -> Result<(), PyErr> {
        super::serial_adapter::SerialAdapter::enable_dtr_resets(self)
    }
    fn disable_dtr_resets(&self) -> Result<(), PyErr> {
        super::serial_adapter::SerialAdapter::disable_dtr_resets(self)
    }
    fn reset_client(&self) -> Result<(), PyErr> {
        super::serial_adapter::SerialAdapter::reset_client(self)
    }
}

/// What the commands use of `MyPrinter` (difference 1): its filesystem.
pub trait CommandPrinter: Send + Sync {
    /// `printer.fs.get(path)`
    fn fs_get(&self, path: &str) -> Option<File>;
    /// `printer.fs.get_os_path(path)`
    fn get_os_path(&self, path: &str) -> Result<String, PyErr>;
}

impl CommandPrinter for MyPrinter {
    fn fs_get(&self, path: &str) -> Option<File> {
        self.printer.fs.get(path)
    }
    fn get_os_path(&self, path: &str) -> Result<String, PyErr> {
        self.printer
            .fs
            .get_os_path(path)
            .map_err(|err| PyErr::Other("Exception", err.repr()))
    }
}

/// What the commands use of `StateManager` (difference 1).
pub trait CommandStateManager: Send + Sync {
    fn get_state(&self) -> State;
    fn expect_change(&self, change: StateChange);
    fn stop_expecting_change(&self);
    fn state_changed_signal(&self) -> &Signal<StateChanged>;
    fn printing(&self) -> Result<(), PyErr>;
    fn ready(&self) -> Result<(), PyErr>;
    fn idle(&self) -> Result<(), PyErr>;
}

impl CommandStateManager for StateManager {
    fn get_state(&self) -> State {
        StateManager::get_state(self)
    }
    fn expect_change(&self, change: StateChange) {
        StateManager::expect_change(self, change)
    }
    fn stop_expecting_change(&self) {
        StateManager::stop_expecting_change(self)
    }
    fn state_changed_signal(&self) -> &Signal<StateChanged> {
        &self.state_changed_signal
    }
    fn printing(&self) -> Result<(), PyErr> {
        StateManager::printing(self)
    }
    fn ready(&self) -> Result<(), PyErr> {
        StateManager::ready(self)
    }
    fn idle(&self) -> Result<(), PyErr> {
        StateManager::idle(self)
    }
}

/// What the commands use of `FilePrinter` (difference 2; section H2 implements it).
pub trait FilePrinterOps: Send + Sync {
    /// `stop_print()`
    fn stop_print(&self);
    /// `pause()`
    fn pause(&self);
    /// `print(os_path, from_gcode_number=None)`
    fn print(&self, os_path: &str, from_gcode_number: Option<i64>) -> Result<(), PyErr>;
    /// `pp_exists`
    fn pp_exists(&self) -> bool;
}

/// What the commands use of `Job` (difference 1).
pub trait CommandJob: Send + Sync {
    /// `set_file_path(path, path_incomplete, prepend_sd_storage)`
    fn set_file_path(
        &self,
        path: &str,
        path_incomplete: bool,
        prepend_sd_storage: bool,
    ) -> Result<(), PyErr>;
    /// `get_job_info_data(for_connect=...)`
    fn get_job_info_data(&self, for_connect: bool) -> Map<String, Value>;
}

impl CommandJob for Job {
    fn set_file_path(
        &self,
        path: &str,
        path_incomplete: bool,
        prepend_sd_storage: bool,
    ) -> Result<(), PyErr> {
        Job::set_file_path(self, path, path_incomplete, prepend_sd_storage)
    }
    fn get_job_info_data(&self, for_connect: bool) -> Map<String, Value> {
        Job::get_job_info_data(self, for_connect)
    }
}

/// The singletons a `Command` asks for (`command.py:48-57`, difference 1).
#[derive(Clone)]
pub struct CommandContext {
    pub serial_queue: Arc<dyn CommandSerialQueue>,
    pub serial_adapter: Arc<dyn CommandSerialAdapter>,
    pub serial_parser: Arc<dyn Parser>,
    pub model: Shared<Model>,
    pub printer: Arc<dyn CommandPrinter>,
    pub state_manager: Arc<dyn CommandStateManager>,
    pub file_printer: Arc<dyn FilePrinterOps>,
    pub job: Arc<dyn CommandJob>,
}

/// The attributes of `Command.__init__(command_id=None, source=Source.CONNECT)` (`:47-62`).
pub struct CommandBase {
    pub context: CommandContext,
    pub command_id: Option<i64>,
    pub source: Source,
    pub quit_evt: Event,
}

impl CommandBase {
    pub fn new(context: CommandContext, command_id: Option<i64>, source: Source) -> CommandBase {
        CommandBase {
            context,
            command_id,
            source,
            quit_evt: Event::new(),
        }
    }

    /// `wait_while_running(instruction)` (`:64-66`): Wait until the instruction is done, or we
    /// quit
    pub fn wait_while_running(&self, instruction: &Instruction) {
        wait_for_instruction(instruction, &|| true, Some(&self.quit_evt), None);
    }

    /// `do_instruction(message)` (`:68-75`): Shorthand for enqueueing and waiting for an
    /// instruction. Enqueues everything to front as commands have a higher priority
    pub fn do_instruction(&self, message: &str) -> Result<Arc<Instruction>, CommandError> {
        let instruction =
            enqueue_instruction(self.context.serial_queue.as_ref(), message, true, false)?;
        self.wait_for_instruction(&instruction)?;
        Ok(instruction)
    }

    /// `do_matchable(message, regexp)` (`:77-85`): Shorthand for enqueueing an waiting for a
    /// matchable instruction. Enqueues everything to front as commands have a higher priority
    pub fn do_matchable(
        &self,
        message: &str,
        regexp: &Regex,
    ) -> Result<Arc<Instruction>, CommandError> {
        let instruction = enqueue_matchable(
            self.context.serial_queue.as_ref(),
            message,
            regexp,
            true,
            false,
            true,
        )?;
        self.wait_for_instruction(&instruction)?;
        Ok(instruction)
    }

    /// `wait_for_instruction(instruction)` (`:87-92`): Waits for instruction until it gets
    /// confirmed or we quit
    pub fn wait_for_instruction(&self, instruction: &Instruction) -> Result<(), CommandError> {
        self.wait_while_running(instruction);

        if !instruction.is_confirmed() {
            return Err(CommandError::Failed("Command interrupted".to_owned()));
        }
        Ok(())
    }
}

/// A command (difference 3): `command_name`, `_run_command` and the base.
pub trait CommandRun: Send + Sync {
    fn base(&self) -> &CommandBase;

    /// `command_name`
    fn command_name(&self) -> &'static str;

    /// `_run_command()`: Put implementation here
    fn run(&self) -> Result<Option<Map<String, Value>>, CommandError>;

    /// `run_command()` (`:94-101`): Encapsulates the run command, provides default data for
    /// returning
    fn run_command(&self) -> Result<Map<String, Value>, CommandError> {
        let data = self.run()?;
        let mut default_data = Map::new();
        default_data.insert("source".to_owned(), json!(self.base().source.value()));
        if let Some(data) = data {
            default_data.extend(data);
        }
        Ok(default_data)
    }

    /// `stop()` (`:107-109`): Stops the command
    fn stop(&self) {
        self.base().quit_evt.set();
    }
}

/// `TelemetryPasser.activity_observed` (difference 5).
pub trait ActivityObserver: Send + Sync {
    fn activity_observed(&self);
}

impl ActivityObserver for TelemetryPasser {
    fn activity_observed(&self) {
        TelemetryPasser::activity_observed(self)
    }
}

/// `CommandResult = Dict[str, Any]` (`command_queue.py:20`)
pub type CommandResult = Map<String, Value>;

/// `CommandAdapter` (`command_queue.py:23-31`): Adapts the command class for processing in a
/// queue
pub struct CommandAdapter {
    pub processed: Event,
    pub data: Mutex<CommandResult>,
    pub exception: Mutex<Option<CommandError>>,
    pub command: Arc<dyn CommandRun>,
}

impl CommandAdapter {
    pub fn new(command: Arc<dyn CommandRun>) -> CommandAdapter {
        CommandAdapter {
            processed: Event::new(),
            data: Mutex::new(Map::new()),
            exception: Mutex::new(None),
            command,
        }
    }
}

/// `queue.Queue()` of adapters: `put`, `get(timeout)`, `get()` and `empty()`.
#[derive(Default)]
struct AdapterQueue {
    items: Mutex<VecDeque<Arc<CommandAdapter>>>,
    not_empty: Condvar,
}

impl AdapterQueue {
    fn put(&self, item: Arc<CommandAdapter>) {
        self.items.lock().unwrap().push_back(item);
        self.not_empty.notify_one();
    }

    fn get(&self, timeout: f64) -> Option<Arc<CommandAdapter>> {
        let deadline = Instant::now() + Duration::from_secs_f64(timeout.max(0.0));
        let mut items = self.items.lock().unwrap();
        loop {
            if let Some(item) = items.pop_front() {
                return Some(item);
            }
            let now = Instant::now();
            if now >= deadline {
                return None;
            }
            items = self
                .not_empty
                .wait_timeout(items, deadline - now)
                .unwrap()
                .0;
        }
    }

    fn pop(&self) -> Option<Arc<CommandAdapter>> {
        self.items.lock().unwrap().pop_front()
    }

    fn len(&self) -> usize {
        self.items.lock().unwrap().len()
    }
}

/// `CommandQueue` (`command_queue.py:34-130`): Executes commands from queue in its own thread.
/// Prevents command racing
pub struct CommandQueue {
    running: AtomicBool,
    command_queue: AdapterQueue,
    current_command_adapter: Mutex<Option<Arc<CommandAdapter>>>,
    pub runner_thread: Thread,
    enqueue_lock: crate::ports::python::py_threading::RLock,
    pub telemetry_passer: Arc<dyn ActivityObserver>,
    me: Weak<CommandQueue>,
}

impl CommandQueue {
    /// `__init__()` (`:40-47`)
    pub fn new(telemetry_passer: Arc<dyn ActivityObserver>) -> Arc<CommandQueue> {
        Arc::new_cyclic(|me| CommandQueue {
            running: AtomicBool::new(false),
            command_queue: AdapterQueue::default(),
            current_command_adapter: Mutex::new(None),
            // name="command_queue"
            runner_thread: Thread::new(true),
            enqueue_lock: Default::default(),
            telemetry_passer,
            me: me.clone(),
        })
    }

    /// `self.running`
    pub fn running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    /// `self.running = value`
    pub fn set_running(&self, value: bool) {
        self.running.store(value, Ordering::SeqCst);
    }

    /// `start()` (`:49-52`): Start the command processing
    pub fn start(&self) -> Result<(), RuntimeError> {
        self.set_running(true);
        let me = self.me.clone();
        self.runner_thread.start(move || {
            if let Some(queue) = me.upgrade() {
                queue.process_queue();
            }
        })
    }

    /// `stop()` (`:54-57`): Stop the command processing
    pub fn stop(&self) {
        self.set_running(false);
        self.stop_current();
    }

    /// `enqueue_command(command)` (`:59-67`): Ask for a command to be processed
    pub fn enqueue_command(&self, command: Arc<dyn CommandRun>) -> Arc<CommandAdapter> {
        let _lock = self.enqueue_lock.lock();
        let adapter = Arc::new(CommandAdapter::new(command));
        self.command_queue.put(adapter.clone());
        adapter
    }

    /// `do_command(command)` (`:69-90`): Block until the command gets processed, pass what it
    /// returns
    pub fn do_command(&self, command: Arc<dyn CommandRun>) -> Result<CommandResult, CommandError> {
        self.telemetry_passer.activity_observed();

        if !self.running() {
            // log.warning("Don't wait for commands enqueued in a non-running command queue")
        }

        let adapter = self.enqueue_command(command);
        while self.running() {
            if adapter.processed.wait(Some(QUIT_INTERVAL)) {
                break;
            }
        }
        if let Some(exception) = adapter.exception.lock().unwrap().clone() {
            return Err(exception);
        }
        if !adapter.processed.is_set() {
            // log.warning("Unprocessed command %s!", adapter.command)
            return Err(CommandError::Failed(
                "Command has not been processed because PrusaLink is stopping or in an error \
                 state"
                    .to_owned(),
            ));
        }
        let data = adapter.data.lock().unwrap().clone();
        Ok(data)
    }

    /// `force_command(command)` (`:92-96`): Drops everything and does the supplied command
    pub fn force_command(
        &self,
        command: Arc<dyn CommandRun>,
    ) -> Result<CommandResult, CommandError> {
        let _lock = self.enqueue_lock.lock();
        self.clear_queue();
        self.do_command(command)
    }

    /// `process_queue()` (`:98-117`): Runs until stopped, processes commands in queue, writes
    /// outputs into a dict
    pub fn process_queue(&self) {
        while self.running() {
            let Some(adapter) = self.command_queue.get(QUIT_INTERVAL) else {
                continue;
            };
            self.process_one(&adapter);
        }
    }

    /// One turn of `process_queue`'s loop body (`:111-117`).
    pub fn process_one(&self, adapter: &Arc<CommandAdapter>) {
        *self.current_command_adapter.lock().unwrap() = Some(adapter.clone());
        match adapter.command.run_command() {
            Ok(data) => *adapter.data.lock().unwrap() = data,
            // Don't forget to pass exceptions as well as values
            Err(exception) => *adapter.exception.lock().unwrap() = Some(exception),
        }
        adapter.processed.set();
    }

    /// `_stop_current()` (`:119-122`): Stops current command, if there is any
    fn stop_current(&self) {
        if let Some(adapter) = self.current_command_adapter.lock().unwrap().as_ref() {
            adapter.command.stop();
        }
    }

    /// `clear_queue()` (`:124-130`): Clears the whole command queue
    pub fn clear_queue(&self) {
        let _lock = self.enqueue_lock.lock();
        self.stop_current();
        while self.command_queue.len() > 0 {
            if let Some(adapter) = self.command_queue.pop() {
                adapter.command.stop();
            }
        }
    }

    /// The adapters waiting in the queue.
    pub fn qsize(&self) -> usize {
        self.command_queue.len()
    }

    /// `self.current_command_adapter = adapter`
    pub fn set_current_command_adapter(&self, adapter: Option<Arc<CommandAdapter>>) {
        *self.current_command_adapter.lock().unwrap() = adapter;
    }

    /// `self.current_command_adapter`
    pub fn current_command_adapter(&self) -> Option<Arc<CommandAdapter>> {
        self.current_command_adapter.lock().unwrap().clone()
    }

    /// Takes the next adapter, as `command_queue.get(timeout=...)`.
    pub fn get_next(&self, timeout: f64) -> Option<Arc<CommandAdapter>> {
        self.command_queue.get(timeout)
    }
}

/// A receiver kept with the signal it is connected to.
pub type StateReceiver = Arc<Receiver<StateChanged>>;

#[cfg(test)]
pub(crate) mod fakes;
#[cfg(test)]
mod tests;
