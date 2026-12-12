//! Port of the parts of OctoPrint 2.0.2 (38fd876) `src/octoprint/printer/standard.py` that drive
//! `plugins/serial_connector/serial_comm.py` (`comm.rs`), and of the constants and exceptions of `printer/__init__.py` it uses.
//!
//! Original: Copyright (C) 2014 The OctoPrint Project, AGPL-3.0
//! (`__author__ = "Gina Häußge <osd@foosel.net>"`).
//!
//! # Ported (source line per item)
//!
//! 2.0.2 `printer/standard.py`: `Printer.__init__` (:85) as far as the ported parts need it (the fields
//! below), `connect` (:447), `disconnect` (:504), `commands` (:549), `script` (:565), `jog` (:646),
//! `home` (:680), `extrude` (:702), `change_tool` (:715), `set_temperature` (:728),
//! `_convert_rate_value` (:783), `feed_rate` (:797), `flow_rate` (:809), `set_job` (:826),
//! `start_print` (:908), `pause_print` (:937), `resume_print` (:953), `cancel_print` (:966), the state
//! getters `get_state_string` (:976), `get_state_id` (:985), `get_error` (:990), `is_closed_or_error`
//! ... `is_ready` (:1028-1057), `get_sd_files` (:1101), `add_sd_file` (:1119), `delete_sd_file`
//! (:1196), `refresh_sd_files` (:1207), the listener methods `on_printer_state_changed` (:1219),
//! `on_printer_job_changed` (:1317), `on_printer_job_started` ... `on_printer_job_cancelled`
//! (:1359-1583), `on_printer_position_changed` (:1584), `on_printer_files_upload_start` /
//! `_done` (:1642, :1663), `_set_state` (:1729), `_set_job_data` (:1884, the `_selected_job` part),
//! `_update_job_user` (:1947), `_payload_for_print_job_event` (:2000), `error_info` (:246),
//! `firmware_info` (:237).
//!
//! 2.0.2 `plugins/serial_connector/connector.py` (`ConnectedSerialPrinter`, merged into this
//! `Printer`, see below): `connect` (:128), `commands` (:196), `script` (:209), `jog` (:239), `home`
//! (:257), `extrude` (:265), `change_tool` (:285), `set_temperature` (:292), `feed_rate` (:326),
//! `flow_rate` (:332), `set_job` (:338), `supports_job` (:368), `job_progress` (:383), `get_state_string`
//! (:473), `get_error` (:497), `is_ready` (:503), `printer_files_mounted` (:528),
//! `get_printer_files` (:536), `upload_printer_file` (:570), `delete_printer_file` (:605),
//! `mount_printer_files` (:615), `unmount_printer_files` (:624), and the `MachineComPrintCallback`
//! methods `on_comm_position_update` (:686) ... `on_comm_firmware_info` (:818).
//!
//! 2.0.2 `printer/__init__.py`: the deprecated `select_file` (:887), `unselect_file` (:927),
//! `get_current_connection` (:982), `is_sd_ready` (:1006), `init_sd_card` (:1014) and
//! `release_sd_card` (:1022); `valid_axes` (:107), `valid_tool_regex` (:110), `valid_heater_regex`
//! (:113), `UnknownScript` (:1162), `InvalidFileLocation` (:1167), `InvalidFileType` (:1171).
//! `printer/connection.py`: `ConnectedPrinterState` (:40-56) and `PRINTING_STATES` (:78-85).
//!
//! # Not ported, and why
//!
//! * The split into `Printer` and a `ConnectedPrinter` (2.0.2 `printer/connection.py:224`
//!   `class ConnectedPrinter(ConnectedPrinterMixin, metaclass=ConnectedPrinterRegistration):`), held as
//!   `self._connection: ConnectedPrinter = None` (`printer/standard.py:157`) and called through, e.g.
//!   `self._connection.connect()` (:494). In 2.0.2 the only `ConnectedPrinter` is the serial one,
//!   `class ConnectedSerialPrinter(ConnectedPrinter, PrinterFilesMixin):`
//!   (`plugins/serial_connector/connector.py:37`); Maker Connect has no other connector. So its methods
//!   are ported into this `Printer` (each cites its `connector.py` line), and no trait, registry or
//!   second layer is added: that changes no byte on the wire. Port the layer when a second connector
//!   exists.
//! * Callbacks left out (UI only, they only feed `StateMonitor`, the log and message buffers or the
//!   temperature history that the web page shows), 2.0.2 `serial_connector/connector.py`:
//!   `on_comm_log` (:663), `on_comm_temperature_update` (:666), `on_comm_message` (:716, a `pass`
//!   in 2.0.2), `on_comm_sd_state_change` (:725). `on_comm_progress` (:720) reaches the top edge and
//!   then `trigger_progress_update` of the ported part of `StateMonitor` (below).
//!   They only reach the port's top edge (`Printer::set_top_edge`, ours, `port.rs`); the other
//!   callbacks that are ported reach it as well, before `Printer`'s own handling.
//! * `StateMonitor` (2.0.2 `printer/standard.py:2051`) is ported only in its progress part,
//!   `ProgressMonitor` (its doc says which methods and lines), with `_update_progress_data`
//!   (:1760), `_update_progress_data_callback` (:1778), `_create_estimator` (:223) and
//!   `printer/estimation.py` (`estimation.rs`). The `_lastProgressReport` and progress plugin part
//!   of the callback (:1836-1843) is not.
//! * Not wire (2.0.2 `printer/standard.py` unless said): the rest of `StateMonitor` (incl.
//!   `set_current_t` :2178), `DataHistory` (:2228), `_update_health_data_callback` (:1853, OctoPrint 1.11.8's
//!   `_updateResendDataCallback`), `_add_temperature_data` (:1870), `_set_offsets` (:1726),
//!   `_add_log` (:1752), `_add_message` (:1756), `_get_state_flags` (:1985),
//!   `_send_initial_state_update` (:1962), the callback registry (`register_callback` :290,
//!   `unregister_callback` :297, `send_initial_callback` :304, `_send_add_*_callbacks` and `_send_current_data_callbacks` :308-359,
//!   `_get_additional_plugin_data` :360), `get_current_data` (:996), `get_current_job` (:999),
//!   `get_current_temperatures` (:1003), `get_temperature_history` (:1025), `get_markings` (:905),
//!   the `_on_event_*` handlers (:389-420: they only refresh the job data for the web page and add
//!   chart markings), `_report_print_progress_to_plugins` (:422), `log_lines` (:1058), the
//!   analysis queue calls of `on_printer_state_changed`, `get_file_position` (:891), `get_transport`
//!   (`printer/__init__.py:946`, deprecated), `job_on_hold` (:533), `set_job_on_hold` (:538),
//!   `fake_ack` (`printer/__init__.py:938`, deprecated), `set_temperature_offset` (:748, decided:
//!   not ported).
//! * `_set_job_data` (:1884): only what sets `self._selected_job` (the display name, estimates,
//!   filament and date go to `StateMonitor` only). No print statistics (`averagePrintTime`) are
//!   kept; for the analysis estimate see difference 10.
//!
//! # Ours (each also listed in the section J report)
//!
//! 1. Arguments Python takes dynamically are `serde_json::Value` where the Python code does
//!    `isinstance` checks (`jog`, `home`, `extrude`, `set_temperature`, the rates, `commands`), so each
//!    check and its `ValueError` is the Python one; `bool` is an `int` there, as in Python. A Python
//!    exception that a caller catches (`ValueError`, `UnknownScript`, `InvalidFileType`,
//!    `InvalidFileLocation`, `OSError`) is `Err(PrinterError)`; any other exception is a panic
//!    (comm.rs, difference 3).
//! 2. `tags=None` / `kwargs.get("tags", set())` is `tags: Option<BTreeSet<String>>`, `None` meaning
//!    no tags.
//! 3. The file manager is the trait `FileManager`, with `LocalFileManager`: the job's file is a local path
//!    (`docs/archive/plans/agent-engine.md`, "Not wire"), so `path_on_disk` and `path_in_storage` are the path itself,
//!    `split_path` splits at the last `/`, there is no recovery data and `log_print` does nothing.
//! 4. `Printer` is created with `Printer::new(..) -> Arc<Printer>` (a `Weak` of itself lets `connect` and
//!    the finalize threads hand `Arc<Printer>` to the comm layer), and `MachineCom` gets `Arc<Printer>` as
//!    its callback object (Python: `callbackObject=self`).
//! 5. Hooks (`octoprint.printer.handle_connect`, `octoprint.printer.sdcardupload`) are called with JSON
//!    arguments and without the printer instance (comm.rs, difference 31); `sdcardupload` hooks need
//!    callables as arguments, so a registered one is `unimplemented!` (no plugin registers one).
//! 6. `Printer.__init__`'s `StateMonitor`, `DataHistory`, deques, callback list and
//!    progress plugins are not created (see above); `_selectedFile` is a `SelectedFile` struct, guarded by
//!    `_selectedFileMutex` (an `RLock`) as in Python.
//! 7. `_payload_for_print_job_event` and the events' payloads are `serde_json` objects in Python's key
//!    order; a float `time` or `progress` of `None` is `null`.
//! 8. `on_comm_file_transfer_done(.., failed)` is `on_comm_file_transfer_done_failed`; the trait
//!    method has no `failed` argument (comm.rs trait, 2.0.2 serial_comm.py:5903).
//! 9. A threaded `finalize` / `log_print` (daemon threads, standard.py:1260-1275, :1508, :1569-1582) is a
//!    `py_threading::Thread` with `daemon = true`.
//! 10. **Exception, owner 2026-11-28 (#186, "b"):** `fileData["analysis"]["estimatedPrintTime"]`
//!    (the job's `duration_estimate`, standard.py:1809-1816, :1920-1921, from OctoPrint's own G-code analysis, `filemanager/analysis.py:540`) is the slicer's estimate in the
//!    file instead: `FileManager::estimated_print_time`, read with our port of gcode-metadata
//!    (`estimated printing time (normal mode)`, `estimated_to_seconds`). Type `"analysis"`, as Python
//!    sets it (`DurationEstimate(source="analysis")`, `storage/common.py:630-634`); the estimator's arithmetic is OctoPrint's.

use super::comm::{
    MachineCom, MachineComPrintCallback, py_float_repr, py_int, py_truthy, py_try, time_monotonic,
};
use super::comm::{OSError, ValueError};
use super::estimation::PrintTimeEstimator;
use super::events::{Events, event_manager};
use super::filemanager::{FileDestinations, valid_file_type};
use super::plugin::{Hooks, plugin_manager};
use super::profile::PrinterProfileManager;
use super::py_attr::Attr;
use super::py_collections::PyDict;
use super::settings::{serial_connector_settings, settings};
use crate::ports::python::py_threading::{Event, RLock, Thread, lock, time_sleep};
use fancy_regex::Regex;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, Weak};

// ---------------------------------------------------------------------------------------------
// printer/__init__.py
// ---------------------------------------------------------------------------------------------

/// `printer/__init__.py:107 CommonPrinterMixin.valid_axes`
pub const VALID_AXES: [&str; 4] = ["x", "y", "z", "e"];

/// `printer/__init__.py:110 valid_tool_regex = re.compile(r"^(tool\d+)$")`. `re.match` anchors the start;
/// Python's `$` also matches before a final `\n`, which is `\n?\z` here.
pub static VALID_TOOL_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A(tool\d+)\n?\z").expect("valid regex"));

/// `printer/__init__.py:113 valid_heater_regex = re.compile(r"^(tool\d*|bed|chamber)$")`
pub static VALID_HEATER_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A(tool\d*|bed|chamber)\n?\z").expect("valid regex"));

/// What the ported methods raise to their caller (comm.rs, difference 3 for every other exception).
#[derive(Debug, Clone, PartialEq)]
pub enum PrinterError {
    /// `ValueError(message)`
    ValueError(String),
    /// `TypeError(message)`
    TypeError(String),
    /// `OverflowError(message)`
    OverflowError(String),
    /// `printer/__init__.py:1162 UnknownScript(name)`
    UnknownScript(String),
    /// `printer/__init__.py:1167 InvalidFileLocation`
    InvalidFileLocation(String),
    /// `printer/__init__.py:1171 InvalidFileType`
    InvalidFileType(String),
    /// `OSError(message)`
    OSError(String),
}

impl std::fmt::Display for PrinterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PrinterError::ValueError(m) => write!(f, "ValueError: {m}"),
            PrinterError::TypeError(m) => write!(f, "TypeError: {m}"),
            PrinterError::OverflowError(m) => write!(f, "OverflowError: {m}"),
            PrinterError::UnknownScript(n) => write!(f, "UnknownScript: {n}"),
            PrinterError::InvalidFileLocation(m) => write!(f, "InvalidFileLocation: {m}"),
            PrinterError::InvalidFileType(m) => write!(f, "InvalidFileType: {m}"),
            PrinterError::OSError(m) => write!(f, "OSError: {m}"),
        }
    }
}

impl From<ValueError> for PrinterError {
    fn from(e: ValueError) -> Self {
        PrinterError::ValueError(e.0.to_string())
    }
}

impl From<OSError> for PrinterError {
    fn from(e: OSError) -> Self {
        PrinterError::OSError(e.0)
    }
}

// ---------------------------------------------------------------------------------------------
// Python value helpers (`str()`, `isinstance(x, (int, float))`, `%d`)
// ---------------------------------------------------------------------------------------------

/// OURS: a Python number: `int` (a `bool` is one too) or `float`
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum PyNum {
    Int(i64),
    Float(f64),
}

impl PyNum {
    pub(crate) fn as_f64(self) -> f64 {
        match self {
            PyNum::Int(i) => i as f64,
            PyNum::Float(f) => f,
        }
    }
}

/// `isinstance(v, (int, float))`, with the value
pub(crate) fn py_number(v: &Value) -> Option<PyNum> {
    match v {
        Value::Bool(b) => Some(PyNum::Int(*b as i64)),
        Value::Number(n) => match n.as_i64() {
            Some(i) => Some(PyNum::Int(i)),
            None => Some(PyNum::Float(n.as_f64().expect("a JSON number is an f64"))),
        },
        _ => None,
    }
}

/// Python `repr(str)`
fn py_repr_str(s: &str) -> String {
    super::py_format::py_str_repr(s, false)
}

/// Python `repr(value)` of a JSON value
pub(crate) fn py_repr_value(v: &Value) -> String {
    match v {
        Value::String(s) => py_repr_str(s),
        Value::Array(a) => format!(
            "[{}]",
            a.iter().map(py_repr_value).collect::<Vec<_>>().join(", ")
        ),
        Value::Object(o) => format!(
            "{{{}}}",
            o.iter()
                .map(|(k, v)| format!("{}: {}", py_repr_str(k), py_repr_value(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        other => py_str_value(other),
    }
}

/// Python `str(value)` of a JSON value
pub(crate) fn py_str_value(v: &Value) -> String {
    match v {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(n) => match n.as_i64() {
            Some(i) => i.to_string(),
            None => match n.as_u64() {
                Some(u) => u.to_string(),
                None => py_float_repr(n.as_f64().expect("a JSON number is an f64")),
            },
        },
        Value::String(s) => s.clone(),
        other => py_repr_value(other),
    }
}

/// `"%d" % value` for an `int`/`float`/`bool`: `int(value)`
pub(crate) fn py_percent_d(n: PyNum) -> i64 {
    match n {
        PyNum::Int(i) => i,
        PyNum::Float(f) => {
            if f.is_nan() {
                panic!("ValueError: cannot convert float NaN to integer")
            }
            if f.is_infinite() || f.abs() >= 9.2e18 {
                panic!("OverflowError: cannot convert float infinity to integer")
            }
            f.trunc() as i64
        }
    }
}

/// `set | {extra}`: `kwargs.get("tags", set()) | {...}`
/// 2.0.2 `serial_connector/connector.py:67-83 STATE_LOOKUP` to `ConnectedPrinterState`
/// (`printer/connection.py:40-56`): `(name, value)`. A state it does not name is `None` in Python;
/// `None` here (no state yet, `self._state` starts `CLOSED`, standard.py:119) is `CLOSED`.
fn state_lookup(state: Option<i64>) -> (&'static str, &'static str) {
    match state.unwrap_or(MachineCom::STATE_CLOSED) {
        MachineCom::STATE_CANCELLING => ("CANCELLING", "Cancelling"),
        MachineCom::STATE_CLOSED_WITH_ERROR => ("CLOSED_WITH_ERROR", "Offline after error"),
        MachineCom::STATE_CONNECTING | MachineCom::STATE_OPEN_SERIAL => {
            ("CONNECTING", "Connecting")
        }
        MachineCom::STATE_DETECT_SERIAL => ("DETECTING", "Detecting"),
        MachineCom::STATE_ERROR => ("ERROR", "Error"),
        MachineCom::STATE_FINISHING => ("FINISHING", "Finishing"),
        MachineCom::STATE_OPERATIONAL => ("OPERATIONAL", "Operational"),
        MachineCom::STATE_PAUSED => ("PAUSED", "Paused"),
        MachineCom::STATE_PAUSING => ("PAUSING", "Pausing"),
        MachineCom::STATE_PRINTING => ("PRINTING", "Printing"),
        MachineCom::STATE_RESUMING => ("RESUMING", "Resuming"),
        MachineCom::STATE_STARTING => ("STARTING", "Starting"),
        MachineCom::STATE_TRANSFERING_FILE => ("TRANSFERRING_FILE", "Transferring file to printer"),
        _ => ("CLOSED", "Offline"),
    }
}

fn with_trigger(tags: &Option<BTreeSet<String>>, extra: &str) -> BTreeSet<String> {
    let mut t = tags.clone().unwrap_or_default();
    t.insert(extra.to_string());
    t
}

/// Python `min(a, b, ...)` of numbers (the first of equal values); a non-number is the `TypeError` of
/// the comparison
fn py_min_values(values: &[Value]) -> Value {
    let mut best = &values[0];
    for v in &values[1..] {
        let (Some(a), Some(b)) = (py_number(best), py_number(v)) else {
            panic!("TypeError: '<' not supported between instances of {v:?} and {best:?}")
        };
        if b.as_f64() < a.as_f64() {
            best = v;
        }
    }
    best.clone()
}

// ---------------------------------------------------------------------------------------------
// The file manager (OURS, see the module doc, 3)
// ---------------------------------------------------------------------------------------------

/// OURS: what `Printer` asks of `octoprint.filemanager.FileManager` (`path_on_disk`, `path_in_storage`,
/// `split_path`, the recovery data and `log_print`), see the module doc.
pub trait FileManager: Send + Sync {
    /// `FileManager.path_on_disk(destination, path)`
    fn path_on_disk(&self, destination: &str, path: &str) -> String;
    /// `FileManager.path_in_storage(destination, path)`
    fn path_in_storage(&self, destination: &str, path: &str) -> String;
    /// `FileManager.split_path(destination, path)`: `(folder, name)`
    fn split_path(&self, destination: &str, path: &str) -> (String, String);
    /// `FileManager.get_recovery_data()`
    fn get_recovery_data(&self) -> Option<Value>;
    /// `FileManager.delete_recovery_data()`
    fn delete_recovery_data(&self);
    /// `FileManager.save_recovery_data(origin, path, pos)`; `Err(())` is `NoSuchStorage`
    fn save_recovery_data(&self, origin: &str, path: &str, pos: Option<i64>) -> Result<(), ()>;
    /// `FileManager.log_print(destination, path, timestamp, print_time, success, printer_profile)`
    fn log_print(
        &self,
        destination: &str,
        path: &str,
        timestamp: f64,
        print_time: Option<f64>,
        success: bool,
        printer_profile: &str,
    );
    /// OURS (difference 10): what stands in for `FileManager.get_metadata(destination,
    /// path)["analysis"]["estimatedPrintTime"]` (2.0.2 `storage/common.py:630-634`), in seconds
    fn estimated_print_time(&self, destination: &str, path: &str) -> Option<f64>;
}

/// OURS: the file manager for a job whose file is a local path (see the module doc, 3)
pub struct LocalFileManager;

impl FileManager for LocalFileManager {
    fn path_on_disk(&self, _destination: &str, path: &str) -> String {
        path.to_string()
    }
    fn path_in_storage(&self, _destination: &str, path: &str) -> String {
        path.to_string()
    }
    fn split_path(&self, _destination: &str, path: &str) -> (String, String) {
        match path.rsplit_once('/') {
            Some((folder, name)) => (folder.to_string(), name.to_string()),
            None => (String::new(), path.to_string()),
        }
    }
    fn get_recovery_data(&self) -> Option<Value> {
        None
    }
    fn delete_recovery_data(&self) {}
    fn save_recovery_data(&self, _origin: &str, _path: &str, _pos: Option<i64>) -> Result<(), ()> {
        Ok(())
    }
    fn log_print(&self, _d: &str, _p: &str, _t: f64, _pt: Option<f64>, _s: bool, _pr: &str) {}
    /// The slicer's `estimated printing time (normal mode)` of the file (difference 10)
    fn estimated_print_time(&self, _destination: &str, path: &str) -> Option<f64> {
        use maker_connect_gcode_metadata::metadata::{estimated_to_seconds, get_metadata};
        use maker_connect_gcode_metadata::py::PyValue;
        // gcode-metadata splits paths as posixpath (at '/'); Windows takes '/' as well
        #[cfg(windows)]
        let path = &path.replace('\\', "/");
        let metadata = get_metadata(path, false, None).ok()?;
        match metadata.data.get("estimated printing time (normal mode)")? {
            PyValue::Str(time) => estimated_to_seconds(time).map(|s| s as f64),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// printer/standard.py
// ---------------------------------------------------------------------------------------------

/// `standard.py:38 ErrorInformation`
#[derive(Debug, Clone, PartialEq)]
pub struct ErrorInformation {
    pub error: String,
    pub reason: String,
    pub consequence: Option<String>,
    pub faq: Option<String>,
    pub logs: Option<Vec<String>>,
}

impl ErrorInformation {
    /// `model_dump()`, in the model's field order
    pub fn model_dump(&self) -> Value {
        json!({
            "error": self.error,
            "reason": self.reason,
            "consequence": self.consequence,
            "faq": self.faq,
            "logs": self.logs,
        })
    }
}

/// 2.0.2 `printer/job.py:7 DurationEstimate`
#[derive(Debug, Clone, PartialEq)]
pub struct DurationEstimate {
    pub estimate: f64,
    pub source: Option<String>,
}

/// 2.0.2 `printer/job.py:18 PrintJob` (and `UploadJob`, :44, as `upload`). Not ported (nothing
/// fills them here): `plate` (always 1), `date`, `filament_estimate`, `params`.
#[derive(Debug, Clone, PartialEq)]
pub struct PrintJob {
    pub storage: String,
    pub path: String,
    pub display: String,
    pub size: Option<i64>,
    pub owner: Option<String>,
    pub duration_estimate: Option<DurationEstimate>,
    pub path_on_disk: Option<String>,
    /// `isinstance(job, UploadJob)`
    pub upload: bool,
}

/// What `standard.py:1140 _updateProgressDataCallback` returns (`self._dict(completion=, filepos=,
/// printTime=, printTimeLeft=, printTimeLeftOrigin=)`)
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ProgressData {
    pub completion: Option<f64>,
    pub filepos: Option<i64>,
    pub print_time: Option<i64>,
    pub print_time_left: Option<i64>,
    pub print_time_left_origin: Option<String>,
}

/// The progress part of `standard.py:1983 StateMonitor` (`__init__` :1987-2010, `trigger_progress_update`
/// :2076, `set_progress` :2081, `_work` :2099, and the progress half of `get_current_data` :2118):
/// the `_progress_dirty` flag, `_change_event`, the `_last_update` spacing of `interval` seconds
/// measured with `time.monotonic()`, and the worker thread. The rest of `StateMonitor` (state, job data,
/// current z, offsets, resends, temperature, log and message sending, and what `_update_callback`
/// sends to the web page's callbacks) is not ported, so the other `_change_event.set()` calls
/// (`add_temperature` :2037, `add_log` :2041, `add_message` :2046, `set_current_z` :2050, `set_state`
/// :2054, `set_job_data` :2146, `set_health` :2161, `set_temp_offsets` :2167) do not wake the worker here;
/// only a progress change does.
///
/// OURS: `_update_callback(data)` is a callback the port installs (`Printer::set_update_callback`),
/// which republishes the telemetry; the worker stops when the printer is dropped (`stop`; Python's
/// daemon thread lives to the end of the process); `_on_get_progress` is a closure.
pub struct ProgressMonitor {
    /// `self._interval`
    _interval: f64,
    /// `self._on_get_progress`
    _on_get_progress: Box<dyn Fn() -> ProgressData + Send + Sync>,
    /// `self._update_callback` (OURS, see above)
    _update_callback: Attr<Option<Arc<dyn Fn() + Send + Sync>>>,
    /// `self._progress` and `self._progress_dirty`, under `self._progress_lock`
    _progress: Mutex<(Option<ProgressData>, bool)>,
    /// `self._change_event`
    _change_event: Event,
    /// `self._last_update`
    _last_update: Attr<f64>,
    /// OURS: ends the worker
    _stop: AtomicBool,
}

impl ProgressMonitor {
    /// `StateMonitor.__init__(interval=.., on_get_progress=..)` with `self._worker.start()`
    pub fn new(
        interval: f64,
        on_get_progress: Box<dyn Fn() -> ProgressData + Send + Sync>,
    ) -> Arc<ProgressMonitor> {
        let monitor = Arc::new(ProgressMonitor {
            _interval: interval,
            _on_get_progress: on_get_progress,
            _update_callback: Attr::new(None),
            _progress: Mutex::new((None, false)),
            _change_event: Event::new(),
            _last_update: Attr::new(time_monotonic()),
            _stop: AtomicBool::new(false),
        });
        let worker = monitor.clone();
        Self::spawn_worker(worker);
        monitor
    }

    fn spawn_worker(monitor: Arc<ProgressMonitor>) {
        let thread = Thread::new(true);
        thread
            .start(move || monitor._work())
            .expect("a fresh thread starts");
    }

    /// OURS: what `_update_callback` does
    pub fn set_update_callback(&self, callback: Arc<dyn Fn() + Send + Sync>) {
        self._update_callback.set(Some(callback));
    }

    /// OURS: ends the worker
    pub fn stop(&self) {
        self._stop.store(true, Ordering::SeqCst);
        self._change_event.set();
    }

    /// `self._progress` as it is now
    pub fn progress(&self) -> Option<ProgressData> {
        lock(&self._progress).0.clone()
    }

    /// `standard.py:2150 trigger_progress_update()`
    pub fn trigger_progress_update(&self) {
        let mut guard = lock(&self._progress);
        guard.1 = true;
        self._change_event.set();
        drop(guard);
    }

    /// `standard.py:2155 set_progress(progress)`
    pub fn set_progress(&self, progress: Option<ProgressData>) {
        let mut guard = lock(&self._progress);
        guard.1 = false;
        guard.0 = progress;
        self._change_event.set();
        drop(guard);
    }

    /// `standard.py:2183 _work()`
    fn _work(&self) {
        loop {
            self._change_event.wait(None);
            if self._stop.load(Ordering::SeqCst) {
                return;
            }

            let now = time_monotonic();
            let delta = now - self._last_update.get();
            let additional_wait_time = self._interval - delta;
            if additional_wait_time > 0.0 {
                time_sleep(additional_wait_time);
            }

            self.get_current_data();
            if let Some(callback) = self._update_callback.get() {
                callback();
            }
            self._last_update.set(time_monotonic());
            self._change_event.clear();
        }
    }

    /// `standard.py:2206 StateMonitor.get_current_data()`, the progress half
    fn get_current_data(&self) {
        let mut guard = lock(&self._progress);
        if guard.1 {
            guard.0 = Some((self._on_get_progress)());
            guard.1 = false;
        }
    }
}

/// Python `int(x)` of a float: truncates; `nan` and `inf` raise `ValueError`/`OverflowError`
/// (a panic, as the port treats uncaught exceptions)
fn py_int_of_float(x: f64) -> i64 {
    if !x.is_finite() {
        panic!("ValueError/OverflowError: cannot convert float {x} to integer");
    }
    x.trunc() as i64
}

/// `self._streamingFinishedCallback` / `_streamingFailedCallback`: `callback(remote, remote, FileDestinations.SDCARD)`
pub type StreamingCallback = Arc<dyn Fn(&str, &str, &str) + Send + Sync>;

/// `standard.py:46 Printer`
pub struct Printer {
    /// OURS: this printer as an `Arc` (module doc, 4)
    weak_self: Weak<Printer>,
    /// `self._fileManager`
    _file_manager: Arc<dyn FileManager>,
    /// `self._printerProfileManager`
    _printer_profile_manager: Arc<PrinterProfileManager>,
    /// `self._state`
    _state: Attr<Option<i64>>,
    /// `self._currentZ`
    _current_z: Attr<Option<f64>>,
    /// `self._printAfterSelect`
    _print_after_select: Attr<bool>,
    /// `self._posAfterSelect`
    _pos_after_select: Attr<Option<i64>>,
    /// `self._firmware_info`
    _firmware_info: Attr<Option<Value>>,
    /// 2.0.2 `self._last_connected_connector: str = "unknown"` (standard.py:158)
    _last_connected_connector: Attr<&'static str>,
    /// `self._error_info`
    _error_info: Attr<Option<ErrorInformation>>,
    /// `self._sdPrinting`
    _sd_printing: Attr<bool>,
    /// `self._sdStreaming`
    _sd_streaming: Attr<bool>,
    /// `self._streamingFinishedCallback`
    _streaming_finished_callback: Attr<Option<StreamingCallback>>,
    /// `self._streamingFailedCallback`
    _streaming_failed_callback: Attr<Option<StreamingCallback>>,
    /// 2.0.2 `self._selected_job_mutex`
    _selected_file_mutex: RLock,
    /// 2.0.2 `self._selected_job`
    _selected_file: Attr<Option<PrintJob>>,
    /// 2.0.2 `connection.py:274` `ConnectedPrinter._job` (`current_job`, :270-272)
    _connection_job: Attr<Option<PrintJob>>,
    /// `self._estimator` (:99), made by `_create_estimator` (the factory is `PrintTimeEstimator`)
    _estimator: Attr<Option<PrintTimeEstimator>>,
    /// `self._stateMonitor`, its progress part (`ProgressMonitor`)
    _state_monitor: Arc<ProgressMonitor>,
    /// `self.sd_card_upload_hooks`
    sd_card_upload_hooks: Hooks,
    /// `self._comm`
    _comm: Attr<Option<Arc<MachineCom>>>,
    /// `self._handle_connect_hooks`
    _handle_connect_hooks: Hooks,
    /// OURS (top edge): the port's own listener of the `MachineComPrintCallback` calls; this
    /// `Printer`, as comm's callback object, passes each call on to it (`port.rs`)
    _top_edge: Attr<Option<Arc<dyn MachineComPrintCallback>>>,
}

impl Drop for Printer {
    /// OURS: ends the `ProgressMonitor` worker
    fn drop(&mut self) {
        self._state_monitor.stop();
    }
}

impl Printer {
    /// `standard.py:85 __init__(file_manager: FileManager, analysis_queue: AnalysisQueue, printer_profile_manager)`; what it does with
    /// the analysis queue, the state monitor, the history and the event subscriptions is not ported
    /// (module doc). The hooks are read from the plugin manager here, as Python does.
    pub fn new(
        file_manager: Arc<dyn FileManager>,
        printer_profile_manager: Arc<PrinterProfileManager>,
    ) -> Arc<Printer> {
        Arc::new_cyclic(|weak| Printer {
            weak_self: weak.clone(),
            // self._stateMonitor = StateMonitor(interval=0.5, ..., on_get_progress=self._updateProgressDataCallback)
            _state_monitor: ProgressMonitor::new(0.5, {
                let weak = weak.clone();
                Box::new(move || {
                    weak.upgrade()
                        .map(|printer| printer._update_progress_data_callback())
                        .unwrap_or_default()
                })
            }),
            _file_manager: file_manager,
            _printer_profile_manager: printer_profile_manager,
            _state: Attr::new(None),
            _current_z: Attr::new(None),
            _print_after_select: Attr::new(false),
            _pos_after_select: Attr::new(None),
            _firmware_info: Attr::new(None),
            _last_connected_connector: Attr::new("unknown"),
            _error_info: Attr::new(None),
            _sd_printing: Attr::new(false),
            _sd_streaming: Attr::new(false),
            _streaming_finished_callback: Attr::new(None),
            _streaming_failed_callback: Attr::new(None),
            _selected_file_mutex: RLock::new(),
            _selected_file: Attr::new(None),
            _connection_job: Attr::new(None),
            _estimator: Attr::new(None),
            // hook card upload
            sd_card_upload_hooks: plugin_manager().get_hooks("octoprint.printer.sdcardupload"),
            // comm
            _comm: Attr::new(None),
            _handle_connect_hooks: plugin_manager().get_hooks("octoprint.printer.handle_connect"),
            _top_edge: Attr::new(None),
        })
    }

    /// OURS: the telemetry's last `self._stateMonitor` progress (`printTimeLeft` and the rest)
    pub fn progress_data(&self) -> Option<ProgressData> {
        self._state_monitor.progress()
    }

    /// OURS: what `StateMonitor._update_callback` is for the port (`ProgressMonitor`)
    pub fn set_update_callback(&self, callback: Arc<dyn Fn() + Send + Sync>) {
        self._state_monitor.set_update_callback(callback);
    }

    /// `standard.py:1122 _updateProgressData(completion=None, filepos=None, printTime=None,
    /// printTimeLeft=None, printTimeLeftOrigin=None)`
    pub fn _update_progress_data(
        &self,
        completion: Option<f64>,
        filepos: Option<i64>,
        print_time: Option<f64>,
        print_time_left: Option<f64>,
        print_time_left_origin: Option<String>,
    ) {
        self._state_monitor.set_progress(Some(ProgressData {
            completion: completion.map(|c| py_int_of_float(c * 100.0) as f64),
            filepos,
            print_time: print_time.map(py_int_of_float),
            print_time_left: print_time_left.map(py_int_of_float),
            print_time_left_origin,
        }));
    }

    /// 2.0.2 `standard.py:223 _create_estimator(job_type=None)`
    pub fn _create_estimator(&self, job_type: Option<&str>) {
        let selected_storage;
        let mut job_type = job_type;
        if job_type.is_none() {
            let _guard = self._selected_file_mutex.lock();
            let Some(selected_job) = self._selected_file.get() else {
                return;
            };

            selected_storage = selected_job.storage;
            job_type = Some(selected_storage.as_str());
        }

        // 2.0.2 standard.py:232-234 (233): `job_status_interval=self._connection.job_status_interval`,
        // connector.py:126 `self._plugin_settings.get_float(["timeout", "sdStatus"])`
        self._estimator.set(Some(PrintTimeEstimator::new(
            job_type,
            serial_connector_settings().get_float(&["timeout", "sdStatus"]),
        )));
    }

    /// 2.0.2 `standard.py:1778 _update_progress_data_callback()`, what `ProgressMonitor` calls
    /// (`on_get_progress`), over `serial_connector/connector.py:383 job_progress` (`None` without comm
    /// or without `self.current_job`, connector.py:391-393). Not ported: `_lastProgressReport` and
    /// `_report_print_progress_to_plugins` (module doc).
    pub fn _update_progress_data_callback(&self) -> ProgressData {
        let job_progress = match self._comm.get() {
            Some(comm) if self._connection_job.get().is_some() => Some((
                comm.get_print_progress(),
                comm.get_print_filepos(),
                comm.get_print_time(),
                comm.get_cleaned_print_time(),
                comm.get_print_time_left(),
            )),
            _ => None,
        };
        let (progress, filepos, print_time, cleaned_print_time, printer_left) =
            job_progress.unwrap_or_default();

        let mut print_time_left: Option<f64> = printer_left;
        let mut print_time_left_origin: Option<String> = None;
        if print_time_left.is_some() {
            // :1833-1835 "we have an estimate from the printer/connector, let's trust that"
            print_time_left_origin = Some("printer".to_string());
        } else if let Some(progress) = progress {
            if progress == 0.0 {
                print_time_left = None;
                print_time_left_origin = None;
            } else if progress == 1.0 {
                print_time_left = Some(0.0);
                print_time_left_origin = None;
            } else {
                let mut statistical_total_print_time: Option<f64> = None;
                let mut statistical_total_print_time_type: Option<String> = None;
                {
                    let _guard = self._selected_file_mutex.lock();
                    // 2.0.2 standard.py:1809-1816
                    if let Some(estimate) = self
                        ._selected_file
                        .get()
                        .and_then(|job| job.duration_estimate)
                    {
                        statistical_total_print_time = Some(estimate.estimate);
                        statistical_total_print_time_type = estimate.source;
                    }
                }

                // estimator = self._estimator; if it is None nothing is estimated
                let estimate = self._estimator.with_mut(|estimator| {
                    estimator.as_mut().map(|estimator| {
                        estimator.estimate(
                            Some(progress),
                            print_time,
                            cleaned_print_time,
                            statistical_total_print_time,
                            statistical_total_print_time_type.as_deref(),
                        )
                    })
                });
                // except Exception: logged, printTimeLeft stays None
                if let Some(Ok((left, origin))) = estimate {
                    print_time_left = left;
                    print_time_left_origin = origin;
                }
            }
        }

        ProgressData {
            completion: progress.map(|p| p * 100.0),
            filepos,
            print_time: print_time.map(py_int_of_float),
            print_time_left: print_time_left.map(py_int_of_float),
            print_time_left_origin,
        }
    }

    /// OURS: `self._comm`
    pub fn comm(&self) -> Option<Arc<MachineCom>> {
        self._comm.get()
    }

    /// OURS: `printer._comm = comm` (what the reference's `test_script.py` does)
    pub fn set_comm(&self, comm: Option<Arc<MachineCom>>) {
        self._comm.set(comm);
    }

    /// OURS (top edge, module doc): the listener the port's top edge installs; every
    /// `MachineComPrintCallback` call that reaches this `Printer` is passed to it as well.
    pub fn set_top_edge(&self, edge: Arc<dyn MachineComPrintCallback>) {
        self._top_edge.set(Some(edge));
    }

    /// OURS: `self._last_connected_connector`
    fn last_connector(&self) -> &'static str {
        self._last_connected_connector.get()
    }

    /// `standard.py:196 firmware_info`
    pub fn firmware_info(&self) -> Option<Value> {
        // frozendict(self._firmware_info) if self._firmware_info else None
        self._firmware_info.get().filter(py_truthy)
    }

    /// `standard.py:200 error_info`
    pub fn error_info(&self) -> Option<Value> {
        self._error_info.get().map(|e| e.model_dump())
    }

    /// `self._printerProfileManager` (OURS: for the top edge)
    pub fn printer_profile_manager(&self) -> &Arc<PrinterProfileManager> {
        &self._printer_profile_manager
    }

    // ~~ PrinterInterface implementation

    /// `standard.py:447 connect(connector=None, parameters=None, profile=None, *args, **kwargs)`
    ///
    /// Connects to the printer. If port and/or baudrate is provided, uses these settings, otherwise
    /// autodetection will be attempted.
    pub fn connect(&self, port: Option<String>, baudrate: Option<i64>, profile: Option<&str>) {
        if self._comm.get().is_some() {
            return;
        }

        for (name, hook) in self._handle_connect_hooks.iter() {
            // OURS (module doc, 5): `hook(self, *args, port=port, baudrate=baudrate, profile=profile, **kwargs)`
            let args = [
                port.clone().map_or(Value::Null, Value::String),
                baudrate.map_or(Value::Null, Value::from),
                profile.map_or(Value::Null, |p| Value::String(p.to_string())),
            ];
            match py_try(|| hook(&args)) {
                Ok(handled) => {
                    if py_truthy(&handled) {
                        // self._logger.info(f"Connect signalled as handled by plugin {name}")
                        let _ = name;
                        return;
                    }
                }
                Err(_) => {
                    // self._logger.exception(f"Exception while handling connect in plugin {name}", ...)
                }
            }
        }

        event_manager().fire(Events::CONNECTING, Some(json!({"connector": "serial"})));
        self._printer_profile_manager.select(profile);
        // 2.0.2 standard.py:485 printer_profile = self._printer_profile_manager.get_current_or_default()
        let printer_profile = self._printer_profile_manager.get_current_or_default();

        // from octoprint.logging.handlers import SerialLogHandler; SerialLogHandler.arm_rollover()
        super::serial_log::arm_rollover();
        if !super::serial_log::debug_enabled() {
            // if serial.log is not enabled, log a line to explain that to reduce "serial.log is empty" in tickets...
            super::serial_log::info(
                "serial.log is currently not enabled, you can enable it via Settings > Serial Connection > Log communication to serial.log",
            );
        }

        let callback: Arc<dyn MachineComPrintCallback> = self
            .weak_self
            .upgrade()
            .expect("a Printer is always inside the Arc that Printer::new made");
        let comm = MachineCom::new(printer_profile, port, baudrate, Some(callback));
        self._comm.set(Some(comm.clone()));
        comm.start();
        // connector.py:152-153 "send an initial tool update": `on_printer_position_changed({"t": ...})`
        // reaches only `set_current_t` (standard.py:1589-1591; not wire, module doc)

        // standard.py:502
        self._last_connected_connector.set("serial");
    }

    /// `standard.py:504 disconnect(*args, **kwargs)`: closes the connection to the printer.
    /// `self._file_manager.remove_storage(FileDestinations.PRINTER)` (:508) has no part here: the
    /// printer storage is not registered with a file manager in this port.
    pub fn disconnect(&self) {
        event_manager().fire(
            Events::DISCONNECTING,
            Some(json!({"connector": if self._comm.get().is_some() { "serial" } else { self.last_connector() }})),
        );
        if let Some(comm) = self._comm.get() {
            // connector.py:155-157 `self._comm.close()`; standard.py:519 `self._connection = None`
            comm.close(false, true, Some(10.0));
            self._comm.set(None);
        } else {
            event_manager().fire(Events::DISCONNECTED, None);
        }
    }

    /// `standard.py:549 commands(*commands, tags=None, force=False, **kwargs)`: sends one or more
    /// gcode commands to the printer. `commands` is a `str` or a list/tuple of them; a command that is not a
    /// `str` is `to_unicode`'s `TypeError` (a panic).
    pub fn commands(&self, commands: &Value, tags: Option<BTreeSet<String>>, force: bool) {
        if self._comm.get().is_none() {
            return;
        }
        let tags = with_trigger(&tags, "trigger:printer.commands");
        self._connection_commands(commands, Some(tags), force);
    }

    /// 2.0.2 `serial_connector/connector.py:196 commands(*commands, tags=None, force=False)`: what
    /// `Printer.commands` and the connector's own `jog`, `home`, `extrude`, `change_tool`,
    /// `set_temperature`, `feed_rate` and `flow_rate` call (no `trigger:printer.commands` tag).
    fn _connection_commands(&self, commands: &Value, tags: Option<BTreeSet<String>>, force: bool) {
        let Some(comm) = self._comm.get() else {
            return;
        };

        let list: Vec<Value> = match commands {
            Value::Array(a) => a.clone(),
            other => vec![other.clone()],
        };

        for command in list {
            let Value::String(command) = command else {
                panic!(
                    "TypeError: decoding to str: need a bytes-like object, {} found",
                    py_repr_value(&command)
                )
            };
            comm.send_command(
                super::comm::QueuedCommand::Command(command),
                None,
                false,
                false,
                force,
                None,
                tags.clone(),
            );
        }
    }

    /// OURS: the connector's `commands` for a list of `str` (the callers below build theirs)
    fn commands_list(&self, commands: &[String], tags: BTreeSet<String>) {
        self._connection_commands(
            &Value::Array(commands.iter().cloned().map(Value::String).collect()),
            Some(tags),
            false,
        );
    }

    /// `standard.py:565 script(name, context=None, tags=None, must_be_set=True, part_of_job=False, *args, **kwargs)`
    pub fn script(
        &self,
        name: &str,
        context: Option<&Value>,
        must_be_set: bool,
        part_of_job: bool,
        tags: Option<BTreeSet<String>>,
    ) -> Result<(), PrinterError> {
        let Some(comm) = self._comm.get() else {
            return Ok(());
        };

        if name.is_empty() {
            return Err(PrinterError::ValueError("name must be set".to_string()));
        }

        // .capitalize() will lowercase all letters but the first
        // this code preserves existing CamelCase
        let mut chars = name.chars();
        let first: String = chars
            .next()
            .expect("name is not empty")
            .to_uppercase()
            .collect();
        let event_name = format!("{first}{}", chars.as_str());

        let event_start = format!("GcodeScript{event_name}Running");
        let payload: Option<Value> = match context {
            Some(Value::Object(m)) => m.get("event").cloned(),
            _ => None,
        };

        event_manager().fire(&event_start, payload.clone());

        let result = comm.send_gcode_script(
            name,
            context,
            Some(with_trigger(&tags, "trigger:printer.script")),
            part_of_job,
        );
        if result.is_empty() && must_be_set {
            return Err(PrinterError::UnknownScript(name.to_string()));
        }

        let event_end = format!("GcodeScript{event_name}Finished");
        event_manager().fire(&event_end, payload);
        Ok(())
    }

    /// `standard.py:646 jog(axes, relative=True, speed=None, tags=None, *args, **kwargs)`. `axes` is a `str` (the
    /// legacy format, with the amount in `args[0]`) or an object of axis -> amount; `speed` is the JSON
    /// value of the argument.
    pub fn jog(
        &self,
        axes: &Value,
        relative: bool,
        speed: Option<&Value>,
        args: &[Value],
        tags: Option<BTreeSet<String>>,
    ) -> Result<(), PrinterError> {
        if self._comm.get().is_none() {
            return Ok(());
        }

        let mut axes = axes.clone();
        if let Value::String(axis) = &axes {
            // legacy parameter format, there should be an amount as first anonymous positional arguments too
            let axis = axis.clone();

            if args.is_empty() {
                return Err(PrinterError::ValueError("amount not set".to_string()));
            }
            let amount = &args[0];
            if py_number(amount).is_none() {
                return Err(PrinterError::ValueError(format!(
                    "amount must be a valid number: {}",
                    py_str_value(amount)
                )));
            }

            let mut m = Map::new();
            m.insert(axis, amount.clone());
            axes = Value::Object(m);
        }

        if !py_truthy(&axes) {
            return Err(PrinterError::ValueError(
                "At least one axis to jog must be provided".to_string(),
            ));
        }

        // `for axis in axes`: the keys of a dict, the items of a list
        let axis_items: Vec<Value> = match &axes {
            Value::Object(o) => o.keys().cloned().map(Value::String).collect(),
            Value::Array(a) => a.clone(),
            other => panic!("TypeError: {} is not iterable", py_repr_value(other)),
        };
        for axis in &axis_items {
            let valid = matches!(axis, Value::String(s) if VALID_AXES.contains(&s.as_str()));
            if !valid {
                return Err(PrinterError::ValueError(format!(
                    "Invalid axis {}, valid axes are {}",
                    py_str_value(axis),
                    VALID_AXES.join(", ")
                )));
            }
        }

        let Value::Object(axes_map) = &axes else {
            panic!("AttributeError: 'list' object has no attribute 'items'")
        };

        let mut command = format!(
            "G0 {}",
            axes_map
                .iter()
                .map(|(axis, amt)| format!("{}{}", axis.to_uppercase(), py_str_value(amt)))
                .collect::<Vec<_>>()
                .join(" ")
        );

        let speed: Value = match speed {
            None | Some(Value::Null) => {
                let printer_profile = self._printer_profile_manager.get_current_or_default();
                let speeds: Vec<Value> = axes_map
                    .keys()
                    .map(|axis| printer_profile["axes"][axis.as_str()]["speed"].clone())
                    .collect();
                py_min_values(&speeds)
            }
            Some(v) => v.clone(),
        };

        if py_truthy(&speed) && !speed.is_boolean() {
            command.push_str(&format!(" F{}", py_str_value(&speed)));
        }

        let commands = if relative {
            vec!["G91".to_string(), command, "G90".to_string()]
        } else {
            vec!["G90".to_string(), command]
        };

        self.commands_list(&commands, with_trigger(&tags, "trigger:printer.jog"));
        Ok(())
    }

    /// `standard.py:680 home(axes, tags=None, *args, **kwargs)` over `serial_connector/connector.py:257`.
    /// `axes` is a list or a `str`.
    pub fn home(&self, axes: &Value, tags: Option<BTreeSet<String>>) -> Result<(), PrinterError> {
        if self._comm.get().is_none() {
            return Ok(());
        }

        let axes: Vec<Value> = match axes {
            Value::Array(a) => a.clone(),
            Value::String(_) => vec![axes.clone()],
            other => {
                return Err(PrinterError::ValueError(format!(
                    "axes is neither a list nor a string: {}",
                    py_str_value(other)
                )));
            }
        };

        let validated_axes: Vec<String> = axes
            .iter()
            .map(|x| match x {
                Value::String(s) => s.to_lowercase(),
                other => panic!(
                    "AttributeError: {} object has no attribute 'lower'",
                    py_repr_value(other)
                ),
            })
            .filter(|x| VALID_AXES.contains(&x.as_str()))
            .collect();
        if axes.len() != validated_axes.len() {
            return Err(PrinterError::ValueError(format!(
                "axes contains invalid axes: {}",
                py_str_value(&Value::Array(axes))
            )));
        }

        let commands = vec![
            "G91".to_string(),
            format!(
                "G28 {}",
                validated_axes
                    .iter()
                    .map(|x| format!("{}0", x.to_uppercase()))
                    .collect::<Vec<_>>()
                    .join(" ")
            ),
            "G90".to_string(),
        ];

        self.commands_list(&commands, with_trigger(&tags, "trigger:printer.home"));
        Ok(())
    }

    /// `standard.py:702 extrude(amount, speed=None, tags=None, *args, **kwargs)`
    pub fn extrude(
        &self,
        amount: &Value,
        speed: Option<&Value>,
        tags: Option<BTreeSet<String>>,
    ) -> Result<(), PrinterError> {
        if self._comm.get().is_none() {
            return Ok(());
        }

        let Some(amount_num) = py_number(amount) else {
            return Err(PrinterError::ValueError(format!(
                "amount must be a valid number: {}",
                py_str_value(amount)
            )));
        };

        let printer_profile = self._printer_profile_manager.get_current_or_default();

        // Use specified speed (if any)
        let max_e_speed = printer_profile["axes"]["e"]["speed"].clone();

        let extrusion_speed = match speed {
            // No speed was specified so default to value configured in printer profile
            None | Some(Value::Null) => max_e_speed,
            // Make sure that specified value is not greater than maximum as defined in printer profile
            Some(s) => py_min_values(&[s.clone(), max_e_speed]),
        };
        let extrusion_speed = py_number(&extrusion_speed).unwrap_or_else(|| {
            panic!(
                "TypeError: %d format: a real number is required, not {}",
                py_repr_value(&extrusion_speed)
            )
        });
        let _ = amount_num;

        self.commands_list(
            &[
                "G91".to_string(),
                "M83".to_string(),
                format!(
                    "G1 E{} F{}",
                    py_str_value(amount),
                    py_percent_d(extrusion_speed)
                ),
                "M82".to_string(),
                "G90".to_string(),
            ],
            with_trigger(&tags, "trigger:printer.extrude"),
        );
        Ok(())
    }

    /// `standard.py:715 change_tool(tool, tags=None, *args, **kwargs)`
    pub fn change_tool(
        &self,
        tool: &Value,
        tags: Option<BTreeSet<String>>,
    ) -> Result<(), PrinterError> {
        if self._comm.get().is_none() {
            return Ok(());
        }

        let Value::String(tool) = tool else {
            panic!(
                "TypeError: expected string or bytes-like object, got {}",
                py_repr_value(tool)
            )
        };
        if !VALID_TOOL_REGEX.is_match(tool).expect("regex runs") {
            return Err(PrinterError::ValueError(format!(
                "tool must match \"tool[0-9]+\": {tool}"
            )));
        }

        let rest: String = tool.chars().skip("tool".len()).collect();
        let tool_num = py_int(&rest).unwrap_or_else(|| {
            panic!("ValueError: invalid literal for int() with base 10: {rest:?}")
        });
        self._connection_commands(
            &Value::String(format!("T{tool_num}")),
            Some(with_trigger(&tags, "trigger:printer.change_tool")),
            false,
        );
        Ok(())
    }

    /// `standard.py:728 set_temperature(heater, value, tags=None, *args, **kwargs)`
    pub fn set_temperature(
        &self,
        heater: &Value,
        value: &Value,
        tags: Option<BTreeSet<String>>,
    ) -> Result<(), PrinterError> {
        if self._comm.get().is_none() {
            return Ok(());
        }

        let Value::String(heater) = heater else {
            panic!(
                "TypeError: expected string or bytes-like object, got {}",
                py_repr_value(heater)
            )
        };
        if !VALID_HEATER_REGEX.is_match(heater).expect("regex runs") {
            return Err(PrinterError::ValueError(format!(
                "heater must match \"tool\", \"tool([0-9])\", \"bed\" or \"chamber\": {heater}"
            )));
        }

        match py_number(value) {
            Some(n) if !(n.as_f64() < 0.0) => {}
            _ => {
                return Err(PrinterError::ValueError(format!(
                    "value must be a valid number >= 0: {}",
                    py_str_value(value)
                )));
            }
        }

        let tags = with_trigger(&tags, "trigger:printer.set_temperature");
        let value = py_str_value(value);

        if heater == "tool" {
            // set current tool, whatever that might be
            self._connection_commands(&Value::String(format!("M104 S{value}")), Some(tags), false);
        } else if heater.starts_with("tool") {
            // set specific tool
            let printer_profile = self._printer_profile_manager.get_current_or_default();
            let extruder_count = printer_profile["extruder"]["count"]
                .as_i64()
                .expect("TypeError: extruder count is not an int");
            let shared_nozzle = py_truthy(&printer_profile["extruder"]["sharedNozzle"]);
            if extruder_count > 1 && !shared_nozzle {
                let rest: String = heater.chars().skip("tool".len()).collect();
                let tool_num = py_int(&rest).ok_or_else(|| {
                    PrinterError::ValueError(format!(
                        "invalid literal for int() with base 10: {}",
                        py_repr_str(&rest)
                    ))
                })?;
                self._connection_commands(
                    &Value::String(format!("M104 T{tool_num} S{value}")),
                    Some(tags),
                    false,
                );
            } else {
                self._connection_commands(
                    &Value::String(format!("M104 S{value}")),
                    Some(tags),
                    false,
                );
            }
        } else if heater == "bed" {
            self._connection_commands(&Value::String(format!("M140 S{value}")), Some(tags), false);
        } else if heater == "chamber" {
            self._connection_commands(&Value::String(format!("M141 S{value}")), Some(tags), false);
        }
        Ok(())
    }

    /// `standard.py:783 _convert_rate_value(factor, min_val=None, max_val=None)`
    pub fn _convert_rate_value(
        &self,
        factor: &Value,
        min_val: Option<i64>,
        max_val: Option<i64>,
    ) -> Result<i64, PrinterError> {
        let Some(n) = py_number(factor) else {
            return Err(PrinterError::ValueError(
                "factor is not a number".to_string(),
            ));
        };

        let factor: i64 = match n {
            PyNum::Float(f) => {
                // int(factor * 100)
                let x = f * 100.0;
                if x.is_nan() {
                    return Err(PrinterError::ValueError(
                        "cannot convert float NaN to integer".to_string(),
                    ));
                }
                if x.is_infinite() {
                    return Err(PrinterError::OverflowError(
                        "cannot convert float infinity to integer".to_string(),
                    ));
                }
                if x.abs() >= 9.2e18 {
                    unimplemented!("standard.py:672 int() of a float beyond the 64-bit range")
                }
                x.trunc() as i64
            }
            PyNum::Int(i) => i,
        };

        // `if min_val and factor < min_val` (a `min_val` of 0 is falsy)
        if let Some(min_val) = min_val.filter(|m| *m != 0) {
            if factor < min_val {
                return Err(PrinterError::ValueError(format!(
                    "factor must be a value >={min_val}"
                )));
            }
        }
        if let Some(max_val) = max_val.filter(|m| *m != 0) {
            if factor > max_val {
                return Err(PrinterError::ValueError(format!(
                    "factor must be a value <={max_val}"
                )));
            }
        }

        Ok(factor)
    }

    /// `standard.py:797 feed_rate(factor, tags=None, *args, **kwargs)`
    pub fn feed_rate(
        &self,
        factor: &Value,
        tags: Option<BTreeSet<String>>,
    ) -> Result<(), PrinterError> {
        if self._comm.get().is_none() {
            return Ok(());
        }

        let factor = self._convert_rate_value(factor, Some(1), None)?;
        self._connection_commands(
            &Value::String(format!("M220 S{factor}")),
            Some(with_trigger(&tags, "trigger:printer.feed_rate")),
            false,
        );
        Ok(())
    }

    /// `standard.py:809 flow_rate(factor, tags=None, *args, **kwargs)`
    pub fn flow_rate(
        &self,
        factor: &Value,
        tags: Option<BTreeSet<String>>,
    ) -> Result<(), PrinterError> {
        if self._comm.get().is_none() {
            return Ok(());
        }

        let factor = self._convert_rate_value(factor, Some(1), None)?;
        self._connection_commands(
            &Value::String(format!("M221 S{factor}")),
            Some(with_trigger(&tags, "trigger:printer.flow_rate")),
            false,
        );
        Ok(())
    }

    /// 2.0.2 `printer/__init__.py:887 select_file(path, sd, printAfterSelect=False, pos=None,
    /// tags=None, user=None)` (deprecated there): `fileManager.create_job(PRINTER if sd else LOCAL,
    /// path, owner=user)` (OURS: [`Printer::create_job`]), then `set_job`
    pub fn select_file(
        &self,
        path: &str,
        sd: bool,
        print_after_select: bool,
        user: Option<&str>,
        pos: Option<i64>,
        tags: Option<BTreeSet<String>>,
    ) -> Result<(), PrinterError> {
        let storage = if sd {
            FileDestinations::PRINTER
        } else {
            FileDestinations::LOCAL
        };
        let job = self.create_job(storage, path, user)?;
        self.set_job(Some(job), print_after_select, pos, tags, None);
        Ok(())
    }

    /// 2.0.2 `printer/__init__.py:927 unselect_file()`: `self.set_job(None)`
    pub fn unselect_file(&self) {
        self.set_job(None, false, None, None, None);
    }

    /// OURS: what `fileManager.create_job(storage, path, owner=user)` (2.0.2
    /// `filemanager/__init__.py:1311`) gives for the two storages this port has. `local`:
    /// `storage/common.py:616` (`ValueError` when it is not a file, :620-621; `path_on_disk`,
    /// :623-625; the slicer's estimate as `DurationEstimate(source="analysis")`, :630-634, from
    /// [`FileManager::estimated_print_time`], module doc difference 10). `printer`:
    /// `storage/printer.py:567` over `printer/__init__.py:738 create_job` (the file from
    /// `get_printer_file`, connector.py:558; `None` falls back to common.py's `ValueError`).
    pub fn create_job(
        &self,
        storage: &str,
        path: &str,
        owner: Option<&str>,
    ) -> Result<PrintJob, PrinterError> {
        let not_a_file = || {
            PrinterError::ValueError(format!("{storage}:{path} is not a file, can't create job"))
        };
        if storage == FileDestinations::PRINTER {
            // storage/printer.py:614 path_in_storage, connector.py:558-568 get_printer_file
            let path = path.trim_start_matches('/');
            let case_sensitive =
                serial_connector_settings().get_boolean(&["sdCaseSensitive"]) == Some(true);
            let file = self
                .get_sd_files(false)
                .into_iter()
                .find(|f| {
                    let name = f["name"].as_str().unwrap_or("");
                    name == path || (!case_sensitive && name.to_lowercase() == path.to_lowercase())
                })
                .ok_or_else(not_a_file)?;
            return Ok(PrintJob {
                storage: FileDestinations::PRINTER.to_string(),
                path: path.to_string(),
                display: file["display"].as_str().unwrap_or(path).to_string(),
                size: file["size"].as_i64(),
                owner: owner.map(str::to_string),
                duration_estimate: None,
                path_on_disk: None,
                upload: false,
            });
        }
        let path_on_disk = self._file_manager.path_on_disk(storage, path);
        let metadata = std::fs::metadata(&path_on_disk).map_err(|_| not_a_file())?;
        if !metadata.is_file() || valid_file_type(path, None, None) != Some(true) {
            return Err(not_a_file());
        }
        let path = self._file_manager.path_in_storage(storage, &path_on_disk);
        let (_, name) = self._file_manager.split_path(storage, &path);
        let duration_estimate = self
            ._file_manager
            .estimated_print_time(storage, &path_on_disk)
            .filter(|t| *t != 0.0)
            .map(|estimate| DurationEstimate {
                estimate,
                source: Some("analysis".to_string()),
            });
        Ok(PrintJob {
            storage: storage.to_string(),
            path,
            display: name,
            size: Some(metadata.len() as i64),
            owner: owner.map(str::to_string),
            duration_estimate,
            path_on_disk: Some(path_on_disk),
            upload: false,
        })
    }

    /// 2.0.2 `printer/standard.py:826 set_job(job, print_after_select=False, pos=None, tags=None,
    /// user=None)`, then `serial_connector/connector.py:338 set_job`
    pub fn set_job(
        &self,
        job: Option<PrintJob>,
        print_after_select: bool,
        pos: Option<i64>,
        tags: Option<BTreeSet<String>>,
        user: Option<&str>,
    ) {
        if !self.is_ready() {
            // 2.0.2 :837 self._logger.info("Cannot load job: printer not connected or currently busy")
            return;
        }
        let comm = self
            ._comm
            .get()
            .expect("is_ready is true, so there is a comm");

        // :840-842 `tags |= {"trigger:printer.set_job"}`
        let tags = with_trigger(&tags, "trigger:printer.set_job");

        let Some(mut job) = job else {
            // standard.py:844-848 `super().set_job(None, ...)` (PrinterMixin: pass); connector.py:352-356:
            // `self._comm.unselectFile(); super().set_job(job)` (connection.py:274)
            comm.unselect_file();
            self._connection_set_job(None, None);
            self._update_progress_data(None, None, None, None, None);
            return;
        };

        // standard.py:850-853 canonicalize
        if job.storage == FileDestinations::LOCAL {
            job.path = self._file_manager.path_in_storage(&job.storage, &job.path);
            job.path_on_disk = Some(self._file_manager.path_on_disk(&job.storage, &job.path));
        } else {
            job.path = job.path.trim_start_matches('/').to_string();
        }

        // :855 `self._connection.supports_job(job)`, connector.py:368-380
        let supported = valid_file_type(&job.path, Some("machinecode"), None) == Some(true)
            && (job.storage == FileDestinations::PRINTER
                || job
                    .path_on_disk
                    .as_ref()
                    .is_some_and(|p| std::path::Path::new(p).is_file()));
        if !supported {
            // 2.0.2 :856 self._logger.info("Cannot load job: printer doesn't support it")
            return;
        }

        // except Exception: anything goes wrong with the recovery data, we ignore it
        let _ = py_try(|| {
            if let Some(recovery_data) = self._file_manager.get_recovery_data().filter(py_truthy) {
                // clean up recovery data if we just selected a different file
                let actual_origin = recovery_data.get("origin").and_then(Value::as_str);
                let actual_path = recovery_data.get("path").and_then(Value::as_str);

                if actual_origin.is_none()
                    || actual_path.is_none()
                    || actual_origin != Some(job.storage.as_str())
                    || actual_path != Some(job.path.as_str())
                {
                    self._file_manager.delete_recovery_data();
                }
            }
        });

        self._print_after_select.set(print_after_select);
        self._pos_after_select.set(pos);

        // connector.py:358-366
        let user = user.map(str::to_string).or_else(|| job.owner.clone());
        let filename = if job.storage != FileDestinations::LOCAL {
            job.path.clone()
        } else {
            job.path_on_disk.clone().unwrap_or_default()
        };
        if let Err(e) = comm.select_file(
            &filename,
            job.storage != FileDestinations::LOCAL,
            user.as_deref(),
            Some(tags),
        ) {
            panic!("OSError: {}", e.0);
        }

        self._update_progress_data(None, None, None, None, None);
    }

    /// 2.0.2 `printer/standard.py:1317 on_printer_job_changed(job, user=None, data=None)`
    fn on_printer_job_changed(&self, job: Option<PrintJob>, user: Option<&str>) {
        if let Some(job) = &job {
            let payload = self._payload_for_print_job_event(Some(job), None, None, None, user);
            event_manager().fire(Events::FILE_SELECTED, Some(Value::Object(payload)));
            // self._logger_job.info("Print job selected - origin: {}, path: {}, owner: {}, user: {}")
        } else {
            let _guard = self._selected_file_mutex.lock();
            if self._selected_file.get().is_some() {
                event_manager().fire(Events::FILE_DESELECTED, None);
                // self._logger_job.info("Print job deselected - user: {}")
            }
        }

        self._set_job_data(job, user);
        // self._stateMonitor.set_state(...)
        self._create_estimator(None);

        if self._print_after_select.get() {
            self._print_after_select.set(false);
            if let Err(e) = self.start_print(self._pos_after_select.get(), user, None) {
                panic!("{e}");
            }
        }
    }

    /// 2.0.2 `connection.py:274 ConnectedPrinter.set_job(job, user=None)`: `self._job = job;
    /// self._listener.on_printer_job_changed(job, user=kwargs.get("user"))`
    fn _connection_set_job(&self, job: Option<PrintJob>, user: Option<&str>) {
        self._connection_job.set(job.clone());
        self.on_printer_job_changed(job, user);
    }

    /// `standard.py:908 start_print(pos=None, user=None, tags=None, params: dict = None, *args, **kwargs )`: starts the currently loaded
    /// print job. Only starts if the printer is connected and operational, not currently printing and a
    /// printjob is loaded
    pub fn start_print(
        &self,
        pos: Option<i64>,
        user: Option<&str>,
        tags: Option<BTreeSet<String>>,
    ) -> Result<(), PrinterError> {
        let comm = match self._comm.get() {
            Some(comm) if comm.is_operational() && !comm.is_printing() => comm,
            _ => return Ok(()),
        };

        {
            let _guard = self._selected_file_mutex.lock();
            if self._selected_file.get().is_none() {
                return Ok(());
            }
        }

        self._file_manager.delete_recovery_data();

        // self._lastProgressReport = None
        self._update_progress_data(None, None, None, None, None);
        comm.start_print(
            pos,
            Some(with_trigger(&tags, "trigger:printer.start_print")),
            false,
            user,
        )?;
        Ok(())
    }

    /// `standard.py:937 pause_print(user=None, tags=None, params: dict = None, *args, **kwargs)`: pause the current printjob.
    pub fn pause_print(&self, user: Option<&str>, tags: Option<BTreeSet<String>>) {
        let Some(comm) = self._comm.get() else {
            return;
        };

        if comm.is_paused() {
            return;
        }

        comm.set_pause(
            true,
            true,
            user,
            Some(with_trigger(&tags, "trigger:printer.pause_print")),
        );
    }

    /// `standard.py:953 resume_print(user=None, tags=None, params: dict = None, *args, **kwargs)`: resume the current printjob.
    pub fn resume_print(&self, user: Option<&str>, tags: Option<BTreeSet<String>>) {
        let Some(comm) = self._comm.get() else {
            return;
        };

        if !comm.is_paused() {
            return;
        }

        comm.set_pause(
            false,
            true,
            user,
            Some(with_trigger(&tags, "trigger:printer.resume_print")),
        );
    }

    /// `standard.py:966 cancel_print(user=None, tags=None, params: dict = None, *args, **kwargs)`: cancel the current printjob.
    pub fn cancel_print(&self, user: Option<&str>, tags: Option<BTreeSet<String>>) {
        let Some(comm) = self._comm.get() else {
            return;
        };

        // tell comm layer to cancel - will also trigger our cancelled handler
        // for further processing
        comm.cancel_print(
            None,
            false,
            user,
            Some(with_trigger(&tags, "trigger:printer.cancel_print")),
            false,
        );
    }

    /// 2.0.2 `standard.py:976 get_state_string(state=None, *args, **kwargs)`: with a connection
    /// `serial_connector/connector.py:473 get_state_string`, which is `comm.getStateString` for every
    /// state it names and `ConnectedPrinterState.value` (`printer/connection.py:40-56`) otherwise.
    pub fn get_state_string(&self, state: Option<i64>) -> String {
        let state = state.or(self._state.get());
        match self._comm.get() {
            None => state_lookup(state).1.to_string(),
            Some(comm) => match state.unwrap_or(MachineCom::STATE_CLOSED) {
                MachineCom::STATE_DETECT_SERIAL
                | MachineCom::STATE_STARTING
                | MachineCom::STATE_PRINTING
                | MachineCom::STATE_TRANSFERING_FILE => comm.get_state_string(state),
                other => state_lookup(Some(other)).1.to_string(),
            },
        }
    }

    /// 2.0.2 `standard.py:985 get_state_id(state=None, *args, **kwargs)`: `state.name` of the
    /// `ConnectedPrinterState`
    pub fn get_state_id(&self, state: Option<i64>) -> String {
        state_lookup(state.or(self._state.get())).0.to_string()
    }

    /// 2.0.2 `standard.py:990 get_error()` over `serial_connector/connector.py:497 get_error`
    pub fn get_error(&self) -> String {
        match self._comm.get() {
            None => String::new(),
            Some(comm) => comm.get_error_string(),
        }
    }

    /// `standard.py:891 get_current_connection(*args, **kwargs)`: `(state string, port, baudrate, profile)`
    pub fn get_current_connection(&self) -> (String, Option<String>, Option<i64>, Option<Value>) {
        let Some(comm) = self._comm.get() else {
            return ("Closed".to_string(), None, None, None);
        };

        // connector.py:114-122 connection_parameters: `self._port`, `self._baudrate` (from
        // `comm.getConnection()`, :693-694) and the `profile` the connection was made with
        // (connection.py:280)
        let (port, baudrate) = comm.get_connection();
        let printer_profile = self._printer_profile_manager.get_current_or_default();
        (
            self.get_state_string(None),
            port,
            baudrate,
            Some(printer_profile),
        )
    }

    /// `standard.py:899 is_closed_or_error`
    pub fn is_closed_or_error(&self) -> bool {
        match self._comm.get() {
            None => true,
            Some(comm) => comm.is_closed_or_error(),
        }
    }

    /// `standard.py:902 is_operational`
    pub fn is_operational(&self) -> bool {
        self._comm.get().is_some_and(|c| c.is_operational())
    }

    /// `standard.py:905 is_printing`
    pub fn is_printing(&self) -> bool {
        self._comm.get().is_some_and(|c| c.is_printing())
    }

    /// `standard.py:908 is_cancelling`
    pub fn is_cancelling(&self) -> bool {
        self._comm.get().is_some_and(|c| c.is_cancelling())
    }

    /// `standard.py:911 is_pausing`
    pub fn is_pausing(&self) -> bool {
        self._comm.get().is_some_and(|c| c.is_pausing())
    }

    /// `standard.py:914 is_paused`
    pub fn is_paused(&self) -> bool {
        self._comm.get().is_some_and(|c| c.is_paused())
    }

    /// `standard.py:917 is_resuming`
    pub fn is_resuming(&self) -> bool {
        self._comm.get().is_some_and(|c| c.is_resuming())
    }

    /// `standard.py:920 is_finishing`
    pub fn is_finishing(&self) -> bool {
        self._comm.get().is_some_and(|c| c.is_finishing())
    }

    /// 2.0.2 `standard.py:1052 is_error` over `printer/connection.py:357`: `ERROR` only, not
    /// `CLOSED_WITH_ERROR`
    pub fn is_error(&self) -> bool {
        self._comm
            .get()
            .is_some_and(|c| c.get_state() == MachineCom::STATE_ERROR)
    }

    /// 2.0.2 `printer/standard.py:1055 is_ready`: `self._connection.is_ready()`,
    /// `serial_connector/connector.py:503`: operational, not printing, not TRANSFERRING_FILE,
    /// not PAUSED (the states through `STATE_LOOKUP`, :67-83)
    pub fn is_ready(&self) -> bool {
        self._comm.get().is_some_and(|c| {
            let state = c.get_state();
            MachineCom::OPERATIONAL_STATES.contains(&state)
                && !MachineCom::PRINTING_STATES.contains(&state)
                && state != MachineCom::STATE_TRANSFERING_FILE
                && state != MachineCom::STATE_PAUSED
        })
    }

    /// 2.0.2 `printer/__init__.py:1006 is_sd_ready` (deprecated): `is_storage_mounted` (`standard.py:1086`), `sdSupport` and
    /// `serial_connector/connector.py:528 printer_files_mounted` (`self._comm.isSdReady()`)
    pub fn is_sd_ready(&self) -> bool {
        match self._comm.get() {
            Some(comm) if settings().get_boolean(&["feature", "sdSupport"]) == Some(true) => {
                comm.is_sd_ready()
            }
            _ => false,
        }
    }

    // ~~ sd file handling

    /// 2.0.2 `printer/standard.py:1101 get_sd_files(*args, **kwargs)` over
    /// `serial_connector/connector.py:536 get_printer_files(refresh=False)`; `refresh` is
    /// `kwargs.get("refresh", False)`. `is_storage_mounted()` (`standard.py:1086`) is `is_sd_ready`.
    pub fn get_sd_files(&self, refresh: bool) -> Vec<Value> {
        if !self.is_sd_ready() {
            return Vec::new();
        }

        // connector.py:541 `self.refresh_printer_files(blocking=True)` (timeout=10, :533)
        if refresh {
            self.refresh_sd_files(true, None);
        }

        // connector.py:550-552 `self._job` (connection.py:270-272 current_job)
        let job = self._connection_job.get();
        self._comm
            .get()
            .expect("is_sd_ready is true, so there is a comm")
            .get_sd_files()
            .into_iter()
            .map(|f| {
                // connector.py:547 `PrinterFile(path=f[0], display=f[2], size=f[1], date=f[3])`
                let mut size = f.1;
                // connector.py:548-554: an unknown size is the current printer job's
                if size.is_none() {
                    if let Some(job) = job
                        .as_ref()
                        .filter(|j| j.storage == FileDestinations::PRINTER && j.path == f.0)
                    {
                        size = job.size;
                    }
                }
                // standard.py:1108 `{"name": x.path, "size": x.size, "display": x.display, "date": x.date}`
                json!({
                    "name": f.0,
                    "size": size,
                    "display": f.2,
                    "date": f.3,
                })
            })
            .collect()
    }

    /// 2.0.2 `printer/standard.py:1119 add_sd_file(filename, path, on_success=None, on_failure=None,
    /// *args, **kwargs)`; returns the remote name (`None`: the printer is not connected or busy, or
    /// the storage cannot be written)
    pub fn add_sd_file(
        &self,
        filename: &str,
        path: &str,
        on_success: Option<StreamingCallback>,
        on_failure: Option<StreamingCallback>,
        tags: Option<BTreeSet<String>>,
    ) -> Result<Option<String>, PrinterError> {
        if !self.is_sd_ready() || !self.is_ready() {
            // self._logger.error("No connection to printer or printer is busy")
            return Ok(None);
        }

        // :1127 `connection.current_storage_capabilities.write_file`, connector.py:105-111:
        // `enableUploadToSd and self.is_ready()`
        if serial_connector_settings().get_boolean(&["enableUploadToSd"]) != Some(true) {
            return Ok(None);
        }

        self._streaming_finished_callback.set(on_success);
        self._streaming_failed_callback.set(on_failure);

        // `sd_upload_started` / `_succeeded` / `_failed` (standard.py:1133-1161) are only handed to the hooks
        // Ported as written: the loop hands the job to the first hook (none are supported).
        #[allow(clippy::never_loop)]
        for (_name, _hook) in self.sd_card_upload_hooks.iter() {
            // first sd card upload plugin that feels responsible gets the job
            unimplemented!(
                "standard.py:1163 an octoprint.printer.sdcardupload hook gets callables (module doc, 5)"
            )
        }

        // no plugin feels responsible, use the default implementation
        self._add_sd_file(filename, path, tags)
    }

    /// 2.0.2 `serial_connector/connector.py:570 upload_printer_file(source, target,
    /// progress_callback=None, *args, **kwargs)`, called by `add_sd_file` (standard.py:1186-1188) with
    /// `path_on_disk(LOCAL, filename)` and `path`. Not ported: `_progress_callback` (none is given).
    pub fn _add_sd_file(
        &self,
        filename: &str,
        path: &str,
        tags: Option<BTreeSet<String>>,
    ) -> Result<Option<String>, PrinterError> {
        // standard.py:1186 `local = self._file_manager.path_on_disk(FileDestinations.LOCAL, filename)`
        let source = self
            ._file_manager
            .path_on_disk(FileDestinations::LOCAL, filename);
        let target = path;
        let comm = match self._comm.get() {
            Some(comm) if !comm.is_busy() && comm.is_sd_ready() => comm,
            _ => {
                // :576-583 `raise PrinterFilesUnavailableError(message)`
                return Err(PrinterError::OSError(
                    "No connection to printer, printer storage unavailable or printer busy"
                        .to_string(),
                ));
            }
        };

        // :586 `tags = kwargs.get("tags", set()) | {"trigger:printer.add_sd_file"}`
        let tags = with_trigger(&tags, "trigger:printer.add_sd_file");
        // :587-589 `keep_case=self._files_case_sensitive` (:100 `sdCaseSensitive`)
        let remote = comm.get_remote_name(
            target,
            true,
            serial_connector_settings().get_boolean(&["sdCaseSensitive"]) == Some(true),
        );
        Ok(comm.start_file_transfer(
            &source,
            target,
            Some(&remote),
            valid_file_type(target, Some("gcode"), None) != Some(true),
            Some(tags),
        )?)
    }

    /// 2.0.2 `printer/standard.py:1196 delete_sd_file(filename, *args, **kwargs)`:
    /// `delete_printer_file("/" + filename)`, then `serial_connector/connector.py:605
    /// delete_printer_file(path)`: `deleteSdFile(path, tags=kwargs.get("tags", set()) |
    /// {"trigger:printer.delete_sd_file"})`
    pub fn delete_sd_file(&self, filename: &str, tags: Option<BTreeSet<String>>) {
        if !self.is_sd_ready() {
            return;
        }
        // connector.py:606-607 `PrinterFilesUnavailableError` cannot happen: is_sd_ready is isSdReady
        if let Some(comm) = self._comm.get() {
            comm.delete_sd_file(
                &format!("/{filename}"),
                Some(with_trigger(&tags, "trigger:printer.delete_sd_file")),
            );
        }
    }

    /// 2.0.2 `printer/__init__.py:1014 init_sd_card(*args, **kwargs)` (deprecated): `mount_storage`
    /// (`standard.py:1064`) over `serial_connector/connector.py:615 mount_printer_files`. Its
    /// `PrinterFilesUnavailableError` (card already ready with `sdSupport` off) is a silent return here:
    /// no API path reaches it (`printerStorageCommand` answers 404 first, `server/api/printer.py:367-368`).
    pub fn init_sd_card(&self, tags: Option<BTreeSet<String>>) {
        let Some(comm) = self._comm.get() else {
            return;
        };
        if self.is_sd_ready() || comm.is_sd_ready() {
            return;
        }
        let tags = with_trigger(&tags, "trigger:printer.mount_storage");
        comm.init_sd_card(Some(with_trigger(
            &Some(tags),
            "trigger:printer.init_sd_card",
        )));
    }

    /// 2.0.2 `printer/__init__.py:1022 release_sd_card(*args, **kwargs)` (deprecated): `unmount_storage`
    /// (`standard.py:1076`) over `serial_connector/connector.py:624 unmount_printer_files`.
    pub fn release_sd_card(&self, tags: Option<BTreeSet<String>>) {
        if !self.is_sd_ready() {
            return;
        }
        let Some(comm) = self._comm.get() else {
            return;
        };
        let tags = with_trigger(&tags, "trigger:printer.unmount_storage");
        comm.release_sd_card(Some(with_trigger(
            &Some(tags),
            "trigger:printer.release_sd_card",
        )));
    }

    /// 2.0.2 `standard.py:1207 refresh_sd_files(blocking=False, *args, **kwargs)` over
    /// `serial_connector/connector.py:533 refresh_printer_files(blocking=False, timeout=10)`:
    /// `timeout` is `kwargs.get("timeout", 10)`; no tags reach comm (`refreshSdFiles(blocking=,
    /// timeout=)`, :534).
    pub fn refresh_sd_files(&self, blocking: bool, timeout: Option<f64>) {
        if !self.is_sd_ready() {
            return;
        }
        if let Some(comm) = self._comm.get() {
            comm.refresh_sd_files(None, blocking, Some(timeout.unwrap_or(10.0)));
        }
    }

    // ~~ state monitoring

    /// 2.0.2 `standard.py:2173 StateMonitor.set_current_z(z)`: only the value (`self._current_z`)
    fn _set_current_z(&self, current_z: Option<f64>) {
        self._current_z.set(current_z);
    }

    /// 2.0.2 `standard.py:1729 _set_state(state, state_string=None, error_string=None)`: the
    /// `StateMonitor` part is not ported. `"connector"` is `"serial"` (connector.py:38), and before the
    /// first connect `self._last_connected_connector`'s `"unknown"` (:158).
    fn _set_state(&self, state: i64, state_string: Option<String>, _error_string: Option<String>) {
        self._state.set(Some(state));

        let state_string = state_string.unwrap_or_else(|| self.get_state_string(None));
        let payload = json!({
            "state_id": self.get_state_id(None),
            "state_string": state_string,
            "connector": self.last_connector(),
        });
        event_manager().fire(Events::PRINTER_STATE_CHANGED, Some(payload));
    }

    /// 2.0.2 `printer/standard.py:1884 _set_job_data(job, user=None, data=None)`: sets
    /// `self._selected_job` (the rest feeds `StateMonitor`, module doc)
    fn _set_job_data(&self, job: Option<PrintJob>, _user: Option<&str>) {
        let _guard = self._selected_file_mutex.lock();
        self._selected_file.set(job);
    }

    /// 2.0.2 `printer/standard.py:1947 _update_job_user(user)`
    fn _update_job_user(&self, user: Option<&str>) {
        let _guard = self._selected_file_mutex.lock();
        if let Some(mut selected) = self._selected_file.get() {
            if selected.owner.as_deref() != user {
                selected.owner = user.map(str::to_string);
                self._selected_file.set(Some(selected));
                // job_data = self.get_current_job(); self._stateMonitor.set_job_data(...)
            }
        }
    }

    /// 2.0.2 `printer/standard.py:2000 _payload_for_print_job_event(job=None, position=None,
    /// fileposition=None, progress=None, action_user=None)`; an empty map is Python's `{}`.
    /// `"connector"` is `"serial"` (`self._connection.connector`, connector.py:38; the only
    /// connector here) or the last one connected, :2023-2027.
    pub fn _payload_for_print_job_event(
        &self,
        job: Option<&PrintJob>,
        position: Option<Value>,
        fileposition: Option<i64>,
        progress: Option<f64>,
        action_user: Option<&str>,
    ) -> Map<String, Value> {
        let selected;
        let job = match job {
            Some(job) => job,
            None => {
                let _guard = self._selected_file_mutex.lock();
                let Some(s) = self._selected_file.get() else {
                    return Map::new();
                };
                selected = s;
                &selected
            }
        };

        let path = job.path.clone();
        let name = match path.rsplit_once('/') {
            Some((_, name)) => name.to_string(),
            None => path.clone(),
        };

        let mut result = Map::new();
        result.insert("connector".into(), Value::String("serial".to_string()));
        result.insert("name".into(), Value::String(name));
        result.insert("path".into(), Value::String(path));
        result.insert("origin".into(), Value::String(job.storage.clone()));
        result.insert("size".into(), job.size.map_or(Value::Null, Value::from));

        if let Some(position) = position {
            result.insert("position".into(), position);
        }

        if let Some(fileposition) = fileposition {
            result.insert("fileposition".into(), Value::from(fileposition));
        }

        if let Some(progress) = progress {
            result.insert("progress".into(), Value::from((progress * 100.0) as i64));
        }

        if let Some(owner) = &job.owner {
            result.insert("owner".into(), Value::String(owner.clone()));
        }

        if let Some(user) = action_user {
            result.insert("user".into(), Value::String(user.to_string()));
        }

        result
    }

    /// OURS: a daemon thread that runs `f` (module doc, 9)
    fn spawn_daemon(f: impl FnOnce() + Send + 'static) {
        let thread = Thread::new(true);
        thread.start(f).expect("a fresh thread starts");
    }

    /// `script(name, context={"event": payload}, part_of_job=True, must_be_set=False)` of the
    /// `on_comm_print_job_*` callbacks; an `UnknownScript` cannot happen with `must_be_set=False`
    fn _script_for_job_event(&self, name: &str, payload: &Map<String, Value>) {
        let context = json!({"event": Value::Object(payload.clone())});
        if let Err(e) = self.script(name, Some(&context), false, true, None) {
            panic!("{e}");
        }
    }

    /// `finalize` of `on_printer_state_changed` (standard.py:1260-1275) and `on_printer_job_cancelled` (:1569-1582): log the
    /// print as failed and fire `PrintFailed`
    fn _finalize_failed(&self, payload: Map<String, Value>) {
        let file_manager = self._file_manager.clone();
        let profile_manager = self._printer_profile_manager.clone();
        Self::spawn_daemon(move || {
            file_manager.log_print(
                payload.get("origin").and_then(Value::as_str).unwrap_or(""),
                payload.get("path").and_then(Value::as_str).unwrap_or(""),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0.0, |d| d.as_secs_f64()),
                payload.get("time").and_then(Value::as_f64),
                false,
                profile_manager.get_current_or_default()["id"]
                    .as_str()
                    .unwrap_or(""),
            );
            event_manager().fire(Events::PRINT_FAILED, Some(Value::Object(payload)));
        });
    }

    /// 2.0.2 `serial_connector/connector.py:793 on_comm_file_transfer_done(local_filename,
    /// remote_filename, elapsed, failed=False)` over `printer/standard.py:1663
    /// on_printer_files_upload_done(job, elapsed, failed=False)`
    pub fn on_comm_file_transfer_done_failed(
        &self,
        _local_filename: &str,
        _remote_filename: &str,
        elapsed: Option<f64>,
        failed: bool,
    ) {
        // connector.py:796 `self.current_job`
        let job_path = self
            ._connection_job
            .get()
            .map(|j| j.path)
            .unwrap_or_default();
        self._sd_streaming.set(false);

        let payload = json!({"local": job_path, "remote": job_path, "time": elapsed});

        if failed {
            event_manager().fire(Events::TRANSFER_FAILED, Some(payload));
            if let Some(callback) = self._streaming_failed_callback.get() {
                callback(&job_path, &job_path, FileDestinations::PRINTER);
                self._streaming_failed_callback.set(None);
                self._streaming_finished_callback.set(None);
            }
        } else {
            event_manager().fire(Events::TRANSFER_DONE, Some(payload));
            if let Some(callback) = self._streaming_finished_callback.get() {
                callback(&job_path, &job_path, FileDestinations::PRINTER);
                self._streaming_failed_callback.set(None);
                self._streaming_finished_callback.set(None);
            }
        }

        self._set_job_data(None, None);
        self._update_progress_data(None, None, None, None, None);
        // self._stateMonitor.set_state(...)

        // connector.py:804 `super().set_job(None)`
        self._connection_set_job(None, None);
    }
}

/// `comm.MachineComPrintCallback` implementation (`standard.py:1440`)
impl MachineComPrintCallback for Printer {
    // OURS (top edge): the calls `standard.py` leaves to its `StateMonitor` and message buffers (module
    // doc, Callbacks left out): they only reach the port's top edge.

    /// `serial_connector/connector.py:663 on_comm_log(message)`
    fn on_comm_log(&self, message: &str) {
        if let Some(edge) = self._top_edge.get() {
            edge.on_comm_log(message);
        }
    }

    /// `serial_connector/connector.py:666 on_comm_temperature_update(tools, bed, chamber, custom=None)`
    fn on_comm_temperature_update(
        &self,
        temp: &[(i64, super::comm::TempTuple)],
        bed_temp: super::comm::TempTuple,
        chamber_temp: super::comm::TempTuple,
        custom_temp: &[(String, super::comm::TempTuple)],
    ) {
        if let Some(edge) = self._top_edge.get() {
            edge.on_comm_temperature_update(temp, bed_temp, chamber_temp, custom_temp);
        }
    }

    /// `serial_connector/connector.py:716 on_comm_message(message)`
    fn on_comm_message(&self, message: &str) {
        if let Some(edge) = self._top_edge.get() {
            edge.on_comm_message(message);
        }
    }

    /// `serial_connector/connector.py:720 on_comm_progress()`
    fn on_comm_progress(&self) {
        if let Some(edge) = self._top_edge.get() {
            edge.on_comm_progress();
        }
        self._state_monitor.trigger_progress_update();
    }

    /// `serial_connector/connector.py:725 on_comm_sd_state_change(sdReady)`
    fn on_comm_sd_state_change(&self, sd_ready: bool) {
        if let Some(edge) = self._top_edge.get() {
            edge.on_comm_sd_state_change(sd_ready);
        }
    }

    /// `serial_connector/connector.py:686 on_comm_position_update(position, reason=None)`
    fn on_comm_position_update(
        &self,
        position: &BTreeMap<String, Option<f64>>,
        reason: Option<&str>,
    ) {
        if let Some(edge) = self._top_edge.get() {
            edge.on_comm_position_update(position, reason);
        }
        // 2.0.2 connector.py:686 -> standard.py:1584 on_printer_position_changed
        if let Some(z) = position.get("z") {
            // track z changes (we know of)
            self._set_current_z(*z);
        }
        // "t": self._stateMonitor.set_current_t (2.0.2 standard.py:1591; not wire, module doc)

        if ["x", "y", "z", "e", "t", "f"]
            .iter()
            .all(|axis| position.contains_key(*axis))
        {
            // only send full position reports onwards
            let mut payload = Map::new();
            payload.insert(
                "reason".into(),
                reason.map_or(Value::Null, |r| Value::String(r.to_string())),
            );
            for (k, v) in position {
                payload.insert(k.clone(), v.map_or(Value::Null, Value::from));
            }
            event_manager().fire(Events::POSITION_UPDATE, Some(Value::Object(payload)));
        }
    }

    /// `serial_connector/connector.py:689 on_comm_state_change(state)`: called if the connection state changes
    fn on_comm_state_change(&self, state: i64) {
        if let Some(edge) = self._top_edge.get() {
            edge.on_comm_state_change(state);
        }
        // connector.py:690-697: `error_str = self._comm.getErrorString()`, then `set_state` ->
        // standard.py:1219 on_printer_state_changed(state, error_str=error_str)
        let old_state = self._state.get();
        let error_string = self._comm.get().map(|comm| comm.get_error_string());

        if old_state.is_some_and(|s| MachineCom::PRINTING_STATES.contains(&s)) {
            // standard.py:1232-1268: if we were in any print-related state and went into an error
            // state, mark the print as failed
            if [
                MachineCom::STATE_CLOSED,
                MachineCom::STATE_ERROR,
                MachineCom::STATE_CLOSED_WITH_ERROR,
            ]
            .contains(&state)
            {
                let _guard = self._selected_file_mutex.lock();
                if self._selected_file.get().is_some() {
                    let mut payload =
                        self._payload_for_print_job_event(None, None, None, None, None);
                    if !payload.is_empty() {
                        // :1239-1253 job_progress (connector.py:383) and error_info, each `None`
                        // without a connection
                        let comm = self._comm.get();
                        let job_progress = comm
                            .as_ref()
                            .filter(|_| self._connection_job.get().is_some());
                        let error = self._error_info.get().map(|e| e.error);
                        payload.insert("reason".into(), Value::String("error".to_string()));
                        payload.insert(
                            "error".into(),
                            Value::String(error.unwrap_or_else(|| "unknown".to_string())),
                        );
                        payload.insert(
                            "time".into(),
                            job_progress.map_or(json!(0), |c| {
                                c.get_print_time().map_or(Value::Null, Value::from)
                            }),
                        );
                        payload.insert(
                            "progress".into(),
                            job_progress.map_or(json!(0), |c| {
                                c.get_print_progress().map_or(Value::Null, Value::from)
                            }),
                        );

                        self._finalize_failed(payload);
                    }
                }
            }

            // self._analysisQueue.resume()  # printing done, put those cpu cycles to good use
        }
        // elif state == comm.MachineCom.STATE_PRINTING: the analysis queue is not ported

        if state == MachineCom::STATE_CLOSED || state == MachineCom::STATE_CLOSED_WITH_ERROR {
            // standard.py:1297-1314: we closed the connection
            let had_connection = self._comm.get().is_some();
            self._comm.set(None);
            if had_connection {
                self._last_connected_connector.set("serial");
            }

            self.on_printer_job_changed(None, None);

            self._update_progress_data(None, None, None, None, None);
            // self._set_offsets(None); self._add_temperature_data()
            self._printer_profile_manager.deselect();

            event_manager().fire(
                Events::DISCONNECTED,
                Some(json!({"connector": self.last_connector()})),
            );
        }

        // standard.py:1316: `state_str` is None here, `_set_state` takes `get_state_string()`
        self._set_state(state, None, error_string);

        if state == MachineCom::STATE_CLOSED || state == MachineCom::STATE_CLOSED_WITH_ERROR {
            // connector.py:699-709, after `set_state` returned: `self.firmware_info = None`,
            // `self.error_info = None`, `super().set_job(None)` (connection.py:274-276)
            self._firmware_info.set(None);
            self._error_info.set(None);
            self._connection_set_job(None, None);
        }
    }

    /// `serial_connector/connector.py:711 on_comm_error(error, reason, consequence=None, faq=None, logs=None)`
    fn on_comm_error(
        &self,
        error: &str,
        reason: &str,
        consequence: Option<&str>,
        faq: Option<&str>,
        logs: Option<&[String]>,
    ) {
        // store error info
        self._error_info.set(Some(ErrorInformation {
            error: error.to_string(),
            reason: reason.to_string(),
            consequence: consequence.map(str::to_string),
            faq: faq.map(str::to_string),
            logs: logs.map(<[String]>::to_vec),
        }));
        // 2.0.2 connector.py:711 -> connection.py:301-310 error_info setter:
        // model_dump(exclude_none=True) + "connector"
        let mut payload = serde_json::Map::new();
        payload.insert("error".into(), json!(error));
        payload.insert("reason".into(), json!(reason));
        for (k, v) in [("consequence", consequence), ("faq", faq)] {
            if let Some(v) = v {
                payload.insert(k.into(), json!(v));
            }
        }
        if let Some(logs) = logs {
            payload.insert("logs".into(), json!(logs));
        }
        payload.insert("connector".into(), json!("serial"));
        event_manager().fire(Events::ERROR, Some(Value::Object(payload)));
        // OURS (K18-1): the top edge learns of an emergency stop that comm's error path starts
        if let Some(edge) = self._top_edge.get() {
            edge.on_comm_error(error, reason, consequence, faq, logs);
        }
    }

    /// `serial_connector/connector.py:728 on_comm_sd_files(files)`
    fn on_comm_sd_files(&self, _files: &[Value]) {
        if let Some(edge) = self._top_edge.get() {
            edge.on_comm_sd_files(_files);
        }
        event_manager().fire(Events::UPDATED_FILES, Some(json!({"type": "printables"})));
    }

    /// `serial_connector/connector.py:731 on_comm_file_selected(full_path, size, sd, user=None, data=None)`; `data` only
    /// 2.0.2 `serial_connector/connector.py:731 on_comm_file_selected(full_path, size, sd, user=None,
    /// data=None)`
    fn on_comm_file_selected(
        &self,
        full_path: Option<&str>,
        size: Option<i64>,
        sd: bool,
        user: Option<&str>,
        _data: Option<&Value>,
    ) {
        let job = full_path.map(|full_path| {
            let storage = if sd {
                FileDestinations::PRINTER
            } else {
                FileDestinations::LOCAL
            };
            // storage/printer.py:614 strips the leading "/"; local: path_in_storage
            let path = if sd {
                full_path.trim_start_matches('/').to_string()
            } else {
                self._file_manager.path_in_storage(storage, full_path)
            };
            self.create_job(storage, &path, user).unwrap_or_else(|_| {
                // file selected by the printer couldn't be found for proper job creation, so let's fall back to this
                let name = match path.rsplit_once('/') {
                    Some((_, name)) => name.to_string(),
                    None => path.clone(),
                };
                PrintJob {
                    storage: storage.to_string(),
                    path: path.clone(),
                    display: name,
                    size,
                    owner: user.map(str::to_string),
                    duration_estimate: None,
                    path_on_disk: None,
                    upload: false,
                }
            })
        });

        // connector.py:749-750 `super().set_job(job)` (connection.py:274, which calls the listener with
        // user=None), then `self._listener.on_printer_job_changed(job, user=user, data=data)`
        self._connection_set_job(job.clone(), None);
        self.on_printer_job_changed(job, user);
    }

    /// `serial_connector/connector.py:752 on_comm_print_job_started(suppress_script=False, user=None)`
    fn on_comm_print_job_started(&self, suppress_script: bool, user: Option<&str>) {
        if let Some(edge) = self._top_edge.get() {
            edge.on_comm_print_job_started(suppress_script, user);
        }
        // clear error info
        self._error_info.set(None);

        self._update_job_user(user); // the final job owner should always be whoever _started_ the job
        self._state_monitor.trigger_progress_update();
        let payload = self._payload_for_print_job_event(None, None, None, None, user);
        if !payload.is_empty() {
            event_manager().fire(Events::PRINT_STARTED, Some(Value::Object(payload.clone())));
            event_manager().fire(
                Events::CHART_MARKED,
                Some(json!({"type": "print", "label": "Start"})),
            );
            // self._logger_job.info("Print job started - origin: {}, path: {}, owner: {}, user: {}")

            if !suppress_script {
                self._script_for_job_event("beforePrintStarted", &payload);
            }
        }
    }

    /// `serial_connector/connector.py:756 on_comm_print_job_done(suppress_script=False)`
    fn on_comm_print_job_done(&self, suppress_script: bool) {
        if let Some(edge) = self._top_edge.get() {
            edge.on_comm_print_job_done(suppress_script);
        }
        self._file_manager.delete_recovery_data();

        let mut payload = self._payload_for_print_job_event(None, None, None, None, None);
        if !payload.is_empty() {
            let comm = self
                ._comm
                .get()
                .expect("AttributeError: 'NoneType' object has no attribute 'getPrintTime'");
            payload.insert(
                "time".into(),
                comm.get_print_time().map_or(Value::Null, Value::from),
            );
            event_manager().fire(
                Events::CHART_MARKED,
                Some(json!({"type": "done", "label": "Done"})),
            );
            self._update_progress_data(
                Some(1.0),
                payload.get("size").and_then(Value::as_i64),
                payload.get("time").and_then(Value::as_f64),
                Some(0.0),
                None,
            );
            // self._stateMonitor.set_state(...)

            event_manager().fire(Events::PRINT_DONE, Some(Value::Object(payload.clone())));
            // self._logger_job.info("Print job done - origin: {}, path: {}, owner: {}")

            if !suppress_script {
                self._script_for_job_event("afterPrintDone", &payload);
            }

            let file_manager = self._file_manager.clone();
            let profile_manager = self._printer_profile_manager.clone();
            Self::spawn_daemon(move || {
                file_manager.log_print(
                    payload.get("origin").and_then(Value::as_str).unwrap_or(""),
                    payload.get("path").and_then(Value::as_str).unwrap_or(""),
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0.0, |d| d.as_secs_f64()),
                    payload.get("time").and_then(Value::as_f64),
                    true,
                    profile_manager.get_current_or_default()["id"]
                        .as_str()
                        .unwrap_or(""),
                );
            });
        } else {
            self._update_progress_data(None, None, None, None, None);
            // self._stateMonitor.set_state(...)
        }
    }

    /// `serial_connector/connector.py:759 on_comm_print_job_cancelling(firmware_error=None, user=None)`
    fn on_comm_print_job_cancelling(&self, firmware_error: Option<&str>, user: Option<&str>) {
        let mut payload = self._payload_for_print_job_event(None, None, None, None, user);
        if !payload.is_empty() {
            if let Some(firmware_error) = firmware_error.filter(|e| !e.is_empty()) {
                payload.insert(
                    "firmwareError".into(),
                    Value::String(firmware_error.to_string()),
                );
            }
            event_manager().fire(Events::PRINT_CANCELLING, Some(Value::Object(payload)));
        }
    }

    /// `serial_connector/connector.py:767 on_comm_print_job_cancelled(suppress_script=False, user=None)`
    fn on_comm_print_job_cancelled(&self, suppress_script: bool, user: Option<&str>) {
        if let Some(edge) = self._top_edge.get() {
            edge.on_comm_print_job_cancelled(suppress_script, user);
        }
        self._update_progress_data(None, None, None, None, None);

        let comm = self._comm.get();
        let fileposition = comm.as_ref().and_then(|c| c.get_file_position());
        let progress = comm.as_ref().and_then(|c| c.get_print_progress());
        let position = comm.as_ref().map(|c| {
            Value::Object(
                c.cancel_position
                    .get()
                    .as_dict()
                    .into_iter()
                    .map(|(k, v)| (k, v.map_or(Value::Null, Value::from)))
                    .collect(),
            )
        });
        let mut payload = self._payload_for_print_job_event(
            None,
            position,
            fileposition.map(|f| f.pos),
            progress,
            user,
        );
        if !payload.is_empty() {
            let comm =
                comm.expect("AttributeError: 'NoneType' object has no attribute 'getPrintTime'");
            payload.insert(
                "time".into(),
                comm.get_print_time().map_or(Value::Null, Value::from),
            );

            event_manager().fire(
                Events::PRINT_CANCELLED,
                Some(Value::Object(payload.clone())),
            );
            event_manager().fire(
                Events::CHART_MARKED,
                Some(json!({"type": "cancel", "label": "Cancel"})),
            );
            // self._logger_job.info("Print job cancelled - origin: {}, path: {}, owner: {}, user: {}, fileposition: {}, position: {}")

            if !suppress_script {
                self._script_for_job_event("afterPrintCancelled", &payload);
            }

            payload.insert("reason".into(), Value::String("cancelled".to_string()));

            self._finalize_failed(payload);
        }
    }

    /// `serial_connector/connector.py:772 on_comm_print_job_paused(suppress_script=False, user=None)`
    fn on_comm_print_job_paused(&self, suppress_script: bool, user: Option<&str>) {
        if let Some(edge) = self._top_edge.get() {
            edge.on_comm_print_job_paused(suppress_script, user);
        }
        let comm = self._comm.get();
        let fileposition = comm.as_ref().and_then(|c| c.get_file_position());
        let progress = comm.as_ref().and_then(|c| c.get_print_progress());
        let position = comm.as_ref().filter(|_| !suppress_script).map(|c| {
            Value::Object(
                c.pause_position
                    .get()
                    .as_dict()
                    .into_iter()
                    .map(|(k, v)| (k, v.map_or(Value::Null, Value::from)))
                    .collect(),
            )
        });
        let payload = self._payload_for_print_job_event(
            None,
            position,
            fileposition.map(|f| f.pos),
            progress,
            user,
        );
        if !payload.is_empty() {
            event_manager().fire(Events::PRINT_PAUSED, Some(Value::Object(payload.clone())));
            // self._logger_job.info("Print job paused - origin: {}, path: {}, owner: {}, user: {}, fileposition: {}, position: {}")
            event_manager().fire(
                Events::CHART_MARKED,
                Some(json!({"type": "pause", "label": "Pause"})),
            );
            if !suppress_script {
                self._script_for_job_event("afterPrintPaused", &payload);
            }
        }
    }

    /// `serial_connector/connector.py:775 on_comm_print_job_resumed(suppress_script=False, user=None)`
    fn on_comm_print_job_resumed(&self, suppress_script: bool, user: Option<&str>) {
        if let Some(edge) = self._top_edge.get() {
            edge.on_comm_print_job_resumed(suppress_script, user);
        }
        let payload = self._payload_for_print_job_event(None, None, None, None, user);
        if !payload.is_empty() {
            event_manager().fire(Events::PRINT_RESUMED, Some(Value::Object(payload.clone())));
            event_manager().fire(
                Events::CHART_MARKED,
                Some(json!({"type": "resume", "label": "Resume"})),
            );
            // self._logger_job.info("Print job resumed - origin: {}, path: {}, owner: {}, user: {}")

            if !suppress_script {
                self._script_for_job_event("beforePrintResumed", &payload);
            }
        }
    }

    /// `serial_connector/connector.py:778 on_comm_file_transfer_started(local_filename, remote_filename, filesize, user=None )`
    fn on_comm_file_transfer_started(
        &self,
        local_filename: &str,
        remote_filename: &str,
        filesize: Option<i64>,
        user: Option<&str>,
    ) {
        // 2.0.2 connector.py:778-789: an UploadJob, `super().set_job(job)`, then
        // `on_printer_files_upload_start(job)` (standard.py:1642)
        let _ = local_filename;
        let job = PrintJob {
            storage: FileDestinations::PRINTER.to_string(),
            path: remote_filename.to_string(),
            display: remote_filename.to_string(),
            size: filesize,
            owner: user.map(str::to_string),
            duration_estimate: None,
            path_on_disk: None,
            upload: true,
        };
        self._connection_set_job(Some(job.clone()), None);

        event_manager().fire(
            Events::TRANSFER_STARTED,
            Some(json!({"local": job.path, "remote": job.path})),
        );

        self._sd_streaming.set(true);

        self._set_job_data(Some(job), None);
        self._update_progress_data(Some(0.0), Some(0), Some(0.0), None, None);
        // self._stateMonitor.set_state(...)
    }

    /// `serial_connector/connector.py:793 on_comm_file_transfer_done(local_filename, remote_filename, elapsed, failed=False )`
    fn on_comm_file_transfer_done(
        &self,
        local_filename: &str,
        remote_filename: &str,
        elapsed: Option<f64>,
    ) {
        self.on_comm_file_transfer_done_failed(local_filename, remote_filename, elapsed, false);
    }

    /// `serial_connector/connector.py:807 on_comm_file_transfer_failed(local_filename, remote_filename, elapsed)`
    fn on_comm_file_transfer_failed(
        &self,
        local_filename: &str,
        remote_filename: &str,
        elapsed: Option<f64>,
    ) {
        self.on_comm_file_transfer_done_failed(local_filename, remote_filename, elapsed, true);
    }

    /// `serial_connector/connector.py:812 on_comm_force_disconnect()`
    fn on_comm_force_disconnect(&self) {
        self.disconnect();
    }

    /// `serial_connector/connector.py:815 on_comm_record_fileposition(origin, name, pos)`
    fn on_comm_record_fileposition(&self, origin: &str, name: &str, pos: Option<i64>) {
        // except NoSuchStorage: pass; except Exception: self._logger.exception("Error while trying to persist ...")
        let _ = py_try(|| {
            let _ = self._file_manager.save_recovery_data(origin, name, pos);
        });
    }

    /// `serial_connector/connector.py:818 on_comm_firmware_info(firmware_name, firmware_data)`
    fn on_comm_firmware_info(&self, firmware_name: &str, firmware_data: &PyDict<String>) {
        if let Some(edge) = self._top_edge.get() {
            edge.on_comm_firmware_info(firmware_name, firmware_data);
        }
        let data: Map<String, Value> = firmware_data
            .iter()
            .map(|(k, v)| (k.clone(), Value::String(v.clone())))
            .collect();
        // 2.0.2 connector.py:818 on_comm_firmware_info -> connection.py:287-294 firmware_info setter
        let info = json!({"name": firmware_name, "data": Value::Object(data)});
        self._firmware_info.set(Some(info.clone()));
        event_manager().fire(Events::FIRMWARE_DATA, Some(info));
    }
}

#[cfg(test)]
mod tests {

    //! `tests/printer/test_script.py` ported (`ScriptsTestCase`, three tests), and OURS for the rest
    //! (OctoPrint 2.0.2 has no test of the other methods of `printer/standard.py`).
    //!
    //! OURS: the reference mocks `comm` with a `MagicMock` (every call answers something truthy) and the
    //! event manager with a mock. Here `comm` is a real, unconnected `MachineCom` (nothing is sent, no serial
    //! port is opened) and the events are recorded by listeners subscribed to the event names the test
    //! uses, so `must_be_set=False` is passed where the reference relies on the mock's truthy answer for a
    //! script name that does not exist. What the commands are is read from the comm's command queue (the
    //! comm is put in the printing state, in which `sendCommand` queues a command).
    use super::*;

    #[test]
    fn progress_monitor_samples_once_per_dirty_progress_and_never_within_interval() {
        use std::sync::atomic::AtomicUsize;
        use std::sync::{Arc, Mutex};
        let calls = Arc::new(AtomicUsize::new(0));
        let times = Arc::new(Mutex::new(Vec::<f64>::new()));
        let monitor = ProgressMonitor::new(0.5, {
            let calls = calls.clone();
            let times = times.clone();
            Box::new(move || {
                calls.fetch_add(1, Ordering::SeqCst);
                times.lock().unwrap().push(time_monotonic());
                ProgressData::default()
            })
        });
        let wait_for = |n: usize| {
            let start = time_monotonic();
            while calls.load(Ordering::SeqCst) < n && time_monotonic() - start < 5.0 {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };

        // nothing dirty: nothing sampled, however long it runs and however `set_progress` is called
        monitor.set_progress(None);
        std::thread::sleep(std::time::Duration::from_millis(700));
        assert_eq!(0, calls.load(Ordering::SeqCst));

        // one trigger, one sample
        monitor.trigger_progress_update();
        wait_for(1);
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(1, calls.load(Ordering::SeqCst));

        // many triggers inside the interval: one sample for all of them. That it is not taken before
        // 0.5 s have passed is checked on the sample times below, not on this thread's clock: a
        // sleep here may overrun the interval on a loaded machine.
        for _ in 0..20 {
            monitor.trigger_progress_update();
        }
        let triggered = time_monotonic();
        wait_for(2);
        std::thread::sleep(std::time::Duration::from_millis(700));
        let after_triggers = calls.load(Ordering::SeqCst);
        // the worker took the sample after the last trigger (it slept out the interval first), so
        // that one sample served all 20; on a machine slow enough that it sampled amid the loop, a
        // later trigger may be sampled once more (not when it fell before `_change_event.clear()`),
        // as in OctoPrint
        if times.lock().unwrap()[1] > triggered {
            assert_eq!(2, after_triggers);
        } else {
            assert!(
                after_triggers == 2 || after_triggers == 3,
                "{after_triggers}"
            );
        }

        // set_progress clears the flag: a trigger followed by set_progress is not sampled
        monitor.trigger_progress_update();
        monitor.set_progress(None);
        std::thread::sleep(std::time::Duration::from_millis(700));
        let n = calls.load(Ordering::SeqCst);
        assert!(n == after_triggers || n == after_triggers + 1, "{n}");

        let times = times.lock().unwrap();
        for pair in times.windows(2) {
            assert!(pair[1] - pair[0] >= 0.5, "{pair:?}");
        }
        monitor.stop();
    }
    use crate::ports::octoprint::events::Listener;
    use std::sync::Mutex;

    fn printer() -> (Arc<Printer>, Arc<MachineCom>) {
        let profile_manager = Arc::new(PrinterProfileManager::new());
        let printer = Printer::new(Arc::new(LocalFileManager), profile_manager.clone());
        let comm = MachineCom::new(profile_manager.get_current_or_default(), None, None, None);
        printer.set_comm(Some(comm.clone()));
        (printer, comm)
    }

    /// the printer with a comm in the state in which `sendCommand` puts the commands into the command queue
    fn printer_printing() -> (Arc<Printer>, Arc<MachineCom>) {
        let (printer, comm) = printer();
        comm._change_state(MachineCom::STATE_PRINTING);
        (printer, comm)
    }

    /// what was queued: `(command, tags)`
    fn queued(comm: &MachineCom) -> Vec<(String, BTreeSet<String>)> {
        comm._command_queue
            .clear()
            .into_iter()
            .map(|(cmd, _, _, tags)| match cmd {
                super::super::comm::QueuedCommand::Command(c) => (c, tags),
                _ => panic!("a marker"),
            })
            .collect()
    }

    fn texts(comm: &MachineCom) -> Vec<String> {
        queued(comm).into_iter().map(|(c, _)| c).collect()
    }

    fn tagset(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    fn record(events: &[&str]) -> Arc<Mutex<Vec<(String, Option<Value>)>>> {
        let seen: Arc<Mutex<Vec<(String, Option<Value>)>>> = Arc::new(Mutex::new(Vec::new()));
        for event in events {
            let seen = seen.clone();
            let listener: Listener =
                Arc::new(move |e, p| seen.lock().unwrap().push((e.to_string(), p.cloned())));
            event_manager().subscribe(event, listener);
        }
        seen
    }

    // ---- tests/printer/test_script.py ---------------------------------------------------------

    #[test]
    fn test_event_name() {
        let seen = record(&["GcodeScriptTestEventRunning"]);
        let (printer, _comm) = printer();
        let _ = printer.script("testEvent", None, true, false, None);
        crate::ports::octoprint::events::wait_idle(); // the events are delivered by the worker thread
        assert!(
            seen.lock()
                .unwrap()
                .iter()
                .any(|(e, _)| e == "GcodeScriptTestEventRunning")
        );
    }

    #[test]
    fn test_event_order() {
        let seen = record(&[
            "GcodeScriptEventOrderRunning",
            "GcodeScriptEventOrderFinished",
        ]);
        let (printer, _comm) = printer();
        printer
            .script("EventOrder", None, false, false, None)
            .unwrap();
        crate::ports::octoprint::events::wait_idle(); // the events are delivered by the worker thread
        let names: Vec<String> = seen
            .lock()
            .unwrap()
            .iter()
            .map(|(e, _)| e.clone())
            .collect();
        assert_eq!(
            vec![
                "GcodeScriptEventOrderRunning",
                "GcodeScriptEventOrderFinished"
            ],
            names
        );
    }

    #[test]
    fn test_payload_handling() {
        let seen = record(&[
            "GcodeScriptGetPayloadRunning",
            "GcodeScriptGetPayloadFinished",
            "GcodeScriptWrongPayloadRunning",
            "GcodeScriptWrongPayloadFinished",
            "GcodeScriptWrongContextRunning",
            "GcodeScriptWrongContextFinished",
        ]);
        let (printer, _comm) = printer();
        let expected_payload = json!({"payloadKey": "payloadValue"});
        let context = json!({"event": expected_payload});

        printer
            .script("GetPayload", Some(&context), false, false, None)
            .unwrap();
        crate::ports::octoprint::events::wait_idle(); // the events are delivered by the worker thread
        assert_eq!(
            Some(expected_payload),
            seen.lock().unwrap().last().unwrap().1
        );

        printer
            .script("WrongPayload", Some(&json!([])), false, false, None)
            .unwrap();
        crate::ports::octoprint::events::wait_idle(); // the events are delivered by the worker thread
        assert_eq!(None, seen.lock().unwrap().last().unwrap().1);

        printer
            .script(
                "WrongContext",
                Some(&json!({"noEvent": {}})),
                false,
                false,
                None,
            )
            .unwrap();
        crate::ports::octoprint::events::wait_idle(); // the events are delivered by the worker thread
        assert_eq!(None, seen.lock().unwrap().last().unwrap().1);
    }

    // ---- OURS ------------------------------------------------------------------------------------

    #[test]
    fn ours_script_name_must_be_set() {
        let (printer, _comm) = printer();
        assert_eq!(
            Err(PrinterError::ValueError("name must be set".into())),
            printer.script("", None, true, false, None)
        );
        // an unknown script with must_be_set is UnknownScript (connector.py:234), after the Running event
        assert_eq!(
            Err(PrinterError::UnknownScript("noSuchScript".into())),
            printer.script("noSuchScript", None, true, false, None)
        );
    }

    #[test]
    fn ours_commands_need_a_comm_and_get_their_tag() {
        // no comm: nothing (standard.py:549-552)
        let printer = Printer::new(
            Arc::new(LocalFileManager),
            Arc::new(PrinterProfileManager::new()),
        );
        printer.commands(&json!("M105"), None, false);
        let (printer, comm) = printer_printing();
        printer.commands(&json!(["M105", "M114"]), Some(tagset(&["a"])), false);
        assert_eq!(
            vec![
                (
                    "M105".to_string(),
                    tagset(&["a", "trigger:printer.commands"])
                ),
                (
                    "M114".to_string(),
                    tagset(&["a", "trigger:printer.commands"])
                ),
            ],
            queued(&comm)
        );
        printer.commands(&json!("G28"), None, false);
        assert_eq!(vec!["G28".to_string()], texts(&comm));
    }

    #[test]
    fn ours_jog() {
        let (printer, comm) = printer_printing();
        // the default speed is the slowest of the axes' speeds in the profile (:524); X6000, Z200 -> F200
        printer
            .jog(&json!({"x": 10, "z": -1.5}), true, None, &[], None)
            .unwrap();
        assert_eq!(vec!["G91", "G0 X10 Z-1.5 F200", "G90"], texts(&comm));
        // absolute, with a speed
        printer
            .jog(
                &json!({"y": 5}),
                false,
                Some(&json!(3000)),
                &[],
                Some(tagset(&["t"])),
            )
            .unwrap();
        let q = queued(&comm);
        assert_eq!(
            vec!["G90", "G0 Y5 F3000"],
            q.iter().map(|(c, _)| c.as_str()).collect::<Vec<_>>()
        );
        assert!(q[0].1.contains("trigger:printer.jog") && q[0].1.contains("t"));
        // speed 0 and a bool speed give no F (:545)
        printer
            .jog(&json!({"y": 5}), false, Some(&json!(0)), &[], None)
            .unwrap();
        printer
            .jog(&json!({"y": 5}), false, Some(&json!(true)), &[], None)
            .unwrap();
        assert_eq!(vec!["G90", "G0 Y5", "G90", "G0 Y5"], texts(&comm));
        // the legacy format
        printer
            .jog(&json!("x"), true, Some(&json!(1)), &[json!(2.5)], None)
            .unwrap();
        assert_eq!(vec!["G91", "G0 X2.5 F1", "G90"], texts(&comm));
        // the refusals (:513-533)
        assert_eq!(
            Err(PrinterError::ValueError("amount not set".into())),
            printer.jog(&json!("x"), true, None, &[], None)
        );
        assert_eq!(
            Err(PrinterError::ValueError(
                "amount must be a valid number: abc".into()
            )),
            printer.jog(&json!("x"), true, None, &[json!("abc")], None)
        );
        assert_eq!(
            Err(PrinterError::ValueError(
                "At least one axis to jog must be provided".into()
            )),
            printer.jog(&json!({}), true, None, &[], None)
        );
        assert_eq!(
            Err(PrinterError::ValueError(
                "Invalid axis q, valid axes are x, y, z, e".into()
            )),
            printer.jog(&json!({"q": 1}), true, None, &[], None)
        );
        assert!(texts(&comm).is_empty());
    }

    #[test]
    fn ours_home() {
        let (printer, comm) = printer_printing();
        printer
            .home(&json!(["x", "Y"]), Some(tagset(&["api"])))
            .unwrap();
        let q = queued(&comm);
        assert_eq!(
            vec!["G91", "G28 X0 Y0", "G90"],
            q.iter().map(|(c, _)| c.as_str()).collect::<Vec<_>>()
        );
        assert!(q[1].1.contains("trigger:printer.home") && q[1].1.contains("api"));
        printer.home(&json!("z"), Some(BTreeSet::new())).unwrap();
        assert_eq!(vec!["G91", "G28 Z0", "G90"], texts(&comm));
        assert_eq!(
            Err(PrinterError::ValueError(
                "axes is neither a list nor a string: 5".into()
            )),
            printer.home(&json!(5), Some(BTreeSet::new()))
        );
        assert_eq!(
            Err(PrinterError::ValueError(
                "axes contains invalid axes: ['x', 'q']".into()
            )),
            printer.home(&json!(["x", "q"]), Some(BTreeSet::new()))
        );
        assert!(texts(&comm).is_empty());
    }

    #[test]
    fn ours_extrude() {
        let (printer, comm) = printer_printing();
        // no speed: the profile's E speed, 300 (connector.py:269-271)
        printer.extrude(&json!(5), None, None).unwrap();
        assert_eq!(vec!["G91", "M83", "G1 E5 F300", "M82", "G90"], texts(&comm));
        // a speed above the profile's is capped, one below is kept (connector.py:272-274)
        printer
            .extrude(&json!(-2.5), Some(&json!(1000)), None)
            .unwrap();
        assert_eq!(
            vec!["G91", "M83", "G1 E-2.5 F300", "M82", "G90"],
            texts(&comm)
        );
        printer
            .extrude(&json!(1), Some(&json!(120.7)), None)
            .unwrap();
        assert_eq!(vec!["G91", "M83", "G1 E1 F120", "M82", "G90"], texts(&comm));
        assert_eq!(
            Err(PrinterError::ValueError(
                "amount must be a valid number: x".into()
            )),
            printer.extrude(&json!("x"), None, None)
        );
    }

    #[test]
    fn ours_change_tool_and_set_temperature() {
        let (printer, comm) = printer_printing();
        printer.change_tool(&json!("tool2"), None).unwrap();
        assert_eq!(vec!["T2"], texts(&comm));
        assert_eq!(
            Err(PrinterError::ValueError(
                "tool must match \"tool[0-9]+\": tool".into()
            )),
            printer.change_tool(&json!("tool"), None)
        );
        printer
            .set_temperature(&json!("tool"), &json!(200), None)
            .unwrap();
        printer
            .set_temperature(&json!("tool1"), &json!(210.5), None)
            .unwrap(); // one extruder: no T
        printer
            .set_temperature(&json!("bed"), &json!(60), None)
            .unwrap();
        printer
            .set_temperature(&json!("chamber"), &json!(0), None)
            .unwrap();
        assert_eq!(
            vec!["M104 S200", "M104 S210.5", "M140 S60", "M141 S0"],
            texts(&comm)
        );
        assert!(matches!(
            printer.set_temperature(&json!("hotend"), &json!(1), None),
            Err(PrinterError::ValueError(_))
        ));
        assert_eq!(
            Err(PrinterError::ValueError(
                "value must be a valid number >= 0: -1".into()
            )),
            printer.set_temperature(&json!("bed"), &json!(-1), None)
        );
        assert_eq!(
            Err(PrinterError::ValueError(
                "value must be a valid number >= 0: hot".into()
            )),
            printer.set_temperature(&json!("bed"), &json!("hot"), None)
        );
    }

    #[test]
    fn ours_set_temperature_of_a_specific_tool_with_several_extruders() {
        let profile = PrinterProfileManager::with_current(
            json!({"extruder": {"count": 2, "sharedNozzle": false}}),
        );
        let profile = Arc::new(profile);
        let printer = Printer::new(Arc::new(LocalFileManager), profile.clone());
        let comm = MachineCom::new(profile.get_current_or_default(), None, None, None);
        comm._change_state(MachineCom::STATE_PRINTING);
        printer.set_comm(Some(comm.clone()));
        printer
            .set_temperature(&json!("tool1"), &json!(215), None)
            .unwrap();
        assert_eq!(vec!["M104 T1 S215"], texts(&comm));
    }

    #[test]
    fn ours_rates() {
        let (printer, comm) = printer_printing();
        printer.feed_rate(&json!(0.5), None).unwrap(); // :672 int(0.5 * 100)
        printer.feed_rate(&json!(150), None).unwrap();
        printer.flow_rate(&json!(1.1), None).unwrap(); // int(1.1 * 100) = 110
        assert_eq!(vec!["M220 S50", "M220 S150", "M221 S110"], texts(&comm));
        assert_eq!(
            Err(PrinterError::ValueError("factor is not a number".into())),
            printer.feed_rate(&json!("x"), None)
        );
        assert_eq!(
            Err(PrinterError::ValueError(
                "factor must be a value >=1".into()
            )),
            printer.feed_rate(&json!(0), None)
        );
        assert_eq!(
            Err(PrinterError::ValueError(
                "factor must be a value >=1".into()
            )),
            printer.flow_rate(&json!(0.001), None)
        );
        // `_convert_rate_value`'s max (:676)
        assert_eq!(
            Err(PrinterError::ValueError(
                "factor must be a value <=10".into()
            )),
            printer._convert_rate_value(&json!(11), None, Some(10))
        );
        assert_eq!(
            Ok(7),
            printer._convert_rate_value(&json!(7), None, Some(10))
        );
    }

    #[test]
    fn ours_state_getters_without_a_comm() {
        let printer = Printer::new(
            Arc::new(LocalFileManager),
            Arc::new(PrinterProfileManager::new()),
        );
        assert_eq!("Offline", printer.get_state_string(None));
        // 2.0.2: `ConnectedPrinterState.CLOSED.name` (standard.py:119, :985-988)
        assert_eq!("CLOSED", printer.get_state_id(None));
        assert_eq!("", printer.get_error());
        assert_eq!(
            ("Closed".to_string(), None, None, None),
            printer.get_current_connection()
        );
        assert!(printer.is_closed_or_error());
        assert!(
            !printer.is_operational()
                && !printer.is_printing()
                && !printer.is_ready()
                && !printer.is_sd_ready()
        );
        assert_eq!(Vec::<Value>::new(), printer.get_sd_files(false));
        // with nothing connected, every control does nothing (:467, :792, :808, :824, :1052-1080)
        printer.pause_print(None, None);
        printer.resume_print(None, None);
        printer.cancel_print(None, None);
        printer.delete_sd_file("a.gco", None);
        printer.init_sd_card(None);
        printer.release_sd_card(None);
        printer.refresh_sd_files(false, None);
        assert_eq!(Ok(()), printer.start_print(None, None, None));
        // 2.0.2 printer/__init__.py:917: create_job first, its ValueError for a missing file
        assert!(matches!(
            printer.select_file("a.gcode", false, false, None, None, None),
            Err(PrinterError::ValueError(_))
        ));
        printer.unselect_file();
    }

    /// 2.0.2 storage/common.py:616-621 (`create_job`) and connector.py:368-380 (`supports_job`)
    #[test]
    fn ours_create_job_and_supports_job() {
        let (printer, _comm) = printer();
        // not a file: ValueError
        assert!(matches!(
            printer.create_job("local", "/no/such/dir/a.gcode", None),
            Err(PrinterError::ValueError(_))
        ));
        // a card file that was never listed: ValueError
        assert!(matches!(
            printer.create_job("printer", "a.gco", None),
            Err(PrinterError::ValueError(_))
        ));
    }

    #[test]
    fn ours_selected_job_and_payload() {
        let (printer, _comm) = printer();
        // nothing selected: {} (standard.py:2008-2011)
        assert!(
            printer
                ._payload_for_print_job_event(None, None, None, None, None)
                .is_empty()
        );
        let job = PrintJob {
            storage: "local".to_string(),
            path: "/jobs/a.gcode".to_string(),
            display: "a.gcode".to_string(),
            size: Some(10),
            owner: Some("owner".to_string()),
            duration_estimate: None,
            path_on_disk: Some("/jobs/a.gcode".to_string()),
            upload: false,
        };
        printer._set_job_data(Some(job), None);
        let payload =
            printer._payload_for_print_job_event(None, None, Some(4), Some(0.456), Some("me"));
        assert_eq!(
            json!({"connector": "serial", "name": "a.gcode", "path": "/jobs/a.gcode", "origin": "local", "size": 10, "fileposition": 4, "progress": 45, "owner": "owner", "user": "me"}),
            Value::Object(payload)
        );
        printer._update_job_user(Some("other"));
        assert_eq!(
            Some("other".to_string()),
            printer._selected_file.get().unwrap().owner
        );
        // a card file: its path as the job has it, origin "printer"
        printer.on_comm_file_selected(Some("/B.GCO"), None, true, None, None);
        let payload = printer._payload_for_print_job_event(None, None, None, None, None);
        assert_eq!(
            json!({"connector": "serial", "name": "B.GCO", "path": "B.GCO", "origin": "printer", "size": null}),
            Value::Object(payload)
        );
        printer._set_job_data(None, None);
        assert!(printer._selected_file.get().is_none());
    }

    /// Difference 10 (#186): the slicer's estimate of a local file is the job's
    /// `duration_estimate`, source `"analysis"`; none for a file without one or on the SD card.
    #[test]
    fn ours_selected_job_duration_estimate() {
        let (printer, _comm) = printer();
        let dir = std::env::temp_dir().join(format!("mc-estimate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let with = dir.join("cube.gcode");
        std::fs::write(
            &with,
            "G28\n; estimated printing time (normal mode) = 18m 22s\n",
        )
        .unwrap();
        let without = dir.join("plain.gcode");
        std::fs::write(&without, "G28\n").unwrap();

        printer.on_comm_file_selected(with.to_str(), None, false, None, None);
        let selected = printer._selected_file.get().unwrap();
        assert_eq!(
            Some(DurationEstimate {
                estimate: 1102.0,
                source: Some("analysis".to_string())
            }),
            selected.duration_estimate
        );

        printer.on_comm_file_selected(without.to_str(), None, false, None, None);
        assert_eq!(
            None,
            printer._selected_file.get().unwrap().duration_estimate
        );
        printer.on_comm_file_selected(Some("/B.GCO"), None, true, None, None);
        assert_eq!(
            None,
            printer._selected_file.get().unwrap().duration_estimate
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 2.0.2 connection.py:287-294 and :301-310: the printer layer fires FirmwareData and Error
    #[test]
    fn ours_printer_layer_fires_firmware_data_and_error() {
        let seen = record(&["FirmwareData", "Error"]);
        let (printer, _comm) = printer();
        let mut data = PyDict::new();
        data.insert("FIRMWARE_NAME", "Marlin X".to_string());
        printer.on_comm_firmware_info("Marlin X", &data);
        printer.on_comm_error("boom", "firmware", None, None, None);
        crate::ports::octoprint::events::wait_idle(); // the events are delivered by the worker thread
        let seen = seen.lock().unwrap();
        assert!(seen.contains(&(
            "FirmwareData".to_string(),
            Some(json!({"name": "Marlin X", "data": {"FIRMWARE_NAME": "Marlin X"}}))
        )));
        let error = seen
            .iter()
            .find(|(e, p)| e == "Error" && p.as_ref().is_some_and(|p| p["error"] == "boom"))
            .and_then(|(_, p)| p.clone())
            .expect("an Error event");
        assert_eq!(
            json!({"error": "boom", "reason": "firmware", "connector": "serial"}),
            error
        );
        assert_eq!(
            vec!["error", "reason", "connector"],
            error.as_object().unwrap().keys().collect::<Vec<_>>()
        );
    }

    #[test]
    fn ours_callbacks_keep_state() {
        let (printer, _comm) = printer();
        printer.on_comm_error("e", "r", Some("c"), None, Some(&["l1".to_string()]));
        assert_eq!(
            Some(
                json!({"error": "e", "reason": "r", "consequence": "c", "faq": null, "logs": ["l1"]})
            ),
            printer.error_info()
        );
        let mut data = PyDict::new();
        data.insert("FIRMWARE_NAME", "Marlin".to_string());
        printer.on_comm_firmware_info("Marlin", &data);
        assert_eq!(
            Some(json!({"name": "Marlin", "data": {"FIRMWARE_NAME": "Marlin"}})),
            printer.firmware_info()
        );
        // 2.0.2 standard.py:1584-1597: a partial position tracks z and fires nothing; a full one fires
        let seen = record(&["PositionUpdate"]);
        printer.on_comm_position_update(&BTreeMap::from([("z".to_string(), Some(1.0))]), None);
        assert_eq!(Some(1.0), printer._current_z.get());
        let full: BTreeMap<String, Option<f64>> = ["x", "y", "z", "e", "t", "f"]
            .iter()
            .map(|a| (a.to_string(), Some(2.0)))
            .collect();
        printer.on_comm_position_update(&full, Some("m114"));
        crate::ports::octoprint::events::wait_idle(); // the events are delivered by the worker thread
        let seen = seen.lock().unwrap();
        assert_eq!(1, seen.len());
        assert_eq!(Some("m114"), seen[0].1.as_ref().unwrap()["reason"].as_str());
    }

    #[test]
    fn ours_state_change_to_closed_forgets_the_comm() {
        let (printer, _comm) = printer();
        let seen = record(&["Disconnected", "PrinterStateChanged"]);
        printer.on_comm_state_change(MachineCom::STATE_CLOSED);
        assert!(printer.comm().is_none());
        crate::ports::octoprint::events::wait_idle(); // the events are delivered by the worker thread
        let names: Vec<String> = seen
            .lock()
            .unwrap()
            .iter()
            .map(|(e, _)| e.clone())
            .collect();
        assert_eq!(vec!["Disconnected", "PrinterStateChanged"], names);
        // 2.0.2 standard.py:1312-1313 and :1744-1751
        assert_eq!(
            Some(json!({"connector": "serial"})),
            seen.lock().unwrap()[0].1
        );
        assert_eq!(
            Some(json!({"state_id": "CLOSED", "state_string": "Offline", "connector": "serial"})),
            seen.lock().unwrap()[1].1
        );
    }
}
