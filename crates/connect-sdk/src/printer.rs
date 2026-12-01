//! The SDK's `prusa/connect/printer/__init__.py` (`Prusa-Connect-SDK-Printer`, `c0d7d233`): the
//! `Printer` (#248, section G1 of `docs/archive/plans/mk3-port-plan.md`).
//!
//! The `Printer` is the seam between PrusaLink and its link (plan §7): PrusaLink fills its queue
//! with `Telemetry` and `Event`s; in the SDK `loop`/`loop_step` send them to Connect. Here the
//! top edge of the port that hosts the printer drains [`Printer::queue`] instead
//! ([`PrinterQueue::get`] with `TIMESTAMP_PRECISION`, as `loop_step` `:788`).
//!
//! **Differences** (plan §7, option 3, the owner's decision of 2026-12-01: "ja optie 3"):
//! 1. `event_cb` (`:312-332`) without its first check, `if not self.token: ...; return`
//!    (`:319-321`): the link to the hub has no Connect token.
//! 2. `telemetry` (`:334-359`) without its check `if not self.token: ...; return` (`:341-343`).
//! 3. Not ported, the Connect link itself: `server`, `token`, `conn` (`requests.Session`,
//!    `RetryingSession`), `connection_from_config`, `set_connection`, `get_connection_details`'s
//!    server (it gives `None`), `register`, `register_handler`, `loop`, `loop_step`,
//!    `stop_loop`, `running_loop`, `deduce_state_from_code`, the WebSocket (`ws`, `ws_url`,
//!    `ensure_ws_connected`, `handle_ws_message`) and the `camera_controller`. Commands reach the
//!    printer through our top edge, which calls [`Command`] as `handle_ws_message` does.
//! 4. `make_headers` (`:273-292`) stays, for the download manager; without a token it adds no
//!    `Token` header, as the source does when `self.token` is unset.
//! 5. `start_connect_download` (`:457-483`) raises its own `RuntimeError("Printer.server must be
//!    set!")`, as the source does without a server.
//! 6. A handler's exception is a [`HandlerError::Failed`] with the exception's `repr`, as
//!    [`Command`] takes it.
//!
//! **Not covered:** logging (`log.debug`, `log.warning`): kept as comments.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, Weak};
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
use crate::models::{Event, EventCallback, Kwargs, LoopObject, Sheet, Telemetry};
use crate::pyos;
use crate::util::get_timestamp;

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

/// `str(KeyError(key))`: the key's `repr`.
fn key_repr(key: &str) -> String {
    repr_str(key)
}

/// `self.queue = Queue()` (`:135`): `put`, `get(timeout=...)`, `qsize()`.
#[derive(Default)]
pub struct PrinterQueue {
    items: Mutex<VecDeque<LoopObject>>,
    not_empty: Condvar,
}

impl PrinterQueue {
    /// `put(item)`
    pub fn put(&self, item: LoopObject) {
        self.items.lock().unwrap().push_back(item);
        self.not_empty.notify_one();
    }

    /// `get(timeout=timeout)`: `None` is `Empty`.
    pub fn get(&self, timeout: f64) -> Option<LoopObject> {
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

    /// `qsize()`
    pub fn qsize(&self) -> usize {
        self.items.lock().unwrap().len()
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
    pub mmu_enabled: bool,
    pub mmu_fw: Option<String>,
    pub mmu_type: Option<MmuType>,
}

/// `self.__type`, `self.__sn`, `self.__fingerprint`, `self.__ready`, `self.__state`.
struct Private {
    type_: Option<PrinterType>,
    sn: Option<String>,
    fingerprint: Option<String>,
    ready: bool,
    state: State,
}

/// `Printer` (`:73-912`): Printer representation object.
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
}

impl Printer {
    /// `__init__(type_=None, sn=None, fingerprint=None, max_retries=1, mmu_supported=True)`
    /// (`:93-179`), without the Connect link (difference 3). `InotifyHandler(self.fs)` (`:159`)
    /// fails here only where the system has no inotify. `if self.token and not
    /// self.is_initialised()` (`:167-168`) only logs, and there is no token.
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
        let fs = Arc::new(Filesystem::new(
            std::path::MAIN_SEPARATOR_STR,
            Some(event_cb.clone()),
        ));
        let inotify_handler = Arc::new(InotifyHandler::new(fs.clone())?);
        let printed_file_cb: PrintedFileCallback = Arc::new(|| None);
        let download_finished_cb: DownloadFinishedCallback = Arc::new(|_| {});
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
                mmu_enabled: false,
                mmu_fw: None,
                mmu_type: None,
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
        self.attrs.lock().unwrap()
    }

    fn private(&self) -> MutexGuard<'_, Private> {
        self.private.lock().unwrap()
    }

    /// `self.inotify_handler`
    pub fn inotify_handler(&self) -> Arc<InotifyHandler> {
        self.inotify_handler.lock().unwrap().clone()
    }

    /// `printed_file_cb` (`:202-205`): Returns path of currently printed file
    pub fn printed_file_cb(&self) -> PrintedFileCallback {
        self.printed_file_cb.lock().unwrap().clone()
    }

    /// `printed_file_cb = value` (`:207-211`): Sets path of currently printed file
    pub fn set_printed_file_cb(&self, value: PrintedFileCallback) {
        *self.printed_file_cb.lock().unwrap() = value.clone();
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
    /// variables (difference 4).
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
        // if self.token: headers['Token'] = self.token (difference 4)

        let mut clock_watcher = self.clock_watcher.lock().unwrap();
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
        self.event_cb(consts::Event::StateChanged, source, None, None, kwargs);
    }

    /// `event_cb(event, source, timestamp=None, command_id=None, **kwargs)` (`:312-332`): Create
    /// event and push it to queue (difference 1).
    pub fn event_cb(
        &self,
        event: consts::Event,
        source: Source,
        timestamp: Option<f64>,
        command_id: Option<i64>,
        mut kwargs: Kwargs,
    ) {
        // if not self.token: return (difference 1)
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
    /// it to queue (difference 2).
    pub fn telemetry(&self, state: Option<State>, timestamp: Option<f64>, mut kwargs: Kwargs) {
        if state.is_some() {
            // log.warning("State argument is deprecated. Use set_state method.")
        }
        // if not self.token: return (difference 2)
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

    /// `get_connection_details()` (`:389-391`): Returns currently set server and headers. The
    /// server is not set (difference 3).
    pub fn get_connection_details(&self) -> (Option<String>, Vec<(String, Option<String>)>) {
        (None, self.make_headers(None))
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

            if let Some(mmu_type) = attrs.mmu_type.filter(|_| attrs.mmu_enabled) {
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
        let name = consts::Command::StartUrlDownload.value();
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
    /// URL using Connect config (difference 5)
    pub fn start_connect_download(&self, caller: &Command) -> Result<Finish, HandlerError> {
        let name = consts::Command::StartConnectDownload.value();
        if Self::kwargs_of(caller).is_none() {
            return Err(value_error(&format!("{name} requires kwargs")));
        }

        // if not self.server: (difference 3: there is no server)
        Err(runtime_error("Printer.server must be set!"))
    }

    /// `transfer_stop(caller)` (`:485-492`): Stop current transfer, if any
    pub fn transfer_stop(&self, caller: &Command) -> Result<Finish, HandlerError> {
        let transfer_id = Self::kwargs_of(caller)
            .and_then(|kwargs| kwargs.get("transfer_id").cloned())
            .filter(crate::util::py_truthy);
        if let Some(transfer_id) = transfer_id {
            if transfer_id != json!(self.transfer.data().transfer_id) {
                return Err(runtime_error("Wrong transfer_id"));
            }
        }
        self.transfer.stop();
        Ok(Finish::new(Source::Connect))
    }

    /// `transfer_info(caller)` (`:494-503`): Provide info of the running transfer
    pub fn transfer_info(&self, caller: &Command) -> Result<Finish, HandlerError> {
        let transfer_id = Self::kwargs_of(caller)
            .and_then(|kwargs| kwargs.get("transfer_id").cloned())
            .filter(crate::util::py_truthy);
        if let Some(transfer_id) = transfer_id {
            if transfer_id != json!(self.transfer.data().transfer_id) {
                return Err(HandlerError::Failed(format!(
                    "CommandFailed({})",
                    repr_str("Not current transfer.")
                )));
            }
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
            return Err(value_error(&format!(
                "{} requires kwargs",
                consts::Command::DialogAction.value()
            )));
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

        if let Some(printed) = (self.printed_file_cb())().filter(|p| !p.is_empty()) {
            if printed.contains(path.as_str()) {
                return Err(value_error(
                    "The file inside of this folder is currently printed",
                ));
            }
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

    /// `set_handler(command, handler)` (`:597-604`): Set handler for the command.
    ///
    /// Handler must return **kwargs dictionary for Command.finish method, which means that
    /// source must be set at least.
    pub fn set_handler(&self, command: consts::Command, handler: CommandHandler) {
        self.command.set_handler(command, handler);
    }

    /// `attach(folderpath, storage, storage_type=LOCAL, system_space=None)` (`:888-904`): Create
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
        *self.inotify_handler.lock().unwrap() = Arc::new(InotifyHandler::new(self.fs.clone())?);
        Ok(())
    }

    /// `detach(storage)` (`:906-912`): Detach `storage`.
    ///
    /// This requires linux kernel with inotify support enabled to work.
    pub fn detach(&self, storage: &str) -> Result<(), files::Error> {
        self.fs.detach(storage)?;
        *self.inotify_handler.lock().unwrap() = Arc::new(InotifyHandler::new(self.fs.clone())?);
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
