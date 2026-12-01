//! PrusaLink's `web/controls.py` (`reference/Prusa-Link`, `171148ce`): /api/printer endpoint
//! handlers, the G-code of the controls (#253, section I; plan: `:38-233`).
//!
//! **Differences:**
//! 1. The web layer (poorwsgi's `app.route`, `check_api_digest`, `JSONResponse`) is not ported
//!    (plan §3.4): an endpoint is a function of the request's JSON and what it reads of the
//!    daemon (`serial_queue`, the state, the telemetry); it returns the status of the response
//!    (`204`) or the [`ErrorClass`] of the `LinkError` it raises.
//! 2. A Python exception that is not a `LinkError` (a `KeyError` of `targets['tool0']`, a
//!    comparison of a value that is not a number) is [`ControlError::Py`]; poorwsgi answers it
//!    with a 500.
//! 3. `f"G1 F{feedrate}"` writes a JSON number as Python's `str` does ([`py_str`]).

use maker_connect_gcode_metadata::py::{PyErr, float_repr};
use maker_connect_sdk::consts::State;
use serde_json::{Map, Value};

use super::conditions::{
    CANT_MOVE_AXIS, CANT_MOVE_AXIS_Z, CURRENTLY_PRINTING, ErrorClass, TEMPERATURE_TOO_HIGH,
    TEMPERATURE_TOO_LOW, VALUE_TOO_HIGH, VALUE_TOO_LOW,
};
use super::consts::LIMITS_MK3;
use super::helpers::{SerialQueue, enqueue_instruction};

/// `state.HTTP_NO_CONTENT`
pub const HTTP_NO_CONTENT: u16 = 204;

/// What an endpoint raises (differences 1, 2).
#[derive(Debug, Clone)]
pub enum ControlError {
    Link(&'static ErrorClass),
    Py(PyErr),
}

impl PartialEq for ControlError {
    /// A `LinkError` class is the same class object.
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (ControlError::Link(a), ControlError::Link(b)) => std::ptr::eq(*a, *b),
            (ControlError::Py(a), ControlError::Py(b)) => a == b,
            _ => false,
        }
    }
}

impl From<PyErr> for ControlError {
    fn from(error: PyErr) -> Self {
        ControlError::Py(error)
    }
}

/// `str(value)` of a JSON value (difference 3).
pub fn py_str(value: &Value) -> String {
    match value {
        Value::Null => "None".to_owned(),
        Value::Bool(true) => "True".to_owned(),
        Value::Bool(false) => "False".to_owned(),
        Value::Number(number) => match (number.as_i64(), number.as_u64()) {
            (Some(n), _) => n.to_string(),
            (_, Some(n)) => n.to_string(),
            _ => float_repr(number.as_f64().unwrap_or(f64::NAN)),
        },
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// A value Python compares with a number: a number, or a `bool` (an `int`). Anything else raises
/// the `TypeError` of `value < min`, which names `min`'s type: `float` for the limits with a
/// fraction (`position_y_max`, `position_z_min`), `int` for the rest (`LimitsFDM`).
fn number(value: &Value, min: f64) -> Result<f64, ControlError> {
    let type_name = match value {
        Value::Number(number) => return Ok(number.as_f64().unwrap_or(f64::NAN)),
        Value::Bool(flag) => return Ok(if *flag { 1.0 } else { 0.0 }),
        Value::Null => "NoneType",
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    };
    let min_type = if min.fract() == 0.0 { "int" } else { "float" };
    Err(ControlError::Py(PyErr::TypeError(format!(
        "'<' not supported between instances of '{type_name}' and '{min_type}'"
    ))))
}

/// Python's truthiness of a JSON value.
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|n| n != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// `req.json.get(key)`: `None` for an absent key or a JSON `null`.
fn get<'a>(json: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    json.get(key).filter(|value| !value.is_null())
}

/// `req.json.get(a) or req.json.get(b, default)`
fn or_get(json: &Map<String, Value>, a: &str, b: &str, default: i64) -> Value {
    match json.get(a) {
        Some(value) if truthy(value) => value.clone(),
        _ => json.get(b).cloned().unwrap_or(Value::from(default)),
    }
}

/// `check_temperature_limits(temperature, min_temperature, max_temperature)` (`:22-27`): Check
/// target temperature limits and raise error if out of limits
pub fn check_temperature_limits(
    temperature: &Value,
    min_temperature: f64,
    max_temperature: f64,
) -> Result<(), ControlError> {
    let temperature = number(temperature, min_temperature)?;
    if temperature < min_temperature {
        return Err(ControlError::Link(&TEMPERATURE_TOO_LOW));
    }
    if temperature > max_temperature {
        return Err(ControlError::Link(&TEMPERATURE_TOO_HIGH));
    }
    Ok(())
}

/// `check_value_limits(value, min_value, max_value)` (`:30-35`): Check target value limits and
/// raise error if out of limits
pub fn check_value_limits(
    value: &Value,
    min_value: f64,
    max_value: f64,
) -> Result<(), ControlError> {
    let value = number(value, min_value)?;
    if value < min_value {
        return Err(ControlError::Link(&VALUE_TOO_LOW));
    }
    if value > max_value {
        return Err(ControlError::Link(&VALUE_TOO_HIGH));
    }
    Ok(())
}

/// `enqueue_instruction(serial_queue, gcode)`
fn send(serial_queue: &dyn SerialQueue, gcode: &str) -> Result<(), ControlError> {
    enqueue_instruction(serial_queue, gcode, false, false)?;
    Ok(())
}

/// `jog(req, serial_queue)` (`:38-88`): XYZ movement command
pub fn jog(json: &Map<String, Value>, serial_queue: &dyn SerialQueue) -> Result<(), ControlError> {
    let limits = LIMITS_MK3;
    // Compatibility with OctoPrint, OP speed == Prusa feedrate in mm/min
    // If feedrate is not defined, use maximum value for X axis
    let feedrate = or_get(json, "feedrate", "speed", limits.feedrate_x_max);

    check_value_limits(
        &feedrate,
        limits.feedrate_x_min as f64,
        limits.feedrate_x_max as f64,
    )?;

    let absolute = json.get("absolute").is_some_and(truthy);
    let mut axes: Vec<String> = vec![];

    // --- Coordinates ---
    let coordinates: [(&str, &str, f64, f64); 3] = [
        (
            "x",
            "X",
            limits.position_x_min as f64,
            limits.position_x_max as f64,
        ),
        (
            "y",
            "Y",
            limits.position_y_min as f64,
            limits.position_y_max,
        ),
        (
            "z",
            "Z",
            limits.position_z_min,
            limits.position_z_max as f64,
        ),
    ];
    for (key, letter, min, max) in coordinates {
        if let Some(axis) = get(json, key) {
            if absolute {
                check_value_limits(axis, min, max)?;
            }
            axes.push(format!("{letter}{}", py_str(axis)));
        }
    }

    if absolute {
        // G90 - absolute movement
        send(serial_queue, "G90")?;
    } else {
        // G91 - relative movement
        send(serial_queue, "G91")?;
    }

    // G1 - linear movement in given axes
    let gcode = format!("G1 F{} {}", py_str(&feedrate), axes.join(" "));
    send(serial_queue, &gcode)
}

/// `home(req, serial_queue)` (`:91-99`): XYZ homing command
pub fn home(json: &Map<String, Value>, serial_queue: &dyn SerialQueue) -> Result<(), ControlError> {
    let axes = json.get("axes").filter(|axes| truthy(axes));
    let axes: Vec<String> = match axes {
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| match item {
                Value::String(text) => Ok(text.to_uppercase()),
                _ => Err(ControlError::Py(PyErr::TypeError(
                    "descriptor 'upper' for 'str' objects doesn't apply".to_owned(),
                ))),
            })
            .collect::<Result<_, _>>()?,
        Some(Value::String(text)) => text.chars().map(|c| c.to_uppercase().collect()).collect(),
        Some(_) => {
            return Err(ControlError::Py(PyErr::TypeError(
                "object is not iterable".to_owned(),
            )));
        }
        None => vec!["X".to_owned(), "Y".to_owned(), "Z".to_owned()],
    };
    let gcode = format!("G28 {}", axes.join(" "));
    send(serial_queue, &gcode)
}

/// `set_speed(req, serial_queue)` (`:102-109`): Speed set command
pub fn set_speed(
    json: &Map<String, Value>,
    serial_queue: &dyn SerialQueue,
) -> Result<(), ControlError> {
    let factor = json.get("factor").cloned().unwrap_or(Value::from(100));
    check_value_limits(
        &factor,
        LIMITS_MK3.print_speed_min as f64,
        LIMITS_MK3.print_speed_max as f64,
    )?;

    send(serial_queue, &format!("M220 S{}", py_str(&factor)))
}

/// `disable_steppers(serial_queue)` (`:112-115`): Disable steppers command
pub fn disable_steppers(serial_queue: &dyn SerialQueue) -> Result<(), ControlError> {
    send(serial_queue, "M84")
}

/// `extrude(req, serial_queue)` (`:118-133`): Extrude given amount of filament in mm, negative
/// value will retract
pub fn extrude(
    json: &Map<String, Value>,
    serial_queue: &dyn SerialQueue,
) -> Result<(), ControlError> {
    let amount = json.get("amount").cloned().unwrap_or(Value::Null);
    // Compatibility with OctoPrint, OP speed == Prusa feedrate in mm/min
    // If feedrate is not defined, use maximum value for E axis
    let feedrate = or_get(json, "feedrate", "speed", LIMITS_MK3.feedrate_e_max);

    check_value_limits(
        &feedrate,
        LIMITS_MK3.feedrate_e_min as f64,
        LIMITS_MK3.feedrate_e_max as f64,
    )?;

    // M83 - relative movement for axis E
    send(serial_queue, "M83")?;

    let gcode = format!("G1 F{} E{}", py_str(&feedrate), py_str(&amount));
    send(serial_queue, &gcode)
}

/// `api_printhead(req)` (`:136-172`): Control the printhead movement in XYZ axes.
/// `printer_state` is `model.state_manager.current_state`.
pub fn api_printhead(
    json: &Map<String, Value>,
    printer_state: State,
    serial_queue: &dyn SerialQueue,
) -> Result<u16, ControlError> {
    let command = json.get("command").and_then(Value::as_str);
    let status = HTTP_NO_CONTENT;

    if command == Some("jog") {
        if json.get("z").is_some_and(truthy) {
            if matches!(
                printer_state,
                State::Idle | State::Ready | State::Finished | State::Stopped
            ) {
                jog(json, serial_queue)?;
            } else {
                return Err(ControlError::Link(&CANT_MOVE_AXIS_Z));
            }
        } else if matches!(
            printer_state,
            State::Idle | State::Ready | State::Finished | State::Paused | State::Stopped
        ) {
            jog(json, serial_queue)?;
        } else {
            return Err(ControlError::Link(&CANT_MOVE_AXIS));
        }
    }

    if command == Some("home") {
        if matches!(printer_state, State::Idle | State::Ready) {
            home(json, serial_queue)?;
        } else {
            return Err(ControlError::Link(&CANT_MOVE_AXIS));
        }
    }

    // Compatibility with OctoPrint, OP feedrate == Prusa speed in %
    if matches!(command, Some("speed") | Some("feedrate")) {
        set_speed(json, serial_queue)?;
    }

    if command == Some("disable_steppers") {
        disable_steppers(serial_queue)?;
    }

    Ok(status)
}

/// `api_tool(req)` (`:175-215`): Control the extruder, including E axis. `temp_nozzle` is
/// `model.latest_telemetry.temp_nozzle`, `printer_state` the SDK printer's `state`.
pub fn api_tool(
    json: &Map<String, Value>,
    temp_nozzle: Option<f64>,
    printer_state: State,
    serial_queue: &dyn SerialQueue,
) -> Result<u16, ControlError> {
    let command = json.get("command").and_then(Value::as_str);
    let status = HTTP_NO_CONTENT;

    if command == Some("target") {
        // Compability with OctoPrint, which uses more tools, here only tool0
        let tool = json
            .get("targets")
            .and_then(|targets| targets.get("tool0"))
            .ok_or_else(|| ControlError::Py(PyErr::KeyError("'tool0'".to_owned())))?;

        check_temperature_limits(
            tool,
            LIMITS_MK3.temp_nozzle_min as f64,
            LIMITS_MK3.temp_nozzle_max as f64,
        )?;

        send(serial_queue, &format!("M104 S{}", py_str(tool)))?;
    }

    if command == Some("extrude") {
        let Some(temp_nozzle) = temp_nozzle else {
            return Err(ControlError::Py(PyErr::TypeError(
                "'<' not supported between instances of 'NoneType' and 'int'".to_owned(),
            )));
        };
        if temp_nozzle < LIMITS_MK3.min_temp_nozzle_e as f64 {
            return Err(ControlError::Link(&TEMPERATURE_TOO_LOW));
        }
        if printer_state == State::Printing {
            return Err(ControlError::Link(&CURRENTLY_PRINTING));
        }

        extrude(json, serial_queue)?;
    }

    if command == Some("flowrate") {
        let factor = json.get("factor").cloned().unwrap_or(Value::Null);

        check_value_limits(
            &factor,
            LIMITS_MK3.print_flow_min as f64,
            LIMITS_MK3.print_flow_max as f64,
        )?;

        send(serial_queue, &format!("M221 S{}", py_str(&factor)))?;
    }

    Ok(status)
}

/// `api_bed(req)` (`:218-233`): Control the heatbed temperature
pub fn api_bed(
    json: &Map<String, Value>,
    serial_queue: &dyn SerialQueue,
) -> Result<u16, ControlError> {
    let command = json.get("command").and_then(Value::as_str);

    if command == Some("target") {
        let target = json.get("target").cloned().unwrap_or(Value::Null);

        check_temperature_limits(
            &target,
            LIMITS_MK3.temp_bed_min as f64,
            LIMITS_MK3.temp_bed_max as f64,
        )?;

        send(serial_queue, &format!("M140 S{}", py_str(&target)))?;
    }

    Ok(HTTP_NO_CONTENT)
}

#[cfg(test)]
mod tests;
