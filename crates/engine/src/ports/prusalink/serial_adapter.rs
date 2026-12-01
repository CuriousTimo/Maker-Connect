//! PrusaLink's `serial/serial_adapter.py` (`reference/Prusa-Link`, `171148ce`): Contains
//! implementation of the Serial class (#246, section D).
//!
//! Class handling the basic serial management, opening, re-opening, writing and reading. It also
//! can reset the connected device using DTR - works only with USB.
//!
//! The module-level names PrusaLink's tests patch (`Serial`, `Thread`, `sleep`, `time`,
//! `glob.glob`, `os.path.realpath`, `os.readlink`, `Path.resolve`, `get_usb_printers`, the
//! `wiringpi` import) are the calls of an [`Env`]: [`Real`] makes them, a test gives its own. The
//! serial port is a [`SerialPort`]: PrusaLink's [`Serial`](super::serial::Serial) on Linux, a
//! test's fake elsewhere.
//!
//! **Differences:**
//! 1. `metaclass=MCSingleton` (`:51`): one adapter per printer module, made through the module's
//!    [`MCSingleton`](super::mc_singleton::MCSingleton) (section A), not per process.
//! 2. `SERIAL` (`conditions.py`, imported at `:16`) is the printer module's own
//!    [`Conditions::serial`](super::conditions::Conditions) (`conditions.rs`, difference 1), given
//!    to [`SerialAdapter::new`].
//! 3. `failed_signal.send(self)` and `renewed_signal.send(self)` (`:266`, `:280`, `:295`): a
//!    receiver gets `()`; the sender is the adapter its owner already holds.
//! 4. An exception that ends a thread in PrusaLink (`threading.excepthook` prints it) is the
//!    `Err` its function returns; the thread ends the same.
//! 5. `Port`s are shared ([`Shared`]): `self.data.ports.append(port)` (`:221`) and the detecting
//!    thread's `port_adapter.port` are one object, as `model.rs` shares the module data.
//!
//! **Not covered:**
//! - logging (`log.debug`, `log.info`, `log.warning`, `log.error`, `log.exception`): kept as
//!   comments.
//! - `prctl_name()` (`:164`, `:299`): the system thread name, nothing the printer sees
//!   (`util.rs`).
//! - `except UnicodeDecodeError` (`:316-317`): `decode_line` decodes cp437, which maps every byte
//!   (`util.rs`); it never raises.
//! - `_reset_pi` with `wiringpi` installed (`:375-391`): the agent has no `wiringpi`, so
//!   [`Real::wiringpi`] is `None` (the "WiringPi missing" branch); the calls are ported for a
//!   test's [`WiringPi`].
//! - [`Real::glob`] covers the patterns `_reopen` uses only (`<dir>/<prefix>*`), [`Real::realpath`]
//!   and [`Real::resolve`] a path that does not exist only as `os.path.abspath`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use fancy_regex::Regex;
use maker_connect_gcode_metadata::py::PyErr;
use maker_connect_sdk::conditions::{CondState, Condition, ConditionError};

use super::blinker::Signal;
use super::consts::{
    PRINTER_BOOT_WAIT, PRINTER_TYPES, QUIT_INTERVAL, RESET_PIN, SERIAL_REOPEN_TIMEOUT,
};
use super::heap::Shared;
use super::model::Model;
use super::module_data_classes::{Port, SerialAdapterData};
use super::regular_expressions::{ATTENTION_REGEX, BUSY_REGEX, FW_REGEX, PRINTER_TYPE_REGEX};
use super::serial_parser::re_match;
use super::util::{PrinterDevice, decode_line};
use crate::ports::python::py_threading::{Event, RLock, RuntimeError, Thread, time_sleep};

/// `SerialException(RuntimeError)` (`serial.py:16-17`)
fn serial_exception(message: &str) -> PyErr {
    PyErr::Other("SerialException", message.to_owned())
}

/// A `ValueError` of `conditions.py` raised by `SERIAL.state = ...`.
fn condition_error(error: ConditionError) -> PyErr {
    PyErr::ValueError(error.to_string())
}

/// What the adapter uses of `Serial` (`serial.py`).
pub trait SerialPort: Send + Sync {
    /// `write(data)`
    fn write(&self, data: &[u8]) -> Result<usize, PyErr>;
    /// `readline()`
    fn readline(&self) -> Result<Vec<u8>, PyErr>;
    /// `is_open`
    fn is_open(&self) -> bool;
    /// `close()`
    fn close(&self);
    /// `dtr = value`
    fn set_dtr(&self, value: bool) -> Result<(), PyErr>;
}

#[cfg(target_os = "linux")]
impl SerialPort for super::serial::Serial {
    fn write(&self, data: &[u8]) -> Result<usize, PyErr> {
        super::serial::Serial::write(self, data)
    }
    fn readline(&self) -> Result<Vec<u8>, PyErr> {
        super::serial::Serial::readline(self)
    }
    fn is_open(&self) -> bool {
        super::serial::Serial::is_open(self)
    }
    fn close(&self) {
        super::serial::Serial::close(self)
    }
    fn set_dtr(&self, value: bool) -> Result<(), PyErr> {
        super::serial::Serial::set_dtr(self, value)
    }
}

/// `threading.Thread(target=..., name=..., daemon=True)`: made, then started and joined.
pub trait PyThread: Send + Sync {
    /// `start()`
    fn start(&self) -> Result<(), RuntimeError>;
    /// `join()`
    fn join(&self) -> Result<(), RuntimeError>;
}

/// The target a [`PyThread`] runs.
pub type Target = Box<dyn FnOnce() + Send>;

/// `wiringpi`'s `OUTPUT`, the one mode `_reset_pi` sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinMode {
    Output,
}

/// `wiringpi`'s `HIGH` and `LOW`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    High,
    Low,
}

/// What `_reset_pi` calls of `wiringpi`.
pub trait WiringPi {
    /// `wiringpi.wiringPiSetupGpio()`
    fn wiring_pi_setup_gpio(&self);
    /// `wiringpi.pinMode(pin, mode)`
    fn pin_mode(&self, pin: i64, mode: PinMode);
    /// `wiringpi.digitalWrite(pin, value)`
    fn digital_write(&self, pin: i64, value: Level);
}

/// The module-level calls of `serial_adapter.py`.
pub trait Env: Send + Sync + 'static {
    /// `Serial(port=..., baudrate=..., timeout=...)` (`:169-171`)
    fn serial(&self, port: &str, baudrate: i64, timeout: i64)
    -> Result<Arc<dyn SerialPort>, PyErr>;
    /// `Thread(target=..., name=..., daemon=True)` (`:109-111`, `:223-226`)
    fn thread(&self, target: Target, name: &'static str) -> Box<dyn PyThread>;
    /// `sleep(seconds)`
    fn sleep(&self, seconds: f64);
    /// `time()`
    fn time(&self) -> f64;
    /// `glob.glob(pattern)`
    fn glob(&self, pattern: &str) -> Vec<String>;
    /// `os.path.realpath(path)`
    fn realpath(&self, path: &str) -> String;
    /// `os.readlink(path)`
    fn readlink(&self, path: &str) -> Result<String, PyErr>;
    /// `Path(path).resolve()`
    fn resolve(&self, path: &Path) -> PathBuf;
    /// `get_usb_printers()` (`util.py:252-286`)
    fn get_usb_printers(&self) -> Result<Vec<PrinterDevice>, PyErr>;
    /// `util.find_spec('wiringpi')`, then `import wiringpi`: `None` when it is missing.
    fn wiringpi(&self) -> Option<Box<dyn WiringPi>>;
}

/// The real calls.
pub struct Real;

/// A started [`Thread`] with its target.
struct RealThread {
    thread: Thread,
    target: Mutex<Option<Target>>,
}

impl PyThread for RealThread {
    fn start(&self) -> Result<(), RuntimeError> {
        let target = self.target.lock().unwrap().take();
        self.thread.start(move || {
            if let Some(target) = target {
                target();
            }
        })
    }

    fn join(&self) -> Result<(), RuntimeError> {
        self.thread.join(None)
    }
}

/// `os.path.abspath(path)`: `path` joined to the current directory and normalised.
fn abspath(path: &Path) -> PathBuf {
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    let mut out = PathBuf::new();
    for part in joined.components() {
        match part {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

impl Env for Real {
    #[cfg(target_os = "linux")]
    fn serial(
        &self,
        port: &str,
        baudrate: i64,
        timeout: i64,
    ) -> Result<Arc<dyn SerialPort>, PyErr> {
        Ok(Arc::new(super::serial::Serial::new(
            port,
            baudrate,
            timeout as f64,
        )?))
    }

    /// `serial.py:59` reads `termios.IUCLC`, which is not on macOS (`serial.rs`).
    #[cfg(not(target_os = "linux"))]
    fn serial(&self, _: &str, _: i64, _: i64) -> Result<Arc<dyn SerialPort>, PyErr> {
        Err(PyErr::AttributeError(
            "module 'termios' has no attribute 'IUCLC'".to_owned(),
        ))
    }

    fn thread(&self, target: Target, _name: &'static str) -> Box<dyn PyThread> {
        Box::new(RealThread {
            thread: Thread::new(true),
            target: Mutex::new(Some(target)),
        })
    }

    fn sleep(&self, seconds: f64) {
        time_sleep(seconds);
    }

    fn time(&self) -> f64 {
        super::util::time()
    }

    /// `glob.glob("<dir>/<prefix>*")`: the names in `dir` that start with `prefix`, not hidden,
    /// in `os.scandir`'s order; `[]` when `dir` cannot be listed.
    fn glob(&self, pattern: &str) -> Vec<String> {
        let path = Path::new(pattern);
        let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
            return vec![];
        };
        let name = name.to_string_lossy();
        let prefix = name.trim_end_matches('*');
        let Ok(entries) = std::fs::read_dir(dir) else {
            return vec![];
        };
        entries
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|entry| !entry.starts_with('.') && entry.starts_with(prefix))
            .map(|entry| dir.join(entry).to_string_lossy().into_owned())
            .collect()
    }

    fn realpath(&self, path: &str) -> String {
        std::fs::canonicalize(path)
            .unwrap_or_else(|_| abspath(Path::new(path)))
            .to_string_lossy()
            .into_owned()
    }

    fn readlink(&self, path: &str) -> Result<String, PyErr> {
        std::fs::read_link(path)
            .map(|link| link.to_string_lossy().into_owned())
            .map_err(|error| PyErr::Other("OSError", error.to_string()))
    }

    fn resolve(&self, path: &Path) -> PathBuf {
        std::fs::canonicalize(path).unwrap_or_else(|_| abspath(path))
    }

    fn get_usb_printers(&self) -> Result<Vec<PrinterDevice>, PyErr> {
        super::util::get_usb_printers()
    }

    fn wiringpi(&self) -> Option<Box<dyn WiringPi>> {
        None
    }
}

/// What the read thread hands each line to: `ThreadedSerialParser.decide`.
pub trait Decide: Send + Sync {
    /// `decide(line)`
    fn decide(&self, line: &str);
}

impl Decide for super::serial_parser::ThreadedSerialParser {
    fn decide(&self, line: &str) {
        self.parser.decide(line);
    }
}

/// `PortAdapter` (`:44-48`): Use the Port class, but allow to pass a Serial instance with it
pub struct PortAdapter {
    pub port: Shared<Port>,
    pub serial: Mutex<Option<Arc<dyn SerialPort>>>,
}

impl PortAdapter {
    /// `__init__(port)` (`:46-48`)
    pub fn new(port: Shared<Port>) -> PortAdapter {
        PortAdapter {
            port,
            serial: Mutex::new(None),
        }
    }

    fn serial(&self) -> Option<Arc<dyn SerialPort>> {
        self.serial.lock().unwrap().clone()
    }
}

/// `^/sys/devices/platform/soc/[^.]*\.serial/tty/ttyAMA\d+$` (`:69-70`)
static PATH_REGEXP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^/sys/devices/platform/soc/[^.]*\.serial/tty/ttyAMA\d+$")
        .expect("the pattern compiles")
});

/// `SerialAdapter` (`:51-427`)
pub struct SerialAdapter {
    env: Arc<dyn Env>,
    pub data: Shared<SerialAdapterData>,
    pub configured_port: String,
    pub baudrate: i64,
    pub timeout: i64,
    write_lock: RLock,
    serial: Mutex<Option<Arc<dyn SerialPort>>>,
    pub serial_parser: Arc<dyn Decide>,
    pub failed_signal: Signal<()>,
    pub renewed_signal: Signal<()>,
    running: AtomicBool,
    work_around_power_panic: Event,
    serial_condition: Condition,
    read_thread: Mutex<Option<Box<dyn PyThread>>>,
}

impl SerialAdapter {
    /// `is_rpi_port(port_path)` (`:59-78`): Figure out, whether we're running through the Einsy
    /// RPi port
    pub fn is_rpi_port(env: &dyn Env, port_path: &str) -> bool {
        let attempt = || -> Result<bool, PyErr> {
            let port_name = Path::new(port_path)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            if !port_name.starts_with("ttyAMA") {
                return Ok(false);
            }
            let sys_path = PathBuf::from(format!("/sys/class/tty/{port_name}"));
            let link_path = env.readlink(&sys_path.to_string_lossy())?;
            let parent = sys_path.parent().unwrap_or(Path::new("/"));
            let device_path = env.resolve(&parent.join(link_path));
            let matched = re_match(&PATH_REGEXP, &device_path.to_string_lossy()).is_some();
            Ok(matched)
        };
        match attempt() {
            Ok(rpi) => rpi,
            Err(_) => {
                // log.exception("Exception when checking if we're connected through "
                //               "the Einsy pins. Assuming we're not.")
                false
            }
        }
    }

    /// `__init__(serial_parser, model, configured_port="auto", baudrate=115200, timeout=2,
    /// reset_disabling=True)` (`:80-112`)
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        env: Arc<dyn Env>,
        serial_parser: Arc<dyn Decide>,
        model: &Shared<Model>,
        serial_condition: Condition,
        configured_port: &str,
        baudrate: i64,
        timeout: i64,
        reset_disabling: bool,
    ) -> Result<Arc<SerialAdapter>, RuntimeError> {
        let data = Arc::new(Mutex::new(SerialAdapterData {
            using_port: None,
            reset_disabling,
            ..SerialAdapterData::default()
        }));
        model.lock().unwrap().serial_adapter = Some(data.clone());

        let work_around_power_panic = Event::new();
        work_around_power_panic.set();

        let adapter = Arc::new(SerialAdapter {
            env: env.clone(),
            data,
            configured_port: configured_port.to_owned(),
            baudrate,
            timeout,
            write_lock: RLock::new(),
            serial: Mutex::new(None),
            serial_parser,
            failed_signal: Signal::new(),
            renewed_signal: Signal::new(),
            running: AtomicBool::new(true),
            work_around_power_panic,
            serial_condition,
            read_thread: Mutex::new(None),
        });

        let reader = adapter.clone();
        let read_thread = env.thread(
            Box::new(move || {
                let _ = reader.read_continually();
            }),
            "serial_read_thread",
        );
        read_thread.start()?;
        *adapter.read_thread.lock().unwrap() = Some(read_thread);
        Ok(adapter)
    }

    /// `is_open(serial)` (`:114-117`): Returns bool indicating whether there's a serial
    /// connection
    pub fn is_open(serial: Option<&Arc<dyn SerialPort>>) -> bool {
        serial.is_some_and(|serial| serial.is_open())
    }

    /// `self.serial`
    pub fn serial(&self) -> Option<Arc<dyn SerialPort>> {
        self.serial.lock().unwrap().clone()
    }

    /// `self.serial = serial`
    pub fn set_serial(&self, serial: Option<Arc<dyn SerialPort>>) {
        *self.serial.lock().unwrap() = serial;
    }

    /// `self.running`
    pub fn running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    /// `self.running = value`
    pub fn set_running(&self, value: bool) {
        self.running.store(value, Ordering::SeqCst);
    }

    /// `_get_info(port_adapter)` (`:119-156`): Gets info about the supplied port; returns
    /// whether it figured something out or not
    pub fn get_info(env: &dyn Env, port_adapter: &PortAdapter) -> Result<(), PyErr> {
        let serial = port_adapter.serial();
        let port = &port_adapter.port;

        let Some(serial) = serial else {
            return Err(serial_exception(
                "Tried getting info without a serial port (mostly for mypy to stop crying)",
            ));
        };

        let (mut name, mut version, mut error_text): (
            Option<String>,
            Option<String>,
            Option<&str>,
        ) = (None, None, None);
        serial.write(b"PRUSA Fir\nM862.2 Q\n")?;
        let timeout_at = env.time() + 5.0;
        loop {
            let raw_line = serial.readline()?;
            if raw_line.is_empty() || !(env.time() < timeout_at) {
                break;
            }
            let line = decode_line(&raw_line);
            // log.debug("Printer detection for '%s' returned: %s", port.path, line)
            if let Some(found) = re_match(&PRINTER_TYPE_REGEX, &line) {
                let code = found
                    .name("code")
                    .and_then(|code| code.as_str().parse::<i64>().ok());
                match PRINTER_TYPES.iter().find(|(known, _)| Some(*known) == code) {
                    Some((_, printer_type)) => {
                        name = Some(format!("Prusa {}", printer_type.name()));
                    }
                    None => error_text = Some("The printer is not supported"),
                }
            } else if let Some(found) = re_match(&FW_REGEX, &line) {
                version = found.name("version").map(|v| v.as_str().to_owned());
            } else if re_match(&BUSY_REGEX, &line).is_some() {
                error_text = Some("The printer is busy");
            } else if re_match(&ATTENTION_REGEX, &line).is_some() {
                error_text = Some("The printer wants user attention");
            }

            if let (Some(name), Some(version)) = (&name, &version) {
                let mut port = port.lock().unwrap();
                port.usable = true;
                port.description = format!("{name} - FW: {version}");
                return Ok(());
            }
            if let Some(error_text) = error_text {
                port.lock().unwrap().description = error_text.to_owned();
                return Ok(());
            }
        }
        port.lock().unwrap().description = "A printer did not answer in time".to_owned();
        Ok(())
    }

    /// `_detect(port_adapter)` (`:158-186`): Detects the usability of given port. Split into two
    /// for pylint, this one is responsible for opening serial
    pub fn detect(env: &dyn Env, port_adapter: &PortAdapter) -> Result<(), PyErr> {
        let port = &port_adapter.port;
        let mut serial: Option<Arc<dyn SerialPort>> = None;
        let attempt = (|| -> Result<(), PyErr> {
            if !SerialAdapter::is_open(serial.as_ref()) {
                let (path, baudrate, timeout, is_rpi_port) = {
                    let port = port.lock().unwrap();
                    (
                        port.path.clone(),
                        port.baudrate,
                        port.timeout,
                        port.is_rpi_port,
                    )
                };
                let opened = env.serial(&path, baudrate, timeout)?;
                serial = Some(opened.clone());
                *port_adapter.serial.lock().unwrap() = Some(opened);
                if !is_rpi_port {
                    port.lock().unwrap().description = "Waiting for printer to boot".to_owned();
                    env.sleep(8.0);
                }
            }

            SerialAdapter::get_info(env, port_adapter)
        })();

        match attempt {
            Ok(()) => {}
            // except (SerialException, FileNotFoundError, OSError)
            Err(error) if is_serial_or_os_error(&error) => {
                port.lock().unwrap().description = format!(
                    "Failed to open. Is a printer connected to this port? Error: {}",
                    error.message()
                );
                if SerialAdapter::is_open(serial.as_ref()) {
                    if let Some(serial) = &serial {
                        serial.close();
                    }
                }
            }
            Err(error) => return Err(error),
        }
        port.lock().unwrap().checked = true;
        // log.debug("Port: '%s' description: '%s'", port.path, port.description)
        Ok(())
    }

    /// `_reopen()` (`:188-247`): Re-open the configured serial port. Do a full re-scan if auto
    /// is configured
    pub fn reopen(&self) -> Result<bool, PyErr> {
        {
            let mut data = self.data.lock().unwrap();
            data.using_port = None;
            data.ports = vec![];
        }
        let mut port_adapters: Vec<Arc<PortAdapter>> = vec![];
        let mut threads: Vec<Box<dyn PyThread>> = vec![];
        let _write_lock = self.write_lock.lock();
        self.close();

        let paths = if self.configured_port == "auto" {
            let mut paths = self.env.glob("/dev/ttyAMA*");
            paths.extend(self.env.glob("/dev/ttyACM*"));
            paths.extend(self.env.glob("/dev/ttyUSB*"));
            paths
        } else {
            // Follow symlinks to the real device file
            let device_path = self.env.realpath(&self.configured_port);
            vec![device_path]
        };

        // Pair the usb printer paths with their serial numbers
        let usb_printers: Vec<(String, String)> = self
            .env
            .get_usb_printers()?
            .into_iter()
            .map(|printer| (printer.path, printer.serial_number))
            .collect();

        for path in paths {
            let mut port = Port {
                path: path.clone(),
                baudrate: 115200,
                timeout: 2,
                is_rpi_port: SerialAdapter::is_rpi_port(self.env.as_ref(), &path),
                ..Port::default()
            };
            // a dict: the last pair of a path wins
            if let Some((_, sn)) = usb_printers.iter().rev().find(|(known, _)| *known == path) {
                port.sn = Some(sn.clone());
            }
            let port = Arc::new(Mutex::new(port));
            let port_adapter = Arc::new(PortAdapter::new(port.clone()));
            self.data.lock().unwrap().ports.push(port);
            port_adapters.push(port_adapter.clone());
            let env = self.env.clone();
            let thread = self.env.thread(
                Box::new(move || {
                    let _ = SerialAdapter::detect(env.as_ref(), &port_adapter);
                }),
                "port_detector",
            );
            thread
                .start()
                .map_err(|error| PyErr::Other("RuntimeError", error.0.to_owned()))?;
            threads.push(thread);
        }

        for thread in &threads {
            thread
                .join()
                .map_err(|error| PyErr::Other("RuntimeError", error.0.to_owned()))?;
        }

        let mut found = false;
        for port_adapter in &port_adapters {
            let usable = port_adapter.port.lock().unwrap().usable;
            if usable && !found {
                found = true;
                port_adapter.port.lock().unwrap().selected = true;
                self.data.lock().unwrap().using_port = Some(port_adapter.port.clone());
                self.set_serial(port_adapter.serial());
                // log.info("Using the serial port %s", self.data.using_port.path)
            } else if SerialAdapter::is_open(port_adapter.serial().as_ref()) {
                // The above if guarantees there's not a None
                // in port.serial. Mypy is being dramatic again
                if let Some(serial) = port_adapter.serial() {
                    serial.close();
                }
                // log.debug("Other port - %s", port)
            }
        }
        Ok(found)
    }

    /// `close()` (`:249-255`): Close the serial. If the read thread is running, it should renew
    /// the connection.
    pub fn close(&self) {
        let _write_lock = self.write_lock.lock();
        let serial = self.serial();
        if SerialAdapter::is_open(serial.as_ref()) {
            if let Some(serial) = serial {
                serial.close();
            }
        }
    }

    /// `SERIAL.state = state`
    fn set_condition(&self, state: CondState) -> Result<(), PyErr> {
        self.serial_condition
            .set_state(state)
            .map_err(condition_error)
    }

    /// `_renew_serial_connection(starting=False)` (`:257-295`): Informs the rest of the app about
    /// failed serial connection, After which it keeps trying to re-open the serial port. If it
    /// succeeds, generates a signal to inform the rest of the app
    pub fn renew_serial_connection(&self, starting: bool) -> Result<(), PyErr> {
        self.renew_serial_connection_with(starting, &|| self.reopen())
    }

    /// [`Self::renew_serial_connection`] with its `_reopen`: PrusaLink's tests patch it.
    pub fn renew_serial_connection_with(
        &self,
        mut starting: bool,
        reopen: &dyn Fn() -> Result<bool, PyErr>,
    ) -> Result<(), PyErr> {
        // Wait for power panic timeout
        if !self.work_around_power_panic.is_set() {
            self.failed_signal.send(&());
            self.set_condition(CondState::Nok)?;
        }

        while self.running() {
            if self.work_around_power_panic.wait(Some(QUIT_INTERVAL)) {
                break;
            }
        }

        if SerialAdapter::is_open(self.serial().as_ref()) {
            return Err(PyErr::Other(
                "RuntimeError",
                "Don't reconnect what is not disconnected".to_owned(),
            ));
        }

        while self.running() {
            if starting {
                starting = false;
            } else {
                self.failed_signal.send(&());
                self.set_condition(CondState::Nok)?;
            }

            if !reopen()? {
                self.set_condition(CondState::Nok)?;
                // log.warning("Error when connecting to serial according to "
                //             "user config:  %s", self.configured_port)
                self.env.sleep(SERIAL_REOPEN_TIMEOUT as f64);
            } else {
                break;
            }
        }

        if self.running() && !self.serial_condition.is_ok() {
            self.set_condition(CondState::Ok)?;
            self.data.lock().unwrap().resets_enabled = None;
            self.renewed_signal.send(&());
        }
        Ok(())
    }

    /// `_read_continually()` (`:297-328`): Ran in a thread, reads stuff over an over
    pub fn read_continually(&self) -> Result<(), PyErr> {
        self.read_continually_with(&|starting| self.renew_serial_connection(starting))
    }

    /// [`Self::read_continually`] with its `_renew_serial_connection`: PrusaLink's tests patch
    /// it.
    pub fn read_continually_with(
        &self,
        renew: &dyn Fn(bool) -> Result<(), PyErr>,
    ) -> Result<(), PyErr> {
        renew(true)?;

        while self.running() {
            // raw_line = "[No data] - This is a fallback value, so stuff doesn't break"
            let attempt = (|| -> Result<String, PyErr> {
                if !self.work_around_power_panic.is_set() {
                    return Err(serial_exception(
                        "Need to re-connect serial after power panic",
                    ));
                }
                let Some(serial) = self.serial() else {
                    return Err(PyErr::AttributeError(
                        "'NoneType' object has no attribute 'readline'".to_owned(),
                    ));
                };
                let raw_line = serial.readline()?;
                Ok(decode_line(&raw_line))
            })();
            match attempt {
                Err(error) if is_serial_or_os_error(&error) => {
                    // log.exception("Failed when reading from the printer. "
                    //               "Trying to re-open")
                    self.close();
                    renew(false)?;
                }
                Err(error) => return Err(error),
                Ok(line) => {
                    // with self.write_read_lock:
                    // Why would I not want to write and handle reads
                    // at the same time? IDK, but if something weird starts
                    // happening, i'll re-enable this
                    if line.is_empty() {
                        // log.debug("Printer has most likely sent something, "
                        //           "which is not human readable")
                    } else {
                        // log.debug("Recv: %s", line)
                    }
                    self.serial_parser.decide(&line);
                }
            }
        }
        Ok(())
    }

    /// `write(message)` (`:330-357`): Writes a message to serial, if it for some reason fails,
    /// calls _renew_serial_connection. Raises SerialException when the communication fails
    pub fn write(&self, message: &[u8]) -> Result<(), PyErr> {
        let mut sent = false;

        let _write_lock = self.write_lock.lock();
        let serial = self.serial();
        let Some(serial) = serial.filter(|serial| serial.is_open()) else {
            // log.warning("No serial to send '%s' to", message)
            return Ok(());
        };
        while !sent && self.running() {
            // Mypy does not work with functions that check for None
            if let Err(error) = serial.write(message) {
                if is_os_error(&error) {
                    // log.error("Serial error when sending '%s' to the printer", message)
                    self.close();
                    return Err(serial_exception("Serial error when sending"));
                }
                return Err(error);
            }
            sent = true;
            // log.debug("Send: %s", message)
        }
        Ok(())
    }

    /// `disable_dtr_resets()` (`:359-365`): Disables DTR resets - should be used by a command
    /// handler
    pub fn disable_dtr_resets(&self) -> Result<(), PyErr> {
        {
            let data = self.data.lock().unwrap();
            if !data.reset_disabling {
                return Ok(());
            }
            if data.resets_enabled == Some(false) {
                return Ok(());
            }
        }
        self.write(b"\n;C32u2_RMD\n")
    }

    /// `enable_dtr_resets()` (`:367-373`): Enables DTR resets - should be used by a command
    /// handler
    pub fn enable_dtr_resets(&self) -> Result<(), PyErr> {
        {
            let data = self.data.lock().unwrap();
            if !data.reset_disabling {
                return Ok(());
            }
            if data.resets_enabled == Some(true) {
                return Ok(());
            }
        }
        self.write(b"\n;C32u2_RME\n")
    }

    /// `_reset_pi()` (`:375-391`): Resets the connected raspberry pi
    pub fn reset_pi(&self) {
        let Some(wiringpi) = self.env.wiringpi() else {
            // log.warning("WiringPi missing, cannot reset using pins")
            return;
        };

        wiringpi.wiring_pi_setup_gpio();
        wiringpi.pin_mode(RESET_PIN, PinMode::Output);
        wiringpi.digital_write(RESET_PIN, Level::High);
        wiringpi.digital_write(RESET_PIN, Level::Low);
        self.env.sleep(0.1);
        wiringpi.digital_write(RESET_PIN, Level::Low);
    }

    /// `_blip_dtr()` (`:393-399`): Pulses the DTR to reset the connected device. Works only over
    /// USB
    pub fn blip_dtr(&self) -> Result<(), PyErr> {
        let _write_lock = self.write_lock.lock();
        let Some(serial) = self.serial() else {
            return Err(PyErr::AttributeError(
                "'NoneType' object has no attribute 'dtr'".to_owned(),
            ));
        };
        serial.set_dtr(false)?;
        serial.set_dtr(true)?;
        self.env.sleep(PRINTER_BOOT_WAIT as f64);
        Ok(())
    }

    /// `reset_client()` (`:401-410`): Resets the connected device, over USB or using the reset
    /// pin
    pub fn reset_client(&self) -> Result<(), PyErr> {
        if !SerialAdapter::is_open(self.serial().as_ref()) {
            // log.warning("No serial connected, will not reset anything.")
            return Ok(());
        }

        let is_rpi_port = {
            let data = self.data.lock().unwrap();
            let Some(using_port) = &data.using_port else {
                return Err(PyErr::AttributeError(
                    "'NoneType' object has no attribute 'is_rpi_port'".to_owned(),
                ));
            };
            using_port.lock().unwrap().is_rpi_port
        };
        if is_rpi_port {
            self.reset_pi();
            Ok(())
        } else {
            self.blip_dtr()
        }
    }

    /// `stop()` (`:412-415`): Stops the component
    pub fn stop(&self) {
        self.set_running(false);
        self.close();
    }

    /// `wait_stopped()` (`:417-419`): Waits for the serial to be stopped
    pub fn wait_stopped(&self) -> Result<(), RuntimeError> {
        match self.read_thread.lock().unwrap().as_ref() {
            Some(thread) => thread.join(),
            None => Err(RuntimeError("cannot join thread before it is started")),
        }
    }

    /// `power_panic_observed()` (`:421-423`): Called when a power panic is observed
    pub fn power_panic_observed(&self) {
        self.work_around_power_panic.clear();
    }

    /// `power_panic_unblock()` (`:425-427`): Re-sets the power panic flag that holds the serial
    /// disconnected
    pub fn power_panic_unblock(&self) {
        self.work_around_power_panic.set();
    }

    /// `self._work_around_power_panic.is_set()`
    pub fn power_panic_unblocked(&self) -> bool {
        self.work_around_power_panic.is_set()
    }
}

/// `except OSError`: `OSError` and its subclasses (CPython 3.13).
fn is_os_error(error: &PyErr) -> bool {
    matches!(
        error.class_name(),
        "OSError"
            | "FileNotFoundError"
            | "PermissionError"
            | "IsADirectoryError"
            | "NotADirectoryError"
            | "BlockingIOError"
            | "InterruptedError"
            | "ConnectionError"
            | "BrokenPipeError"
            | "ConnectionResetError"
            | "ConnectionAbortedError"
            | "ConnectionRefusedError"
            | "FileExistsError"
            | "ChildProcessError"
            | "ProcessLookupError"
            | "TimeoutError"
    )
}

/// `except (SerialException, OSError)`
fn is_serial_or_os_error(error: &PyErr) -> bool {
    error.class_name() == "SerialException" || is_os_error(error)
}

/// What the serial queue uses of the adapter (`serial_queue.rs`, difference 1).
impl super::serial_queue::SerialAdapter for SerialAdapter {
    fn write(&self, data: &[u8]) -> Result<(), PyErr> {
        SerialAdapter::write(self, data)
    }

    fn close(&self) {
        SerialAdapter::close(self)
    }
}

#[cfg(test)]
mod tests;
