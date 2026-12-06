//! The SDK's `prusa/connect/printer/__init__.py` (`Prusa-Connect-SDK-Printer`, `dea3ad5`): the
//! `Printer` (#248, section G1 of `docs/archive/plans/mk3-port-plan.md`).
//!
//! The `Printer` with its Connect link: the agent's device for a printer driven by PrusaLink (the
//! MK3) runs it as PrusaLink does, its `loop` sending what is queued over the printer's own
//! `/p/ws` to the hub (the decision of 2026-11-20, OQ-45 (a); the owner, 2026-12-01: "het
//! besluit van 20-11"). Option 3 of plan §7 is withdrawn: the token checks are the source's.
//!
//! **Differences:**
//! 1. `conn` is a [`RetryingSession`] also for `max_retries=1` (`:130-133`, `Session()` in the
//!    source): the port's `LoopObject::send` takes it; one try is the same request.
//! 2. The camera controller (`:175-176`, `:782-787`) is not here: cameras are the agent's own
//!    device (`maker-connect.cameras`, prusa-sdk-extension part 5); `loop` does not tick it.
//! 3. A handler's exception is a [`HandlerError::Failed`] with the exception's `repr`, as
//!    [`Command`] takes it.
//! 4. `register_handler` (`:161`) is a callback the owner sets ([`Printer::set_register_handler`]).
//! 5. A `J` frame's `command` that is not a str (`:716`, `data.get("command", "")` keeps the
//!    object) is kept as its JSON text: as in the source it names no `Command`, so the command
//!    is rejected the same way ("Unknown command"). Approved as ours (owner-proxy, the owner
//!    agreeing, 2026-12-01).
//! 6. The loop catches a failing step (a panic) for the source's `except Exception`
//!    (`:775-796`), and the printer's locks go on after a panic. Approved likewise.
//!
//! **Not covered:** logging (`log.debug`, `log.warning`): kept as comments.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant};

use maker_connect_gcode_metadata::py::repr_str;
use serde_json::{Map, Value, json};

use crate::clock::ClockWatcher;
use crate::command::{Command, CommandHandler, Finish, HandlerError};
use crate::conditions::{CHAIN, CondState};
use crate::consts::{self, MmuType, PrinterType, Source, State, StorageType, TransferType};
use crate::download::{DownloadFinishedCallback, DownloadMgr, PrintedFileCallback, Transfer};
use crate::errors;
use crate::files::{self, Filesystem, InotifyHandler, delete};
use crate::models::{
    Event, EventCallback, Kwargs, LoopObject, Register, SendError, Sheet, Telemetry,
};
use crate::pyos;
use crate::util::get_timestamp;
use crate::util::{RequestError, RetryingSession};
use crate::ws::PrinterWs;

/// `__version__` (`:39`)
pub const VERSION: &str = "0.9.0dev0";

/// `NOT_INITIALISED_MSG` (`:91`)
pub const NOT_INITIALISED_MSG: &str = "Printer has not been initialized properly";

/// `ValueError(message)` as a handler's failure.
fn value_error(message: &str) -> HandlerError {
    HandlerError::Failed(format!("ValueError({})", repr_str(message)))
}

/// `RuntimeError(message)` as a handler's failure.
fn runtime_error(message: &str) -> HandlerError {
    HandlerError::Failed(format!("RuntimeError({})", repr_str(message)))
}

/// An exception of `fs.file_info`: its `CommandRejected` keeps the exact reason (the SDK's
/// `Command` sends it as is), any other is a failure.
pub fn file_info_error(err: crate::fileinfo::Error) -> HandlerError {
    match err {
        crate::fileinfo::Error::Rejected(reason) => HandlerError::Rejected(reason.to_owned()),
        other => HandlerError::Failed(other.repr()),
    }
}

/// `str(value)` of a JSON value from a command's kwargs.
fn py_str(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => "None".to_owned(),
        Value::Bool(true) => "True".to_owned(),
        Value::Bool(false) => "False".to_owned(),
        other => other.to_string(),
    }
}

/// `int(text, 16)` of eight characters: Python takes a sign, white space and underscores
/// between digits.
fn py_int16(text: &str) -> Option<i64> {
    let trimmed = text.trim();
    let (negative, digits) = match trimmed.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    let digits = digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
        .unwrap_or(digits);
    if digits.is_empty()
        || digits.starts_with('_')
        || digits.ends_with('_')
        || digits.contains("__")
    {
        return None;
    }
    let value = i64::from_str_radix(&digits.replace('_', ""), 16).ok()?;
    Some(if negative { -value } else { value })
}

/// `str(KeyError(key))`: the key's `repr`.
fn key_repr(key: &str) -> String {
    repr_str(key)
}

/// `self.queue = Queue()` (`:135`): `put`, `get(timeout=...)`, `qsize()`. A `None` item
/// (`queue.put(None)`, PrusaLink's "Trick the SDK into quitting fast") is [`PrinterQueue::put_none`].
#[derive(Default)]
pub struct PrinterQueue {
    items: Mutex<VecDeque<Option<LoopObject>>>,
    not_empty: Condvar,
}

impl PrinterQueue {
    /// `put(item)`
    pub fn put(&self, item: LoopObject) {
        self.items
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(Some(item));
        self.not_empty.notify_one();
    }

    /// `put(None)`
    pub fn put_none(&self) {
        self.items
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(None);
        self.not_empty.notify_one();
    }

    /// `get(timeout=timeout)`: `None` is `Empty`, or a `None` item (`loop_step` returns on both:
    /// "Enqueued an unknown item").
    pub fn get(&self, timeout: f64) -> Option<LoopObject> {
        let deadline = Instant::now() + Duration::from_secs_f64(timeout.max(0.0));
        let mut items = self.items.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if let Some(item) = items.pop_front() {
                return item;
            }
            let now = Instant::now();
            if now >= deadline {
                return None;
            }
            items = self
                .not_empty
                .wait_timeout(items, deadline - now)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// `qsize()`
    pub fn qsize(&self) -> usize {
        self.items
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }
}

/// The public attributes of `Printer` (`:81-128`) a caller reads and sets.
#[derive(Debug, Clone)]
pub struct Attrs {
    /// Printer firmware version
    pub firmware: Option<String>,
    /// Software version if is different to printer version
    pub software: Option<String>,
    pub network_info: Map<String, Value>,
    pub api_key: Option<String>,
    pub code: Option<String>,
    pub job_id: Option<i64>,
    pub mbl: Option<Vec<f64>>,
    pub sheet_settings: Option<Vec<Sheet>>,
    pub active_sheet: Option<i64>, // index
    pub mmu_supported: bool,
    /// `bool` in the SDK; PrusaLink sets `None` while the MMU is not known (`prusa_link.py`
    /// `mmu_info_changed`)
    pub mmu_enabled: Option<bool>,
    pub mmu_fw: Option<String>,
    pub mmu_type: Option<MmuType>,
    /// `server` (`:82`)
    pub server: Option<String>,
    /// `token` (`:83`)
    pub token: Option<String>,
}

/// `self.__type`, `self.__sn`, `self.__fingerprint`, `self.__ready`, `self.__state`.
struct Private {
    type_: Option<PrinterType>,
    sn: Option<String>,
    fingerprint: Option<String>,
    ready: bool,
    state: State,
}

/// `Printer` (`:73-953`): Printer representation object.
///
/// To process inotify_handler, please create your own thread, calling printer.inotify_handler()
/// in a loop.
pub struct Printer {
    pub queue: PrinterQueue,
    attrs: Mutex<Attrs>,
    private: Mutex<Private>,
    pub command: Command,
    pub fs: Arc<Filesystem>,
    inotify_handler: Mutex<Arc<InotifyHandler>>,
    printed_file_cb: Mutex<PrintedFileCallback>,
    pub download_finished_cb: Mutex<DownloadFinishedCallback>,
    clock_watcher: Mutex<ClockWatcher>,
    pub transfer: Arc<Transfer>,
    pub download_mgr: DownloadMgr,
    /// `self.conn` (`:130-133`, difference 1)
    pub conn: RetryingSession,
    /// `self.ws` (`:177`)
    pub ws: Arc<PrinterWs>,
    /// `self.__running_loop` (`:178`)
    running_loop: AtomicBool,
    /// `self.register_handler` (`:161`, difference 4)
    register_handler: Mutex<RegisterHandler>,
}

/// `register_handler(token)`: called with the token when the printer is registered
pub type RegisterHandler = Arc<dyn Fn(&str) + Send + Sync>;

/// `default_register_handler(token)` (`:65-70`): Default register handler. It blocks
/// communication with Connect in loop method!
fn default_register_handler(token: &str) {
    assert!(!token.is_empty());
}

impl Printer {
    /// `__init__(type_=None, sn=None, fingerprint=None, max_retries=1, mmu_supported=True)`
    /// (`:93-179`). `InotifyHandler(self.fs)` (`:159`)
    /// fails here only where the system has no inotify. `if self.token and not
    /// self.is_initialised()` (`:167-168`) only logs; a new printer has no token.
    pub fn new(
        type_: Option<PrinterType>,
        sn: Option<&str>,
        fingerprint: Option<&str>,
        mmu_supported: bool,
    ) -> Result<Arc<Printer>, files::Error> {
        // `self.event_cb`, `self.get_connection_details`: the printer, once it is made
        let cell: Arc<OnceLock<Weak<Printer>>> = Arc::new(OnceLock::new());
        let event_cell = cell.clone();
        let event_cb: EventCallback =
            Arc::new(move |event, source, timestamp, command_id, kwargs| {
                if let Some(printer) = event_cell.get().and_then(Weak::upgrade) {
                    printer.event_cb(event, source, timestamp, command_id, kwargs);
                }
            });
        // `Filesystem(sep=os.sep, ...)` (`__init__.py:158`); `/` on every OS (owner 2026-12-04,
        // "1a", as journal mk3-port:0058): the virtual paths are Connect's (`/SD Card/a.gcode`), and
        // on Windows `os.sep` would be `\`. The SDK is Linux's (`/`) everywhere else the same.
        let fs = Arc::new(Filesystem::new("/", Some(event_cb.clone())));
        let inotify_handler = Arc::new(InotifyHandler::new(fs.clone())?);
        let printed_file_cb: PrintedFileCallback = Arc::new(|| None);
        let download_finished_cb: DownloadFinishedCallback = Arc::new(|_| Ok(()));
        let transfer = Arc::new(Transfer::new());
        let headers_cell = cell.clone();
        let download_mgr = DownloadMgr::new(
            fs.clone(),
            transfer.clone(),
            Arc::new(move || match headers_cell.get().and_then(Weak::upgrade) {
                Some(printer) => printer.get_connection_details(),
                None => (None, vec![]),
            }),
            event_cb.clone(),
            printed_file_cb.clone(),
            download_finished_cb.clone(),
        );

        let network_info: Map<String, Value> = [
            "lan_mac",
            "lan_ipv4",
            "lan_ipv6",
            "wifi_mac",
            "wifi_ipv4",
            "wifi_ipv6",
            "wifi_ssid",
            "hostname",
            "username",
            "digest",
        ]
        .iter()
        .map(|key| ((*key).to_owned(), Value::Null))
        .collect();

        let printer = Arc::new(Printer {
            queue: PrinterQueue::default(),
            attrs: Mutex::new(Attrs {
                firmware: None,
                software: None,
                network_info,
                api_key: None,
                code: None,
                job_id: None,
                mbl: None,
                sheet_settings: None,
                active_sheet: None,
                mmu_supported,
                mmu_enabled: Some(false),
                mmu_fw: None,
                mmu_type: None,
                server: None,
                token: None,
            }),
            private: Mutex::new(Private {
                type_,
                sn: sn.map(str::to_owned),
                fingerprint: fingerprint.map(str::to_owned),
                ready: false,
                state: State::Busy,
            }),
            command: Command::new(event_cb),
            fs,
            inotify_handler: Mutex::new(inotify_handler),
            printed_file_cb: Mutex::new(printed_file_cb),
            download_finished_cb: Mutex::new(download_finished_cb),
            clock_watcher: Mutex::new(ClockWatcher::new()),
            transfer,
            download_mgr,
            conn: RetryingSession::new(1),
            ws: {
                let ws_cell = cell.clone();
                Arc::new(PrinterWs::new(Arc::new(move |message: String| {
                    if let Some(printer) = ws_cell.get().and_then(Weak::upgrade) {
                        printer.handle_ws_message(&message);
                    }
                })))
            },
            running_loop: AtomicBool::new(false),
            register_handler: Mutex::new(Arc::new(default_register_handler)),
        });
        let _ = cell.set(Arc::downgrade(&printer));

        type Method = fn(&Printer, &Command) -> Result<Finish, HandlerError>;
        let handlers: [(consts::Command, Method); 15] = [
            (consts::Command::SendInfo, Printer::send_info),
            (consts::Command::SendFileInfo, Printer::get_file_info),
            (consts::Command::SendStateInfo, Printer::get_state_info),
            (consts::Command::CreateFolder, Printer::create_folder),
            (consts::Command::CreateDirectory, Printer::create_folder),
            (consts::Command::DeleteFile, Printer::delete_file),
            (consts::Command::DeleteFolder, Printer::delete_folder),
            (consts::Command::DeleteDirectory, Printer::delete_folder),
            (
                consts::Command::StartUrlDownload,
                Printer::start_url_download,
            ),
            (
                consts::Command::StartConnectDownload,
                Printer::start_connect_download,
            ),
            (consts::Command::StopTransfer, Printer::transfer_stop),
            (consts::Command::SendTransferInfo, Printer::transfer_info),
            (consts::Command::SetPrinterReady, Printer::set_printer_ready),
            (
                consts::Command::CancelPrinterReady,
                Printer::cancel_printer_ready,
            ),
            (consts::Command::DialogAction, Printer::dialog_action),
        ];
        for (command, method) in handlers {
            let me = Arc::downgrade(&printer);
            let handler: CommandHandler = Arc::new(move |caller: &Command| match me.upgrade() {
                Some(printer) => method(&printer, caller),
                None => Err(runtime_error("the printer is gone")),
            });
            printer.set_handler(command, handler);
        }

        Ok(printer)
    }

    /// The public attributes.
    pub fn attrs(&self) -> MutexGuard<'_, Attrs> {
        self.attrs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn private(&self) -> MutexGuard<'_, Private> {
        self.private.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `self.inotify_handler`
    pub fn inotify_handler(&self) -> Arc<InotifyHandler> {
        self.inotify_handler
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// `printed_file_cb` (`:202-205`): Returns path of currently printed file
    pub fn printed_file_cb(&self) -> PrintedFileCallback {
        self.printed_file_cb
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// `printed_file_cb = value` (`:207-211`): Sets path of currently printed file
    pub fn set_printed_file_cb(&self, value: PrintedFileCallback) {
        *self
            .printed_file_cb
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = value.clone();
        self.download_mgr.set_printed_file_cb(value);
    }

    /// `ready` (`:213-221`): Returns ready flag.
    ///
    /// Ready flag can be set with set_state method. It is additional flag for IDLE state, which
    /// has info about user confirmation *ready to print*.
    pub fn ready(&self) -> bool {
        self.private().ready
    }

    /// `state` (`:223-226`): Returns printer state.
    pub fn state(&self) -> State {
        self.private().state
    }

    /// `fingerprint` (`:228-231`): Returns printer fingerprint.
    pub fn fingerprint(&self) -> Option<String> {
        self.private().fingerprint.clone()
    }

    /// `fingerprint = value` (`:233-238`): Set fingerprint if is not set.
    pub fn set_fingerprint(&self, value: &str) -> Result<(), String> {
        let mut private = self.private();
        if private.fingerprint.is_some() {
            return Err("Fingerprint is already set.".to_owned());
        }
        private.fingerprint = Some(value.to_owned());
        Ok(())
    }

    /// `sn` (`:240-243`): Returns printer serial number
    pub fn sn(&self) -> Option<String> {
        self.private().sn.clone()
    }

    /// `sn = value` (`:245-250`): Set serial number if is not set. `Err` is the `RuntimeError`'s
    /// message.
    pub fn set_sn(&self, value: &str) -> Result<(), String> {
        let mut private = self.private();
        if private.sn.is_some() {
            return Err("Serial number is already set.".to_owned());
        }
        private.sn = Some(value.to_owned());
        Ok(())
    }

    /// `type` (`:252-255`): Returns printer type
    pub fn type_(&self) -> Option<PrinterType> {
        self.private().type_
    }

    /// `type = value` (`:257-262`): Set the printer type if is not set.
    pub fn set_type(&self, value: PrinterType) -> Result<(), String> {
        let mut private = self.private();
        if private.type_.is_some() {
            return Err("Printer type is already set.".to_owned());
        }
        private.type_ = Some(value);
        Ok(())
    }

    /// `is_initialised()` (`:264-271`): Returns True if the printer is initialised
    pub fn is_initialised(&self) -> bool {
        let initialised = {
            let private = self.private();
            private.sn.as_deref().is_some_and(|sn| !sn.is_empty())
                && private
                    .fingerprint
                    .as_deref()
                    .is_some_and(|fingerprint| !fingerprint.is_empty())
                && private.type_.is_some()
        };
        if !initialised {
            errors::CHAIN.api.set_ok(false);
            let _ = CHAIN.api.set_state(CondState::Nok);
        }
        initialised
    }

    /// `make_headers(timestamp=None)` (`:273-292`): Returns request headers from connection
    /// variables.
    pub fn make_headers(&self, timestamp: Option<f64>) -> Vec<(String, Option<String>)> {
        let timestamp = get_timestamp(timestamp);
        let (fingerprint, type_) = {
            let private = self.private();
            (private.fingerprint.clone(), private.type_)
        };
        let version = {
            let attrs = self.attrs();
            attrs
                .software
                .clone()
                .filter(|software| !software.is_empty())
                .or_else(|| attrs.firmware.clone())
        };

        let mut headers = vec![
            ("Fingerprint".to_owned(), fingerprint),
            ("Timestamp".to_owned(), Some(py_float(timestamp))),
            (
                "User-Agent".to_owned(),
                Some(format!("Prusa-Connect-SDK-Printer/{VERSION}")),
            ),
            (
                "User-Agent-Printer".to_owned(),
                Some(type_.map_or("None".to_owned(), |t| t.to_string())),
            ),
            (
                "User-Agent-Version".to_owned(),
                Some(version.unwrap_or_else(|| "None".to_owned())),
            ),
        ];
        if let Some(token) = self.attrs().token.clone().filter(|token| !token.is_empty()) {
            headers.push(("Token".to_owned(), Some(token)));
        }

        let mut clock_watcher = self
            .clock_watcher
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if clock_watcher.clock_adjusted() {
            // log.debug("Clock adjustment detected. Resetting watcher")
            headers.push(("Clock-Adjusted".to_owned(), Some("1".to_owned())));
            clock_watcher.reset();
        }

        headers
    }

    /// `set_state(state, source, ready=None, **kwargs)` (`:294-310`): Set printer state and push
    /// event about that to queue.
    ///
    /// :source: the initiator of printer state
    /// :ready: If state is PRINTING, ready argument is ignored, and flag is set to False.
    pub fn set_state(&self, state: State, source: Source, ready: Option<bool>, mut kwargs: Kwargs) {
        {
            let mut private = self.private();
            if state == State::Printing {
                private.ready = false;
            } else if let Some(ready) = ready {
                private.ready = ready;
            }
            private.state = state;
        }
        kwargs.insert("state".to_owned(), Value::String(state.value().to_owned()));
        // `**kwargs` binds `timestamp` and `command_id` to `event_cb`'s own parameters
        let timestamp = kwargs.shift_remove("timestamp").and_then(|v| v.as_f64());
        let command_id = kwargs.shift_remove("command_id").and_then(|v| v.as_i64());
        self.event_cb(
            consts::Event::StateChanged,
            source,
            timestamp,
            command_id,
            kwargs,
        );
    }

    /// `event_cb(event, source, timestamp=None, command_id=None, **kwargs)` (`:312-332`): Create
    /// event and push it to queue.
    pub fn event_cb(
        &self,
        event: consts::Event,
        source: Source,
        timestamp: Option<f64>,
        command_id: Option<i64>,
        mut kwargs: Kwargs,
    ) {
        if self.attrs().token.as_deref().is_none_or(str::is_empty) {
            // log.debug("Skipping event, no token: %s", event.value)
            return;
        }
        if let Some(job_id) = self.attrs().job_id.filter(|id| *id != 0) {
            kwargs.insert("job_id".to_owned(), json!(job_id));
        }
        let (in_progress, start_ts, transfer_id) = {
            let in_progress = self.transfer.in_progress();
            let data = self.transfer.data();
            (in_progress, data.start_ts, data.transfer_id)
        };
        if in_progress && start_ts != 0.0 {
            kwargs.insert("transfer_id".to_owned(), json!(transfer_id));
        }
        if !kwargs.contains_key("state") {
            kwargs.insert(
                "state".to_owned(),
                Value::String(self.state().value().to_owned()),
            );
        }
        let event_ = Event::new(event, source, timestamp, command_id, kwargs);
        // log.debug("Putting event to queue: %s", event_)
        if !self.is_initialised() {
            // log.warning("Printer fingerprint and/or SN is not set")
        }
        self.queue.put(LoopObject::Event(event_));
    }

    /// `telemetry(state=None, timestamp=None, **kwargs)` (`:334-359`): Create telemetry end push
    /// it to queue.
    pub fn telemetry(&self, state: Option<State>, timestamp: Option<f64>, mut kwargs: Kwargs) {
        if state.is_some() {
            // log.warning("State argument is deprecated. Use set_state method.")
        }
        if self.attrs().token.as_deref().is_none_or(str::is_empty) {
            // log.debug("Skipping telemetry, no token.")
            return;
        }
        if self.command.state().is_some() {
            kwargs.insert("command_id".to_owned(), json!(self.command.command_id()));
        }
        if let Some(job_id) = self.attrs().job_id.filter(|id| *id != 0) {
            kwargs.insert("job_id".to_owned(), json!(job_id));
        }
        let (in_progress, start_ts, transfer_id) = {
            let in_progress = self.transfer.in_progress();
            let data = self.transfer.data();
            (in_progress, data.start_ts, data.transfer_id)
        };
        if in_progress && start_ts != 0.0 {
            kwargs.insert("transfer_id".to_owned(), json!(transfer_id));
            kwargs.insert(
                "transfer_progress".to_owned(),
                self.transfer.progress().map_or(Value::Null, |p| json!(p)),
            );
            kwargs.insert(
                "transfer_time_remaining".to_owned(),
                self.transfer
                    .time_remaining()
                    .map_or(Value::Null, |r| json!(r)),
            );
            kwargs.insert(
                "transfer_transferred".to_owned(),
                json!(self.transfer.transferred()),
            );
            kwargs.insert(
                "time_transferring".to_owned(),
                json!(self.transfer.time_transferring()),
            );
        }
        let current = self.state();
        let telemetry = if self.is_initialised() {
            Telemetry::new(current, timestamp, kwargs)
        } else {
            // log.warning("Printer fingerprint and/or SN is not set")
            Telemetry::new(current, timestamp, Kwargs::new())
        };
        self.queue.put(LoopObject::Telemetry(telemetry));
    }

    /// `send_cb(loop_object)` (`:361-364`): Enqueues any supported loop object for sending,
    /// without modifying it
    pub fn send_cb(&self, loop_object: LoopObject) {
        self.queue.put(loop_object);
    }

    /// `connect_url(host, tls, port=0)` (`:181-195`): Format url from settings value.
    pub fn connect_url(host: &str, tls: bool, port: i64) -> String {
        let protocol = if tls { "https" } else { "http" };
        if port != 0 {
            return format!("{protocol}://{host}:{port}");
        }
        format!("{protocol}://{host}")
    }

    /// `set_connection(server, token)` (`:381-387`): Sets the connection details
    pub fn set_connection(&self, server: &str, token: &str) {
        {
            let mut attrs = self.attrs();
            attrs.server = Some(server.to_owned());
            attrs.token = Some(token.to_owned());
        }
        // self.camera_controller.server = server (difference 2)
        self.ws.retry_now(); // even a refused token
        errors::CHAIN.token.set_ok(true);
        let _ = CHAIN.token.set_state(CondState::Ok);
    }

    /// `get_connection_details()` (`:389-391`): Returns currently set server and headers
    pub fn get_connection_details(&self) -> (Option<String>, Vec<(String, Option<String>)>) {
        // the lock of `attrs()` is released before `make_headers` takes it again
        let server = self.attrs().server.clone();
        (server, self.make_headers(None))
    }

    /// `self.register_handler = handler` (difference 4)
    pub fn set_register_handler(&self, handler: RegisterHandler) {
        *self
            .register_handler
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = handler;
    }

    /// `running_loop` (`:197-200`): Return if loop is running (if was started but not stopped).
    pub fn running_loop(&self) -> bool {
        self.running_loop.load(Ordering::SeqCst)
    }

    /// `get_info()` (`:393-429`): Returns kwargs for Command.finish method as reaction to
    /// SEND_INFO.
    pub fn get_info(&self) -> Result<Finish, HandlerError> {
        let (type_, state, sn, fingerprint) = {
            let private = self.private();
            (
                private.type_,
                private.state,
                private.sn.clone(),
                private.fingerprint.clone(),
            )
        };
        let (type_, ver, sub) = match type_ {
            Some(type_) => {
                let (t, v, s) = type_.value();
                (json!(t), json!(v), json!(s))
            }
            None => (Value::Null, Value::Null, Value::Null),
        };
        let storages = self
            .fs
            .storages()
            .map_err(|err| HandlerError::Failed(err.repr()))?;
        let attrs = self.attrs().clone();

        let mut data = Kwargs::new();
        data.insert("state".into(), Value::String(state.value().to_owned()));
        data.insert("type".into(), type_);
        data.insert("version".into(), ver);
        data.insert("subversion".into(), sub);
        data.insert("firmware".into(), json!(attrs.firmware));
        data.insert("sdk".into(), json!(VERSION));
        data.insert(
            "network_info".into(),
            Value::Object(attrs.network_info.clone()),
        );
        data.insert("api_key".into(), json!(attrs.api_key));
        data.insert("storages".into(), json!(storages));
        data.insert("sn".into(), json!(sn));
        data.insert("fingerprint".into(), json!(fingerprint));
        data.insert("mbl".into(), json!(attrs.mbl));
        data.insert("sheet_settings".into(), json!(attrs.sheet_settings));
        data.insert("active_sheet".into(), json!(attrs.active_sheet));

        if attrs.mmu_supported {
            let mut mmu = Map::new();
            mmu.insert("enabled".into(), json!(attrs.mmu_enabled));
            if let Some(mmu_fw) = &attrs.mmu_fw {
                mmu.insert("version".into(), json!(mmu_fw));
            }
            data.insert("mmu".into(), Value::Object(mmu));

            if let Some(mmu_type) = attrs.mmu_type.filter(|_| attrs.mmu_enabled == Some(true)) {
                data.insert("slots".into(), json!(consts::mmu_slot_count(mmu_type)));
            }
        }
        Ok(Finish {
            source: Source::Connect,
            event: Some(consts::Event::Info),
            kwargs: data,
        })
    }

    /// `send_info(caller)` (`:431-434`): Accept command arguments and adapt the call for the
    /// getter
    pub fn send_info(&self, _caller: &Command) -> Result<Finish, HandlerError> {
        self.get_info()
    }

    /// The command's kwargs: `None` when `not caller.kwargs` (none, or an empty dict).
    fn kwargs_of(caller: &Command) -> Option<Map<String, Value>> {
        match caller.kwargs() {
            Some(Value::Object(kwargs)) if !kwargs.is_empty() => Some(kwargs),
            _ => None,
        }
    }

    /// `caller.kwargs.get(name, False)` as the download's flag.
    fn flag(kwargs: &Map<String, Value>, name: &str) -> Option<bool> {
        Some(kwargs.get(name).is_some_and(crate::util::py_truthy))
    }

    /// `start_url_download(caller)` (`:436-455`): Download an URL specified by url, to_select
    /// and to_print flags in `caller`
    pub fn start_url_download(&self, caller: &Command) -> Result<Finish, HandlerError> {
        // f"{const.Command.START_URL_DOWNLOAD}": an Enum's str() is `Class.NAME`
        let name = "Command.START_URL_DOWNLOAD";
        let Some(kwargs) = Self::kwargs_of(caller) else {
            return Err(value_error(&format!("{name} requires kwargs")));
        };

        let get = |key: &str| {
            kwargs
                .get(key)
                .map(py_str)
                .ok_or_else(|| value_error(&format!("{name} requires kwarg {}.", key_repr(key))))
        };
        let path = get("path")?;
        let url = get("url")?;
        let mut retval = self
            .download_mgr
            .start(
                TransferType::FromWeb,
                &path,
                Some(&url),
                Self::flag(&kwargs, "printing"),
                Self::flag(&kwargs, "selecting"),
                Some(caller.command_id()),
                None,
                None,
            )
            .map_err(|err| HandlerError::Failed(err.repr()))?;
        retval.source = Source::Connect;
        Ok(retval)
    }

    /// `start_connect_download(caller)` (`:457-483`): Download a gcode from Connect, compose an
    /// URL using Connect config
    pub fn start_connect_download(&self, caller: &Command) -> Result<Finish, HandlerError> {
        // f"{const.Command.START_CONNECT_DOWNLOAD}": an Enum's str() is `Class.NAME`
        let name = "Command.START_CONNECT_DOWNLOAD";
        if Self::kwargs_of(caller).is_none() {
            return Err(value_error(&format!("{name} requires kwargs")));
        }

        let Some(server) = self.attrs().server.clone() else {
            return Err(runtime_error("Printer.server must be set!"));
        };

        let kwargs = Self::kwargs_of(caller).unwrap_or_default();
        // "/p/teams/{team_id}/files/{hash}/raw".format(**caller.kwargs)
        let get = |key: &str| {
            kwargs
                .get(key)
                .cloned()
                .ok_or_else(|| value_error(&format!("{name} requires kwarg {}.", key_repr(key))))
        };
        let team_id = get("team_id")?;
        let hash = get("hash")?;
        let uri = format!("/p/teams/{}/files/{}/raw", py_str(&team_id), py_str(&hash));
        let path = py_str(&get("path")?);
        let mut retval = self
            .download_mgr
            .start(
                TransferType::FromConnect,
                &path,
                Some(&format!("{server}{uri}")),
                Self::flag(&kwargs, "printing"),
                Self::flag(&kwargs, "selecting"),
                Some(caller.command_id()),
                Some(&py_str(&hash)),
                Some(team_id),
            )
            .map_err(|err| HandlerError::Failed(err.repr()))?;
        retval.source = Source::Connect;
        Ok(retval)
    }

    /// `transfer_stop(caller)` (`:485-492`): Stop current transfer, if any
    pub fn transfer_stop(&self, caller: &Command) -> Result<Finish, HandlerError> {
        let transfer_id = Self::kwargs_of(caller)
            .and_then(|kwargs| kwargs.get("transfer_id").cloned())
            .filter(crate::util::py_truthy);
        if let Some(transfer_id) = transfer_id
            && transfer_id != json!(self.transfer.data().transfer_id)
        {
            return Err(runtime_error("Wrong transfer_id"));
        }
        self.transfer.stop();
        Ok(Finish::new(Source::Connect))
    }

    /// `transfer_info(caller)` (`:494-503`): Provide info of the running transfer
    pub fn transfer_info(&self, caller: &Command) -> Result<Finish, HandlerError> {
        let transfer_id = Self::kwargs_of(caller)
            .and_then(|kwargs| kwargs.get("transfer_id").cloned())
            .filter(crate::util::py_truthy);
        if let Some(transfer_id) = transfer_id
            && transfer_id != json!(self.transfer.data().transfer_id)
        {
            return Err(HandlerError::Failed(format!(
                "CommandFailed({})",
                repr_str("Not current transfer.")
            )));
        }
        let info = self
            .download_mgr
            .info()
            .map_err(|err| HandlerError::Failed(err.repr()))?;
        Ok(Finish {
            source: Source::Connect,
            event: Some(consts::Event::TransferInfo),
            kwargs: info,
        })
    }

    /// `set_printer_ready(caller)` (`:505-509`): Set READY state
    pub fn set_printer_ready(&self, _caller: &Command) -> Result<Finish, HandlerError> {
        self.set_state(State::Ready, Source::Connect, Some(true), Kwargs::new());
        Ok(Finish::new(Source::Connect))
    }

    /// `cancel_printer_ready(caller)` (`:511-517`): Cancel READY state and switch printer back
    /// to IDLE
    pub fn cancel_printer_ready(&self, _caller: &Command) -> Result<Finish, HandlerError> {
        if self.ready() {
            self.set_state(State::Idle, Source::Connect, Some(false), Kwargs::new());
            return Ok(Finish::new(Source::Connect));
        }
        Err(value_error("Can't cancel, printer isn't ready"))
    }

    /// `dialog_action(caller)` (`:519-524`): Process dialog action
    pub fn dialog_action(&self, caller: &Command) -> Result<Finish, HandlerError> {
        if Self::kwargs_of(caller).is_none() {
            // f"{const.Command.DIALOG_ACTION}": an Enum's str() is `Class.NAME`
            return Err(value_error("Command.DIALOG_ACTION requires kwargs"));
        }
        Ok(Finish::new(Source::Connect))
    }

    /// The `path` kwarg: `ValueError(message)` without it.
    fn path_kwarg(caller: &Command, message: &str) -> Result<String, HandlerError> {
        Self::kwargs_of(caller)
            .and_then(|kwargs| kwargs.get("path").map(py_str))
            .ok_or_else(|| value_error(message))
    }

    /// `get_file_info(caller)` (`:526-537`): Returns file info for a given file, if it exists.
    pub fn get_file_info(&self, caller: &Command) -> Result<Finish, HandlerError> {
        let path = Self::path_kwarg(caller, "SEND_FILE_INFO requires kwargs")?;

        let info = self.fs.file_info(&path).map_err(file_info_error)?;
        Ok(Finish {
            source: Source::Connect,
            event: Some(consts::Event::FileInfo),
            kwargs: info,
        })
    }

    /// `get_state_info(caller)` (`:539-547`): Returns state info for a given file, if it exists.
    pub fn get_state_info(&self, _caller: &Command) -> Result<Finish, HandlerError> {
        let mut kwargs = Kwargs::new();
        kwargs.insert(
            "state".into(),
            Value::String(self.state().value().to_owned()),
        );
        Ok(Finish {
            source: Source::Connect,
            event: Some(consts::Event::StateChanged),
            kwargs,
        })
    }

    /// `self.fs.get(path).to_dict()["read_only"]`: `AttributeError` for a path not in the tree.
    fn read_only(&self, path: &str) -> Result<bool, HandlerError> {
        let Some(file) = self.fs.get(path) else {
            return Err(HandlerError::Failed(format!(
                "AttributeError({})",
                repr_str("'NoneType' object has no attribute 'to_dict'")
            )));
        };
        Ok(file
            .to_dict(true)
            .get("read_only")
            .is_some_and(crate::util::py_truthy))
    }

    /// `self.inotify_handler.get_abs_os_path(path)`
    fn abs_os_path(&self, path: &str) -> Result<String, HandlerError> {
        self.inotify_handler()
            .get_abs_os_path(path)
            .map_err(|err| HandlerError::Failed(err.repr()))
    }

    /// `delete_file(caller)` (`:549-564`): Handler for delete a file.
    pub fn delete_file(&self, caller: &Command) -> Result<Finish, HandlerError> {
        let name = caller.command_name().unwrap_or_else(|| "None".to_owned());
        let path = Self::path_kwarg(caller, &format!("{name} requires kwargs"))?;

        if self.read_only(&path)? {
            return Err(value_error("File is read only"));
        }

        if (self.printed_file_cb())().as_deref() == Some(path.as_str()) {
            return Err(value_error("This file is currently printed"));
        }

        let abs_path = self.abs_os_path(&path)?;

        delete(&abs_path, false, false).map_err(|err| HandlerError::Failed(err.repr()))?;

        Ok(Finish::new(Source::Connect))
    }

    /// `delete_folder(caller)` (`:566-583`): Handler for delete a folder.
    pub fn delete_folder(&self, caller: &Command) -> Result<Finish, HandlerError> {
        let name = caller.command_name().unwrap_or_else(|| "None".to_owned());
        let path = Self::path_kwarg(caller, &format!("{name} requires kwargs"))?;

        if self.read_only(&path)? {
            return Err(value_error("Folder is read only"));
        }

        if let Some(printed) = (self.printed_file_cb())().filter(|p| !p.is_empty())
            && printed.contains(path.as_str())
        {
            return Err(value_error(
                "The file inside of this folder is currently printed",
            ));
        }

        let abs_path = self.abs_os_path(&path)?;

        let force = Self::kwargs_of(caller)
            .and_then(|kwargs| kwargs.get("force").cloned())
            .is_some_and(|force| crate::util::py_truthy(&force));
        delete(&abs_path, true, force).map_err(|err| HandlerError::Failed(err.repr()))?;

        Ok(Finish::new(Source::Connect))
    }

    /// `create_folder(caller)` (`:585-595`): Handler for create a folder.
    pub fn create_folder(&self, caller: &Command) -> Result<Finish, HandlerError> {
        let name = caller.command_name().unwrap_or_else(|| "None".to_owned());
        let relative_path_parameter = Self::path_kwarg(caller, &format!("{name} requires kwargs"))?;
        let abs_path = self.abs_os_path(&relative_path_parameter)?;

        pyos::makedirs(abs_path.as_bytes(), true)
            .map_err(|err| HandlerError::Failed(err.repr()))?;
        Ok(Finish::new(Source::Connect))
    }

    /// The headers as `requests` sends them: a header whose value is `None` is left out.
    fn request_headers(&self, timestamp: Option<f64>) -> Vec<(String, String)> {
        self.make_headers(timestamp)
            .into_iter()
            .filter_map(|(key, value)| value.map(|value| (key, value)))
            .collect()
    }

    /// `ws_url()` (`:625-629`): Return the WebSocket URL derived from self.server.
    pub fn ws_url(&self) -> String {
        let server = self.attrs().server.clone();
        // assert self.server
        let server = server.expect("assert self.server");
        let url = server.replacen("https://", "wss://", 1);
        url.replacen("http://", "ws://", 1) + "/p/ws"
    }

    /// `ensure_ws_connected()` (`:631-661`): Connect the WS when needed, see
    /// PrinterWS.ensure_connected.
    ///
    /// A failed attempt sets the condition of its cause. Connect refuses a handshake without
    /// the fingerprint, so it waits until it is set.
    pub fn ensure_ws_connected(&self) {
        let (server, token) = {
            let attrs = self.attrs();
            (attrs.server.clone(), attrs.token.clone())
        };
        let (Some(_), Some(token), true) = (
            server.filter(|s| !s.is_empty()),
            token.filter(|t| !t.is_empty()),
            self.fingerprint().is_some_and(|f| !f.is_empty()),
        ) else {
            return;
        };
        if !self
            .ws
            .ensure_connected(&self.ws_url(), &token, || self.make_headers(None))
        {
            return;
        }
        if self.ws.connected() {
            return;
        }

        match self.ws.status_code() {
            None if self.ws.timed_out() => {
                // Connect was reached, but it did not answer in time
                errors::CHAIN.internet.set_ok(true);
                let _ = CHAIN.internet.set_state(CondState::Ok);
                errors::CHAIN.http.set_ok(false);
                let _ = CHAIN.http.set_state(CondState::Nok);
            }
            None => {
                // the server could not be reached
                errors::CHAIN.internet.set_ok(false);
                let _ = CHAIN.internet.set_state(CondState::Nok);
            }
            Some(status) if status >= 500 => {
                errors::CHAIN.internet.set_ok(true);
                let _ = CHAIN.internet.set_state(CondState::Ok);
                errors::CHAIN.http.set_ok(false);
                let _ = CHAIN.http.set_state(CondState::Nok);
            }
            Some(status) => {
                errors::CHAIN.http.set_ok(true);
                let _ = CHAIN.http.set_state(CondState::Ok);
                if status == 401 || status == 403 {
                    errors::CHAIN.token.set_ok(false);
                    let _ = CHAIN.token.set_state(CondState::Nok);
                } else {
                    Printer::deduce_state_from_code(status);
                }
            }
        }
    }

    /// `event_cb(REJECTED, source, command_id=..., reason=...)`
    fn reject(&self, source: Source, command_id: Option<i64>, reason: &str) {
        let mut kwargs = Kwargs::new();
        kwargs.insert("reason".to_owned(), json!(reason));
        self.event_cb(consts::Event::Rejected, source, None, command_id, kwargs);
    }

    /// `handle_ws_message(message)` (`:663-737`): Process a text frame pushed by the server over
    /// the WebSocket.
    ///
    /// Wire format (BuddyEncoder):
    ///   J{08x command_id}{JSON body}  — high-level JSON command
    ///   G{08x command_id}{gcode text} — low-level GCode command
    ///   F{08x command_id}{gcode text} — forced GCode command
    ///   T…                            — file transfer block (ignored)
    pub fn handle_ws_message(&self, message: &str) {
        if message.chars().count() < 9 {
            // log.error("WS: message too short: %r", message)
            return;
        }

        let msg_type: String = message.chars().take(1).collect();
        let id_text: String = message.chars().skip(1).take(8).collect();
        // int(message[1:9], 16): Python's int() takes a sign, white space and underscores
        let Some(command_id) = py_int16(&id_text) else {
            // log.error("WS: invalid command_id in: %r", message[:9])
            self.reject(Source::Connect, None, "Invalid command_id");
            return;
        };

        let body: String = message.chars().skip(9).collect();

        if msg_type == "T" {
            // log.debug("WS: file transfer message, ignoring")
            return;
        }

        if !self.is_initialised() {
            self.reject(Source::Wui, Some(command_id), NOT_INITIALISED_MSG);
            return;
        }

        if msg_type == "G" || msg_type == "F" {
            // Low-level GCode command; F prefix means force=True
            let force = msg_type == "F";
            let command_name = consts::Command::Gcode.value();
            // log.debug("WS GCode command: id=%s force=%s", command_id, force)
            if self.command.check_state(command_id, command_name) {
                self.command.accept(
                    command_id,
                    command_name,
                    Some(json!([body])),
                    Some(json!({"gcode": body})),
                    force,
                );
            }
        } else if msg_type == "J" {
            // High-level JSON command — body is raw Connect HTTP response body
            // data = None on a JSONDecodeError; `if not isinstance(data, dict)`
            let data = serde_json::from_str::<Value>(&body).ok();
            let Some(object) = data.as_ref().and_then(Value::as_object) else {
                // log.error("WS: invalid JSON body: %r", body)
                self.reject(Source::Connect, Some(command_id), "Invalid JSON body");
                return;
            };
            let command_name = match object.get("command") {
                Some(Value::String(name)) => name.clone(),
                None => String::new(),
                // (ours) a name that is not a str is kept as its JSON text; as Python's, it
                // names no `Command`, so `check_state` and `__call__` end the same (REJECTED,
                // "Unknown command")
                Some(other) => other.to_string(),
            };
            // log.debug("WS JSON command: id=%s cmd=%s", command_id, command_name)
            if self.command.check_state(command_id, &command_name) {
                self.command.accept(
                    command_id,
                    &command_name,
                    object.get("args").cloned(),
                    object.get("kwargs").cloned(),
                    false,
                );
            }
        } else {
            // log.warning("WS: unknown message type: %r", msg_type)
        }
    }

    /// `register()` (`:739-773`): Register the printer with Connect and return a registration
    /// temporary code, or fail with a RuntimeError.
    pub fn register(&self) -> Result<String, String> {
        let Some(server) = self.attrs().server.clone().filter(|s| !s.is_empty()) else {
            return Err("Server is not set".to_owned());
        };

        // type-version-subversion is deprecated and replaced by printer_type
        let (sn, fingerprint, type_) = {
            let private = self.private();
            (
                private.sn.clone(),
                private.fingerprint.clone(),
                private.type_,
            )
        };
        let firmware = self.attrs().firmware.clone();
        let data = json!({
            "sn": sn,
            "fingerprint": fingerprint,
            "printer_type": type_.map_or("None".to_owned(), |t| t.to_string()),
            "firmware": firmware,
        });
        let res = self
            .conn
            .post(
                &format!("{server}/p/register"),
                &self.request_headers(None),
                Some(&data),
            )
            .map_err(|err| err.to_string())?;

        if res.status_code != 200 {
            errors::CHAIN.api.set_ok(false);
            let _ = CHAIN.api.set_state(CondState::Nok);
            if res.status_code >= 500 {
                errors::CHAIN.http.set_ok(false);
                let _ = CHAIN.http.set_state(CondState::Nok);
            } else {
                errors::CHAIN.http.set_ok(true);
                let _ = CHAIN.http.set_state(CondState::Ok);
            }
            // log.debug("Status code: %d", res.status_code)
            return Err(res.text);
        }

        let Some(code) = res.header("Code").map(str::to_owned) else {
            return Err("KeyError('Code')".to_owned());
        };
        self.attrs().code = Some(code.clone());
        self.queue.put(LoopObject::Register(Register::new(&code)));
        errors::CHAIN.api.set_ok(true);
        let _ = CHAIN.api.set_state(CondState::Ok);
        Ok(code)
    }

    /// `loop()` (`:775-796`): Calls loop_step in a loop. Handles any unexpected Exceptions.
    ///
    /// The WebSocket is closed when the loop ends.
    pub fn run_loop(&self) {
        self.running_loop.store(true, Ordering::SeqCst);
        while self.running_loop.load(Ordering::SeqCst) {
            // self.camera_controller.tick() (difference 2)
            // `except Exception: log.exception(...)`: an exception of a step (here a panic)
            // does not end the loop; the printer's locks go on after a panic (`PoisonError::
            // into_inner`), so one failed step does not make every later step fail
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.loop_step())).is_err()
            {
                log::error!("Unexpected exception caught in SDK loop!");
            }
        }
        // finally: Only this thread (re)opens the socket, so nothing can race the close here,
        // unlike in stop_loop().
        self.ws.disconnect();
    }

    /// `loop_step()` (`:798-896`): Gets a LoopObject from the queue and sends it.
    ///
    /// Telemetry and Event travel over the persistent WebSocket (/p/ws). Commands from Connect
    /// arrive asynchronously via handle_ws_message. Register (/p/register) and CameraRegister
    /// (/p/camera) remain HTTP.
    pub fn loop_step(&self) {
        let Some(mut item) = self.queue.get(consts::TIMESTAMP_PRECISION) else {
            return;
        };

        let (server, token) = {
            let attrs = self.attrs();
            (attrs.server.clone(), attrs.token.clone())
        };
        let Some(server) = server.filter(|s| !s.is_empty()) else {
            // log.warning("Server is not set, skipping item: %s", item)
            return;
        };
        if item.needs_token() && token.as_deref().is_none_or(str::is_empty) {
            errors::CHAIN.token.set_ok(false);
            let _ = CHAIN.token.set_state(CondState::Nok);
            // log.warning("No token, skipping item: %s", item)
            return;
        }

        // --- WebSocket path: Telemetry and Event ---
        if matches!(item, LoopObject::Telemetry(_) | LoopObject::Event(_)) {
            self.ensure_ws_connected();
            if !self.ws.connected() {
                // Connect would ignore an old message anyway
                // log.debug("WS not connected, dropping item: %s", item)
                return;
            }
            let payload = match &item {
                LoopObject::Telemetry(telemetry) => telemetry.to_payload(),
                LoopObject::Event(event) => event.to_payload(),
                _ => unreachable!("matched above"),
            };
            let sent = self.ws.send(&payload);
            if sent {
                errors::CHAIN.api.set_ok(true);
                let _ = CHAIN.api.set_state(CondState::Ok);
            } else {
                // WS connected but send failed — HTTP/WS layer issue
                errors::CHAIN.http.set_ok(false);
                let _ = CHAIN.http.set_state(CondState::Nok);
            }
            return;
        }

        // --- HTTP path: Register and CameraRegister ---
        let headers = self.request_headers(Some(item.timestamp()));
        let res = match item.send(&self.conn, &server, headers) {
            Err(SendError::Request(RequestError::ReadTimeout(_))) => {
                // Connect was reached, but it did not answer in time
                errors::CHAIN.internet.set_ok(true);
                let _ = CHAIN.internet.set_state(CondState::Ok);
                errors::CHAIN.http.set_ok(false);
                let _ = CHAIN.http.set_state(CondState::Nok);
                // log.error("Connect does not answer in time - %s", err)
                return self.retry_item(item);
            }
            Err(SendError::Request(RequestError::ConnectionError(_))) => {
                errors::CHAIN.http.set_ok(false);
                let _ = CHAIN.http.set_state(CondState::Nok);
                // log.error(err)
                return self.retry_item(item);
            }
            Err(_) => {
                errors::CHAIN.internet.set_ok(false);
                let _ = CHAIN.internet.set_state(CondState::Nok);
                // log.error(err) / log.exception('Unhandled error')
                return self.retry_item(item);
            }
            Ok(res) => res,
        };
        let failed = res.status_code >= 500;
        if !failed {
            item.failing_since().take();
        }
        match &item {
            LoopObject::Register(register) => {
                if res.status_code == 200 {
                    if let Some(token) = res.header("Token").map(str::to_owned) {
                        self.attrs().token = Some(token.clone());
                        errors::CHAIN.token.set_ok(true);
                        let _ = CHAIN.token.set_state(CondState::Ok);
                        // log.info("New token was set.")
                        let handler = self
                            .register_handler
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .clone();
                        handler(&token);
                        self.attrs().code = None;
                    }
                } else if res.status_code == 202 && register.timeout as f64 > crate::clock::time() {
                    self.queue.put(item.clone());
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
            LoopObject::CameraRegister(camera_register) => {
                let camera = &camera_register.camera;
                if res.status_code == 200 {
                    let camera_token = res.header("Token").map(str::to_owned);
                    let _ = camera.set_token(camera_token);
                } else {
                    log::warn!(
                        "Camera registration failed ({}): {}",
                        res.status_code,
                        res.text
                    );
                }
            }
            _ => {}
        }

        // Connect local has no camera endpoints, it doesn't break the API
        if !matches!(item, LoopObject::CameraRegister(_)) {
            Printer::deduce_state_from_code(res.status_code);
            // if res.status_code > 400: log.warning(res.text)
            // elif res.status_code == 400: log.debug(res.text)
        }

        if failed {
            self.retry_item(item);
        }
    }

    /// `retry_item(item)` (`:898-908`): Put a failed HTTP item back to the queue.
    ///
    /// It is given up when it keeps failing longer than HTTP_RETRY_TIMEOUT.
    fn retry_item(&self, mut item: LoopObject) {
        if item.retry_expired() {
            log::warn!(
                "Giving up {}, failing for more than {} s",
                item.class_name(),
                consts::HTTP_RETRY_TIMEOUT
            );
            return;
        }
        self.queue.put(item);
        std::thread::sleep(Duration::from_secs(1));
    }

    /// `deduce_state_from_code(status_code)` (`:910-923`): Deduce our state from the HTTP
    /// status code
    pub fn deduce_state_from_code(status_code: u16) {
        if (200..=299).contains(&status_code) {
            errors::CHAIN.api.set_ok(true);
            let _ = CHAIN.api.set_state(CondState::Ok);
        } else if status_code == 403 {
            errors::CHAIN.token.set_ok(false);
            let _ = CHAIN.token.set_state(CondState::Nok);
        } else if status_code > 400 {
            errors::CHAIN.api.set_ok(false);
            let _ = CHAIN.api.set_state(CondState::Nok);
        }
    }

    /// `stop_loop()` (`:925-927`): Set internal variable, to stop the loop method.
    pub fn stop_loop(&self) {
        self.running_loop.store(false, Ordering::SeqCst);
    }

    /// `set_handler(command, handler)` (`:597-604`): Set handler for the command.
    ///
    /// Handler must return **kwargs dictionary for Command.finish method, which means that
    /// source must be set at least.
    pub fn set_handler(&self, command: consts::Command, handler: CommandHandler) {
        self.command.set_handler(command, handler);
    }

    /// `attach(folderpath, storage, storage_type=LOCAL, system_space=None)` (`:929-945`): Create
    /// a listing of `folderpath` and attach it under `storage`.
    ///
    /// This requires linux kernel with inotify support enabled to work.
    pub fn attach(
        &self,
        folderpath: &str,
        storage: &str,
        storage_type: StorageType,
        system_space: Option<i64>,
    ) -> Result<(), files::Error> {
        self.fs
            .from_dir(folderpath, storage, storage_type, system_space)?;
        *self
            .inotify_handler
            .lock()
            .unwrap_or_else(PoisonError::into_inner) =
            Arc::new(InotifyHandler::new(self.fs.clone())?);
        Ok(())
    }

    /// `detach(storage)` (`:947-953`): Detach `storage`.
    ///
    /// This requires linux kernel with inotify support enabled to work.
    pub fn detach(&self, storage: &str) -> Result<(), files::Error> {
        self.fs.detach(storage)?;
        *self
            .inotify_handler
            .lock()
            .unwrap_or_else(PoisonError::into_inner) =
            Arc::new(InotifyHandler::new(self.fs.clone())?);
        Ok(())
    }
}

/// `str(timestamp)` of a float: Python's shortest repr, with `.0` for a whole number.
fn py_float(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e16 {
        format!("{value:.1}")
    } else {
        format!("{value}")
    }
}

#[cfg(test)]
mod tests;
