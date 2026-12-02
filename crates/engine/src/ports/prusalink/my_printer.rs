//! PrusaLink's `sdk_augmentation/printer.py`, `sdk_augmentation/command_handler.py` and
//! `file_to_dict_legacy` of `sdk_augmentation/file_tree.py` (`reference/Prusa-Link`, `171148ce`):
//! the augmented Printer class from the SDK (#252, section G2).
//!
//! **Differences:**
//! 1. `MyPrinter(SDKPrinter)` is a subclass; here a type that holds the SDK's [`Printer`] and
//!    sets its own `SEND_INFO` and `SEND_FILE_INFO` handlers on it, as Python's method lookup
//!    makes the SDK call `MyPrinter.get_info` and `MyPrinter.get_file_info`.
//! 2. `metaclass=MCSingleton` (`:30`), and `LCDPrinter.get_instance()`, `Keepalive.get_instance()`
//!    and `Model.get_instance()` (`:38-42`): the printer module's own objects, given to
//!    [`MyPrinter::new`]. `self.lcd_printer` is not used by the class itself and is not kept.
//! 3. The SDK port has no camera controller (`printer.rs`, difference 2), so the
//!    `snapshot_thread` (`:211-214`) and `indicate_stop`'s `camera_controller.stop()` are not
//!    here. (Under option 3 the Connect link was left out too; the owner took that back on
//!    2026-12-01 for the decision of 2026-11-20, so `connection_from_settings` and the `loop`
//!    thread are here.)
//! 4. `replace_sd_tree` (`:110-130`): `storage.tree = tree` is the SDK `Storage`'s `set_tree`
//!    (the port keeps the tree behind a lock); the storage itself stays, as in the source.
//! 5. A handler's exception is a [`HandlerError`] (`printer.rs`, difference 6); a
//!    `CommandRejected` of the file info keeps its exact reason.
//! 6. `use_connect_errors` (`conditions.py`), which PrusaLink's tests patch, is given to
//!    `connection_from_settings`: the printer module's [`Conditions`](super::conditions::Conditions)' method.
//! 7. A handler of a `MyPrinter` that is gone answers `(ours) MyPrinter is gone`; in the source
//!    the bound method keeps the printer alive, so it cannot happen there.
//!
//! **Not covered:** a Connect port beyond an `i64` (`connection_from_settings`; Python formats any
//! int), an error marked `(ours)`; logging (`log.info`, `log.exception`): kept as comments; `prctl_name()`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use maker_connect_gcode_metadata::metadata::MetaData;
use maker_connect_gcode_metadata::py::PyErr;
use maker_connect_sdk::command::{Command, CommandHandler as SdkHandler, Finish, HandlerError};
use maker_connect_sdk::consts::{self, Event, Source};
use maker_connect_sdk::fileinfo::py_to_json;
use maker_connect_sdk::files::File;
use maker_connect_sdk::printer::{Printer, file_info_error};
use serde_json::{Map, Value, json};

use super::config::{Settings, Value as ConfigValue};
use super::consts::{PRINTER_CONF_TYPES, QUIT_INTERVAL};
use super::heap::Shared;
use super::keepalive::Keepalive;
use super::model::Model;
use super::sd_card::PurePath;
use super::util::file_is_on_sd;
use crate::ports::python::py_threading::{RuntimeError, Thread, time_sleep};

/// PrusaLink's `__version__` (`prusa/link/__init__.py:8`)
pub const PRUSALINK_VERSION: &str = "1.0.0.dev0";

/// `file_to_dict_legacy(file)` (`file_tree.py:11-26`): Return the file or the folder with all of
/// its descendants in the format of the legacy API
pub fn file_to_dict_legacy(file: &File) -> Map<String, Value> {
    let mut result = Map::new();
    result.insert(
        "type".to_owned(),
        json!(if file.is_dir() { "DIR" } else { "FILE" }),
    );
    result.insert("name".to_owned(), json!(file.name()));
    let attrs = file.attrs();
    for attr in ["read_only", "m_timestamp"] {
        if let Some(value) = attrs.get(attr) {
            result.insert(attr.to_owned(), value.clone());
        }
    }
    result.insert("size".to_owned(), json!(file.size()));
    if file.is_dir() {
        result.insert(
            "children".to_owned(),
            Value::Array(
                file.children()
                    .iter()
                    .map(|child| Value::Object(file_to_dict_legacy(child)))
                    .collect(),
            ),
        );
    }
    result
}

/// `CommandHandler` (`command_handler.py:9-38`): Waits for commands from the SDK, calls their
/// handlers
pub struct CommandHandler {
    pub command_thread: Thread,
    running: Arc<AtomicBool>,
}

impl CommandHandler {
    /// `__init__(sdk_command)` (`:12-21`): the SDK's `Command` is the printer's.
    pub fn new(printer: &Arc<Printer>) -> Result<CommandHandler, RuntimeError> {
        // Can't start a new thread for every command.
        // So let's recycle one in here
        let handler = CommandHandler {
            // name="command_runner"
            command_thread: Thread::new(true),
            running: Arc::new(AtomicBool::new(true)),
        };
        let printer = Arc::downgrade(printer);
        let running = handler.running.clone();
        handler.command_thread.start(move || {
            CommandHandler::handle_commands(&printer, &running);
        })?;
        Ok(handler)
    }

    /// `handle_commands()` (`:23-34`): Waits on an event, set by the SDK whenever an unprocessed
    /// command gets received. Calls the sdk command class, which is overloaded and in turn calls
    /// the commands handler
    fn handle_commands(printer: &Weak<Printer>, running: &AtomicBool) {
        while running.load(Ordering::SeqCst) {
            let Some(printer) = printer.upgrade() else {
                return;
            };
            // `threading.Event.wait` is a blocking point (`py_threading.rs` module doc); the
            // SDK crate's event cannot say so itself
            crate::ports::python::py_threading::blocking_point("Condition wait");
            if printer
                .command
                .new_cmd_evt
                .wait(Some(Duration::from_secs_f64(QUIT_INTERVAL)))
            {
                printer.command.run();
            }
        }
    }

    /// `stop()` (`:36-38`): Stops the command handling module
    pub fn stop(&self) {
        self.running.store(false, Ordering::SeqCst);
    }

    /// `self.running`
    pub fn running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }
}

/// `MyPrinter(SDKPrinter)` (`printer.py:30-221`): Overrides some methods of the SDK Printer to
/// provide better support for PrusaLink
pub struct MyPrinter {
    pub printer: Arc<Printer>,
    pub keepalive: Arc<Keepalive>,
    pub model: Shared<Model>,
    nozzle_diameter: Mutex<Option<f64>>,
    pub command_handler: Mutex<Option<CommandHandler>>,
    inotify_running: Arc<AtomicBool>,
    pub inotify_thread: Thread,
    pub download_thread: Thread,
    /// `self.loop_thread = Thread(target=self.loop, name="loop")`
    pub loop_thread: Thread,
}

impl MyPrinter {
    /// `__init__(*args, **kwargs)` (`:36-50`), with the SDK printer made by the caller
    /// (difference 1) and the module's objects (difference 2). `start_command_handler` is false
    /// only where PrusaLink's tests patch `CommandHandler`.
    pub fn new(
        printer: Arc<Printer>,
        keepalive: Arc<Keepalive>,
        model: Shared<Model>,
        start_command_handler: bool,
    ) -> Result<Arc<MyPrinter>, RuntimeError> {
        let command_handler = if start_command_handler {
            Some(CommandHandler::new(&printer)?)
        } else {
            None
        };
        let my_printer = Arc::new(MyPrinter {
            printer,
            keepalive,
            model,
            nozzle_diameter: Mutex::new(None),
            command_handler: Mutex::new(command_handler),
            inotify_running: Arc::new(AtomicBool::new(false)),
            // name="inotify"
            inotify_thread: Thread::new(false),
            // name="download"
            download_thread: Thread::new(false),
            // name="loop"
            loop_thread: Thread::new(false),
        });

        // The SDK's handlers call these methods of the subclass (difference 1).
        let me = Arc::downgrade(&my_printer);
        let send_info: SdkHandler = Arc::new(move |_caller: &Command| match me.upgrade() {
            Some(my_printer) => my_printer.get_info(),
            None => Err(HandlerError::Failed("(ours) MyPrinter is gone".to_owned())),
        });
        my_printer
            .printer
            .set_handler(consts::Command::SendInfo, send_info);
        let me = Arc::downgrade(&my_printer);
        let file_info: SdkHandler = Arc::new(move |caller: &Command| match me.upgrade() {
            Some(my_printer) => my_printer.get_file_info(caller),
            None => Err(HandlerError::Failed("(ours) MyPrinter is gone".to_owned())),
        });
        my_printer
            .printer
            .set_handler(consts::Command::SendFileInfo, file_info);
        Ok(my_printer)
    }

    /// `self.nozzle_diameter`
    pub fn nozzle_diameter(&self) -> Option<f64> {
        *self.nozzle_diameter.lock().unwrap()
    }

    /// `self.nozzle_diameter = value`
    pub fn set_nozzle_diameter(&self, value: Option<f64>) {
        *self.nozzle_diameter.lock().unwrap() = value;
    }

    /// `get_info()` (`:52-58`): Returns a dictionary containing the printers info.
    pub fn get_info(&self) -> Result<Finish, HandlerError> {
        let mut info = self.printer.get_info()?;
        info.kwargs
            .insert("nozzle_diameter".to_owned(), json!(self.nozzle_diameter()));
        info.kwargs
            .insert("prusa_link".to_owned(), json!(PRUSALINK_VERSION)); // TODO: remove later
        info.kwargs
            .insert("prusalink".to_owned(), json!(PRUSALINK_VERSION));
        Ok(info)
    }

    /// `get_file_info(caller)` (`:73-92`): Return file info for a given file or folder
    ///
    /// A path which does not exist is rejected with the exact reason (raised as CommandRejected
    /// by the SDK filesystem)
    pub fn get_file_info(&self, caller: &Command) -> Result<Finish, HandlerError> {
        let kwargs = match caller.kwargs() {
            Some(Value::Object(kwargs)) if !kwargs.is_empty() => kwargs,
            _ => {
                return Err(HandlerError::Failed(
                    "ValueError('SEND_FILE_INFO requires kwargs')".to_owned(),
                ));
            }
        };

        let Some(file_path_string) = kwargs.get("path") else {
            return Err(HandlerError::Failed("KeyError('path')".to_owned()));
        };
        let file_path_string = match file_path_string {
            Value::String(text) => text.clone(),
            // not covered (ours): `Path()` of what is not a str raises a `TypeError` in Python
            _ => {
                return Err(HandlerError::Failed(
                    "TypeError('(ours) not covered: path is not a str')".to_owned(),
                ));
            }
        };
        let path = PurePath::new(&file_path_string);
        // log.info("FILE_INFO for: %s", path)
        let mut parts: Vec<&str> = vec![];
        if path.absolute {
            parts.push("/");
        }
        parts.extend(path.parts.iter().map(String::as_str));

        if file_is_on_sd(&parts) {
            self.sd_file_info(&path)
        } else {
            self.printer.get_file_info(caller)
        }
        // log.info("FILE_INFO: %s", data)
    }

    /// `sd_file_info(path)` (`:94-108`): Return FILE_INFO of a file or a folder on the SD card
    ///
    /// The SD card has no path on the disk, so the SDK answers from the tree of the card. A
    /// folder is described by its direct children, a file gets the metadata parsed from its name.
    pub fn sd_file_info(&self, path: &PurePath) -> Result<Finish, HandlerError> {
        let string_path = path.to_string();
        let info = self
            .printer
            .fs
            .file_info(&string_path)
            .map_err(file_info_error)?;
        if info.contains_key("children") {
            return Ok(Finish {
                source: Source::Connect,
                event: Some(Event::FileInfo),
                kwargs: info,
            });
        }
        MyPrinter::from_path(path, Some(info))
    }

    /// `replace_sd_tree(name, tree)` (`:110-130`): Make the SDK use a new tree of the SD card
    ///
    /// The SDK answers SEND_FILE_INFO of the SD card from the tree it was given when the storage
    /// was attached. Connect has no tree of its own anymore, so after the swap it is told to
    /// forget the card and ask again. The event has to follow the swap, otherwise Connect would
    /// get the old data.
    pub fn replace_sd_tree(&self, name: &str, tree: &File) -> Result<(), HandlerError> {
        let fs = &self.printer.fs;
        // storage = self.fs.storage_dict.get(name)
        let Some(storage) = fs.storage_dict().get(name).cloned() else {
            return Ok(());
        };
        let old_tree = storage.tree();
        if old_tree.ptr_eq(tree) {
            return Ok(());
        }
        let unchanged = file_to_dict_legacy(&old_tree) == file_to_dict_legacy(tree);
        storage.set_tree(tree.clone());
        if unchanged {
            // a repeated listing, Connect knows it all already
            return Ok(());
        }
        let mut data = Map::new();
        data.insert("old_path".to_owned(), Value::Null);
        data.insert("new_path".to_owned(), json!(format!("{}{name}", fs.sep)));
        data.insert("rescan".to_owned(), json!(true));
        fs.connect_event(Event::FileChanged, data);
        Ok(())
    }

    /// `from_path(path, info=None)` (`:132-151`): Parses SD file metadata from its name only
    ///
    /// :param info: Data of the file from the SDK filesystem
    pub fn from_path(
        path: &PurePath,
        info: Option<Map<String, Value>>,
    ) -> Result<Finish, HandlerError> {
        let string_path = path.to_string();

        let mut meta = MetaData::fdm(&string_path);
        meta.load_from_path(&string_path)
            .map_err(|err| HandlerError::Failed(format!("{err:?}")))?;
        // log.info(meta.data)

        let mut data = Map::new();
        data.insert("path".to_owned(), json!(string_path));
        if let Some(info) = info.filter(|info| !info.is_empty()) {
            data.extend(info);
        }
        for (key, value) in meta.data.iter() {
            data.insert(key.clone(), py_to_json(value));
        }
        Ok(Finish {
            source: Source::Connect,
            event: Some(Event::FileInfo),
            kwargs: data,
        })
    }

    /// `start()` (`:153-163`): Start SDK related threads (difference 3: the inotify and download
    /// threads).
    pub fn start(self: &Arc<Self>) -> Result<(), RuntimeError> {
        self.inotify_running.store(true, Ordering::SeqCst);
        let me = Arc::downgrade(self);
        self.loop_thread.start(move || {
            if let Some(my_printer) = me.upgrade() {
                my_printer.r#loop();
            }
        })?;
        let me = Arc::downgrade(self);
        self.inotify_thread.start(move || {
            if let Some(my_printer) = me.upgrade() {
                my_printer.inotify_loop();
            }
        })?;
        let me = Arc::downgrade(self);
        self.download_thread.start(move || {
            if let Some(my_printer) = me.upgrade() {
                my_printer.download_loop();
            }
        })
    }

    /// `indicate_stop()` (`:165-177`): Passes the stop request to all SDK related threads
    /// (difference 3).
    pub fn indicate_stop(&self) {
        self.inotify_running.store(false, Ordering::SeqCst);
        self.printer.download_mgr.stop_loop();
        self.printer.stop_loop();
        self.printer.queue.put_none(); // Trick the SDK into quitting fast
        if let Some(command_handler) = self.command_handler.lock().unwrap().as_ref() {
            command_handler.stop();
        }
    }

    /// `wait_stopped()` (`:179-189`): Waits for the SDK threads to join (difference 3).
    pub fn wait_stopped(&self) -> Result<(), RuntimeError> {
        self.inotify_thread.join(None)?;
        self.loop_thread.join(None)?;
        self.download_thread.join(None)
    }

    /// `loop()` (`:191-194`): SDKPrinter.loop with thread name (`prctl_name()` not covered).
    pub fn r#loop(&self) {
        // its first blocking point is `loop_step`'s `queue.get` (`py_threading.rs` module doc);
        // the SDK crate's queue cannot say so itself
        crate::ports::python::py_threading::blocking_point("Queue.get");
        self.printer.run_loop();
    }

    /// `connection_from_settings(settings)` (`:60-71`): Loads connection details from the
    /// Settings class.
    pub fn connection_from_settings(
        &self,
        settings: &Settings,
        use_connect_errors: &dyn Fn(bool),
    ) -> Result<(), PyErr> {
        // an attribute that is not there, or not a str, is the settings' own error
        let cfg_err = |e: maker_connect_sdk::configparser::Error| PyErr::Other(e.class, e.message);
        let api_key = settings.service_local.str("api_key").map_err(cfg_err)?;
        self.printer.attrs().api_key = Some(api_key.to_owned());
        let hostname = settings.service_connect.str("hostname").map_err(cfg_err)?;
        let tls = settings
            .service_connect
            .attr("tls")
            .map_err(cfg_err)?
            .truthy();
        let port = match settings.service_connect.attr("port").map_err(cfg_err)? {
            ConfigValue::Int(port) => port.to_i64().ok_or_else(|| {
                // not covered (ours): a port beyond an i64, which Python formats as it is
                PyErr::OverflowError("Python int too large to convert to C long".to_owned())
            })?,
            // ours: cannot happen, `Settings` makes the port an int (`config.rs`)
            other => {
                return Err(PyErr::TypeError(format!(
                    "(ours) port is not an int: {other}"
                )));
            }
        };
        let server = Printer::connect_url(hostname, tls, port);
        let token = settings.service_connect.str("token").map_err(cfg_err)?;

        self.printer.set_connection(&server, token);
        let use_connect = settings.use_connect();
        self.keepalive.set_use_connect(use_connect);
        use_connect_errors(use_connect);
        Ok(())
    }

    /// `inotify_loop()` (`:196-204`): Inotify_handler in loop.
    pub fn inotify_loop(&self) {
        self.inotify_loop_with(
            &|| {
                self.printer
                    .inotify_handler()
                    .call(0)
                    .map_err(|err| err.repr())
            },
            &time_sleep,
        );
    }

    /// [`Self::inotify_loop`] with its handler and `sleep`: PrusaLink's tests patch them.
    pub fn inotify_loop_with(
        &self,
        inotify_handler: &dyn Fn() -> Result<(), String>,
        sleep: &dyn Fn(f64),
    ) {
        while self.inotify_running.load(Ordering::SeqCst) {
            match inotify_handler() {
                Ok(()) => sleep(0.2),
                Err(_) => {
                    // log.exception('Unhandled exception')
                }
            }
        }
    }

    /// `self.__inotify_running = value`
    pub fn set_inotify_running(&self, value: bool) {
        self.inotify_running.store(value, Ordering::SeqCst);
    }

    /// `download_loop()` (`:206-209`): Handler for download loop
    pub fn download_loop(&self) {
        // its first blocking point is the loop's `sleep(LOOP_INTERVAL)` (`py_threading.rs` module
        // doc); the SDK crate's sleep cannot say so itself
        crate::ports::python::py_threading::blocking_point("time.sleep");
        self.printer.download_mgr.run_loop();
    }

    /// `type_string` (`:216-221`): Gets the string version of the printer type
    ///
    /// `PRINTER_CONF_TYPES.inverse[self.type]` of a type it does not know raises a `KeyError`,
    /// here its `repr`.
    pub fn type_string(&self) -> Result<Option<&'static str>, String> {
        let Some(type_) = self.printer.type_() else {
            return Ok(None);
        };
        PRINTER_CONF_TYPES
            .iter()
            .find(|(_, known)| *known == type_)
            .map(|(name, _)| Some(*name))
            .ok_or_else(|| {
                let (a, b, c) = type_.value();
                format!("KeyError(<PrinterType.{}: ({a}, {b}, {c})>)", type_.name())
            })
    }
}

/// What `printer_polling` uses of `MyPrinter` (`printer_polling.rs`, difference 2).
impl super::printer_polling::PollingPrinter for MyPrinter {
    fn type_(&self) -> Option<consts::PrinterType> {
        self.printer.type_()
    }
    fn set_type(&self, value: consts::PrinterType) -> Result<(), String> {
        self.printer.set_type(value)
    }
    fn sn(&self) -> Option<String> {
        self.printer.sn()
    }
    fn set_sn(&self, value: &str) -> Result<(), String> {
        self.printer.set_sn(value)
    }
    fn set_fingerprint(&self, value: &str) -> Result<(), String> {
        self.printer.set_fingerprint(value)
    }
    fn set_firmware(&self, value: &str) {
        self.printer.attrs().firmware = Some(value.to_owned());
    }
    fn set_network_info(&self, value: Map<String, Value>) {
        self.printer.attrs().network_info = value;
    }
    fn set_nozzle_diameter(&self, value: f64) {
        MyPrinter::set_nozzle_diameter(self, Some(value));
    }
    fn send_info(&self) -> Result<(), maker_connect_gcode_metadata::py::PyErr> {
        // `event_cb(**self.printer.get_info())`: an exception of `get_info` as raised (its `repr`)
        let info = self.get_info().map_err(|err| match err {
            HandlerError::Failed(repr) | HandlerError::Rejected(repr) => {
                maker_connect_gcode_metadata::py::PyErr::Other("Exception", repr)
            }
        })?;
        self.printer.event_cb(
            // `get_info` always sets the event (`__init__.py:408`)
            info.event.expect("get_info sets the event"),
            info.source,
            None,
            None,
            info.kwargs,
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests;
