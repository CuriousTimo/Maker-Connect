//! PrusaLink's `printer_adapter/printer_polling.py` (`reference/Prusa-Link`, `171148ce`): Uses
//! info updater to keep up with the printer info. Hope I can get most of printer polling to use
//! this mechanism (#251, section F1).
//!
//! **Differences:**
//! 1. A watched value is Python's `Any`; here each item has its type (`item_updater.rs`,
//!    difference 1): `printer_type` an `i64`, `byte_position` an `(i64, i64)`, `print_state` an
//!    `Option<PrintState>` (`_parse_print_state` can give `None`), `network_info` and `mbl` JSON
//!    (`dict`s in the source), and so on, as each gatherer returns it.
//! 2. `printer: Printer` (`:96`) is `MyPrinter` in PrusaLink (section G2); the module takes what
//!    it uses of it, [`PollingPrinter`]: `type`, `sn`, `fingerprint`, `firmware`,
//!    `network_info`, `nozzle_diameter` (`MyPrinter`'s own attribute) and
//!    `event_cb(**printer.get_info())`.
//! 3. `telemetry_passer`, `job` and `sd_card` are what the module uses of them:
//!    [`SetTelemetry`] (and `reset_value`, [`ResetValue`]), [`Job`] and [`SDCard`].
//! 4. `FW`, `ID`, `JOB_ID` and `SN` (`conditions.py`) are the printer module's own conditions
//!    ([`PollingConditions`], `conditions.rs` difference 1).
//! 5. `InfoGroup.to_send` is a flag beside the group ([`PrinterPolling::info_to_send`]).
//! 6. The receivers hold the module weakly (`state_manager.rs`, difference 7); the source
//!    connects bound methods weakly (blinker's default) and lambdas strongly.
//! 7. `Version(without_buildnumber) < MINIMAL_FIRMWARE` (`:878`): `packaging`'s `Version` is
//!    [`release_version`], the release segment (`N(.N)*`) compared as `packaging` compares it,
//!    trailing zeros ignored.
//! 8. An exception in a gatherer is its `GatherError::Raised`; in a receiver it is dropped (the
//!    signal's sender logs it in the source).
//!
//! PrusaLink has no unit tests of this module; the plan proves it with the harness run against
//! the fake MK3S (`docs/archive/plans/mk3-port-plan.md` §4, section F1).
//!
//! **Not covered:**
//! - logging (`log.debug`, `log.warning`, `log.error`): kept as comments.
//! - A firmware version `packaging` reads beyond a release (`3.14.0rc1`, `1!3.14`, `3.14+local`):
//!   [`release_version`] raises `InvalidVersion` for it, where `packaging` reads it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

use fancy_regex::Regex;
use maker_connect_gcode_metadata::py::{PyErr, repr_str};
use maker_connect_sdk::conditions::{CondState, Condition};
use maker_connect_sdk::consts::PrinterType;
use serde_json::{Map, Value, json};

use super::blinker::Receiver;
use super::consts::{
    FAST_POLL_INTERVAL, MINIMAL_FIRMWARE, MK25_PRINTERS, MMU3_TYPE_CODE, PRINT_MODE_ID_PAIRING,
    PRINT_STATE_PAIRING, PRINTER_TYPES, SLOW_POLL_INTERVAL, VERY_SLOW_POLL_INTERVAL,
};
use super::heap::Shared;
use super::helpers::{SerialQueue, enqueue_matchable, wait_for_instruction};
use super::instruction::Match;
use super::item_updater::{
    GatherError, GatherFn, ItemArgs, ItemUpdater, Tracked, ValidationFn, WatchedGroup, WatchedItem,
    WatchedValue, WriteFn,
};
use super::job::Job;
use super::mmu_observer::SetTelemetry;
use super::model::Model;
use super::model_classes::{EEPROMParams, NetworkInfo, PrintMode, PrintState, Telemetry};
use super::module_data_classes::Sheet;
use super::regular_expressions::{
    D3_OUTPUT_REGEX, FW_REGEX, M27_OUTPUT_REGEX, MBL_REGEX, MMU_BUILD_REGEX, MMU_MAJOR_REGEX,
    MMU_MINOR_REGEX, MMU_REVISION_REGEX, NOZZLE_REGEX, PERCENT_REGEX, PRINT_INFO_REGEX,
    PRINTER_TYPE_REGEX, SN_REGEX, VALID_SN_REGEX,
};
use super::sd_card::SDCard;
use super::serial_parser::re_match;
use super::telemetry_passer::TelemetryPasser;
use super::util::{get_d3_code, make_fingerprint, parse_little_endian_uint32};

impl WatchedValue for PrintMode {}
impl WatchedValue for Sheet {}
impl WatchedValue for Value {
    fn is_none(&self) -> bool {
        self.is_null()
    }
}

/// What the module uses of `MyPrinter` (difference 2).
pub trait PollingPrinter: Send + Sync {
    /// `printer.type`
    fn type_(&self) -> Option<PrinterType>;
    /// `printer.type = value`; `Err` is the `RuntimeError`'s message
    fn set_type(&self, value: PrinterType) -> Result<(), String>;
    /// `printer.sn`
    fn sn(&self) -> Option<String>;
    /// `printer.sn = value`
    fn set_sn(&self, value: &str) -> Result<(), String>;
    /// `printer.fingerprint = value`
    fn set_fingerprint(&self, value: &str) -> Result<(), String>;
    /// `printer.firmware = value`
    fn set_firmware(&self, value: &str);
    /// `printer.network_info = value`
    fn set_network_info(&self, value: Map<String, Value>);
    /// `printer.nozzle_diameter = value` (`MyPrinter`'s)
    fn set_nozzle_diameter(&self, value: f64);
    /// `printer.event_cb(**printer.get_info())`
    fn send_info(&self) -> Result<(), PyErr>;
}

/// What the module uses of `TelemetryPasser` beside `set_telemetry` (difference 3).
pub trait ResetValue: Send + Sync {
    /// `reset_value(key_path)`
    fn reset_value(&self, key_path: &[String]) -> Result<(), PyErr>;
}

impl ResetValue for TelemetryPasser {
    fn reset_value(&self, key_path: &[String]) -> Result<(), PyErr> {
        TelemetryPasser::reset_value(self, key_path)
    }
}

/// The telemetry passer as the module uses it.
pub trait Passer: SetTelemetry + ResetValue {}
impl<T: SetTelemetry + ResetValue> Passer for T {}

/// `FW`, `ID`, `JOB_ID`, `SN` (difference 4).
#[derive(Debug, Clone, Copy)]
pub struct PollingConditions {
    pub fw: Condition,
    pub id: Condition,
    pub job_id: Condition,
    pub sn: Condition,
}

/// `packaging.version.Version` of a release segment `N(.N)*` (difference 7): its numbers with the
/// trailing zeros dropped, as `packaging` compares them.
pub fn release_version(text: &str) -> Result<Vec<u64>, PyErr> {
    let invalid = || {
        PyErr::Other(
            "InvalidVersion",
            format!("Invalid version: {}", repr_str(text)),
        )
    };
    let trimmed = text.trim();
    let trimmed = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    if trimmed.is_empty() {
        return Err(invalid());
    }
    let mut numbers = trimmed
        .split('.')
        .map(|part| {
            if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                return Err(invalid());
            }
            part.parse::<u64>().map_err(|_| invalid())
        })
        .collect::<Result<Vec<u64>, PyErr>>()?;
    while numbers.len() > 1 && numbers.last() == Some(&0) {
        numbers.pop();
    }
    Ok(numbers)
}

fn runtime_error(message: &str) -> PyErr {
    PyErr::Other("RuntimeError", message.to_owned())
}

fn raised(error: PyErr) -> GatherError {
    GatherError::Raised(error)
}

/// `int(text)` of a decimal group.
fn py_int(text: Option<&str>) -> Result<i64, PyErr> {
    let text = text.ok_or_else(|| {
        PyErr::TypeError(
            "int() argument must be a string, a bytes-like object or a real number, not \
             'NoneType'"
                .to_owned(),
        )
    })?;
    text.trim().parse::<i64>().map_err(|_| {
        PyErr::ValueError(format!(
            "invalid literal for int() with base 10: {}",
            repr_str(text)
        ))
    })
}

/// `int(text, 16)`
fn py_int16(text: &str) -> Result<i64, PyErr> {
    let trimmed = text.trim();
    let digits = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    i64::from_str_radix(digits, 16).map_err(|_| {
        PyErr::ValueError(format!(
            "invalid literal for int() with base 16: {}",
            repr_str(text)
        ))
    })
}

/// `bytes.fromhex(text)`
fn fromhex(text: &str) -> Result<Vec<u8>, PyErr> {
    let digits: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    if digits.len() % 2 != 0 {
        return Err(PyErr::ValueError(
            "non-hexadecimal number found in fromhex() arg".to_owned(),
        ));
    }
    digits
        .chunks(2)
        .map(|pair| {
            let byte: String = pair.iter().collect();
            u8::from_str_radix(&byte, 16).map_err(|_| {
                PyErr::ValueError("non-hexadecimal number found in fromhex() arg".to_owned())
            })
        })
        .collect()
}

/// `get_d3_code(*EEPROMParams.X.value)`
fn d3(param: EEPROMParams) -> Result<String, PyErr> {
    let (address, byte_count) = param.value();
    get_d3_code(address, byte_count)
}

/// `PrintInfo` (`:755-761`): A shell for print stat data
#[derive(Debug, Clone, Copy)]
struct PrintInfo {
    valid: bool,
    progress: i64,
    remaining: i64,
    filament_change_in: i64,
}

impl Default for PrintInfo {
    fn default() -> Self {
        PrintInfo {
            valid: false,
            progress: -1,
            remaining: -1,
            filament_change_in: -1,
        }
    }
}

/// `PrinterPolling` (`:88-1093`): Sets up the tracked values for info_updater
pub struct PrinterPolling {
    pub item_updater: ItemUpdater,
    pub serial_queue: Arc<dyn SerialQueue + Send + Sync>,
    pub printer: Arc<dyn PollingPrinter>,
    pub model: Shared<Model>,
    pub telemetry_passer: Arc<dyn Passer>,
    pub job: Arc<Job>,
    pub sd_card: Arc<SDCard>,
    pub conditions: PollingConditions,

    // Printer info (for init and SEND_INFO)
    pub network_info: Arc<WatchedItem<Value>>,
    pub printer_type: Arc<WatchedItem<i64>>,
    pub firmware_version: Arc<WatchedItem<String>>,
    pub nozzle_diameter: Arc<WatchedItem<f64>>,
    pub serial_number: Arc<WatchedItem<String>>,
    pub sheet_settings: Arc<WatchedItem<Vec<Sheet>>>,
    pub active_sheet: Arc<WatchedItem<i64>>,
    pub mmu_connected: Arc<WatchedItem<bool>>,
    pub mmu_version: Arc<WatchedItem<Option<String>>>,
    pub printer_info: Arc<WatchedGroup>,
    /// `InfoGroup.to_send` (difference 5)
    pub info_to_send: AtomicBool,

    // Other stuff
    pub job_id: Arc<WatchedItem<i64>>,
    pub print_mode: Arc<WatchedItem<PrintMode>>,
    pub mbl: Arc<WatchedItem<Value>>,
    pub flash_air: Arc<WatchedItem<bool>>,
    pub other_stuff: Arc<WatchedGroup>,

    // Telemetry
    pub speed_multiplier: Arc<WatchedItem<i64>>,
    pub flow_multiplier: Arc<WatchedItem<i64>>,
    pub print_progress: Arc<WatchedItem<i64>>,
    pub progress_broken: Arc<WatchedItem<bool>>,
    pub time_remaining: Arc<WatchedItem<i64>>,
    pub time_broken: Arc<WatchedItem<bool>>,
    pub filament_change_in: Arc<WatchedItem<i64>>,
    pub inaccurate_estimates: Arc<WatchedItem<bool>>,
    pub print_state: Arc<WatchedItem<Option<PrintState>>>,
    pub mixed_path: Arc<WatchedItem<String>>,
    pub byte_position: Arc<WatchedItem<(i64, i64)>>,
    pub progress_from_bytes: Arc<WatchedItem<i64>>,
    pub sd_seconds_printing: Arc<WatchedItem<i64>>,
    pub time_remaining_guesstimate: Arc<WatchedItem<f64>>,
    pub total_filament: Arc<WatchedItem<i64>>,
    pub total_print_time: Arc<WatchedItem<i64>>,
    pub telemetry: Arc<WatchedGroup>,

    /// The `job_became_valid` receivers `ensure_job_id` connected and not yet disconnected.
    job_receivers: Mutex<Vec<Arc<Receiver<Arc<WatchedItem<i64>>>>>>,
}

/// Builds a gather function from a method of the module.
fn gather<V: WatchedValue>(
    me: &Weak<PrinterPolling>,
    method: fn(&PrinterPolling) -> Result<V, GatherError>,
) -> Option<GatherFn<V>> {
    let me = me.clone();
    Some(Arc::new(move || match me.upgrade() {
        Some(polling) => method(&polling),
        None => Err(GatherError::Raised(runtime_error("the polling is gone"))),
    }))
}

/// Builds a write function from a method of the module.
fn write<V: WatchedValue>(
    me: &Weak<PrinterPolling>,
    method: fn(&PrinterPolling, &V),
) -> Option<WriteFn<V>> {
    let me = me.clone();
    Some(Arc::new(move |value: &V| {
        if let Some(polling) = me.upgrade() {
            method(&polling, value);
        }
    }))
}

/// Builds a validation function from a method of the module.
fn validate<V: WatchedValue>(
    me: &Weak<PrinterPolling>,
    method: fn(&PrinterPolling, &V) -> Result<bool, PyErr>,
) -> Option<ValidationFn<V>> {
    let me = me.clone();
    Some(Arc::new(move |value: &V| match me.upgrade() {
        Some(polling) => method(&polling, value),
        None => Ok(false),
    }))
}

/// A validation function from a static method.
fn validate_static<V: WatchedValue>(
    method: fn(&V) -> Result<bool, PyErr>,
) -> Option<ValidationFn<V>> {
    Some(Arc::new(method))
}

/// A receiver of a signal, holding the module weakly.
fn receiver<A: 'static>(
    me: &Weak<PrinterPolling>,
    method: impl Fn(&PrinterPolling, &A) + Send + Sync + 'static,
) -> Arc<Receiver<A>> {
    let me = me.clone();
    Arc::new(move |args: &A| {
        if let Some(polling) = me.upgrade() {
            method(&polling, args);
        }
    })
}

fn tracked<V: WatchedValue>(item: &Arc<WatchedItem<V>>) -> Arc<dyn Tracked> {
    item.clone()
}

impl PrinterPolling {
    /// `quit_interval = QUIT_INTERVAL` (`:91`); `ItemUpdater()` takes its own default, 0.2.
    pub const ITEM_UPDATER_QUIT_INTERVAL: f64 = 0.2;

    /// `__init__(serial_queue, serial_parser, printer, model, telemetry_passer, job, sd_card)`
    /// (`:94-369`). `serial_parser` is not used by the source beyond keeping it.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        serial_queue: Arc<dyn SerialQueue + Send + Sync>,
        printer: Arc<dyn PollingPrinter>,
        model: Shared<Model>,
        telemetry_passer: Arc<dyn Passer>,
        job: Arc<Job>,
        sd_card: Arc<SDCard>,
        conditions: PollingConditions,
    ) -> Result<Arc<PrinterPolling>, PyErr> {
        let mut group_error: Option<PyErr> = None;
        let polling = Arc::new_cyclic(|me: &Weak<PrinterPolling>| {
            let item = |name: &str| -> Arc<WatchedItem<bool>> {
                WatchedItem::new(name, ItemArgs::default())
            };

            // Printer info (for init and SEND_INFO)
            let network_info = WatchedItem::new(
                "network_info",
                ItemArgs {
                    gather_function: gather(me, |p| p.get_network_info().map_err(raised)),
                    write_function: write(me, PrinterPolling::set_network_info),
                    ..ItemArgs::default()
                },
            );

            let printer_type = WatchedItem::new(
                "printer_type",
                ItemArgs {
                    gather_function: gather(me, |p| p.get_printer_type().map_err(raised)),
                    write_function: write(me, PrinterPolling::set_printer_type),
                    validation_function: validate(me, PrinterPolling::validate_printer_type),
                    interval: Some(VERY_SLOW_POLL_INTERVAL as f64),
                    on_fail_interval: Some(SLOW_POLL_INTERVAL as f64),
                    ..ItemArgs::default()
                },
            );

            let firmware_version = WatchedItem::new(
                "firmware_version",
                ItemArgs {
                    gather_function: gather(me, |p| p.get_firmware_version().map_err(raised)),
                    write_function: write(me, PrinterPolling::set_firmware_version),
                    validation_function: validate_static(PrinterPolling::validate_fw_version),
                    ..ItemArgs::default()
                },
            );

            let nozzle_diameter = WatchedItem::new(
                "nozzle_diameter",
                ItemArgs {
                    gather_function: gather(me, |p| p.get_nozzle_diameter().map_err(raised)),
                    write_function: write(me, PrinterPolling::set_nozzle_diameter),
                    ..ItemArgs::default()
                },
            );
            nozzle_diameter.state.lock().unwrap().interval = Some(10.0);

            let serial_number = WatchedItem::new(
                "serial_number",
                ItemArgs {
                    gather_function: gather(me, |p| p.get_serial_number().map_err(raised)),
                    write_function: write(me, PrinterPolling::set_serial_number),
                    validation_function: validate(me, |p, value: &String| {
                        p.validate_serial_number(value)
                    }),
                    ..ItemArgs::default()
                },
            );
            serial_number.state.lock().unwrap().timeout = Some(25.0);

            let sheet_settings = WatchedItem::new(
                "sheet_settings",
                ItemArgs {
                    gather_function: gather(me, |p| p.get_sheet_settings().map_err(raised)),
                    ..ItemArgs::default()
                },
            );

            let active_sheet = WatchedItem::new(
                "active_sheet",
                ItemArgs {
                    gather_function: gather(me, |p| p.get_active_sheet().map_err(raised)),
                    ..ItemArgs::default()
                },
            );

            let mmu_connected = item("mmu_connected");

            let mmu_version = WatchedItem::new(
                "mmu_version",
                ItemArgs {
                    gather_function: gather(me, |p| p.get_mmu_version().map(Some).map_err(raised)),
                    ..ItemArgs::default()
                },
            );

            let printer_info = WatchedGroup::new(vec![
                tracked(&network_info),
                tracked(&printer_type),
                tracked(&firmware_version),
                tracked(&nozzle_diameter),
                tracked(&serial_number),
                tracked(&sheet_settings),
                tracked(&active_sheet),
                tracked(&mmu_connected),
            ]);

            // Other stuff

            let job_id = WatchedItem::new(
                "job_id",
                ItemArgs {
                    gather_function: gather(me, |p| p.get_job_id().map_err(raised)),
                    write_function: write(me, PrinterPolling::set_job_id),
                    ..ItemArgs::default()
                },
            );

            let print_mode = WatchedItem::new(
                "print_mode",
                ItemArgs {
                    gather_function: gather(me, |p| p.get_print_mode().map_err(raised)),
                    interval: Some(SLOW_POLL_INTERVAL as f64),
                    ..ItemArgs::default()
                },
            );

            let mbl = WatchedItem::new(
                "mbl",
                ItemArgs {
                    gather_function: gather(me, |p| p.get_mbl().map_err(raised)),
                    validation_function: validate_static(PrinterPolling::validate_mbl),
                    on_fail_interval: None,
                    ..ItemArgs::default()
                },
            );

            let flash_air = WatchedItem::new(
                "flash_air",
                ItemArgs {
                    gather_function: gather(me, |p| p.get_flash_air().map_err(raised)),
                    write_function: write(me, PrinterPolling::set_flash_air),
                    // lambda value: isinstance(value, bool): the type is bool
                    validation_function: Some(Arc::new(|_: &bool| Ok(true))),
                    ..ItemArgs::default()
                },
            );
            let other_stuff = WatchedGroup::new(vec![
                tracked(&job_id),
                tracked(&print_mode),
                tracked(&mbl),
                tracked(&flash_air),
            ]);

            // Telemetry
            let speed_multiplier = WatchedItem::new(
                "speed_multiplier",
                ItemArgs {
                    gather_function: gather(me, |p| p.get_speed_multiplier().map_err(raised)),
                    write_function: write(me, |p, v| {
                        p.set_telemetry(Telemetry {
                            speed: Some(*v),
                            ..Telemetry::default()
                        })
                    }),
                    validation_function: validate_static(PrinterPolling::validate_percent),
                    interval: Some(FAST_POLL_INTERVAL as f64),
                    ..ItemArgs::default()
                },
            );

            let flow_multiplier = WatchedItem::new(
                "flow_multiplier",
                ItemArgs {
                    gather_function: gather(me, |p| p.get_flow_multiplier().map_err(raised)),
                    write_function: write(me, |p, v| {
                        p.set_telemetry(Telemetry {
                            flow: Some(*v),
                            ..Telemetry::default()
                        })
                    }),
                    validation_function: validate_static(PrinterPolling::validate_percent),
                    interval: Some(FAST_POLL_INTERVAL as f64),
                    ..ItemArgs::default()
                },
            );

            // Print info can be autoreported or polled

            // Only the progress gets an interval
            // Its gatherer sets all the other values manually while other
            // get set in cascade, converted from sooner acquired values
            let print_progress = WatchedItem::new(
                "print_progress",
                ItemArgs {
                    gather_function: gather(me, PrinterPolling::get_print_info),
                    validation_function: validate_static(PrinterPolling::validate_progress),
                    write_function: write(me, |p, v| {
                        p.set_telemetry(Telemetry {
                            progress: Some(*v),
                            ..Telemetry::default()
                        })
                    }),
                    ..ItemArgs::default()
                },
            );

            let progress_broken = item("progress_broken");

            let time_remaining = WatchedItem::new(
                "time_remaining",
                ItemArgs {
                    validation_function: validate_static(PrinterPolling::validate_time_till),
                    write_function: write(me, |p, v| {
                        p.set_telemetry(Telemetry {
                            time_remaining: Some(*v),
                            ..Telemetry::default()
                        })
                    }),
                    ..ItemArgs::default()
                },
            );

            let time_broken = item("time_broken");

            let filament_change_in = WatchedItem::new(
                "filament_change_in",
                ItemArgs {
                    validation_function: validate_static(PrinterPolling::validate_time_till),
                    write_function: write(me, |p, v| {
                        p.set_telemetry(Telemetry {
                            filament_change_in: Some(*v),
                            ..Telemetry::default()
                        })
                    }),
                    on_fail_interval: None,
                    ..ItemArgs::default()
                },
            );

            let inaccurate_estimates = item("inaccurate_estimates");

            // M27 results
            // These are sometimes auto reported, but due to some technical
            // limitations, I'm not able to read them when auto reported
            let print_state = WatchedItem::new(
                "print_state",
                ItemArgs {
                    gather_function: gather(me, |p| p.get_m27().map_err(raised)),
                    interval: Some(FAST_POLL_INTERVAL as f64),
                    on_fail_interval: Some(SLOW_POLL_INTERVAL as f64),
                    ..ItemArgs::default()
                },
            );

            // short (8.3) folder names, long file name (52 chars)
            let mixed_path = WatchedItem::new("mixed_path", ItemArgs::default());

            let byte_position = WatchedItem::new("byte_position", ItemArgs::default());

            let progress_from_bytes = WatchedItem::new(
                "progress_from_bytes",
                ItemArgs {
                    write_function: write(me, PrinterPolling::set_progress_from_bytes),
                    ..ItemArgs::default()
                },
            );

            let sd_seconds_printing = WatchedItem::new(
                "sd_seconds_printing",
                ItemArgs {
                    write_function: write(me, |p, v| {
                        p.set_telemetry(Telemetry {
                            time_printing: Some(*v),
                            ..Telemetry::default()
                        })
                    }),
                    ..ItemArgs::default()
                },
            );

            let time_remaining_guesstimate = WatchedItem::new(
                "time_remaining_guesstimate",
                ItemArgs {
                    write_function: write(me, PrinterPolling::set_time_remaining_guesstimate),
                    ..ItemArgs::default()
                },
            );

            let total_filament = WatchedItem::new(
                "total_filament",
                ItemArgs {
                    gather_function: gather(me, |p| p.get_total_filament().map_err(raised)),
                    write_function: write(me, |p, v| {
                        p.set_telemetry(Telemetry {
                            total_filament: Some(*v),
                            ..Telemetry::default()
                        })
                    }),
                    on_fail_interval: Some(SLOW_POLL_INTERVAL as f64),
                    ..ItemArgs::default()
                },
            );

            let total_print_time = WatchedItem::new(
                "total_print_time",
                ItemArgs {
                    gather_function: gather(me, |p| p.get_total_print_time().map_err(raised)),
                    write_function: write(me, |p, v| {
                        p.set_telemetry(Telemetry {
                            total_print_time: Some(*v),
                            ..Telemetry::default()
                        })
                    }),
                    on_fail_interval: Some(SLOW_POLL_INTERVAL as f64),
                    ..ItemArgs::default()
                },
            );

            let telemetry = WatchedGroup::new(vec![
                tracked(&speed_multiplier),
                tracked(&flow_multiplier),
                tracked(&print_progress),
                tracked(&time_remaining),
                tracked(&filament_change_in),
                tracked(&print_state),
                tracked(&mixed_path),
                tracked(&byte_position),
                tracked(&progress_from_bytes),
                tracked(&time_remaining_guesstimate),
                tracked(&sd_seconds_printing),
                tracked(&total_filament),
                tracked(&total_print_time),
                tracked(&progress_broken),
                tracked(&time_broken),
                tracked(&inaccurate_estimates),
            ]);

            let mut group = |result: Result<Arc<WatchedGroup>, PyErr>| {
                result.unwrap_or_else(|error| {
                    group_error.get_or_insert(error);
                    WatchedGroup::new(vec![]).expect("an empty group")
                })
            };
            let printer_info = group(printer_info);
            let other_stuff = group(other_stuff);
            let telemetry = group(telemetry);

            PrinterPolling {
                item_updater: ItemUpdater::new(Self::ITEM_UPDATER_QUIT_INTERVAL),
                serial_queue,
                printer,
                model,
                telemetry_passer,
                job,
                sd_card,
                conditions,
                network_info,
                printer_type,
                firmware_version,
                nozzle_diameter,
                serial_number,
                sheet_settings,
                active_sheet,
                mmu_connected,
                mmu_version,
                printer_info,
                info_to_send: AtomicBool::new(false),
                job_id,
                print_mode,
                mbl,
                flash_air,
                other_stuff,
                speed_multiplier,
                flow_multiplier,
                print_progress,
                progress_broken,
                time_remaining,
                time_broken,
                filament_change_in,
                inaccurate_estimates,
                print_state,
                mixed_path,
                byte_position,
                progress_from_bytes,
                sd_seconds_printing,
                time_remaining_guesstimate,
                total_filament,
                total_print_time,
                telemetry,
                job_receivers: Mutex::new(vec![]),
            }
        });
        if let Some(error) = group_error {
            return Err(error);
        }
        polling.connect_and_add()?;
        Ok(polling)
    }

    /// The signal connections and `add_item` calls of `__init__` (`:121-369`), in its order.
    fn connect_and_add(self: &Arc<Self>) -> Result<(), PyErr> {
        let me = Arc::downgrade(self);
        let updater = &self.item_updater;

        self.printer_type
            .became_valid_signal
            .connect(&receiver(&me, |p, _| p.printer_type_became_valid()), false);
        self.printer_type.val_err_timeout_signal.connect(
            &receiver(&me, |p, _| p.set_condition(p.conditions.id, CondState::Nok)),
            false,
        );

        self.firmware_version.became_valid_signal.connect(
            &receiver(&me, |p, _| p.firmware_version_became_valid()),
            false,
        );
        self.firmware_version.val_err_timeout_signal.connect(
            &receiver(&me, |p, _| p.set_condition(p.conditions.fw, CondState::Nok)),
            false,
        );

        self.serial_number.became_valid_signal.connect(
            &receiver(&me, |p, _| p.set_condition(p.conditions.sn, CondState::Ok)),
            false,
        );
        self.serial_number.val_err_timeout_signal.connect(
            &receiver(&me, |p, _| p.set_condition(p.conditions.sn, CondState::Nok)),
            false,
        );

        self.mmu_connected
            .became_valid_signal
            .connect(&receiver(&me, |p, _| p.mmu_connected_became_valid()), false);

        self.mmu_version
            .became_valid_signal
            .connect(&receiver(&me, |p, _| p.printer_info_became_valid()), false);

        updater.add_item(&self.network_info, false)?;
        updater.add_item(&self.printer_type, false)?;
        updater.add_item(&self.firmware_version, false)?;
        updater.add_item(&self.nozzle_diameter, false)?;
        updater.add_item(&self.serial_number, false)?;
        updater.add_item(&self.sheet_settings, false)?;
        updater.add_item(&self.active_sheet, false)?;
        updater.add_item(&self.mmu_connected, false)?;

        updater.add_item(&self.mmu_version, false)?;

        // TODO: Put this outside
        // every printer info item but "active_sheet" and "sheet_settings"
        fn mark<A: 'static>(me: &Weak<PrinterPolling>) -> Arc<Receiver<A>> {
            receiver(me, |p, _: &A| p.mark_for_send())
        }
        self.network_info
            .value_changed_signal
            .connect(&mark(&me), false);
        self.printer_type
            .value_changed_signal
            .connect(&mark(&me), false);
        self.firmware_version
            .value_changed_signal
            .connect(&mark(&me), false);
        self.nozzle_diameter
            .value_changed_signal
            .connect(&mark(&me), false);
        self.serial_number
            .value_changed_signal
            .connect(&mark(&me), false);
        self.mmu_connected
            .value_changed_signal
            .connect(&mark(&me), false);

        self.printer_info
            .became_valid_signal
            .connect(&receiver(&me, |p, _| p.printer_info_became_valid()), false);

        // Other stuff

        self.job_id.became_valid_signal.connect(
            &receiver(&me, |p, _| {
                p.set_condition(p.conditions.job_id, CondState::Ok)
            }),
            false,
        );
        self.job_id.val_err_timeout_signal.connect(
            &receiver(&me, |p, _| {
                p.set_condition(p.conditions.job_id, CondState::Nok)
            }),
            false,
        );

        updater.add_item(&self.job_id, false)?;
        updater.add_item(&self.print_mode, false)?;
        updater.add_item(&self.mbl, false)?;
        updater.add_item(&self.flash_air, false)?;

        updater.set_value(&self.flash_air, false)?;
        // Make silent the default for when we fail to get the value in time
        updater.set_value(&self.print_mode, PrintMode::Silent)?;

        // Telemetry

        self.print_progress
            .validation_error_signal
            .connect(&receiver(&me, |p, _| p.set_progress_broken(true)), false);
        self.print_progress
            .became_valid_signal
            .connect(&receiver(&me, |p, _| p.set_progress_broken(false)), false);

        self.time_remaining
            .validation_error_signal
            .connect(&receiver(&me, |p, _| p.set_time_broken(true)), false);
        self.time_remaining
            .value_changed_signal
            .connect(&receiver(&me, |p, _| p.set_time_broken(false)), false);

        self.filament_change_in.validation_error_signal.connect(
            &receiver(&me, |p, _| {
                let _ = p
                    .telemetry_passer
                    .reset_value(&["filament_change_in".to_owned()]);
            }),
            false,
        );

        self.time_broken
            .value_changed_signal
            .connect(&receiver(&me, |p, _| p.infer_estimate_accuracy()), false);
        self.speed_multiplier
            .value_changed_signal
            .connect(&receiver(&me, |p, _| p.infer_estimate_accuracy()), false);
        self.inaccurate_estimates.value_changed_signal.connect(
            &receiver(&me, |p, value: &bool| {
                p.set_telemetry(Telemetry {
                    inaccurate_estimates: Some(*value),
                    ..Telemetry::default()
                })
            }),
            false,
        );

        self.byte_position.value_changed_signal.connect(
            &receiver(&me, |p, value: &(i64, i64)| {
                p.get_progress_from_byte_position(*value)
            }),
            false,
        );

        self.byte_position
            .value_changed_signal
            .connect(&receiver(&me, |p, _| p.guess_time_remaining()), false);
        self.sd_seconds_printing
            .value_changed_signal
            .connect(&receiver(&me, |p, _| p.guess_time_remaining()), false);

        for item in [
            &self.speed_multiplier,
            &self.flow_multiplier,
            &self.print_progress,
            &self.time_remaining,
            &self.filament_change_in,
        ] {
            updater.add_item(item, false)?;
        }
        updater.add_item(&self.print_state, false)?;
        updater.add_item(&self.mixed_path, false)?;
        updater.add_item(&self.byte_position, false)?;
        updater.add_item(&self.progress_from_bytes, false)?;
        updater.add_item(&self.time_remaining_guesstimate, false)?;
        updater.add_item(&self.sd_seconds_printing, false)?;
        updater.add_item(&self.total_filament, false)?;
        updater.add_item(&self.total_print_time, false)?;
        updater.add_item(&self.progress_broken, false)?;
        updater.add_item(&self.time_broken, false)?;
        updater.add_item(&self.inaccurate_estimates, false)?;

        self.invalidate_printer_info()
    }

    /// `InfoGroup.mark_for_send()` (`:79-81`): Marks printer info for sending
    pub fn mark_for_send(&self) {
        self.info_to_send.store(true, Ordering::SeqCst);
    }

    /// `self.telemetry_passer.set_telemetry(telemetry)`
    fn set_telemetry(&self, telemetry: Telemetry) {
        let _ = self.telemetry_passer.set_telemetry(&telemetry);
    }

    /// `X.state = state` of a condition
    fn set_condition(&self, condition: Condition, state: CondState) {
        let _ = condition.set_state(state);
    }

    /// `start()` (`:371-373`): Starts the item updater
    pub fn start(&self) -> Result<(), PyErr> {
        self.item_updater.start()
    }

    /// `stop()` (`:375-377`): Stops the item updater
    pub fn stop(&self) {
        self.item_updater.stop();
    }

    /// `wait_stopped()` (`:379-381`): Waits for the item updater to stop
    pub fn wait_stopped(&self) -> Result<(), PyErr> {
        self.item_updater.wait_stopped()
    }

    /// `invalidate_printer_info()` (`:383-390`): Invalidates all unnecessary watched items
    pub fn invalidate_printer_info(&self) -> Result<(), PyErr> {
        self.disable_group(&self.telemetry)?;
        self.disable_group(&self.other_stuff)?;
        self.disable_group(&self.printer_info)?;
        self.item_updater.disable(&self.mmu_version)?;

        self.item_updater.enable(&self.printer_type)
    }

    /// `item_updater.disable(item)` for each item of a group.
    fn disable_group(&self, group: &WatchedGroup) -> Result<(), PyErr> {
        for item in group.iter() {
            self.item_updater.disable_dyn(item)?;
        }
        Ok(())
    }

    /// `item_updater.enable(item)` for each item of a group.
    fn enable_group(&self, group: &WatchedGroup) -> Result<(), PyErr> {
        for item in group.iter() {
            self.item_updater.enable_dyn(item)?;
        }
        Ok(())
    }

    /// `invalidate_network_info()` (`:392-394`): Invalidates just the network info
    pub fn invalidate_network_info(&self) -> Result<(), PyErr> {
        self.item_updater.invalidate(&self.network_info)
    }

    /// `invalidate_serial_number()` (`:396-398`): Invalidates just the serial number
    pub fn invalidate_serial_number(&self) -> Result<(), PyErr> {
        self.item_updater.invalidate(&self.serial_number)
    }

    /// `invalidate_mbl()` (`:400-402`): Invalidates the mbl_data, so it will get updated.
    pub fn invalidate_mbl(&self) -> Result<(), PyErr> {
        self.item_updater.invalidate(&self.mbl)
    }

    /// `invalidate_statistics()` (`:404-407`): Invalidates the statistics, so they get updated.
    pub fn invalidate_statistics(&self) -> Result<(), PyErr> {
        self.item_updater.invalidate(&self.total_filament)?;
        self.item_updater.invalidate(&self.total_print_time)
    }

    /// `schedule_printer_type_invalidation()` (`:409-412`): Marks printer_type gor gathering in
    /// X seconds
    pub fn schedule_printer_type_invalidation(&self) -> Result<(), PyErr> {
        self.item_updater.schedule_invalidation(
            &self.printer_type,
            Some(SLOW_POLL_INTERVAL as f64),
            false,
        )
    }

    /// `_change_interval(item, interval)` (`:414-420`): Changes the item interval and schedules
    /// depending on the new one
    fn change_interval<V: WatchedValue>(
        &self,
        item: &Arc<WatchedItem<V>>,
        interval: Option<f64>,
    ) -> Result<(), PyErr> {
        item.state.lock().unwrap().interval = interval;
        match interval {
            None => self.item_updater.cancel_scheduled_invalidation(item),
            Some(_) => self.item_updater.schedule_invalidation(item, None, false),
        }
    }

    /// `polling_not_ok()` (`:422-431`): Stops polling of some values
    pub fn polling_not_ok(&self) -> Result<(), PyErr> {
        let slow = Some(SLOW_POLL_INTERVAL as f64);
        self.change_interval(&self.nozzle_diameter, None)?;
        self.change_interval(&self.flow_multiplier, slow)?;
        self.change_interval(&self.speed_multiplier, slow)?;
        self.change_interval(&self.print_progress, slow)?;
        self.change_interval(&self.sheet_settings, None)?;
        self.change_interval(&self.active_sheet, None)?;
        self.change_interval(&self.flash_air, None)?;
        self.change_interval(&self.printer_type, None)
    }

    /// `polling_ok()` (`:433-442`): Re-starts polling of some values
    pub fn polling_ok(&self) -> Result<(), PyErr> {
        let fast = Some(FAST_POLL_INTERVAL as f64);
        let slow = Some(SLOW_POLL_INTERVAL as f64);
        let very_slow = Some(VERY_SLOW_POLL_INTERVAL as f64);
        self.change_interval(&self.nozzle_diameter, slow)?;
        self.change_interval(&self.flow_multiplier, fast)?;
        self.change_interval(&self.speed_multiplier, fast)?;
        self.change_interval(&self.print_progress, None)?;
        self.change_interval(&self.sheet_settings, very_slow)?;
        self.change_interval(&self.active_sheet, slow)?;
        self.change_interval(&self.flash_air, very_slow)?;
        self.change_interval(&self.printer_type, very_slow)
    }

    /// `ensure_job_id()` (`:444-458`): This is an oddball, I don't have anything able to ensure
    /// the job_id stays in sync, I cannot wait for it, that would block the read thread. I cannot
    /// just write it either, I wouldn't know if it failed.
    pub fn ensure_job_id(self: &Arc<Self>) -> Result<(), PyErr> {
        let me = Arc::downgrade(self);
        let holder: Arc<Mutex<Option<Arc<Receiver<Arc<WatchedItem<i64>>>>>>> =
            Arc::new(Mutex::new(None));
        let own = holder.clone();
        let job_became_valid: Arc<Receiver<Arc<WatchedItem<i64>>>> =
            Arc::new(move |item: &Arc<WatchedItem<i64>>| {
                let Some(polling) = me.upgrade() else {
                    return;
                };
                if let Some(this) = own.lock().unwrap().take() {
                    polling.job_id.became_valid_signal.disconnect(&this);
                    polling
                        .job_receivers
                        .lock()
                        .unwrap()
                        .retain(|kept| !Arc::ptr_eq(kept, &this));
                }
                let local = polling.job.data.lock().unwrap().job_id;
                if local != item.value() {
                    // log.warning("Job id on the printer: %s differs from the local one: %s!")
                    let _ = polling.job.write();
                    let _ = polling.ensure_job_id();
                }
            });
        *holder.lock().unwrap() = Some(job_became_valid.clone());

        self.item_updater
            .schedule_invalidation(&self.job_id, Some(1.0), false)?;
        self.job_id
            .became_valid_signal
            .connect(&job_became_valid, false);
        self.job_receivers.lock().unwrap().push(job_became_valid);
        Ok(())
    }

    // -- Gather --

    /// `should_wait()` (`:461-463`): Gather helper returning if the component is still running
    pub fn should_wait(&self) -> bool {
        self.item_updater.running()
    }

    /// `do_matchable(gcode, regex, to_front=False, has_to_match=True)` (`:465-477`): Analog to
    /// the command one, as the getters do this over and over again
    pub fn do_matchable(
        &self,
        gcode: &str,
        regex: &Regex,
        to_front: bool,
        has_to_match: bool,
    ) -> Result<Arc<Match>, PyErr> {
        let instruction = enqueue_matchable(
            self.serial_queue.as_ref(),
            gcode,
            regex,
            to_front,
            false,
            has_to_match,
        )?;
        wait_for_instruction(instruction.as_ref(), &|| self.should_wait(), None, None);
        instruction
            .r#match(0)
            .ok_or_else(|| runtime_error("Printer responded with something unexpected"))
    }

    /// `do_multimatch(gcode, regex, to_front=False)` (`:479-488`): Send an instruction with
    /// multiple lines as output
    pub fn do_multimatch(
        &self,
        gcode: &str,
        regex: &Regex,
        to_front: bool,
    ) -> Result<Vec<Arc<Match>>, PyErr> {
        let instruction = enqueue_matchable(
            self.serial_queue.as_ref(),
            gcode,
            regex,
            to_front,
            false,
            true,
        )?;
        wait_for_instruction(instruction.as_ref(), &|| self.should_wait(), None, None);
        let matches = instruction.get_matches();
        if matches.is_empty() {
            return Err(runtime_error(&format!(
                "There are no matches for {gcode}. That is weird."
            )));
        }
        Ok(matches)
    }

    /// `_get_network_info()` (`:490-518`): Gets the mac and ip addresses and packages them into
    /// an object.
    pub fn get_network_info(&self) -> Result<Value, PyErr> {
        let mut network_info = NetworkInfo::default();
        let ip_data = {
            let model = self.model.lock().unwrap();
            Model::get(&model.ip_updater, "ip_updater")?.clone()
        };
        let ip_data = ip_data.lock().unwrap().clone();
        if ip_data.local_ip.is_some() {
            if ip_data.is_wireless {
                // log.debug("WIFI - mac: %s", ip_data.mac)
                network_info.wifi_ipv4 = ip_data.local_ip.clone();
                network_info.wifi_ipv6 = ip_data.local_ip6.clone();
                network_info.wifi_mac = ip_data.mac.clone();
                network_info.wifi_ssid = ip_data.ssid.clone();
                network_info.lan_ipv4 = None;
                network_info.lan_ipv6 = None;
                network_info.lan_mac = None;
            } else {
                // log.debug("LAN - mac: %s", ip_data.mac)
                network_info.lan_ipv4 = ip_data.local_ip.clone();
                network_info.lan_ipv6 = ip_data.local_ip6.clone();
                network_info.lan_mac = ip_data.mac.clone();
                network_info.wifi_ipv4 = None;
                network_info.wifi_ipv6 = None;
                network_info.wifi_mac = None;
                network_info.wifi_ssid = None;
            }

            network_info.hostname = ip_data.hostname.clone();
            network_info.username = ip_data.username.clone();
            network_info.digest = ip_data.digest.clone();
        }

        Ok(Value::Object(network_info.dict(false)))
    }

    /// `_get_printer_type()` (`:520-528`): Gets the printer code using the M862.2 Q gcode.
    pub fn get_printer_type(&self) -> Result<i64, PyErr> {
        let r#match = self.do_matchable("M862.2 Q", &PRINTER_TYPE_REGEX, true, true)?;
        let code = py_int(r#match.named("code"))?;
        let mmu_connected = code == MMU3_TYPE_CODE;
        self.item_updater
            .set_value(&self.mmu_connected, mmu_connected)?;
        Ok(code)
    }

    /// `_get_firmware_version()` (`:530-533`): Try to get firmware version from the printer.
    pub fn get_firmware_version(&self) -> Result<String, PyErr> {
        let r#match = self.do_matchable("PRUSA Fir", &FW_REGEX, true, true)?;
        Ok(r#match.named("version").unwrap_or_default().to_owned())
    }

    /// `_get_nozzle_diameter()` (`:535-538`): Gets the printers nozzle diameter using M862.1 Q
    pub fn get_nozzle_diameter(&self) -> Result<f64, PyErr> {
        let r#match = self.do_matchable("M862.1 Q", &NOZZLE_REGEX, true, true)?;
        let size = r#match.named("size").unwrap_or_default();
        size.parse::<f64>().map_err(|_| {
            PyErr::ValueError(format!(
                "could not convert string to float: {}",
                repr_str(size)
            ))
        })
    }

    /// `_get_serial_number()` (`:540-554`): Returns the SN regex match
    pub fn get_serial_number(&self) -> Result<String, PyErr> {
        // If we're connected through USB and we know the SN, use that one
        let serial_port = {
            let model = self.model.lock().unwrap();
            let serial_adapter = Model::get(&model.serial_adapter, "serial_adapter")?.clone();
            drop(model);
            let using_port = serial_adapter.lock().unwrap().using_port.clone();
            using_port
        };
        if let Some(sn) = serial_port.and_then(|port| port.lock().unwrap().sn.clone()) {
            // except RuntimeError: pass
            if let Ok(true) = self.validate_serial_number(&sn) {
                return Ok(sn);
            }
        }
        // Do not ask MK2.5 for its SN, it would break serial communications
        let type_ = self.printer.type_();
        if type_.is_none_or(|t| MK25_PRINTERS.contains(&t)) {
            return Ok(String::new());
        }
        let r#match = self.do_matchable("PRUSA SN", &SN_REGEX, true, true)?;
        Ok(r#match.named("sn").unwrap_or_default().to_owned())
    }

    /// `_get_sheet_settings()` (`:556-587`): Gets all the sheet settings from the EEPROM
    pub fn get_sheet_settings(&self) -> Result<Vec<Sheet>, PyErr> {
        // TODO: How do we deal with default settings?
        let matches =
            self.do_multimatch(&d3(EEPROMParams::SheetSettings)?, &D3_OUTPUT_REGEX, true)?;

        let mut sheets: Vec<Sheet> = vec![];
        let mut str_data = String::new();
        for r#match in &matches {
            str_data += &r#match.named("data").unwrap_or_default().replace(' ', "");
        }

        let data = fromhex(&str_data)?;
        for i in (0..8 * 11).step_by(11) {
            let sheet_data: Vec<u8> = data.iter().skip(i).take(11).copied().collect();

            // struct.unpack("H", sheet_data[7:9]): native, little-endian on the hosts we run on
            let unpack_error = || {
                PyErr::Other(
                    "struct.error",
                    "unpack requires a buffer of 2 bytes".to_owned(),
                )
            };
            let (Some(low), Some(high)) = (sheet_data.get(7), sheet_data.get(8)) else {
                return Err(unpack_error());
            };
            let z_offset_u16 = u16::from_le_bytes([*low, *high]) as i64;
            let max_uint16: i64 = (1 << 16) - 1;
            let z_offset_workaround = if z_offset_u16 == 0 || z_offset_u16 == max_uint16 {
                max_uint16
            } else {
                z_offset_u16 - 1
            };
            let z_offset = (z_offset_workaround - max_uint16) as f64 / 400.0;

            let name_bytes = &sheet_data[..7.min(sheet_data.len())];
            if !name_bytes.is_ascii() {
                return Err(PyErr::Other(
                    "UnicodeDecodeError",
                    "'ascii' codec can't decode byte".to_owned(),
                ));
            }
            let byte = |index: usize| -> Result<i64, PyErr> {
                sheet_data.get(index).map(|b| *b as i64).ok_or_else(|| {
                    PyErr::Other(
                        "struct.error",
                        "unpack requires a buffer of 1 bytes".to_owned(),
                    )
                })
            };
            sheets.push(Sheet {
                name: String::from_utf8_lossy(name_bytes).into_owned(),
                z_offset,
                bed_temp: byte(9)?,
                pinda_temp: byte(10)?,
            });
        }

        Ok(sheets)
    }

    /// `get_active_sheet()` (`:589-598`): Gets the active sheet from the EEPROM
    pub fn get_active_sheet(&self) -> Result<i64, PyErr> {
        let r#match = self.do_matchable(
            &d3(EEPROMParams::ActiveSheet)?,
            &D3_OUTPUT_REGEX,
            true,
            true,
        )?;

        let str_data = r#match.named("data").unwrap_or_default().replace(' ', "");
        let data = fromhex(&str_data)?;
        // struct.unpack("B", data): exactly one byte
        if data.len() != 1 {
            return Err(PyErr::Other(
                "struct.error",
                "unpack requires a buffer of 1 bytes".to_owned(),
            ));
        }
        Ok(data[0] as i64)
    }

    /// `_get_mmu_version()` (`:600-613`): Gets the mmu_version
    pub fn get_mmu_version(&self) -> Result<String, PyErr> {
        let major_match = self.do_matchable("M707 A0x00", &MMU_MAJOR_REGEX, false, false)?;
        let minor_match = self.do_matchable("M707 A0x01", &MMU_MINOR_REGEX, false, false)?;
        let revision_match = self.do_matchable("M707 A0x02", &MMU_REVISION_REGEX, false, false)?;
        let build_match = self.do_matchable("M707 A0x03", &MMU_BUILD_REGEX, false, false)?;
        let numbers = [major_match, minor_match, revision_match, build_match]
            .iter()
            .map(|m| py_int16(m.named("number").unwrap_or_default()).map(|n| n.to_string()))
            .collect::<Result<Vec<String>, PyErr>>()?;
        Ok(format!("{}+{}", numbers[..3].join("."), numbers[3]))
    }

    /// `_get_job_id()` (`:615-620`): Gets the current job_id from the printer
    pub fn get_job_id(&self) -> Result<i64, PyErr> {
        let r#match = self.do_matchable(&d3(EEPROMParams::JobId)?, &D3_OUTPUT_REGEX, true, true)?;
        py_int16(&r#match.named("data").unwrap_or_default().replace(' ', ""))
    }

    /// `_get_mbl()` (`:622-640`): Gets the current MBL data
    pub fn get_mbl(&self) -> Result<Value, PyErr> {
        let matches = self.do_multimatch("M420", &MBL_REGEX, true)?;
        let groups = &matches[0];

        let mut data = Map::new();
        if groups.named("no_mbl").is_none() {
            let num_x = py_int(groups.named("num_x"))?;
            let num_y = py_int(groups.named("num_y"))?;
            data.insert("shape".to_owned(), json!([num_x, num_y]));
            let mut values: Vec<Value> = vec![];
            for r#match in matches.iter().skip(1) {
                let line = r#match.named("mbl_row").unwrap_or_default();
                for val in line.split_whitespace() {
                    let value: f64 = val.parse().map_err(|_| {
                        PyErr::ValueError(format!(
                            "could not convert string to float: {}",
                            repr_str(val)
                        ))
                    })?;
                    values.push(json!(value));
                }
            }
            data.insert("data".to_owned(), Value::Array(values));
        }
        Ok(Value::Object(data))
    }

    /// `_get_flash_air()` (`:642-646`): Determines if the Flash Air functionality is on
    pub fn get_flash_air(&self) -> Result<bool, PyErr> {
        let r#match =
            self.do_matchable(&d3(EEPROMParams::FlashAir)?, &D3_OUTPUT_REGEX, false, true)?;
        Ok(r#match.named("data") == Some("01"))
    }

    /// `_get_print_mode()` (`:648-654`): Gets the print mode from the printer
    pub fn get_print_mode(&self) -> Result<PrintMode, PyErr> {
        let r#match =
            self.do_matchable(&d3(EEPROMParams::PrintMode)?, &D3_OUTPUT_REGEX, true, true)?;
        let index = py_int16(&r#match.named("data").unwrap_or_default().replace(' ', ""))?;
        PRINT_MODE_ID_PAIRING
            .iter()
            .find(|(known, _)| *known == index)
            .map(|(_, mode)| *mode)
            .ok_or_else(|| PyErr::KeyError(index.to_string()))
    }

    /// `_get_speed_multiplier()` (`:656-658`)
    pub fn get_speed_multiplier(&self) -> Result<i64, PyErr> {
        let r#match = self.do_matchable("M220", &PERCENT_REGEX, false, true)?;
        py_int(r#match.named("percent"))
    }

    /// `_get_flow_multiplier()` (`:660-662`)
    pub fn get_flow_multiplier(&self) -> Result<i64, PyErr> {
        let r#match = self.do_matchable("M221", &PERCENT_REGEX, false, true)?;
        py_int(r#match.named("percent"))
    }

    /// `_get_print_info()` (`:664-670`): Polls the print info, but instead of returning it, it
    /// uses another method, that will eventually set it
    pub fn get_print_info(&self) -> Result<i64, GatherError> {
        let matches = self
            .do_multimatch("M73", &PRINT_INFO_REGEX, false)
            .map_err(raised)?;
        self.print_info_handler(&matches).map_err(raised)?;

        Err(GatherError::SideEffectOnly)
    }

    /// `_get_m27()` (`:672-691`): Polls M27, sets all values got from it manually, and returns
    /// its own
    pub fn get_m27(&self) -> Result<Option<PrintState>, PyErr> {
        let matches = self.do_multimatch("M27 P", &M27_OUTPUT_REGEX, true)?;

        if matches.len() >= 3 {
            self.parse_sd_seconds_printing(&matches[2])?;
        }

        if matches.len() >= 2 {
            self.parse_byte_position(&matches[1])?;
        }

        if let Some(first_match) = matches.first() {
            self.parse_mixed_path(first_match)?;
            return Ok(Self::parse_print_state(first_match));
        }

        Err(runtime_error("Failed to gather print info"))
    }

    /// `_parse_print_state(groups)` (`:693-700`): Parse a printer tracked state depending on
    /// which match group is present
    pub fn parse_print_state(groups: &Match) -> Option<PrintState> {
        PRINT_STATE_PAIRING
            .iter()
            .find(|(group, _)| groups.named(group).is_some())
            .map(|(_, state)| *state)
    }

    /// `_parse_mixed_path(groups)` (`:702-706`): Here we get a printer print state and if
    /// printing a mixed length path of the file being printed from the SD card
    fn parse_mixed_path(&self, groups: &Match) -> Result<(), PyErr> {
        if let Some(sdn_lfn) = groups.named("sdn_lfn") {
            self.item_updater
                .set_value(&self.mixed_path, sdn_lfn.to_owned())?;
        }
        Ok(())
    }

    /// `_parse_byte_position(groups)` (`:708-711`): Gets the byte position of the file being sd
    /// printed
    fn parse_byte_position(&self, groups: &Match) -> Result<(), PyErr> {
        let byte_position = (
            py_int(groups.named("current"))?,
            py_int(groups.named("sum"))?,
        );
        self.item_updater
            .set_value(&self.byte_position, byte_position)
    }

    /// `_parse_sd_seconds_printing(groups)` (`:713-718`): Gets the time for which we've been
    /// printing already
    fn parse_sd_seconds_printing(&self, groups: &Match) -> Result<(), PyErr> {
        let hours = py_int(groups.named("hours"))?;
        let minutes = py_int(groups.named("minutes"))?;
        // timedelta(hours=..., minutes=...).seconds: the seconds within the last day
        let total = hours * 3600 + minutes * 60;
        let seconds = total.rem_euclid(86400);
        self.item_updater
            .set_value(&self.sd_seconds_printing, seconds)
    }

    /// `_get_progress_from_byte_position(value)` (`:720-724`): Gets a progress value out of byte
    /// position
    fn get_progress_from_byte_position(&self, (current, total): (i64, i64)) {
        if total == 0 {
            // (current / total): ZeroDivisionError, the receiver fails
            return;
        }
        let progress = ((current as f64 / total as f64) * 100.0) as i64;
        let _ = self
            .item_updater
            .set_value(&self.progress_from_bytes, progress);
    }

    /// `_guess_time_remaining(_)` (`:726-748`): Tracking is nonexistant, guess a time_remaining
    /// value. I'd just write out "On Friday" but people don't like that
    fn guess_time_remaining(&self) {
        if self.time_broken.value() != Some(true) {
            return;
        }
        if !self.sd_seconds_printing.state.lock().unwrap().valid {
            return;
        }
        let Some(sd_seconds_printing) = self.sd_seconds_printing.value() else {
            return;
        };
        let progress = if self.progress_broken.value() == Some(true) {
            if !self.progress_from_bytes.state.lock().unwrap().valid {
                return;
            }
            self.progress_from_bytes.value()
        } else {
            if !self.print_progress.state.lock().unwrap().valid {
                return;
            }
            self.print_progress.value()
        };
        let Some(progress) = progress else {
            return;
        };
        if progress == 0 {
            return;
        }
        let percent_remaining = 100 - progress;
        let multiplier = percent_remaining as f64 / progress as f64;
        let guesstimation = sd_seconds_printing as f64 * multiplier;
        let _ = self
            .item_updater
            .set_value(&self.time_remaining_guesstimate, guesstimation);
    }

    /// `print_info_handler(sender, matches)` (`:750-810`): One special handler supporting
    /// polling and spontaneous unsolicited reporting of progress and minutes remaining
    pub fn print_info_handler(&self, matches: &[Arc<Match>]) -> Result<(), PyErr> {
        let mut silent = PrintInfo::default();
        let mut normal = PrintInfo::default();
        for groups in matches {
            let mut info = PrintInfo {
                progress: py_int(groups.named("progress"))?,
                ..PrintInfo::default()
            };
            // Convert both time values to seconds and adjust by print speed
            let secs_remaining_unadjusted = py_int(groups.named("remaining"))? * 60;
            info.remaining = self.speed_adjust_time_value(secs_remaining_unadjusted);
            let secs_change_in_unadjusted = py_int(groups.named("change_in"))? * 60;
            info.filament_change_in = self.speed_adjust_time_value(secs_change_in_unadjusted);

            // except ValueError: pass
            if let Ok(valid) = Self::validate_progress(&info.progress) {
                info.valid = valid;
            }

            let mode = groups.named("mode");
            if mode == Some(PrintMode::Silent.value()) {
                silent = info;
            } else if mode == Some(PrintMode::Normal.value()) {
                normal = info;
            }
        }

        let mut use_normal = false;

        if self.print_mode.value() == Some(PrintMode::Normal) {
            if !normal.valid && silent.valid {
                // log.warning("We are in normal mode but only silent print "
                //             "tracking info is valid. That's weird")
            } else {
                use_normal = true;
            }
        } else if !silent.valid {
            // The file must have been sliced in a semi-compatible slicer
            use_normal = true;
        }
        // Yes, this solution ignores MK25 auto mode. Sorry

        // Gladly reports even the wrong values
        // just to set off handlers that depend on the validation failing
        let info = if use_normal { normal } else { silent };
        self.item_updater
            .set_value(&self.print_progress, info.progress)?;
        self.item_updater
            .set_value(&self.time_remaining, info.remaining)?;
        self.item_updater
            .set_value(&self.filament_change_in, info.filament_change_in)
    }

    // -- From other watched items --

    /// `_speed_adjust_time_value(value)` (`:813-824`): Multiplies tha value by the inverse of
    /// the speed multiplier
    fn speed_adjust_time_value(&self, value: i64) -> i64 {
        let speed = self.model.lock().unwrap().latest_telemetry.speed;
        let speed_multiplier = match speed {
            Some(speed) => speed as f64 / 100.0,
            None => 1.0,
        };
        let inverse_speed_multiplier = 1.0 / speed_multiplier;

        // log.debug("Secs without speed scaling %s, secs otherwise %s", value, adjusted_value)
        (value as f64 * inverse_speed_multiplier) as i64
    }

    /// `_eeprom_little_endian_uint32(dcode)` (`:826-832`): Reads and decodes the D-Code
    /// specified little-endian uint32_t eeprom variable
    fn eeprom_little_endian_uint32(&self, dcode: &str) -> Result<i64, PyErr> {
        let r#match = self.do_matchable(dcode, &D3_OUTPUT_REGEX, true, true)?;
        Ok(parse_little_endian_uint32(r#match.named("data").unwrap_or_default())? as i64)
    }

    /// `_get_total_filament()` (`:834-838`): Gets the total filament used from the eeprom
    pub fn get_total_filament(&self) -> Result<i64, PyErr> {
        let total_filament = self.eeprom_little_endian_uint32(&d3(EEPROMParams::TotalFilament)?)?;
        Ok(total_filament * 1000)
    }

    /// `_get_total_print_time()` (`:840-844`): Gets the total print time from the eeprom
    pub fn get_total_print_time(&self) -> Result<i64, PyErr> {
        let total_minutes = self.eeprom_little_endian_uint32(&d3(EEPROMParams::TotalPrintTime)?)?;
        Ok(total_minutes * 60)
    }

    // -- Validate --

    /// `_validate_serial_number(value)` (`:848-858`): Validates the serial number, throws error
    /// because a more descriptive error message can be shown this way
    pub fn validate_serial_number(&self, value: &str) -> Result<bool, PyErr> {
        if re_match(&VALID_SN_REGEX, value).is_none() {
            return Ok(false);
        }

        if let Some(sn) = self.printer.sn() {
            if value != sn {
                // log.error("The new serial number is different from the old one!")
                return Err(runtime_error(&format!(
                    "Serial numbers differ. Original: {sn} new one: {value}."
                )));
            }
        }
        Ok(true)
    }

    /// `_validate_printer_type(value)` (`:860-872`): Validates the printer type, throws error
    /// because a more descriptive error message can be shown this way
    pub fn validate_printer_type(&self, value: &i64) -> Result<bool, PyErr> {
        let Some((_, printer_type)) = PRINTER_TYPES.iter().find(|(code, _)| code == value) else {
            return Err(PyErr::ValueError(format!(
                "The printer with type {value} is not supported"
            )));
        };

        if let Some(current) = self.printer.type_() {
            if *printer_type != current {
                // log.error("The printer type changed while running.")
                return Err(runtime_error(&format!(
                    "Printer type cannot change! Original: {current} current: {value}."
                )));
            }
        }

        Ok(true)
    }

    /// `_validate_fw_version(value)` (`:874-880`): Validates that the printer fw version is up
    /// to date enough
    pub fn validate_fw_version(value: &String) -> Result<bool, PyErr> {
        let without_buildnumber = value.split('-').next().unwrap_or_default();
        if release_version(without_buildnumber)? < release_version(MINIMAL_FIRMWARE)? {
            return Err(PyErr::ValueError(
                "The printer firmware is outdated".to_owned(),
            ));
        }
        Ok(true)
    }

    /// `_validate_mbl(value)` (`:882-892`): Validates the mesh bed leveling data
    pub fn validate_mbl(value: &Value) -> Result<bool, PyErr> {
        let shape = value
            .get("shape")
            .and_then(Value::as_array)
            .ok_or_else(|| PyErr::KeyError(repr_str("shape")))?;
        let (num_x, num_y) = match shape.as_slice() {
            [x, y] => (x.as_i64().unwrap_or(0), y.as_i64().unwrap_or(0)),
            _ => {
                return Err(PyErr::ValueError("not enough values to unpack".to_owned()));
            }
        };
        let number_of_points = num_x * num_y;
        let data = value
            .get("data")
            .and_then(Value::as_array)
            .ok_or_else(|| PyErr::KeyError(repr_str("data")))?;
        if data.len() as i64 != number_of_points {
            return Err(PyErr::ValueError(format!(
                "The mbl data matrix was reported to have {num_x} x {num_y} values, but {} \
                 were observed.",
                data.len()
            )));
        }
        Ok(true)
    }

    /// `_validate_percent(value)` (`:894-900`): Validates the speed multiplier as well as the
    /// flow rate
    pub fn validate_percent(value: &i64) -> Result<bool, PyErr> {
        if !(0..=999).contains(value) {
            return Err(PyErr::ValueError(
                "The speed multiplier or flow rate is not between 0 and 999".to_owned(),
            ));
        }
        Ok(true)
    }

    /// `_validate_progress(value)` (`:902-908`): Validates progress
    pub fn validate_progress(value: &i64) -> Result<bool, PyErr> {
        if !(0..=100).contains(value) {
            return Err(PyErr::ValueError(
                "The progress value is outside 0 and 100, this is usually a perfectly normal \
                 behaviour"
                    .to_owned(),
            ));
        }
        Ok(true)
    }

    /// `_validate_time_till(value)` (`:910-916`): Validates both time values because negative
    /// time till something is impossible
    pub fn validate_time_till(value: &i64) -> Result<bool, PyErr> {
        if *value < 0 {
            return Err(PyErr::ValueError(
                "There cannot be negative time till something".to_owned(),
            ));
        }
        Ok(true)
    }

    // -- Write --

    /// `_set_network_info(value)` (`:919-921`): Sets network info
    fn set_network_info(&self, value: &Value) {
        if let Value::Object(map) = value {
            self.printer.set_network_info(map.clone());
        }
    }

    /// `_set_printer_type(value)` (`:923-927`): Do not try and overwrite the printer type, that
    /// would raise an error
    fn set_printer_type(&self, value: &i64) {
        if self.printer.type_().is_none() {
            if let Some((_, printer_type)) = PRINTER_TYPES.iter().find(|(code, _)| code == value) {
                let _ = self.printer.set_type(*printer_type);
            }
        }
    }

    /// `_set_firmware_version(value)` (`:929-932`): It's a setter, what am I expected to write
    /// here? Sets the firmware version duh
    fn set_firmware_version(&self, value: &String) {
        self.printer.set_firmware(value);
    }

    /// `_set_nozzle_diameter(value)` (`:934-936`): Sets the nozzle diameter
    fn set_nozzle_diameter(&self, value: &f64) {
        self.printer.set_nozzle_diameter(*value);
    }

    /// `_set_serial_number(value)` (`:938-942`): Set serial number and fingerprint
    fn set_serial_number(&self, value: &String) {
        if self.printer.sn().is_none() {
            let _ = self.printer.set_sn(value);
            let _ = self.printer.set_fingerprint(&make_fingerprint(value));
        }
    }

    /// `_set_job_id(value)` (`:944-946`): Set the job id
    fn set_job_id(&self, value: &i64) {
        let _ = self.job.job_id_from_eeprom(*value);
    }

    /// `_set_flash_air(value)` (`:948-950`): Passes the flash air value to sd updater
    fn set_flash_air(&self, value: &bool) {
        self.sd_card.set_flash_air(*value);
    }

    /// `_set_progress_from_bytes(value)` (`:977-987`): Sets the progress gathered from the byte
    /// position, But only if it's broken in the printer
    fn set_progress_from_bytes(&self, value: &i64) {
        if self.progress_broken.value() == Some(true) {
            // log.debug("SD print has no inbuilt percentage tracking, ...")
            self.set_telemetry(Telemetry {
                progress: Some(*value),
                ..Telemetry::default()
            });
        }
    }

    /// `_set_time_remaining_guesstimate(value)` (`:989-995`): Set the guesstimated time
    /// remaining if the real one's broken
    fn set_time_remaining_guesstimate(&self, value: &f64) {
        if self.time_broken.value() == Some(true) {
            // log.debug("SD print has no time remaining tracking. Guesstimating")
            // Telemetry(time_remaining=value): pydantic makes the float an int
            self.set_telemetry(Telemetry {
                time_remaining: Some(*value as i64),
                ..Telemetry::default()
            });
        }
    }

    // -- Signal handlers --

    /// `set_progress_broken(value)` (`:1012-1014`): Sets progress as being broken or
    /// functioning normally
    pub fn set_progress_broken(&self, value: bool) {
        let _ = self.item_updater.set_value(&self.progress_broken, value);
    }

    /// `set_time_broken(value)` (`:1016-1018`): Sets time_remaining as being broken or
    /// functioning normally
    pub fn set_time_broken(&self, value: bool) {
        let _ = self.item_updater.set_value(&self.time_broken, value);
    }

    /// `_printer_type_became_valid(_)` (`:1040-1044`): Printer type became valid, set the
    /// condition and enable the fw check
    fn printer_type_became_valid(&self) {
        let _ = self.item_updater.enable(&self.firmware_version);
        self.set_condition(self.conditions.id, CondState::Ok);
    }

    /// `_firmware_version_became_valid(_)` (`:1046-1051`): Firmware version became valid,
    /// enable polling of the rest of the info
    fn firmware_version_became_valid(&self) {
        let _ = self.enable_group(&self.printer_info);
        self.set_condition(self.conditions.fw, CondState::Ok);
    }

    /// `_mmu_connected_became_valid(_)` (`:1053-1059`): MMU connected became valid, enable
    /// polling of its version
    fn mmu_connected_became_valid(&self) {
        if self.mmu_connected.value() == Some(true) {
            let _ = self.item_updater.enable(&self.mmu_version);
        } else {
            let _ = self.item_updater.set_value(&self.mmu_version, None);
            let _ = self.item_updater.disable(&self.mmu_version);
        }
    }

    /// `_printer_info_became_valid(_)` (`:1061-1076`): Printer info became valid, we can start
    /// looking at telemetry and other stuff
    ///
    /// Also activated when the mmu version becomes valid. This only works because the
    /// mmu_version cannot become valide unless the printer_info is valid already
    fn printer_info_became_valid(&self) {
        if self.mmu_connected.value() == Some(true) && !self.mmu_version.state.lock().unwrap().valid
        {
            return; // We'll get here again when it becomes valid
        }

        self.send_info_if_changed();
        let _ = self.enable_group(&self.telemetry);
        let _ = self.enable_group(&self.other_stuff);
    }

    /// `_send_info_if_changed()` (`:1078-1083`): Sends printer info if a value change marked it
    /// for sending
    fn send_info_if_changed(&self) {
        // This relies on update being called after became_valid_signal
        let valid = *self.printer_info.valid.lock().unwrap();
        if valid && self.info_to_send.load(Ordering::SeqCst) {
            let _ = self.printer.send_info();
            self.info_to_send.store(false, Ordering::SeqCst);
        }
    }

    /// `_infer_estimate_accuracy()` (`:1085-1093`): Looks at the current state of things and
    /// infers whether the time estimates are accurate or not
    fn infer_estimate_accuracy(&self) {
        let inaccurate = if self.time_broken.value() != Some(false) {
            true
        } else {
            self.speed_multiplier.value() != Some(100)
        };
        let _ = self
            .item_updater
            .set_value(&self.inaccurate_estimates, inaccurate);
    }
}

/// `MyPrinter` (section G2) is the SDK's `Printer` with `nozzle_diameter`; until G2 the SDK's
/// `Printer` stands in, without `nozzle_diameter` (it keeps nothing) and with its own
/// `get_info()`.
impl PollingPrinter for maker_connect_sdk::printer::Printer {
    fn type_(&self) -> Option<PrinterType> {
        maker_connect_sdk::printer::Printer::type_(self)
    }
    fn set_type(&self, value: PrinterType) -> Result<(), String> {
        maker_connect_sdk::printer::Printer::set_type(self, value)
    }
    fn sn(&self) -> Option<String> {
        maker_connect_sdk::printer::Printer::sn(self)
    }
    fn set_sn(&self, value: &str) -> Result<(), String> {
        maker_connect_sdk::printer::Printer::set_sn(self, value)
    }
    fn set_fingerprint(&self, value: &str) -> Result<(), String> {
        maker_connect_sdk::printer::Printer::set_fingerprint(self, value)
    }
    fn set_firmware(&self, value: &str) {
        self.attrs().firmware = Some(value.to_owned());
    }
    fn set_network_info(&self, value: Map<String, Value>) {
        self.attrs().network_info = value;
    }
    fn set_nozzle_diameter(&self, _value: f64) {}
    fn send_info(&self) -> Result<(), PyErr> {
        let info = self
            .get_info()
            .map_err(|err| PyErr::Other("Exception", format!("{err:?}")))?;
        self.event_cb(
            info.event.unwrap_or(maker_connect_sdk::consts::Event::Info),
            info.source,
            None,
            None,
            info.kwargs,
        );
        Ok(())
    }
}
