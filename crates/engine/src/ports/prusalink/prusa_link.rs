//! PrusaLink's `printer_adapter/prusa_link.py` (`reference/Prusa-Link`, `171148ce`): Implements
//! the PrusaLink class, the controller for PrusaLink, more specifically the part that
//! communicates with the printer. It connects signals with their handlers (#256 and #257,
//! sections J1 and J2).
//!
//! The printer talks the Prusa Connect printer protocol to the hub itself (registration, token,
//! `/p/ws`): the owner's decision of 2026-11-20 (OQ-45 (a)), confirmed for the MK3 on 2026-12-01.
//!
//! **Differences:**
//! 1. The handlers the constructor connects reach the `PrusaLink` through a cell, set as soon as
//!    the `PrusaLink` exists (after `self.serial_parser`, before the first handler is connected),
//!    as the source's bound methods have `self` from the start. The attributes the source sets
//!    one by one (`self.serial` on) are each set at the statement the source sets them; reading one
//!    before then is the source's `AttributeError` (owner, 2026-12-01, "ok, doe A",
//!    journal:mk3-port:0104). So a handler that fires while the constructor runs (the serial
//!    adapter's `renewed_signal` from its read thread) runs as in the source, on what is set so far.
//!    Handlers that return nothing in the source return that `AttributeError` here.
//! 2. The conditions of `conditions.py` (`HW`, `ROOT_COND`, `UPGRADED`, `use_connect_errors`)
//!    are the printer module's own [`Conditions`] (`conditions.rs`, difference 1); the SDK's
//!    (`API`) its [`CHAIN`].
//! 3. `settings` is the printer module's [`Shared`] [`Settings`]; `settings.write(ini)` is its
//!    parser's `write_file`.
//! 4. A command handler's dict (`CommandResult`) is the SDK's [`Finish`]: its `source` and
//!    `event` by their values, the rest its kwargs; an exception is the SDK's
//!    [`HandlerError::Failed`] with its `repr`. `self.printer.event_cb(**job_info)` likewise
//!    takes `event`, `source`, `timestamp` and `command_id` out of the dict.
//! 5. A signal's arguments are what the ported signal sends (`blinker.rs`); a `WatchedItem`'s
//!    `value_changed_signal` sends the value.
//! 6. An exception in a handler is the `Err` the method returns; the thread that called it
//!    (the parser's, a signal's sender) gets it as the source's would, and logs it.
//! 7. `self.printer` is [`MyPrinter`]; what the source calls on the SDK `Printer` it inherits
//!    is called on [`MyPrinter::printer`].
//!
//! **Not covered:**
//! - `ServiceDiscovery` (`:154`, `stop`'s `unregister`): it announces PrusaLink's web server,
//!   which is not ported.
//! - The cameras: `CameraConfigurator`, `CameraGovernor`, `V4L2Driver`, `PiCameraDriver`
//!   (`:180-192`, `camera_governor.start/stop/wait_stopped`) and `layer_trigger`'s
//!   `camera_controller.layer_trigger()`: the SDK port has no camera controller (`printer.rs`,
//!   difference 2).
//! - `CommandType.UPGRADE` / `upgrade_link` (`UpgradeLink`, pip): not ported
//!   (`command_handlers.rs`); the SDK answers it as not implemented.
//! - `debug_shell` (`:404-440`): `debug = False` in the source, never started.
//! - `InterestingLogRotator.trigger`, logging (`log.*`), `prctl_name()`,
//!   `enumerate_threads()`: kept as comments.
//! - Inputs the source never gets, each failing with an error marked `(ours)` where Python would
//!   go on and fail later or not at all: a `gcode`/`path` that is not a str, a transfer to print
//!   without a path, an SD card without files (`SDCardData.files` unset), a config int beyond an
//!   `i64`, a `baudrate` of None (the config always gives one).

use std::path::Path;
use std::str::FromStr;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock, Weak};

use maker_connect_gcode_metadata::py::{PyErr, repr_str};
use maker_connect_sdk::command::{Command as SdkCommand, CommandHandler, Finish, HandlerError};
use maker_connect_sdk::conditions::{CHAIN, CondState, Condition, Handler as CondHandler};
use maker_connect_sdk::consts::{
    self, Command as CommandType, Event as EventType, MmuType, Source, State, StorageType,
};
use maker_connect_sdk::download::{DownloadMgr, Transfer};
use maker_connect_sdk::files::File;
use maker_connect_sdk::models::Kwargs;
use maker_connect_sdk::printer::Printer;
use serde_json::{Map, Value, json};

use super::blinker::Receiver;
use super::command::{CommandContext, CommandError, CommandQueue, CommandResult, CommandRun};
use super::command_handlers::{
    CancelReady, DisableResets, EnableResets, ExecuteGcode, JobInfo, LoadFilament, PPRecovery,
    PausePrint, RePrint, ResetPrinter, ResumePrint, SetReady, SetReadyThroughQueue, SetValue,
    StartPrint, StopPrint, UnloadFilament,
};
use super::conditions::Conditions;
use super::config::{Config, Settings, Value as ConfigValue};
use super::consts::{
    BASE_STATES, MK25_PRINTERS, PATH_WAIT_TIMEOUT, PRINTER_CONF_TYPES, PRINTER_TYPES,
    PRINTING_STATES, SD_STORAGE_NAME,
};
use super::file_printer::FilePrinter;
use super::heap::Shared;
use super::helpers::enqueue_instruction;
use super::ip_updater::{self, IPUpdater};
use super::item_updater::WatchedItem;
use super::job::Job;
use super::keepalive::Keepalive;
use super::link_lcd_printer::LCDPrinter;
use super::mmu_observer::MMUObserver;
use super::model::Model;
use super::model_classes::{JobState, PrintState, SDState, Telemetry};
use super::module_data_classes::Sheet;
use super::my_printer::{MyPrinter, PRUSALINK_VERSION};
use super::print_stat_doubler::PrintStatDoubler;
use super::printer_polling::{PollingConditions, PrinterPolling};
use super::regular_expressions::{
    LCD_UPDATE_REGEX, MBL_TRIGGER_REGEX, NOT_READY_REGEX, PAUSE_PRINT_REGEX, POWER_PANIC_REGEX,
    PP_AUTO_RECOVER_REGEX, PP_RECOVER_REGEX, PRINTER_BOOT_REGEX, READY_REGEX, REPRINT_REGEX,
    RESUME_PRINT_REGEX, TM_CAL_END_REGEX, TM_CAL_START_REGEX, TM_ERROR_LOG_REGEX,
};
use super::serial_adapter::{self, SerialAdapter};
use super::serial_parser::{Fired, Handler, ThreadedSerialParser};
use super::serial_queue::{Parts, SerialQueue};
use super::special_commands::SpecialCommands;
use super::state_manager::{self, StateChange, StateChanged, StateManager};
use super::storage::StorageController;
use super::telemetry_passer::TelemetryPasser;
use super::util::{get_print_stats_gcode, is_potato_cpu, make_fingerprint, power_panic_delay};
use crate::ports::python::py_threading::Event;

/// `TransferCallbackState` (`:124-129`): Return values form download_finished_cb.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferCallbackState {
    Success = 0,
    NotInTree = 1,
    AnotherPrinting = 2,
    PrinterInAttention = 3,
}

/// The cell the handlers reach the `PrusaLink` through (difference 1).
type Cell = Arc<OnceLock<Weak<PrusaLink>>>;

fn upgrade(cell: &Cell) -> Option<Arc<PrusaLink>> {
    cell.get().and_then(Weak::upgrade)
}

/// A configparser error as the exception it is.
fn cfg_err(error: maker_connect_sdk::configparser::Error) -> PyErr {
    PyErr::Other(error.class, error.message)
}

fn runtime(error: crate::ports::python::py_threading::RuntimeError) -> PyErr {
    PyErr::Other("RuntimeError", error.0.to_owned())
}

/// `cfg.<section>.<key>` as a `str`
fn cfg_str(model: &super::config::Model, key: &str) -> Result<String, PyErr> {
    Ok(model.attr(key).map_err(cfg_err)?.to_string())
}

/// `cfg.<section>.<key>` as an `int` (`None`: `Value::None`)
fn cfg_int(model: &super::config::Model, key: &str) -> Result<Option<i64>, PyErr> {
    match model.attr(key).map_err(cfg_err)? {
        ConfigValue::Int(value) => value.to_i64().map(Some).ok_or_else(|| {
            PyErr::OverflowError(format!("(ours) not covered: {key} beyond an i64"))
        }),
        ConfigValue::None => Ok(None),
        // `Config` makes these options ints or None (`config.rs`)
        other => Err(PyErr::TypeError(format!(
            "(ours) {key} is not an int: {other}"
        ))),
    }
}

/// `cfg.<section>.<key>` as a `bool`
fn cfg_bool(model: &super::config::Model, key: &str) -> Result<bool, PyErr> {
    Ok(model.attr(key).map_err(cfg_err)?.truthy())
}

/// `repr(err)` of an exception with one message, or none: `Class('message')`, `Class()`
fn py_repr(class: &str, message: &str) -> String {
    if message.is_empty() {
        format!("{class}()")
    } else {
        format!("{class}({})", repr_str(message))
    }
}

/// `repr(err)` of a command's exception (difference 4)
fn command_error_repr(error: &CommandError) -> String {
    match error {
        CommandError::Failed(message) => py_repr("CommandFailed", message),
        CommandError::NotStateToPrint(message) => py_repr("NotStateToPrint", message),
        CommandError::FileNotFound(message) => py_repr("FileNotFound", message),
        CommandError::Py(error) => py_repr(error.class_name(), error.message()),
    }
}

/// `Command.finish(command_id=command_id, **kwargs)`'s kwargs from a handler's dict
/// (difference 4)
fn finish_from(mut result: CommandResult) -> Result<Finish, HandlerError> {
    // `run_command` always puts the command's `source` (`command.py:98`) and a command its
    // `event` from `consts`: their values always name a member
    let source = match result.shift_remove("source") {
        Some(Value::String(source)) => {
            Source::from_str(&source).expect("run_command's source is a Source")
        }
        _ => unreachable!("run_command always sets the source"),
    };
    let event = match result.shift_remove("event") {
        Some(Value::String(event)) => {
            Some(EventType::from_str(&event).expect("a command's event is an Event"))
        }
        _ => None,
    };
    Ok(Finish {
        source,
        event,
        kwargs: result,
    })
}

/// `self.printer.event_cb(**kwargs)` (difference 4)
fn event_cb_from(printer: &Printer, mut kwargs: Map<String, Value>) {
    // `JobInfo` puts `event` and the caller `source` (`job_info_updated`), each a member's value
    let event = match kwargs.shift_remove("event") {
        Some(Value::String(event)) => EventType::from_str(&event).expect("JobInfo's event"),
        _ => unreachable!("JobInfo always sets the event"),
    };
    let source = match kwargs.shift_remove("source") {
        Some(Value::String(source)) => Source::from_str(&source).expect("a Source"),
        _ => unreachable!("job_info_updated sets the source"),
    };
    let timestamp = kwargs.shift_remove("timestamp").and_then(|v| v.as_f64());
    let command_id = kwargs.shift_remove("command_id").and_then(|v| v.as_i64());
    printer.event_cb(event, source, timestamp, command_id, kwargs);
}

/// An exception of the SDK's `files.py` as raised: its class, with its `repr` as the message
/// (these are only logged, difference 6)
fn files_err(error: maker_connect_sdk::files::Error) -> PyErr {
    use maker_connect_sdk::files::Error;
    let class = match &error {
        Error::InvalidStorage(_) => "InvalidStorageError",
        Error::Value(_) => "ValueError",
        Error::Os(maker_connect_sdk::pyos::Error::Os(err)) => err.class_name(),
        Error::Os(maker_connect_sdk::pyos::Error::Value(_)) => "ValueError",
        Error::FileNotFound(_) => "FileNotFoundError",
        Error::Key(_) => "KeyError",
        Error::Index(_) => "IndexError",
        Error::Attribute(_) => "AttributeError",
        Error::Type(_) => "TypeError",
        Error::Assertion => "AssertionError",
        Error::Reference => "ReferenceError",
        Error::Meta(_) => "Exception",
    };
    PyErr::Other(class, error.repr())
}

/// `sd_attach`'s body: `self.printer.fs.attach(SD_STORAGE_NAME, files, "", use_inotify=False,
/// storage_type=StorageType.SD_CARD)` (`:944-945`)
pub fn sd_attach_to(printer: &Printer, files: &File) -> Result<(), PyErr> {
    printer
        .fs
        .attach(
            SD_STORAGE_NAME,
            files.clone(),
            "",
            false,
            StorageType::SdCard,
            None,
        )
        .map_err(files_err)
}

/// `sd_tree_updated`'s body: `self.printer.replace_sd_tree(SD_STORAGE_NAME, tree)` (`:949`).
/// Its error is the `repr` of the SDK's exception (`my_printer.rs`); only logged (difference 6).
pub fn sd_tree_updated_on(printer: &MyPrinter, tree: &File) -> Result<(), PyErr> {
    printer
        .replace_sd_tree(SD_STORAGE_NAME, tree)
        .map_err(|error| match error {
            HandlerError::Failed(repr) | HandlerError::Rejected(repr) => {
                PyErr::Other("Exception", repr)
            }
        })
}

/// A command's exception as raised (`CommandFailed` and its subclasses by their names)
fn command_err(error: CommandError) -> PyErr {
    match error {
        CommandError::Failed(message) => PyErr::Other("CommandFailed", message),
        CommandError::NotStateToPrint(message) => PyErr::Other("NotStateToPrint", message),
        CommandError::FileNotFound(message) => PyErr::Other("FileNotFound", message),
        CommandError::Py(error) => error,
    }
}

/// `os.path.basename(path)`
fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// `self.<name>` of an attribute the constructor sets later (difference 1)
fn attr<'a, T>(cell: &'a OnceLock<T>, name: &str) -> Result<&'a T, PyErr> {
    cell.get().ok_or_else(|| {
        PyErr::AttributeError(format!("'PrusaLink' object has no attribute '{name}'"))
    })
}

/// `PrusaLink` (`:132-1127`): This class is the controller for PrusaLink, more specifically the
/// part that communicates with the printer. It connects signals with their handlers
pub struct PrusaLink {
    pub cfg: Config,
    pub settings: Shared<Settings>,
    pub conditions: Arc<Conditions>,
    pub quit_evt: Event,
    pub stopped_event: Event,
    pub model: Shared<Model>,
    pub serial_parser: Arc<ThreadedSerialParser>,
    pub serial: OnceLock<Arc<SerialAdapter>>,
    pub serial_queue: OnceLock<Arc<SerialQueue>>,
    pub keepalive: OnceLock<Arc<Keepalive>>,
    pub printer: OnceLock<Arc<MyPrinter>>,
    pub lcd_printer: OnceLock<Arc<LCDPrinter>>,
    pub job: OnceLock<Arc<Job>>,
    pub state_manager: OnceLock<Arc<StateManager>>,
    pub file_printer: OnceLock<Arc<FilePrinter>>,
    pub storage_controller: OnceLock<Arc<StorageController>>,
    pub ip_updater: OnceLock<Arc<IPUpdater>>,
    pub telemetry_passer: OnceLock<Arc<TelemetryPasser>>,
    pub printer_polling: OnceLock<Arc<PrinterPolling>>,
    pub command_queue: OnceLock<Arc<CommandQueue>>,
    pub special_commands: OnceLock<Arc<SpecialCommands>>,
    pub print_stat_doubler: OnceLock<Arc<PrintStatDoubler>>,
    pub auto_telemetry: OnceLock<Arc<super::auto_telemetry::AutoTelemetry>>,
    pub mmu_observer: OnceLock<Arc<MMUObserver>>,
    /// What a `Command` asks for (`command.rs`, difference 1)
    pub context: OnceLock<CommandContext>,
}

/// A parser handler that calls `f` on the `PrusaLink` (difference 1)
fn parser_handler(
    cell: &Cell,
    f: impl Fn(&PrusaLink, &Fired) -> Result<(), PyErr> + Send + Sync + 'static,
) -> Handler {
    let cell = cell.clone();
    Arc::new(move |fired: &Fired| {
        if let Some(link) = upgrade(&cell) {
            // an exception is logged by the parser's thread (difference 6)
            let _ = f(&link, fired);
        }
    })
}

/// A signal receiver that calls `f` on the `PrusaLink` (difference 1)
fn receiver<A: 'static>(
    cell: &Cell,
    f: impl Fn(&PrusaLink, &A) -> Result<(), PyErr> + Send + Sync + 'static,
) -> Arc<Receiver<A>> {
    let cell = cell.clone();
    Arc::new(move |args: &A| {
        if let Some(link) = upgrade(&cell) {
            let _ = f(&link, args);
        }
    })
}

/// An SDK command handler that calls `f` on the `PrusaLink` (difference 1)
fn command_handler(
    cell: &Cell,
    f: impl Fn(&PrusaLink, &SdkCommand) -> Result<CommandResult, CommandError> + Send + Sync + 'static,
) -> CommandHandler {
    let cell = cell.clone();
    Arc::new(move |caller: &SdkCommand| {
        let Some(link) = upgrade(&cell) else {
            // before the constructor is done (difference 1): the source's `self.command_queue`
            // is not set yet then
            return Err(HandlerError::Failed(py_repr(
                "AttributeError",
                "'PrusaLink' object has no attribute 'command_queue'",
            )));
        };
        match f(&link, caller) {
            Ok(result) => finish_from(result),
            Err(error) => Err(HandlerError::Failed(command_error_repr(&error))),
        }
    })
}

/// `caller.kwargs` as a dict (`None` when there are none)
fn kwargs_of(caller: &SdkCommand) -> Option<Map<String, Value>> {
    match caller.kwargs() {
        Some(Value::Object(kwargs)) => Some(kwargs),
        _ => None,
    }
}

/// `caller.kwargs["key"]` as a str, with the source's `assert caller.kwargs` and `KeyError`.
/// A value that is not a str is not covered (Connect sends a str; the source would fail later
/// where the value is first used): an error marked as ours.
fn kwarg_str(caller: &SdkCommand, key: &str) -> Result<String, CommandError> {
    let kwargs = kwargs_of(caller)
        .filter(|kwargs| !kwargs.is_empty())
        .ok_or_else(|| CommandError::Py(PyErr::AssertionError(String::new())))?;
    match kwargs.get(key) {
        Some(Value::String(value)) => Ok(value.clone()),
        Some(_) => Err(CommandError::Py(PyErr::TypeError(format!(
            "(ours) not covered: {key} is not a str"
        )))),
        None => Err(CommandError::Py(PyErr::KeyError(key.to_owned()))),
    }
}

impl PrusaLink {
    /// `self.serial`: an `AttributeError` until the constructor sets it (difference 1)
    pub fn serial(&self) -> Result<&Arc<SerialAdapter>, PyErr> {
        attr(&self.serial, "serial")
    }

    /// `self.serial_queue`: an `AttributeError` until the constructor sets it (difference 1)
    pub fn serial_queue(&self) -> Result<&Arc<SerialQueue>, PyErr> {
        attr(&self.serial_queue, "serial_queue")
    }

    /// `self.keepalive`: an `AttributeError` until the constructor sets it (difference 1)
    pub fn keepalive(&self) -> Result<&Arc<Keepalive>, PyErr> {
        attr(&self.keepalive, "keepalive")
    }

    /// `self.printer`: an `AttributeError` until the constructor sets it (difference 1)
    pub fn printer(&self) -> Result<&Arc<MyPrinter>, PyErr> {
        attr(&self.printer, "printer")
    }

    /// `self.lcd_printer`: an `AttributeError` until the constructor sets it (difference 1)
    pub fn lcd_printer(&self) -> Result<&Arc<LCDPrinter>, PyErr> {
        attr(&self.lcd_printer, "lcd_printer")
    }

    /// `self.job`: an `AttributeError` until the constructor sets it (difference 1)
    pub fn job(&self) -> Result<&Arc<Job>, PyErr> {
        attr(&self.job, "job")
    }

    /// `self.state_manager`: an `AttributeError` until the constructor sets it (difference 1)
    pub fn state_manager(&self) -> Result<&Arc<StateManager>, PyErr> {
        attr(&self.state_manager, "state_manager")
    }

    /// `self.file_printer`: an `AttributeError` until the constructor sets it (difference 1)
    pub fn file_printer(&self) -> Result<&Arc<FilePrinter>, PyErr> {
        attr(&self.file_printer, "file_printer")
    }

    /// `self.storage_controller`: an `AttributeError` until the constructor sets it (difference 1)
    pub fn storage_controller(&self) -> Result<&Arc<StorageController>, PyErr> {
        attr(&self.storage_controller, "storage_controller")
    }

    /// `self.ip_updater`: an `AttributeError` until the constructor sets it (difference 1)
    pub fn ip_updater(&self) -> Result<&Arc<IPUpdater>, PyErr> {
        attr(&self.ip_updater, "ip_updater")
    }

    /// `self.telemetry_passer`: an `AttributeError` until the constructor sets it (difference 1)
    pub fn telemetry_passer(&self) -> Result<&Arc<TelemetryPasser>, PyErr> {
        attr(&self.telemetry_passer, "telemetry_passer")
    }

    /// `self.printer_polling`: an `AttributeError` until the constructor sets it (difference 1)
    pub fn printer_polling(&self) -> Result<&Arc<PrinterPolling>, PyErr> {
        attr(&self.printer_polling, "printer_polling")
    }

    /// `self.command_queue`: an `AttributeError` until the constructor sets it (difference 1)
    pub fn command_queue(&self) -> Result<&Arc<CommandQueue>, PyErr> {
        attr(&self.command_queue, "command_queue")
    }

    /// `self.context`: an `AttributeError` until the constructor sets it (difference 1)
    pub fn context(&self) -> Result<&CommandContext, PyErr> {
        attr(&self.context, "context")
    }

    /// `self.special_commands`: an `AttributeError` until the constructor sets it (difference 1)
    pub fn special_commands(&self) -> Result<&Arc<SpecialCommands>, PyErr> {
        attr(&self.special_commands, "special_commands")
    }

    /// `self.print_stat_doubler`: an `AttributeError` until the constructor sets it (difference 1)
    pub fn print_stat_doubler(&self) -> Result<&Arc<PrintStatDoubler>, PyErr> {
        attr(&self.print_stat_doubler, "print_stat_doubler")
    }

    /// `self.auto_telemetry`: an `AttributeError` until the constructor sets it (difference 1)
    pub fn auto_telemetry(&self) -> Result<&Arc<super::auto_telemetry::AutoTelemetry>, PyErr> {
        attr(&self.auto_telemetry, "auto_telemetry")
    }

    /// `self.mmu_observer`: an `AttributeError` until the constructor sets it (difference 1)
    pub fn mmu_observer(&self) -> Result<&Arc<MMUObserver>, PyErr> {
        attr(&self.mmu_observer, "mmu_observer")
    }

    /// `__init__(cfg, settings)` (`:140-403`)
    pub fn new(cfg: Config, settings: Settings) -> Result<Arc<PrusaLink>, PyErr> {
        // log.info('Starting adapter for port %s', self.cfg.printer.port)
        let settings: Shared<Settings> = Arc::new(Mutex::new(settings));
        let cell: Cell = Arc::new(OnceLock::new());

        let conditions = Arc::new(Conditions::new().map_err(|e| PyErr::ValueError(e.to_string()))?);
        conditions.use_connect_errors(settings.lock().unwrap().use_connect());

        let quit_evt = Event::new();
        let stopped_event = Event::new();
        conditions
            .hw
            .set_state(CondState::Ok)
            .map_err(|e| PyErr::ValueError(e.to_string()))?;
        let model: Shared<Model> = Arc::new(Mutex::new(Model::new()));

        // These start by themselves
        // self.service_discovery = ServiceDiscovery(self.cfg.http.port) (not covered)

        let serial_parser = Arc::new(ThreadedSerialParser::new().map_err(runtime)?);
        let link = Arc::new(PrusaLink {
            cfg: cfg.clone(),
            settings: settings.clone(),
            conditions: conditions.clone(),
            quit_evt,
            stopped_event,
            model: model.clone(),
            serial_parser: serial_parser.clone(),
            serial: OnceLock::new(),
            serial_queue: OnceLock::new(),
            keepalive: OnceLock::new(),
            printer: OnceLock::new(),
            lcd_printer: OnceLock::new(),
            job: OnceLock::new(),
            state_manager: OnceLock::new(),
            file_printer: OnceLock::new(),
            storage_controller: OnceLock::new(),
            ip_updater: OnceLock::new(),
            telemetry_passer: OnceLock::new(),
            printer_polling: OnceLock::new(),
            command_queue: OnceLock::new(),
            context: OnceLock::new(),
            special_commands: OnceLock::new(),
            print_stat_doubler: OnceLock::new(),
            auto_telemetry: OnceLock::new(),
            mmu_observer: OnceLock::new(),
        });
        // the handlers reach `self` from here on, each attribute once it is set (difference 1)
        let _ = cell.set(Arc::downgrade(&link));

        // Wait for power panic recovery to reach a stable state
        power_panic_delay(&cfg)?;

        let serial = SerialAdapter::new(
            Arc::new(serial_adapter::Real),
            serial_parser.clone(),
            &model,
            conditions.serial,
            &cfg_str(&cfg.printer, "port")?,
            // `Config` gives the option a default (`config.rs`), so it is never None
            cfg_int(&cfg.printer, "baudrate")?.ok_or_else(|| {
                PyErr::TypeError("(ours) not covered: baudrate is None".to_owned())
            })?,
            2,
            cfg_bool(&cfg.printer, "reset_disabling")?,
        )
        .map_err(runtime)?;
        let _ = link.serial.set(serial.clone());

        let serial_queue = SerialQueue::monitored(
            Parts::new(
                serial.clone(),
                serial_parser.clone(),
                &cfg_str(&cfg.daemon, "threshold_file")?,
                conditions.rpi_enabled,
                conditions.serial,
            ),
            None,
        )?;
        let _ = link.serial_queue.set(serial_queue.clone());
        // -----

        let keepalive = Keepalive::new(serial_queue.clone());
        let _ = link.keepalive.set(keepalive.clone());
        keepalive.set_use_connect(settings.lock().unwrap().use_connect());

        let sdk = Printer::new(None, None, None, true).map_err(files_err)?;
        let printer =
            MyPrinter::new(sdk.clone(), keepalive.clone(), model.clone(), true).map_err(runtime)?;
        let _ = link.printer.set(printer.clone());
        sdk.attrs().software = Some(PRUSALINK_VERSION.to_owned());

        // drivers, camera_configurator, camera_governor (not covered)

        {
            let cell = cell.clone();
            sdk.set_register_handler(Arc::new(move |token: &str| {
                if let Some(link) = upgrade(&cell) {
                    let _ = link.printer_registered(token);
                }
            }));
        }
        printer.connection_from_settings(&settings.lock().unwrap(), &|use_connect| {
            conditions.use_connect_errors(use_connect)
        })?;

        // Set download callbacks
        {
            let printed_cell = cell.clone();
            sdk.set_printed_file_cb(Arc::new(move || {
                upgrade(&printed_cell).and_then(|link| link.printed_file_cb())
            }));
            let cell = cell.clone();
            sdk.download_mgr
                .set_download_finished_cb(Arc::new(move |transfer: &Transfer| {
                    // its exception goes to the download manager, which sends TRANSFER_ABORTED
                    // with `str(err)` (`download.py:376-382`); the returned state is not used
                    match upgrade(&cell) {
                        Some(link) => {
                            link.download_finished_cb(transfer)
                                .map(|_| ())
                                .map_err(|err| {
                                    maker_connect_sdk::download::Exception::Other(
                                        err.class_name(),
                                        err.message().to_owned(),
                                    )
                                })
                        }
                        None => Ok(()),
                    }
                }));
        }

        // Bind command handlers
        let handlers: [(
            CommandType,
            fn(&PrusaLink, &SdkCommand) -> Result<CommandResult, CommandError>,
        ); 12] = [
            (CommandType::Gcode, PrusaLink::execute_gcode),
            (CommandType::SetValue, PrusaLink::set_value),
            (CommandType::PausePrint, PrusaLink::pause_print),
            (CommandType::ResetPrinter, PrusaLink::reset_printer),
            // CommandType.UPGRADE: self.upgrade_link (not covered)
            (CommandType::ResumePrint, PrusaLink::resume_print),
            (CommandType::StartPrint, PrusaLink::start_print),
            (CommandType::StopPrint, PrusaLink::stop_print),
            (CommandType::SendJobInfo, PrusaLink::job_info),
            (CommandType::LoadFilament, PrusaLink::load_filament),
            (CommandType::UnloadFilament, PrusaLink::unload_filament),
            (CommandType::SetPrinterReady, PrusaLink::set_printer_ready),
            (
                CommandType::CancelPrinterReady,
                PrusaLink::cancel_printer_ready,
            ),
        ];
        for (command, handler) in handlers {
            sdk.set_handler(command, command_handler(&cell, handler));
        }

        let add = |regexp: &fancy_regex::Regex, handler: Handler| {
            serial_parser.add_decoupled_handler(regexp, &handler, 0.0)
        };
        add(
            &PAUSE_PRINT_REGEX,
            parser_handler(&cell, |link, _| link.fw_pause_print()),
        )?;
        add(
            &RESUME_PRINT_REGEX,
            parser_handler(&cell, |link, _| link.fw_resume_print()),
        )?;
        add(
            &READY_REGEX,
            parser_handler(&cell, |link, _| link.fw_set_ready()),
        )?;
        add(
            &NOT_READY_REGEX,
            parser_handler(&cell, |link, _| link.fw_cancel_ready()),
        )?;
        add(
            &REPRINT_REGEX,
            parser_handler(&cell, |link, _| link.fw_reprint()),
        )?;

        // Init components first, so they all exist for signal binding stuff
        // TODO: does not need printer, the transfer object should be
        //  viewable from elsewhere imo
        let printer_number = cfg_int(&cfg.daemon, "printer_number")?.map(|n| n.to_string());
        let lcd_printer = LCDPrinter::new(
            Some(serial_queue.clone()),
            model.clone(),
            settings.clone(),
            sdk.clone(),
            printer_number,
            conditions.clone(),
        );
        let _ = link.lcd_printer.set(lcd_printer.clone());
        {
            let lcd = Arc::downgrade(&lcd_printer);
            let handler: Handler = Arc::new(move |fired: &Fired| {
                if let Some(lcd) = lcd.upgrade() {
                    lcd.lcd_updated(fired.r#match.as_deref());
                }
            });
            add(&LCD_UPDATE_REGEX, handler)?;
        }

        let job = Arc::new(Job::new(serial_queue.clone(), model.clone(), sdk.clone()));
        let _ = link.job.set(job.clone());
        let state_manager = StateManager::new(
            Arc::new(state_manager::Real),
            serial_parser.clone(),
            model.clone(),
            conditions.serial,
            conditions.hw,
        )?;
        let _ = link.state_manager.set(state_manager.clone());

        let file_printer = FilePrinter::new(
            serial_queue.clone(),
            serial_parser.as_ref(),
            model.clone(),
            &cfg,
        )?;
        let _ = link.file_printer.set(file_printer.clone());
        let storage_controller = StorageController::new(
            &cfg_str(&cfg.printer, "directory")?,
            serial_queue.clone(),
            serial_parser.clone(),
            model.clone(),
        )?;
        let _ = link.storage_controller.set(storage_controller.clone());
        let ip_updater = Arc::new(IPUpdater::new(
            &model,
            serial_queue.clone(),
            conditions.lan,
            Arc::new(ip_updater::Real),
        ));
        let _ = link.ip_updater.set(ip_updater.clone());
        let telemetry_passer = TelemetryPasser::new(model.clone(), sdk.clone(), settings.clone());
        let _ = link.telemetry_passer.set(telemetry_passer.clone());
        let printer_polling = PrinterPolling::new(
            serial_queue.clone(),
            printer.clone(),
            model.clone(),
            telemetry_passer.clone(),
            job.clone(),
            storage_controller.sd_card.clone(),
            PollingConditions {
                fw: conditions.fw,
                id: conditions.id,
                job_id: conditions.job_id,
                sn: conditions.sn,
            },
        )?;
        let _ = link.printer_polling.set(printer_polling.clone());
        let command_queue = CommandQueue::new(telemetry_passer.clone());
        let _ = link.command_queue.set(command_queue.clone());
        let context = CommandContext {
            serial_queue: serial_queue.clone(),
            serial_adapter: serial.clone(),
            serial_parser: serial_parser.clone(),
            model: model.clone(),
            printer: printer.clone(),
            state_manager: state_manager.clone(),
            file_printer: file_printer.clone(),
            job: job.clone(),
        };
        let _ = link.context.set(context.clone());
        let special_commands = SpecialCommands::new(
            serial_parser.as_ref(),
            Arc::new(SetReadyThroughQueue {
                command_queue: command_queue.clone(),
                context: context.clone(),
            }),
        )?;
        let _ = link.special_commands.set(special_commands.clone());

        // Set Transfer callbacks
        for set in [
            Transfer::set_started_cb,
            Transfer::set_progress_cb,
            Transfer::set_stopped_cb,
        ] {
            let cell = cell.clone();
            set(
                &sdk.transfer,
                Arc::new(move || {
                    if let Some(link) = upgrade(&cell) {
                        // an exception is logged by the caller's thread (difference 6)
                        let _ = link.transfer_activity_observed();
                    }
                }),
            );
        }
        for state in conditions.root_cond.iter() {
            let notify = |lcd: &Arc<LCDPrinter>| -> CondHandler {
                let lcd = Arc::downgrade(lcd);
                Arc::new(move |_: Condition, _: CondState| {
                    if let Some(lcd) = lcd.upgrade() {
                        lcd.notify();
                    }
                })
            };
            let _ = state.add_broke_handler(notify(&lcd_printer));
            let _ = state.add_fixed_handler(notify(&lcd_printer));
        }

        add(
            &MBL_TRIGGER_REGEX,
            parser_handler(&cell, |link, _| link.printer_polling()?.invalidate_mbl()),
        )?;
        add(
            &TM_CAL_START_REGEX,
            parser_handler(&cell, |link, _| link.block_serial_queue()),
        )?;
        add(
            &TM_CAL_END_REGEX,
            parser_handler(&cell, |link, _| link.unblock_serial_queue()),
        )?;
        add(
            &POWER_PANIC_REGEX,
            parser_handler(&cell, |link, _| link.power_panic_observed()),
        )?;
        add(
            &PP_RECOVER_REGEX,
            parser_handler(&cell, |link, _| link.recover_from_pp()),
        )?;
        add(
            &PP_AUTO_RECOVER_REGEX,
            parser_handler(&cell, |link, _| link.recover_from_pp()),
        )?;

        let print_stat_doubler =
            PrintStatDoubler::new(serial_parser.as_ref(), printer_polling.clone())?;
        let _ = link.print_stat_doubler.set(print_stat_doubler.clone());

        // Bind signals
        serial_queue.serial_queue_failed.connect(
            &receiver(&cell, |link, _: &Arc<SerialQueue>| {
                link.serial_queue_failed()
            }),
            false,
        );

        serial
            .failed_signal
            .connect(&receiver(&cell, |link, _: &()| link.serial_failed()), false);
        serial.renewed_signal.connect(
            &receiver(&cell, |link, _: &()| link.serial_renewed()),
            false,
        );
        serial_queue.instruction_confirmed_signal.connect(
            &receiver(&cell, |link, _: &Arc<SerialQueue>| {
                link.instruction_confirmed()
            }),
            false,
        );
        serial_queue.message_number_changed.connect(
            &receiver(&cell, |link, message_number: &i64| {
                link.serial_message_number_changed(*message_number)
            }),
            false,
        );
        add(
            &PRINTER_BOOT_REGEX,
            parser_handler(&cell, |link, _| link.printer_reconnected()),
        )?;
        add(
            &TM_ERROR_LOG_REGEX,
            parser_handler(&cell, |link, fired| link.log_tm_error(fired)),
        )?;

        // Set up the signals for special menu handling
        // And for passthrough
        {
            let job_weak = Arc::downgrade(&job);
            let file_opened: Arc<Receiver<Option<Arc<super::instruction::Match>>>> =
                Arc::new(move |r#match| {
                    if let Some(job) = job_weak.upgrade() {
                        let sdn_lfn = r#match
                            .as_ref()
                            .and_then(|m| m.named("sdn_lfn").map(str::to_owned));
                        let _ = job.file_opened(sdn_lfn.as_deref());
                    }
                });
            special_commands
                .open_result_signal
                .connect(&file_opened, false);
        }
        special_commands.start_print_signal.connect(
            &receiver(&cell, |link, _| link.state_manager()?.printing()),
            false,
        );
        special_commands.print_done_signal.connect(
            &receiver(&cell, |link, _| link.state_manager()?.finished()),
            false,
        );
        {
            let special = Arc::downgrade(&special_commands);
            let found: Arc<Receiver<String>> = Arc::new(move |menu_sfn: &String| {
                if let Some(special) = special.upgrade() {
                    special.menu_folder_found(menu_sfn);
                }
            });
            storage_controller.menu_found_signal.connect(&found, false);
            let special = Arc::downgrade(&special_commands);
            let gone: Arc<Receiver<()>> = Arc::new(move |_: &()| {
                if let Some(special) = special.upgrade() {
                    special.menu_folder_gone();
                }
            });
            storage_controller.sd_detached_signal.connect(&gone, false);
        }

        {
            let command_queue = Arc::downgrade(&command_queue);
            sdk.command.set_stop_cb(Arc::new(move || {
                if let Some(command_queue) = command_queue.upgrade() {
                    command_queue.clear_queue();
                }
            }));
        }

        job.job_info_updated_signal.connect(
            &receiver(&cell, |link, _: &()| link.job_info_updated()),
            false,
        );
        job.job_id_updated_signal.connect(
            &receiver(&cell, |link, job_id: &Option<i64>| {
                link.job_id_updated(*job_id)
            }),
            false,
        );
        state_manager.pre_state_change_signal.connect(
            &receiver(&cell, |link, command_id: &Option<i64>| {
                link.pre_state_change(*command_id)
            }),
            false,
        );
        state_manager.post_state_change_signal.connect(
            &receiver(&cell, |link, _: &()| link.post_state_change()),
            false,
        );
        state_manager.state_changed_signal.connect(
            &receiver(&cell, |link, changed: &StateChanged| {
                link.state_changed(changed)
            }),
            false,
        );
        state_manager.pause_signal.connect(
            &receiver(&cell, |link, _: &()| {
                link.file_printer()?.pause();
                Ok(())
            }),
            false,
        );
        file_printer.time_printing_signal.connect(
            &receiver(&cell, |link, time_printing: &i64| {
                link.time_printing_updated(*time_printing)
            }),
            false,
        );
        file_printer.new_print_started_signal.connect(
            &receiver(&cell, |link, _: &()| link.file_printer_started_printing()),
            false,
        );
        file_printer.print_stopped_signal.connect(
            &receiver(&cell, |link, _: &()| link.file_printer_stopped_printing()),
            false,
        );
        file_printer.print_finished_signal.connect(
            &receiver(&cell, |link, _: &()| link.file_printer_finished_printing()),
            false,
        );
        file_printer.byte_position_signal.connect(
            &receiver(&cell, |link, (current, total): &(i64, i64)| {
                link.byte_position_changed(*current, *total)
            }),
            false,
        );
        file_printer.layer_trigger_signal.connect(
            &receiver(&cell, |link, _: &()| {
                link.layer_trigger();
                Ok(())
            }),
            false,
        );
        file_printer.recovery_done_signal.connect(
            &receiver(&cell, |link, _: &()| {
                link.lcd_printer()?.notify();
                Ok(())
            }),
            false,
        );
        storage_controller.folder_attached_signal.connect(
            &receiver(&cell, |link, path: &String| link.folder_attach(path)),
            false,
        );
        storage_controller.folder_detached_signal.connect(
            &receiver(&cell, |link, path: &String| link.folder_detach(path)),
            false,
        );
        storage_controller.sd_attached_signal.connect(
            &receiver(&cell, |link, files: &Option<File>| {
                link.sd_attach(files.as_ref())
            }),
            false,
        );
        storage_controller
            .sd_detached_signal
            .connect(&receiver(&cell, |link, _: &()| link.sd_detach()), false);
        storage_controller.sd_tree_updated_signal.connect(
            &receiver(&cell, |link, tree: &Option<File>| {
                link.sd_tree_updated(tree.as_ref())
            }),
            false,
        );
        printer_polling.printer_type.became_valid_signal.connect(
            &receiver(&cell, |link, item: &Arc<WatchedItem<i64>>| {
                link.printer_type_changed(item)
            }),
            false,
        );
        printer_polling.print_state.became_valid_signal.connect(
            &receiver(
                &cell,
                |link, item: &Arc<WatchedItem<Option<PrintState>>>| link.print_state_changed(item),
            ),
            false,
        );
        printer_polling.byte_position.value_changed_signal.connect(
            &receiver(&cell, |link, value: &(i64, i64)| {
                link.byte_position_changed(value.0, value.1)
            }),
            false,
        );
        printer_polling.mixed_path.value_changed_signal.connect(
            &receiver(&cell, |link, path: &String| link.mixed_path_changed(path)),
            false,
        );
        printer_polling
            .progress_broken
            .value_changed_signal
            .connect(
                &receiver(&cell, |link, progress_broken: &bool| {
                    link.progress_broken(*progress_broken)
                }),
                false,
            );
        printer_polling.mbl.value_changed_signal.connect(
            &receiver(&cell, |link, data: &Value| link.mbl_data_changed(data)),
            false,
        );
        printer_polling.sheet_settings.value_changed_signal.connect(
            &receiver(&cell, |link, sheets: &Vec<Sheet>| {
                link.sheet_settings_changed(sheets)
            }),
            false,
        );
        printer_polling.active_sheet.value_changed_signal.connect(
            &receiver(&cell, |link, active_sheet: &i64| {
                link.active_sheet_changed(*active_sheet)
            }),
            false,
        );
        printer_polling.mmu_connected.value_changed_signal.connect(
            &receiver(&cell, |link, _: &bool| link.mmu_connection_changed()),
            false,
        );
        printer_polling.mmu_version.value_changed_signal.connect(
            &receiver(&cell, |link, _: &Option<String>| link.mmu_info_changed()),
            false,
        );
        {
            let lcd = Arc::downgrade(&lcd_printer);
            let notify: Arc<Receiver<i64>> = Arc::new(move |_: &i64| {
                if let Some(lcd) = lcd.upgrade() {
                    lcd.notify();
                }
            });
            printer_polling
                .speed_multiplier
                .value_changed_signal
                .connect(&notify, false);
        }

        {
            let cell = cell.clone();
            let _ = CHAIN
                .api
                .add_fixed_handler(Arc::new(move |_: Condition, _: CondState| {
                    if let Some(link) = upgrade(&cell) {
                        // an exception is logged by the caller's thread (difference 6)
                        let _ = link.connection_renewed();
                    }
                }));
        }

        // get the ip, then poll the rest of the network info
        {
            use super::updatable::Update;
            ip_updater.update()?;
        }
        ip_updater
            .updated_signal
            .connect(&receiver(&cell, |link, _: &()| link.ip_updated()), false);

        // self.camera_governor.start() (not covered)

        // Leave the non-polled telemetry split from the rest
        let auto_telemetry = super::auto_telemetry::AutoTelemetry::new(
            serial_parser.as_ref(),
            serial_queue.clone(),
            model.clone(),
            telemetry_passer.clone(),
        )?;
        let _ = link.auto_telemetry.set(auto_telemetry.clone());
        auto_telemetry
            .updatable
            .start(auto_telemetry.clone())
            .map_err(runtime)?;

        let mmu_observer = MMUObserver::new(
            serial_parser.clone(),
            model.clone(),
            sdk.clone(),
            telemetry_passer.clone(),
        )?;
        let _ = link.mmu_observer.set(mmu_observer.clone());

        mmu_observer.error_changed_signal.connect(
            &receiver(&cell, |link, _: &()| link.mmu_error_changed()),
            false,
        );

        link.keepalive()?.start().map_err(runtime)?;
        link.printer_polling()?.start()?;
        link.storage_controller()?.start().map_err(runtime)?;
        link.ip_updater()?
            .updatable
            .start(link.ip_updater()?.clone())
            .map_err(runtime)?;
        link.lcd_printer()?.start()?;
        link.command_queue()?.start().map_err(runtime)?;
        link.telemetry_passer()?.start().map_err(runtime)?;
        link.printer()?.start().map_err(runtime)?;

        // log.debug("Initialization done")

        // debug = False: the debug shell is not started (not covered)
        Ok(link)
    }

    /// The SDK printer `MyPrinter` augments (difference 7)
    fn sdk(&self) -> Result<&Arc<Printer>, PyErr> {
        Ok(&self.printer()?.printer)
    }

    /// `stop(fast=False)` (`:442-509`): Calls stop on every module containing a thread, for
    /// debugging prints out all threads which are still running and sets an event to signalize
    /// that PrusaLink has stopped.
    pub fn stop(&self, fast: bool) -> Result<(), PyErr> {
        // log.debug("Stop start%s", ' fast' if fast else '')

        let was_printing = self.file_printer_data()?.0;
        let was_sd_printing =
            self.printer_polling()?.print_state.value() == Some(Some(PrintState::SdPrinting));

        self.quit_evt.set();
        // self.camera_governor.stop() (not covered)
        self.file_printer()?.stop();
        self.command_queue()?.stop();
        self.telemetry_passer()?.stop();
        self.sdk()?.stop_loop();
        self.printer()?.indicate_stop();
        self.printer_polling()?.stop();
        self.storage_controller()?.stop();
        self.keepalive()?.stop();
        self.lcd_printer()?.stop(fast)?;
        // This is for pylint to stop complaining, I'd like stop(fast) more
        if fast {
            self.ip_updater()?.updatable.stop();
            self.auto_telemetry()?.updatable.stop();
        } else {
            self.ip_updater()?.proper_stop()?;
            self.auto_telemetry()?.proper_stop()?;
        }

        if was_sd_printing {
            self.serial()?.enable_dtr_resets()?;
        }

        self.serial_queue()?.stop()?;
        self.serial_parser.stop();

        if was_printing && !fast {
            // except SerialException: pass
            let _ = self.serial()?.write(b"M603\n");
        }

        self.serial()?.stop();
        // log.debug("Stop signalled")

        if !fast {
            // self.service_discovery.unregister() (not covered)
            self.file_printer()?.wait_stopped().map_err(runtime)?;
            self.telemetry_passer()?.wait_stopped().map_err(runtime)?;
            self.printer()?.wait_stopped().map_err(runtime)?;
            self.printer_polling()?.wait_stopped()?;
            self.storage_controller()?.wait_stopped().map_err(runtime)?;
            self.keepalive()?.wait_stopped().map_err(runtime)?;
            self.lcd_printer()?.wait_stopped();
            self.ip_updater()?
                .updatable
                .wait_stopped()
                .map_err(runtime)?;
            // self.camera_governor.wait_stopped() (not covered)
            self.auto_telemetry()?
                .updatable
                .wait_stopped()
                .map_err(runtime)?;
            self.serial_queue()?.wait_stopped().map_err(runtime)?;
            self.serial_parser.wait_stopped().map_err(runtime)?;
            self.serial()?.wait_stopped().map_err(runtime)?;

            // log.debug("Remaining threads, that might prevent stopping:")
            // for thread in enumerate_threads(): log.debug(thread)
        }
        self.stopped_event.set();
        // log.info("Stop completed%s", ' fast!' if fast else '')
        Ok(())
    }

    /// `self.model.file_printer`: (printing, recovering)
    fn file_printer_data(&self) -> Result<(bool, bool), PyErr> {
        let data = self
            .model
            .lock()
            .unwrap()
            .file_printer
            .clone()
            .ok_or_else(|| {
                PyErr::Other(
                    "AttributeError",
                    "'Model' object has no attribute 'file_printer'".to_owned(),
                )
            })?;
        let data = data.lock().unwrap();
        Ok((data.printing, data.recovering))
    }

    // --- Download callbacks ---

    /// `printed_file_cb()` (`:512-518`): Return absolute path of the currently printed file.
    pub fn printed_file_cb(&self) -> Option<String> {
        // the SDK calls it only after `printer.start()` (`:394`), when `self.job` is set
        let data = self.job().ok()?.data.lock().unwrap();
        if data.job_state == JobState::InProgress {
            return data.selected_file_path.clone();
        }
        None
    }

    /// `download_finished_cb(transfer)` (`:519-541`): Called when download is finished
    /// successfully
    pub fn download_finished_cb(
        &self,
        transfer: &Transfer,
    ) -> Result<TransferCallbackState, PyErr> {
        let (to_print, path) = {
            let data = transfer.data();
            (data.to_print, data.path.clone())
        };
        if !to_print.unwrap_or(false) {
            return Ok(TransferCallbackState::Success);
        }

        if self.sdk()?.state() == State::Attention {
            return Ok(TransferCallbackState::PrinterInAttention);
        }

        let job_state = self.job()?.data.lock().unwrap().job_state;
        if job_state == JobState::Idle {
            self.job()?.deselect_file()?;
            // not covered (ours): a transfer to print without a path (Connect gives one)
            let path = path.ok_or_else(|| {
                PyErr::TypeError("(ours) not covered: a transfer without a path".to_owned())
            })?;
            if !self
                .sdk()?
                .fs
                .wait_until_path(&path, PATH_WAIT_TIMEOUT as f64)
            {
                // log.warning("Transferred file %s not found in tree", transfer.path)
                return Ok(TransferCallbackState::NotInTree);
            }

            self.job()?.select_file(&path)?;
            let selected_file_path = self
                .job()?
                .data
                .lock()
                .unwrap()
                .selected_file_path
                .clone()
                // `select_file` has just set it (`job.rs`)
                .ok_or_else(|| {
                    PyErr::TypeError("(ours) not covered: no file selected".to_owned())
                })?;
            self.command_queue()?
                .do_command(Arc::new(StartPrint::new(
                    self.context()?.clone(),
                    &selected_file_path,
                    None,
                    Source::Connect,
                )))
                .map_err(command_err)?;
            return Ok(TransferCallbackState::Success);
        }

        // log.warning("Printer is printing another file.")
        Ok(TransferCallbackState::AnotherPrinting)
    }

    // --- Command handlers ---

    fn do_command(
        &self,
        command: impl CommandRun + 'static,
    ) -> Result<CommandResult, CommandError> {
        self.command_queue()?.do_command(Arc::new(command))
    }

    /// `execute_gcode(caller)` (`:545-552`): Connects the command to exectue gcode from CONNECT
    /// with its handler
    pub fn execute_gcode(&self, caller: &SdkCommand) -> Result<CommandResult, CommandError> {
        let gcode = kwarg_str(caller, "gcode")?;
        let command = ExecuteGcode::new(
            self.context()?.clone(),
            &gcode,
            Some(caller.command_id()),
            Source::Connect,
        );
        self.do_command(command)
    }

    /// `set_value(caller)` (`:554-561`): Connects the command to set speed, flow or
    /// temperatures from CONNECT with its handler
    pub fn set_value(&self, caller: &SdkCommand) -> Result<CommandResult, CommandError> {
        let command = SetValue::new(
            self.context()?.clone(),
            kwargs_of(caller),
            Some(caller.command_id()),
            Source::Connect,
        );
        self.do_command(command)
    }

    /// `start_print(caller)` (`:563-570`): Connects the command to start print from CONNECT
    /// with its handler
    pub fn start_print(&self, caller: &SdkCommand) -> Result<CommandResult, CommandError> {
        let path = kwarg_str(caller, "path")?;
        let command = StartPrint::new(
            self.context()?.clone(),
            &path,
            Some(caller.command_id()),
            Source::Connect,
        );
        self.do_command(command)
    }

    /// `pause_print(caller)` (`:572-577`): Connects the command to pause print from CONNECT
    /// with its handler
    pub fn pause_print(&self, caller: &SdkCommand) -> Result<CommandResult, CommandError> {
        let command = PausePrint::new(
            self.context()?.clone(),
            Some(caller.command_id()),
            Source::Connect,
        );
        self.do_command(command)
    }

    /// `resume_print(caller)` (`:579-584`): Connects the command to resume print from CONNECT
    /// with its handler
    pub fn resume_print(&self, caller: &SdkCommand) -> Result<CommandResult, CommandError> {
        let command = ResumePrint::new(
            self.context()?.clone(),
            Some(caller.command_id()),
            Source::Connect,
        );
        self.do_command(command)
    }

    /// `stop_print(caller)` (`:586-591`): Connects the command to stop print from CONNECT with
    /// its handler
    pub fn stop_print(&self, caller: &SdkCommand) -> Result<CommandResult, CommandError> {
        let command = StopPrint::new(
            self.context()?.clone(),
            Some(caller.command_id()),
            Source::Connect,
        );
        self.do_command(command)
    }

    /// `reset_printer(caller)` (`:593-598`): Connects the command to reset printer from CONNECT
    /// with its handler
    pub fn reset_printer(&self, caller: &SdkCommand) -> Result<CommandResult, CommandError> {
        let command = ResetPrinter::new(
            self.context()?.clone(),
            Some(caller.command_id()),
            Source::Connect,
        );
        self.command_queue()?.force_command(Arc::new(command))
    }

    /// `job_info(caller)` (`:607-612`): Connects the command to send job info from CONNECT with
    /// its handler
    pub fn job_info(&self, caller: &SdkCommand) -> Result<CommandResult, CommandError> {
        let command = JobInfo::new(
            self.context()?.clone(),
            Some(caller.command_id()),
            Source::Connect,
        );
        self.do_command(command)
    }

    /// `load_filament(caller)` (`:614-618`): Load filament
    pub fn load_filament(&self, caller: &SdkCommand) -> Result<CommandResult, CommandError> {
        let command = LoadFilament::new(
            self.context()?.clone(),
            kwargs_of(caller),
            Some(caller.command_id()),
            Source::Connect,
        );
        self.do_command(command)
    }

    /// `unload_filament(caller)` (`:620-624`): Unload filament
    pub fn unload_filament(&self, caller: &SdkCommand) -> Result<CommandResult, CommandError> {
        let command = UnloadFilament::new(
            self.context()?.clone(),
            kwargs_of(caller),
            Some(caller.command_id()),
            Source::Connect,
        );
        self.do_command(command)
    }

    /// `set_printer_ready(caller)` (`:626-629`): Set printer ready
    pub fn set_printer_ready(&self, caller: &SdkCommand) -> Result<CommandResult, CommandError> {
        let command = SetReady::new(
            self.context()?.clone(),
            Some(caller.command_id()),
            Source::Connect,
        );
        self.do_command(command)
    }

    /// `cancel_printer_ready(caller)` (`:631-634`): Cancel printer ready
    pub fn cancel_printer_ready(&self, caller: &SdkCommand) -> Result<CommandResult, CommandError> {
        let command = CancelReady::new(
            self.context()?.clone(),
            Some(caller.command_id()),
            Source::Connect,
        );
        self.do_command(command)
    }

    // --- FW Command handlers ---

    /// `fw_pause_print()` (`:638-646`): Pauses the print, when fw asks to through serial. This
    /// is activated by the user most of the time
    pub fn fw_pause_print(&self) -> Result<(), PyErr> {
        // FIXME: The source is wrong for the LCD pause
        // prctl_name()
        let command = PausePrint::new(self.context()?.clone(), None, Source::Firmware);
        self.command_queue()?.enqueue_command(Arc::new(command));
        Ok(())
    }

    /// `fw_resume_print()` (`:648-655`): Pauses the print, when fw asks to through serial. This
    /// happens, when the user presses resume on the LCD
    pub fn fw_resume_print(&self) -> Result<(), PyErr> {
        let command = ResumePrint::new(self.context()?.clone(), None, Source::User);
        self.command_queue()?.enqueue_command(Arc::new(command));
        Ok(())
    }

    /// `fw_set_ready()` (`:657-661`): Set printer ready from the printer LCD menu
    pub fn fw_set_ready(&self) -> Result<(), PyErr> {
        let command = SetReady::new(self.context()?.clone(), None, Source::User);
        self.command_queue()?.enqueue_command(Arc::new(command));
        Ok(())
    }

    /// `fw_cancel_ready()` (`:663-667`): Cancel printer ready from the printer LCD menu
    pub fn fw_cancel_ready(&self) -> Result<(), PyErr> {
        let command = CancelReady::new(self.context()?.clone(), None, Source::User);
        self.command_queue()?.enqueue_command(Arc::new(command));
        Ok(())
    }

    /// `fw_reprint()` (`:669-673`): Prints the last job again, activated from the printer LCD
    /// screen
    pub fn fw_reprint(&self) -> Result<(), PyErr> {
        let command =
            RePrint::new(self.context()?.clone(), None, Source::User).map_err(command_err)?;
        self.command_queue()?.enqueue_command(Arc::new(command));
        Ok(())
    }

    // --- Signal handlers ---

    /// `layer_trigger(_)` (`:676-678`): Passes the call to trigger to the camera controller
    /// (not covered: no camera controller)
    pub fn layer_trigger(&self) {
        // self.printer()?.camera_controller.layer_trigger()
    }

    /// `mbl_data_changed(data)` (`:680-685`): Sends the mesh bed leveling data to Connect
    pub fn mbl_data_changed(&self, data: &Value) -> Result<(), PyErr> {
        let mbl = data
            .get("data")
            .cloned()
            .ok_or_else(|| PyErr::KeyError("data".to_owned()))?;
        self.sdk()?.attrs().mbl = serde_json::from_value(mbl.clone()).ok();
        let mut kwargs = Kwargs::new();
        kwargs.insert("mbl".to_owned(), mbl);
        self.sdk()?
            .event_cb(EventType::MeshBedData, Source::Marlin, None, None, kwargs);
        Ok(())
    }

    /// `sheet_settings_changed(printer_sheets)` (`:687-702`): Sends the new sheet settings
    pub fn sheet_settings_changed(&self, printer_sheets: &[Sheet]) -> Result<(), PyErr> {
        let sdk_sheets: Vec<maker_connect_sdk::models::Sheet> = printer_sheets
            .iter()
            .map(|sheet| maker_connect_sdk::models::Sheet {
                name: sheet.name.clone(),
                z_offset: sheet.z_offset,
            })
            .collect();
        let as_json: Vec<Value> = sdk_sheets
            .iter()
            .map(|sheet| json!({"name": sheet.name, "z_offset": sheet.z_offset}))
            .collect();
        self.sdk()?.attrs().sheet_settings = Some(sdk_sheets);

        if !self.sdk()?.is_initialised() {
            return Ok(());
        }
        let mut kwargs = Kwargs::new();
        kwargs.insert("sheet_settings".to_owned(), Value::Array(as_json));
        self.sdk()?
            .event_cb(EventType::Info, Source::User, None, None, kwargs);
        Ok(())
    }

    /// `active_sheet_changed(active_sheet)` (`:704-712`): Sends the new active sheet
    pub fn active_sheet_changed(&self, active_sheet: i64) -> Result<(), PyErr> {
        self.sdk()?.attrs().active_sheet = Some(active_sheet);

        if !self.sdk()?.is_initialised() {
            return Ok(());
        }
        let mut kwargs = Kwargs::new();
        kwargs.insert("active_sheet".to_owned(), json!(active_sheet));
        self.sdk()?
            .event_cb(EventType::Info, Source::User, None, None, kwargs);
        Ok(())
    }

    /// `mmu_connection_changed(_)` (`:714-719`): Notifies the telemetry passer about the new
    /// state of the mmu connection ans continues ba calling the info sending method
    pub fn mmu_connection_changed(&self) -> Result<(), PyErr> {
        self.telemetry_passer()?.state_changed()?;
        self.mmu_info_changed()
    }

    /// `mmu_info_changed(_)` (`:721-749`): Sends the mmu connection status
    pub fn mmu_info_changed(&self) -> Result<(), PyErr> {
        // `None` until the item has a value, as the source's `.value`
        let mmu_connected = self.printer_polling()?.mmu_connected.value();
        let mut mmu_version = self.printer_polling()?.mmu_version.value().flatten();
        if mmu_connected != Some(true) {
            mmu_version = None;
        }

        {
            let mut attrs = self.sdk()?.attrs();
            attrs.mmu_enabled = mmu_connected;
            // Hardcoded MMU3, sorry
            attrs.mmu_type = if mmu_connected == Some(true) {
                Some(MmuType::Mmu3)
            } else {
                None
            };
        }

        if !self
            .printer_polling()?
            .mmu_version
            .state
            .lock()
            .unwrap()
            .valid
        {
            return Ok(());
        }

        self.sdk()?.attrs().mmu_fw = mmu_version.clone();

        if !self.sdk()?.is_initialised() {
            return Ok(());
        }

        let mut kwargs = Kwargs::new();
        let mut mmu = Map::new();
        mmu.insert("enabled".to_owned(), json!(mmu_connected));
        let mmu_type = self.sdk()?.attrs().mmu_type;
        if let (Some(true), Some(mmu_type)) = (mmu_connected, mmu_type) {
            mmu.insert("version".to_owned(), json!(mmu_version));
            kwargs.insert("slots".to_owned(), json!(consts::mmu_slot_count(mmu_type)));
        }
        kwargs.insert("mmu".to_owned(), Value::Object(mmu));

        self.sdk()?
            .event_cb(EventType::Info, Source::Firmware, None, None, kwargs);
        Ok(())
    }

    /// `mmu_error_changed(_)` (`:751-753`): Connect the mmu error code changing to the state
    /// manager
    pub fn mmu_error_changed(&self) -> Result<(), PyErr> {
        self.state_manager()?.mmu_error_changed()
    }

    /// `job_info_updated(_)` (`:755-764`): On job info update, sends the updated job info to
    /// the Connect
    pub fn job_info_updated(&self) -> Result<(), PyErr> {
        let command = JobInfo::new(self.context()?.clone(), None, Source::Connect);
        match self.do_command(command) {
            Err(_) => {
                // log.warning("Job update could not get job info")
            }
            Ok(mut job_info) => {
                job_info.insert("source".to_owned(), json!(Source::Firmware.value()));
                event_cb_from(self.sdk()?, job_info);
            }
        }
        Ok(())
    }

    /// `job_id_updated(_, job_id)` (`:766-769`): Passes the job_id into the SDK
    pub fn job_id_updated(&self, job_id: Option<i64>) -> Result<(), PyErr> {
        self.sdk()?.attrs().job_id = job_id;
        self.printer_polling()?.ensure_job_id()
    }

    /// `printer_type_changed(item)` (`:771-796`): Watches for printer type mismatches
    pub fn printer_type_changed(&self, item: &WatchedItem<i64>) -> Result<(), PyErr> {
        let settings_type_name = {
            let settings = self.settings.lock().unwrap();
            match settings.printer.attr("type") {
                Ok(value) if value.truthy() => value.to_string(),
                _ => return Ok(()),
            }
        };

        let settings_type = PRINTER_CONF_TYPES
            .iter()
            .find(|(name, _)| *name == settings_type_name)
            .map(|(_, printer_type)| *printer_type)
            .ok_or_else(|| PyErr::KeyError(settings_type_name.clone()))?;
        let value = item.value();
        let detected_type = PRINTER_TYPES
            .iter()
            .find(|(key, _)| Some(*key) == value)
            .map(|(_, printer_type)| *printer_type)
            .ok_or_else(|| {
                PyErr::KeyError(value.map_or_else(|| "None".to_owned(), |v| v.to_string()))
            })?;
        let set_upgraded = |state| {
            self.conditions
                .upgraded
                .set_state(state)
                .map_err(|e| PyErr::ValueError(e.to_string()))
        };
        if settings_type == detected_type {
            return set_upgraded(CondState::Ok);
        }

        let use_connect = self.settings.lock().unwrap().use_connect();
        if use_connect {
            // log.warning("Configured printer type does not match the one of the printer")
            set_upgraded(CondState::Nok)?;
            // Keep this getter spinning, so we get called again
            self.printer_polling()?
                .schedule_printer_type_invalidation()?;
        } else {
            // If not using connect, update the type straight away
            let type_name = PRINTER_CONF_TYPES
                .iter()
                .find(|(_, printer_type)| *printer_type == detected_type)
                .map(|(name, _)| *name)
                .ok_or_else(|| PyErr::KeyError(detected_type.to_string()))?;
            {
                let mut settings = self.settings.lock().unwrap();
                settings
                    .printer
                    .set("type", ConfigValue::Str(type_name.to_owned()));
                settings.update_sections(true).map_err(cfg_err)?;
                self.write_settings(&settings)?;
            }

            set_upgraded(CondState::Ok)?;
        }
        Ok(())
    }

    /// `with open(self.cfg.printer.settings, 'w', encoding='utf-8') as ini:
    /// self.settings.write(ini)` (difference 3)
    fn write_settings(&self, settings: &Settings) -> Result<(), PyErr> {
        let path = cfg_str(&self.cfg.printer, "settings")?;
        settings
            .parser
            .write_file(Path::new(&path))
            .map_err(cfg_err)
    }

    /// `print_state_changed(item)` (`:798-807`): Handles the newly observed print state
    pub fn print_state_changed(&self, item: &WatchedItem<Option<PrintState>>) -> Result<(), PyErr> {
        let Some(Some(value)) = item.value() else {
            return Err(PyErr::AssertionError(String::new()));
        };
        match value {
            PrintState::SdPrinting => self.observed_print(),
            PrintState::NotSdPrinting => self.observed_no_print(),
            PrintState::SdPaused => self.observed_sd_pause(),
            PrintState::SerialPaused => self.observed_serial_pause(),
        }
    }

    /// `observed_print()` (`:809-818`): The telemetry can observe some states, this method
    /// connects it observing a print in progress to the state manager
    pub fn observed_print(&self) -> Result<(), PyErr> {
        let command = DisableResets::new(self.context()?.clone(), None, Source::Connect);
        self.command_queue()?.enqueue_command(Arc::new(command));
        self.state_manager()?.expect_change(StateChange::to(
            vec![(State::Printing, Some(Source::Firmware))],
            None,
        ));
        let result = self.state_manager()?.printing();
        self.state_manager()?.stop_expecting_change();
        result
    }

    /// `observed_sd_pause()` (`:820-827`): Connects telemetry observing a paused sd print to the
    /// state manager
    pub fn observed_sd_pause(&self) -> Result<(), PyErr> {
        self.state_manager()?.expect_change(StateChange::to(
            vec![(State::Paused, Some(Source::Firmware))],
            None,
        ));
        let result = self.state_manager()?.paused();
        self.state_manager()?.stop_expecting_change();
        result
    }

    /// `observed_serial_pause()` (`:829-842`): If the printer says the serial print is paused,
    /// but we're not serial printing at all, we'll resolve it by stopping whatever was going on
    /// before. If the serial print is recovering, we tell that to connnect
    pub fn observed_serial_pause(&self) -> Result<(), PyErr> {
        if self.file_printer_data()?.1 {
            self.state_manager()?.expect_change(StateChange::to(
                vec![(State::Paused, Some(Source::Firmware))],
                Some("Waiting for the user to recover the print after a power failure."),
            ));
            let result = self.state_manager()?.paused();
            self.state_manager()?.stop_expecting_change();
            return result;
        }
        Ok(())
    }

    /// `observed_no_print()` (`:844-856`): Useful only when not serial printing. Connects
    /// telemetry observing there's no print in progress to the state_manager
    pub fn observed_no_print(&self) -> Result<(), PyErr> {
        let command = EnableResets::new(self.context()?.clone(), None, Source::Connect);
        self.command_queue()?.enqueue_command(Arc::new(command));
        // When serial printing, the printer reports not printing
        // Let's ignore it in that case
        if !self.file_printer_data()?.0 {
            self.state_manager()?.expect_change(StateChange::from(
                vec![(State::Printing, Some(Source::Firmware))],
                None,
            ));
            let result = self.state_manager()?.stopped_or_not_printing();
            self.state_manager()?.stop_expecting_change();
            return result;
        }
        Ok(())
    }

    /// `progress_broken(progress_broken)` (`:858-863`): Connects telemetry, which can see the
    /// progress returning garbage values to the job component
    pub fn progress_broken(&self, progress_broken: bool) -> Result<(), PyErr> {
        self.job()?.progress_broken(progress_broken);
        Ok(())
    }

    /// `byte_position_changed(_, current, total)` (`:865-867`): Passes byte positions to the
    /// job component
    pub fn byte_position_changed(&self, current: i64, total: i64) -> Result<(), PyErr> {
        self.job()?.file_position(current, total);
        Ok(())
    }

    /// `mixed_path_changed(path)` (`:869-871`): Connects telemetry observed file path to the
    /// job component
    pub fn mixed_path_changed(&self, path: &str) -> Result<(), PyErr> {
        self.job()?.process_mixed_path(path)
    }

    /// `_reset_print_stats()` (`:873-882`): Reset print stats on the printer and in telemetry
    fn _reset_print_stats(&self) -> Result<(), PyErr> {
        let gcode = get_print_stats_gcode(-1, -1, -1, -1, -1, -1);
        enqueue_instruction(self.serial_queue()?.as_ref(), &gcode, false, false)?;

        self.telemetry_passer()?.set_telemetry(&Telemetry {
            time_printing: Some(0),
            time_remaining: Some(0),
            filament_change_in: Some(0),
            ..Telemetry::default()
        })
    }

    /// `file_printer_started_printing(_)` (`:884-886`): Tells the state manager about a new
    /// print job starting
    pub fn file_printer_started_printing(&self) -> Result<(), PyErr> {
        self.state_manager()?.file_printer_started_printing()
    }

    /// `file_printer_stopped_printing(_)` (`:888-890`): Connects file printer stopping with
    /// state manager
    pub fn file_printer_stopped_printing(&self) -> Result<(), PyErr> {
        self.state_manager()?.stopped()
    }

    /// `file_printer_finished_printing(_)` (`:892-894`): Connects file printer finishing a
    /// print with state manager
    pub fn file_printer_finished_printing(&self) -> Result<(), PyErr> {
        self.state_manager()?.finished()
    }

    /// `serial_failed(_)` (`:896-899`): Connects serial errors with state manager
    pub fn serial_failed(&self) -> Result<(), PyErr> {
        self.state_manager()?.serial_error()?;
        self.file_printer()?.stop_print();
        Ok(())
    }

    /// `serial_renewed(_)` (`:901-904`): Connects serial recovery with state manager
    pub fn serial_renewed(&self) -> Result<(), PyErr> {
        self.state_manager()?.serial_error_resolved()?;
        self.printer_reconnected()
    }

    /// `set_sn(_, serial_number)` (`:906-916`): Set serial number and fingerprint
    pub fn set_sn(&self, serial_number: &str) -> Result<(), PyErr> {
        // Only do it if the serial number is missing
        // Setting it for a second time raises an error for some reason
        match self.sdk()?.sn() {
            None => {
                let _ = self.sdk()?.set_sn(serial_number);
                let _ = self
                    .sdk()?
                    .set_fingerprint(&make_fingerprint(serial_number));
                Ok(())
            }
            Some(sn) if sn != serial_number => {
                // log.error("The new serial number is different from the old one!")
                Err(PyErr::Other(
                    "RuntimeError",
                    format!("Serial numbers differ original: {sn} new one: {serial_number}."),
                ))
            }
            Some(_) => Ok(()),
        }
    }

    /// `printer_registered(token)` (`:918-928`): Store settings with updated token when printer
    /// was registered.
    pub fn printer_registered(&self, token: &str) -> Result<(), PyErr> {
        let printer_type = self.sdk()?.type_();
        let printer_type_string = PRINTER_CONF_TYPES
            .iter()
            .find(|(_, t)| Some(*t) == printer_type)
            .map(|(name, _)| *name)
            .ok_or_else(|| {
                PyErr::KeyError(printer_type.map_or_else(|| "None".to_owned(), |t| t.to_string()))
            })?;
        let mut settings = self.settings.lock().unwrap();
        settings
            .printer
            .set("type", ConfigValue::Str(printer_type_string.to_owned()));
        settings
            .service_connect
            .set("token", ConfigValue::Str(token.to_owned()));
        settings.update_sections(false).map_err(cfg_err)?;
        let use_connect = settings.use_connect();
        self.conditions.use_connect_errors(use_connect);
        self.keepalive()?.set_use_connect(use_connect);
        self.write_settings(&settings)
    }

    /// `ip_updated(_)` (`:930-932`): On every ip change from ip updater sends a new info
    pub fn ip_updated(&self) -> Result<(), PyErr> {
        self.printer_polling()?.invalidate_network_info()
    }

    /// `folder_attach(_, path)` (`:934-936`): Connects a folder being attached to PrusaConnect
    /// events
    pub fn folder_attach(&self, path: &str) -> Result<(), PyErr> {
        self.sdk()?
            .attach(path, basename(path), StorageType::Local, None)
            .map_err(files_err)
    }

    /// `folder_detach(_, path)` (`:938-940`): Connects a folder being detached to PrusaConnect
    /// events
    pub fn folder_detach(&self, path: &str) -> Result<(), PyErr> {
        self.sdk()?.detach(basename(path)).map_err(files_err)
    }

    /// `sd_attach(_, files)` (`:942-945`): Connects the sd being attached to PrusaConnect events
    pub fn sd_attach(&self, files: Option<&File>) -> Result<(), PyErr> {
        // not covered (ours): no files yet (`SDCardData.files` unset); PrusaLink would attach a
        // storage without a tree
        let files = files.ok_or_else(|| {
            PyErr::TypeError("(ours) not covered: an SD card without files".to_owned())
        })?;
        sd_attach_to(self.sdk()?, files)
    }

    /// `sd_tree_updated(_, tree)` (`:947-949`): Gives the SDK the freshly listed SD card files
    pub fn sd_tree_updated(&self, tree: Option<&File>) -> Result<(), PyErr> {
        // not covered (ours): no files yet (`SDCardData.files` unset); PrusaLink would compare
        // and keep a `None` tree
        let tree = tree.ok_or_else(|| {
            PyErr::TypeError("(ours) not covered: an SD card without files".to_owned())
        })?;
        sd_tree_updated_on(self.printer()?, tree)
    }

    /// `sd_detach(_)` (`:951-953`): Connects the sd being detached to PrusaConnect events
    pub fn sd_detach(&self) -> Result<(), PyErr> {
        self.sdk()?.fs.detach(SD_STORAGE_NAME).map_err(files_err)
    }

    /// `instruction_confirmed(_)` (`:955-959`): Connects instruction confirmation from serial
    /// queue to state manager
    pub fn instruction_confirmed(&self) -> Result<(), PyErr> {
        self.state_manager()?.instruction_confirmed()
    }

    /// `serial_message_number_changed(message_number)` (`:961-964`): Connects serial message
    /// number change to file printer for power panic to work
    pub fn serial_message_number_changed(&self, message_number: i64) -> Result<(), PyErr> {
        self.file_printer()?
            .serial_message_number_changed(message_number)
    }

    /// `block_serial_queue()` (`:966-968`): Blocks the serial queue
    pub fn block_serial_queue(&self) -> Result<(), PyErr> {
        self.serial_queue()?.block_sending();
        Ok(())
    }

    /// `unblock_serial_queue()` (`:970-972`): Unblocks the serial queue
    pub fn unblock_serial_queue(&self) -> Result<(), PyErr> {
        self.serial_queue()?.unblock_sending();
        Ok(())
    }

    /// `power_panic_observed()` (`:974-983`): Routes a power panic message to components
    pub fn power_panic_observed(&self) -> Result<(), PyErr> {
        self.file_printer()?.power_panic();
        self.state_manager()?.power_panic_observed();
        self.serial()?.power_panic_observed();
        self.state_manager()?.paused()?;
        // This is normally a bad idea in a serial handler
        // But as we are holding the serial disconnected anyways, it's OK
        std::thread::sleep(std::time::Duration::from_secs(10));
        self.serial()?.power_panic_unblock();
        Ok(())
    }

    /// `recover_from_pp()` (`:985-987`): Recover from power panic
    pub fn recover_from_pp(&self) -> Result<(), PyErr> {
        let command = PPRecovery::new(self.context()?.clone(), None, Source::Connect);
        self.command_queue()?.enqueue_command(Arc::new(command));
        Ok(())
    }

    /// `printer_reconnected()` (`:989-1012`): Connects the printer reconnect (reset) to many
    /// other components. Stops serial prints, flushes the serial queue, updates the state and
    /// tries to send its info again.
    pub fn printer_reconnected(&self) -> Result<(), PyErr> {
        let was_printing = PRINTING_STATES.contains(&self.state_manager()?.get_state());
        let was_power_panic = self.state_manager()?.in_power_panic();
        self.file_printer()?.stop_print();
        self.file_printer()?.wait_stopped().map_err(runtime)?;
        self.serial_queue()?
            .printer_reconnected(was_printing, was_power_panic)
            .map_err(runtime)?;
        let command = CancelReady::new(self.context()?.clone(), None, Source::Serial);
        self.command_queue()?.enqueue_command(Arc::new(command));

        // file printer stop print needs to happen before this
        self.state_manager()?.reset()?;
        self.lcd_printer()?.reset_error_grace();
        self.printer_polling()?.invalidate_printer_info()?;
        // Don't wait for the instruction confirmation, we'd be blocking the
        // thread supposed to provide it
        self.ip_updater()?.send_ip_to_printer(None, false, 0.0)?;
        self.telemetry_passer()?.wipe_telemetry();

        // Re-set the power panic flag once we-re done
        self.state_manager()?.reset_power_panic();
        Ok(())
    }

    /// `sd_ready` (`:1014-1017`): Returns if sd_state is PRESENT.
    pub fn sd_ready(&self) -> bool {
        let sd_card = self.model.lock().unwrap().sd_card.clone();
        sd_card.is_some_and(|data| data.lock().unwrap().sd_state == SDState::Present)
    }

    /// `pre_state_change(_, command_id)` (`:1019-1024`): First step of a two step process.
    /// Connects the state change to the job module. Explanation is(will be) in the job module
    pub fn pre_state_change(&self, command_id: Option<i64>) -> Result<(), PyErr> {
        self.job()?.state_changed(command_id)
    }

    /// `post_state_change(_)` (`:1026-1032`): Second step of a two step process. Connects the
    /// state change to the job module. Explanation is(will be) in the job module
    pub fn post_state_change(&self) -> Result<(), PyErr> {
        self.job()?.tick();
        Ok(())
    }

    /// `state_changed(_, from_state, to_state, source=None, command_id=None, reason=None,
    /// ready=False)` (`:1033-1095`): Connects the state manager state change to PrusaConnect
    pub fn state_changed(&self, changed: &StateChanged) -> Result<(), PyErr> {
        let from_state = changed.from_state;
        let to_state = changed.to_state;
        let source = match changed.source {
            Some(source) => source,
            None => {
                // InterestingLogRotator.trigger("by an unexpected state change.")
                // log.warning("State change had no source %s", to_state.value)
                Source::Wui
            }
        };

        if to_state == State::Error {
            // InterestingLogRotator.trigger("the printer entering the ERROR state.")
            self.file_printer()?.stop_print();
        }

        self.telemetry_passer()?.state_changed()?;
        if PRINTING_STATES.contains(&from_state) && BASE_STATES.contains(&to_state) {
            self._reset_print_stats()?;
        }

        // Was printing. Statistics probably changed, let's poll those now
        if from_state == State::Printing {
            self.printer_polling()?.invalidate_statistics()?;
        }

        // No other trigger exists for these older printers
        // The printer will dip into BUSY for MBL, so lets use that
        let printer_type = self.sdk()?.type_();
        if [State::Printing, State::Idle].contains(&to_state)
            && printer_type.is_some_and(|t| MK25_PRINTERS.contains(&t))
        {
            self.printer_polling()?.invalidate_mbl()?;
        }

        // The states should be completely re-done i'm told. So this janky
        // stuff is what we're going to deal with for now
        let not_ok_states = [State::Printing, State::Attention, State::Error];
        if not_ok_states.contains(&to_state) {
            self.printer_polling()?.polling_not_ok()?;
        }
        if !not_ok_states.contains(&to_state) {
            self.printer_polling()?.polling_ok()?;
        }

        // Set download throttling depending on printer state and cpu count
        let download_mgr = &self.sdk()?.download_mgr;
        if to_state == State::Printing && is_potato_cpu()? {
            download_mgr
                .buffer_size
                .store(DownloadMgr::SMALL_BUFFER, Ordering::SeqCst);
            *download_mgr.throttle.lock().unwrap() = 0.03;
        } else {
            download_mgr
                .buffer_size
                .store(DownloadMgr::BIG_BUFFER, Ordering::SeqCst);
            *download_mgr.throttle.lock().unwrap() = 0.0;
        }

        let mut extra_data = Kwargs::new();
        if let Some(reason) = &changed.reason {
            extra_data.insert("reason".to_owned(), json!(reason));
        }

        let job_id = self
            .model
            .lock()
            .unwrap()
            .job
            .clone()
            .and_then(|job| job.lock().unwrap().get_job_id_for_api());
        extra_data.insert("command_id".to_owned(), json!(changed.command_id));
        extra_data.insert("job_id".to_owned(), json!(job_id));
        self.sdk()?
            .set_state(to_state, source, Some(changed.ready), extra_data);
        Ok(())
    }

    /// `time_printing_updated(_, time_printing)` (`:1097-1100`): Connects the serial-print
    /// print-timer with telemetry
    pub fn time_printing_updated(&self, time_printing: i64) -> Result<(), PyErr> {
        self.telemetry_passer()?.set_telemetry(&Telemetry {
            time_printing: Some(time_printing),
            ..Telemetry::default()
        })
    }

    /// `serial_queue_failed(_)` (`:1102-1110`): Handles the serial queue failure by resetting
    /// the printer
    pub fn serial_queue_failed(&self) -> Result<(), PyErr> {
        let reset_command = ResetPrinter::new(self.context()?.clone(), None, Source::Connect);
        let _ = self.state_manager()?.serial_error();
        if self.do_command(reset_command).is_err() {
            // log.exception("Failed to reset the printer. Oh my god... "
            //               "my attempt at safely failing has failed.")
        }
        Ok(())
    }

    /// `connection_renewed()` (`:1112-1114`): Reacts to the connection with connect being ok
    /// again
    pub fn connection_renewed(&self) -> Result<(), PyErr> {
        self.telemetry_passer()?.resend_latest_telemetry();
        Ok(())
    }

    /// `transfer_activity_observed()` (`:1116-1119`): Notifies PrusaLink components about a
    /// transfer happening
    pub fn transfer_activity_observed(&self) -> Result<(), PyErr> {
        self.telemetry_passer()?.activity_observed();
        self.lcd_printer()?.notify();
        Ok(())
    }

    /// `log_tm_error(_, match)` (`:1121-1127`): Logs the temperature model errors
    pub fn log_tm_error(&self, fired: &Fired) -> Result<(), PyErr> {
        let groups = fired.r#match.as_ref().ok_or_else(|| {
            PyErr::AttributeError("'NoneType' object has no attribute 'groupdict'".to_owned())
        })?;
        let float = |name: &str| -> Result<f64, PyErr> {
            let Some(text) = groups.named(name) else {
                return Err(PyErr::TypeError(
                    "float() argument must be a string or a real number, not 'NoneType'".to_owned(),
                ));
            };
            text.parse::<f64>().map_err(|_| {
                PyErr::Other(
                    "ValueError",
                    format!("could not convert string to float: {}", repr_str(text)),
                )
            })
        };
        let _deviation = float("deviation")?;
        let _threshold = float("threshold")?;
        // log.warning("The hot-end temperature differs from the expected one. |%s|>%s", ...)
        Ok(())
    }
}

#[cfg(test)]
mod tests;
