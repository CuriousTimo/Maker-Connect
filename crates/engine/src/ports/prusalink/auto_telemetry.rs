//! PrusaLink's `printer_adapter/auto_telemetry.py` (`reference/Prusa-Link`, `171148ce`): Contains
//! implementation of the ReportingEnsurer class (#251, section F1).
//!
//! **Differences:**
//! 1. `telemetry_passer` is what the module uses of it, [`SetTelemetry`] (`mmu_observer.rs`).
//! 2. `"btemp" in values` (`:62-66`): `match.groupdict()` has a key for each named group of the
//!    pattern, set or not; here [`Match::has_group`]. A group that is in the pattern but did not
//!    take part is `float(None)`, a `TypeError`, as in the source.
//! 3. The handlers hold the module weakly (`state_manager.rs`, difference 7).
//! 4. `ThreadedUpdatable`'s subclass is a type that holds one and is an [`Update`]
//!    (`updatable.rs`).

use std::sync::{Arc, Mutex, Weak};

use maker_connect_gcode_metadata::py::{PyErr, repr_str};

use super::consts::REPORTING_TIMEOUT;
use super::heap::Shared;
use super::helpers::{SerialQueue, enqueue_instruction, wait_for_instruction};
use super::instruction::Match;
use super::mmu_observer::SetTelemetry;
use super::model::Model;
use super::model_classes::Telemetry;
use super::regular_expressions::{
    FAN_REGEX, HEATING_HOTEND_REGEX, HEATING_REGEX, POSITION_REGEX, TEMPERATURE_REGEX,
};
use super::serial_parser::{Fired, Handler};
use super::state_manager::Parser;
use super::updatable::{ThreadedUpdatable, Update};
use super::util::time;

/// `thread_name = "temp_ensurer"` (`:27`)
pub const THREAD_NAME: &str = "temp_ensurer";

/// `float(values[name])`: `TypeError` for a group that did not take part.
fn py_float(groups: &Match, name: &str) -> Result<f64, PyErr> {
    let Some(text) = groups.named(name) else {
        return Err(PyErr::TypeError(
            "float() argument must be a string or a real number, not 'NoneType'".to_owned(),
        ));
    };
    text.trim().parse::<f64>().map_err(|_| {
        PyErr::ValueError(format!(
            "could not convert string to float: {}",
            repr_str(text)
        ))
    })
}

/// `int(values[name])`
fn py_int(groups: &Match, name: &str) -> Result<i64, PyErr> {
    let Some(text) = groups.named(name) else {
        return Err(PyErr::TypeError(
            "int() argument must be a string, a bytes-like object or a real number, not \
             'NoneType'"
                .to_owned(),
        ));
    };
    text.trim().parse::<i64>().map_err(|_| {
        PyErr::ValueError(format!(
            "invalid literal for int() with base 10: {}",
            repr_str(text)
        ))
    })
}

/// The match of a handler's call.
fn groups(fired: &Fired) -> Result<&Match, PyErr> {
    fired.r#match.as_deref().ok_or_else(|| {
        PyErr::AttributeError("'NoneType' object has no attribute 'groupdict'".to_owned())
    })
}

struct LastSeen {
    positions: f64,
    fans: f64,
    temps: f64,
}

/// `AutoTelemetry(ThreadedUpdatable)` (`:22-136`): Monitors and parses autoreporting output, if
/// any is missing, tries to turn the autoreporting back on
pub struct AutoTelemetry {
    pub updatable: ThreadedUpdatable,
    pub serial_queue: Arc<dyn SerialQueue + Send + Sync>,
    pub model: Shared<Model>,
    pub telemetry_passer: Arc<dyn SetTelemetry>,
    last_seen: Mutex<LastSeen>,
}

impl AutoTelemetry {
    /// `__init__(serial_parser, serial_queue, model, telemetry_passer)` (`:30-50`)
    pub fn new(
        serial_parser: &dyn Parser,
        serial_queue: Arc<dyn SerialQueue + Send + Sync>,
        model: Shared<Model>,
        telemetry_passer: Arc<dyn SetTelemetry>,
    ) -> Result<Arc<AutoTelemetry>, PyErr> {
        let auto = Arc::new(AutoTelemetry {
            updatable: ThreadedUpdatable::new(THREAD_NAME),
            serial_queue,
            model,
            telemetry_passer,
            last_seen: Mutex::new(LastSeen {
                positions: 0.0,
                fans: 0.0,
                temps: 0.0,
            }),
        });

        type Call = fn(&AutoTelemetry, &Fired) -> Result<(), PyErr>;
        let handlers: [(&fancy_regex::Regex, Call); 5] = [
            (&TEMPERATURE_REGEX, AutoTelemetry::temps_recorded),
            (&HEATING_REGEX, AutoTelemetry::temps_recorded),
            (&HEATING_HOTEND_REGEX, AutoTelemetry::temps_recorded),
            (&POSITION_REGEX, AutoTelemetry::positions_recorded),
            (&FAN_REGEX, AutoTelemetry::fans_recorded),
        ];
        for (regex, call) in handlers {
            let me: Weak<AutoTelemetry> = Arc::downgrade(&auto);
            let handler: Handler = Arc::new(move |fired: &Fired| {
                if let Some(auto) = me.upgrade() {
                    let _ = call(&auto, fired);
                }
            });
            serial_parser.add_decoupled_handler(regex, &handler)?;
        }
        Ok(auto)
    }

    /// `self.last_seen_temps`
    pub fn last_seen_temps(&self) -> f64 {
        self.last_seen.lock().unwrap().temps
    }

    /// `self.last_seen_positions`
    pub fn last_seen_positions(&self) -> f64 {
        self.last_seen.lock().unwrap().positions
    }

    /// `self.last_seen_fans`
    pub fn last_seen_fans(&self) -> f64 {
        self.last_seen.lock().unwrap().fans
    }

    /// `self.last_seen_fans = value`
    pub fn set_last_seen_fans(&self, value: f64) {
        self.last_seen.lock().unwrap().fans = value;
    }

    /// `temps_recorded(sender, match)` (`:52-67`): Reset the timeout for temperatures and write
    /// them through to the model
    pub fn temps_recorded(&self, fired: &Fired) -> Result<(), PyErr> {
        self.last_seen.lock().unwrap().temps = time();

        let values = groups(fired)?;
        let mut telemetry = Telemetry {
            temp_nozzle: Some(py_float(values, "ntemp")?),
            ..Telemetry::default()
        };
        if values.has_group("btemp") {
            telemetry.temp_bed = Some(py_float(values, "btemp")?);
        }
        if values.has_group("set_ntemp") && values.has_group("set_btemp") {
            telemetry.target_nozzle = Some(py_float(values, "set_ntemp")?);
            telemetry.target_bed = Some(py_float(values, "set_btemp")?);
        }
        self.telemetry_passer.set_telemetry(&telemetry)
    }

    /// `positions_recorded(sender, match)` (`:69-81`): Reset the timeout for positions and write
    /// them through to the model
    pub fn positions_recorded(&self, fired: &Fired) -> Result<(), PyErr> {
        self.last_seen.lock().unwrap().positions = time();

        let values = groups(fired)?;
        self.telemetry_passer.set_telemetry(&Telemetry {
            axis_x: Some(py_float(values, "x")?),
            axis_y: Some(py_float(values, "y")?),
            axis_z: Some(py_float(values, "z")?),
            ..Telemetry::default()
        })
    }

    /// `fans_recorded(sender, match)` (`:83-98`): Reset the timeout for fans and write their RPMs
    /// through to the model
    pub fn fans_recorded(&self, fired: &Fired) -> Result<(), PyErr> {
        self.last_seen.lock().unwrap().fans = time();

        let values = groups(fired)?;
        self.telemetry_passer.set_telemetry(&Telemetry {
            fan_extruder: Some(py_int(values, "hotend_rpm")?),
            fan_hotend: Some(py_int(values, "hotend_rpm")?),
            fan_print: Some(py_int(values, "print_rpm")?),
            target_fan_extruder: Some(py_int(values, "hotend_power")?),
            target_fan_hotend: Some(py_int(values, "hotend_power")?),
            target_fan_print: Some(py_int(values, "print_power")?),
            ..Telemetry::default()
        })
    }

    /// `update()` (`:100-110`): If any one of the report intervals is larger than
    /// REPORTING_TIMEOUT calls turn_reporting_on()
    pub fn update_reporting(&self) -> Result<(), PyErr> {
        self.update_reporting_with(&|| self.turn_reporting_on())
    }

    /// [`Self::update_reporting`] with its `turn_reporting_on`: PrusaLink's tests patch it.
    pub fn update_reporting_with(
        &self,
        turn_reporting_on: &dyn Fn() -> Result<(), PyErr>,
    ) -> Result<(), PyErr> {
        let biggest_interval = {
            let last_seen = self.last_seen.lock().unwrap();
            let refresh_times = [last_seen.temps, last_seen.positions, last_seen.fans];
            time() - refresh_times.iter().copied().fold(f64::INFINITY, f64::min)
        };

        if biggest_interval > REPORTING_TIMEOUT as f64 {
            turn_reporting_on()?;
        }
        Ok(())
    }

    /// `turn_reporting_on()` (`:112-120`): Tries to turn reporting on using the M155. The C
    /// argument is the bitmask for type of autoreporting. The S argument is the frequency of
    /// autoreports
    pub fn turn_reporting_on(&self) -> Result<(), PyErr> {
        let instruction =
            enqueue_instruction(self.serial_queue.as_ref(), "M155 S2 C7", false, false)?;
        wait_for_instruction(
            instruction.as_ref(),
            &|| true,
            Some(&self.updatable.quit_evt),
            None,
        );
        self.reset_last_seen();
        Ok(())
    }

    /// `proper_stop()` (`:122-130`): Stops the autoreporting ensurer and tries to turn the
    /// auto-reporting off
    pub fn proper_stop(&self) -> Result<(), PyErr> {
        let timeout_at = time() + 5.0;
        let instruction =
            enqueue_instruction(self.serial_queue.as_ref(), "M155 S0 C0", false, false)?;
        wait_for_instruction(instruction.as_ref(), &|| time() < timeout_at, None, None);
        self.updatable.stop();
        Ok(())
    }

    /// `_reset_last_seen()` (`:132-136`): Resets the last seen time of all tracked values
    pub fn reset_last_seen(&self) {
        let mut last_seen = self.last_seen.lock().unwrap();
        last_seen.positions = time();
        last_seen.fans = time();
        last_seen.temps = time();
    }
}

impl Update for AutoTelemetry {
    /// `update_interval = 10` (`:28`)
    fn update_interval(&self) -> f64 {
        10.0
    }

    fn update(&self) -> Result<(), PyErr> {
        self.update_reporting()
    }
}

#[cfg(test)]
mod tests;
