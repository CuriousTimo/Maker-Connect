//! PrusaLink's `tests/test_web_controls.py` (`171148ce`), test by test. An endpoint is called
//! with the JSON the client posts (difference 1); the queue records the G-code, as the source's
//! patched `enqueue_instruction`. A response's status is `204`, or the raised error's
//! `status_code`.

use std::sync::{Arc, Mutex};

use serde_json::json;

use super::*;
use crate::ports::prusalink::instruction::Instruction;

#[derive(Default)]
struct Queue {
    gcodes: Mutex<Vec<String>>,
}

impl SerialQueue for Queue {
    fn enqueue_one(&self, instruction: Arc<Instruction>, _: bool) {
        self.gcodes.lock().unwrap().push(instruction.message());
    }
    fn enqueue_list(&self, instruction_list: Vec<Arc<Instruction>>, to_front: bool) {
        for instruction in instruction_list {
            self.enqueue_one(instruction, to_front);
        }
    }
}

impl Queue {
    fn gcodes(&self) -> Vec<String> {
        self.gcodes.lock().unwrap().clone()
    }
}

fn data(value: Value) -> Map<String, Value> {
    value.as_object().unwrap().clone()
}

/// The response's status.
fn status(result: Result<u16, ControlError>) -> u16 {
    match result {
        Ok(status) => status,
        Err(ControlError::Link(class)) => class.status_code.unwrap_or(500) as u16,
        Err(ControlError::Py(_)) => 500,
    }
}

fn printhead(queue: &Queue, state: State, value: Value) -> u16 {
    status(api_printhead(&data(value), state, queue))
}

/// Temperatures out of limits are refused with a specific error (`:32-40`)
#[test]
fn test_check_temperature_limits() {
    for (value, error) in [(-1, "Temperature too low"), (301, "Temperature too high")] {
        let Err(ControlError::Link(class)) = check_temperature_limits(&json!(value), 0.0, 300.0)
        else {
            panic!("{value} passed");
        };
        assert_eq!(class.title, Some(error));
    }
}

/// Limits are inclusive (`:43-46`)
#[test]
fn test_check_temperature_limits_ok() {
    check_temperature_limits(&json!(0), 0.0, 300.0).unwrap();
    check_temperature_limits(&json!(300), 0.0, 300.0).unwrap();
}

/// Same for generic values (`:49-56`)
#[test]
fn test_check_value_limits() {
    check_value_limits(&json!(5), 5.0, 10.0).unwrap();
    check_value_limits(&json!(10), 5.0, 10.0).unwrap();
    assert_eq!(
        check_value_limits(&json!(4), 5.0, 10.0),
        Err(ControlError::Link(&VALUE_TOO_LOW))
    );
    assert_eq!(
        check_value_limits(&json!(11), 5.0, 10.0),
        Err(ControlError::Link(&VALUE_TOO_HIGH))
    );
}

/// Nothing happens for an unknown command (`:59-64`)
#[test]
fn test_printhead_unknown_command() {
    let queue = Queue::default();
    assert_eq!(
        printhead(&queue, State::Idle, json!({"command": "dance"})),
        204
    );
    assert!(queue.gcodes().is_empty());
}

/// Steppers are disabled in any state (`:67-73`)
#[test]
fn test_disable_steppers() {
    let queue = Queue::default();
    assert_eq!(
        printhead(
            &queue,
            State::Printing,
            json!({"command": "disable_steppers"})
        ),
        204
    );
    assert_eq!(queue.gcodes(), vec!["M84"]);
}

/// Octoprint's feedrate is the speed in percent (`:76-82`)
#[test]
fn test_speed() {
    for command in ["speed", "feedrate"] {
        let queue = Queue::default();
        printhead(
            &queue,
            State::Printing,
            json!({"command": command, "factor": 120}),
        );
        assert_eq!(queue.gcodes(), vec!["M220 S120"]);
    }
}

/// 100 % is the default (`:85-89`)
#[test]
fn test_speed_default() {
    let queue = Queue::default();
    printhead(&queue, State::Idle, json!({"command": "speed"}));
    assert_eq!(queue.gcodes(), vec!["M220 S100"]);
}

/// Speed has limits (`:92-101`)
#[test]
fn test_speed_out_of_limits() {
    for factor in [
        LIMITS_MK3.print_speed_min - 1,
        LIMITS_MK3.print_speed_max + 1,
    ] {
        let queue = Queue::default();
        assert_eq!(
            printhead(
                &queue,
                State::Idle,
                json!({"command": "speed", "factor": factor})
            ),
            400
        );
        assert!(queue.gcodes().is_empty());
    }
}

/// Relative movement is G91 and a move (`:104-111`)
#[test]
fn test_jog_relative() {
    let queue = Queue::default();
    assert_eq!(
        printhead(
            &queue,
            State::Idle,
            json!({"command": "jog", "x": 10, "feedrate": 1000})
        ),
        204
    );
    assert_eq!(queue.gcodes()[0], "G91");
    assert!(queue.gcodes()[1].starts_with("G1 F1000 "));
}

/// Absolute movement is G90 (`:114-119`)
#[test]
fn test_jog_absolute() {
    let queue = Queue::default();
    printhead(
        &queue,
        State::Idle,
        json!({"command": "jog", "x": 10, "absolute": true}),
    );
    assert_eq!(queue.gcodes()[0], "G90");
}

/// The G1 gcode lists the axes the way Marlin understands (`:122-127`)
#[test]
fn test_jog_gcode_format() {
    let queue = Queue::default();
    printhead(
        &queue,
        State::Idle,
        json!({"command": "jog", "x": 10, "y": 20}),
    );
    assert_eq!(
        queue.gcodes()[1],
        format!("G1 F{} X10 Y20", LIMITS_MK3.feedrate_x_max)
    );
}

/// Octoprint's speed is accepted instead of feedrate (`:130-135`)
#[test]
fn test_jog_speed_alias() {
    let queue = Queue::default();
    printhead(
        &queue,
        State::Idle,
        json!({"command": "jog", "x": 1, "speed": 500}),
    );
    assert!(queue.gcodes()[1].starts_with("G1 F500 "));
}

/// Absolute positions are limited, relative ones are not (`:138-152`)
#[test]
fn test_jog_absolute_out_of_limits() {
    for (axis, value) in [
        ("x", json!(LIMITS_MK3.position_x_max + 1)),
        ("y", json!(LIMITS_MK3.position_y_min - 1)),
        ("z", json!(LIMITS_MK3.position_z_max + 1)),
    ] {
        let queue = Queue::default();
        let mut request = data(json!({"command": "jog", "absolute": true}));
        request.insert(axis.to_owned(), value.clone());
        assert_eq!(status(api_printhead(&request, State::Idle, &queue)), 400);
        assert!(queue.gcodes().is_empty());
        request.remove("absolute");
        assert_eq!(status(api_printhead(&request, State::Idle, &queue)), 204);
    }
}

/// Feedrate is limited (`:155-163`)
#[test]
fn test_jog_feedrate_out_of_limits() {
    let queue = Queue::default();
    assert_eq!(
        printhead(
            &queue,
            State::Idle,
            json!({"command": "jog", "x": 1, "feedrate": LIMITS_MK3.feedrate_x_max + 1})
        ),
        400
    );
    assert!(queue.gcodes().is_empty());
}

/// The Z axis is moved only when the printer is not printing (`:166-177`)
#[test]
fn test_jog_z_states() {
    for (current, allowed) in [
        (State::Idle, true),
        (State::Ready, true),
        (State::Finished, true),
        (State::Stopped, true),
        (State::Paused, false),
        (State::Printing, false),
        (State::Busy, false),
    ] {
        let queue = Queue::default();
        assert_eq!(
            printhead(&queue, current, json!({"command": "jog", "z": 1})),
            if allowed { 204 } else { 400 },
            "{current:?}"
        );
        assert_eq!(!queue.gcodes().is_empty(), allowed);
    }
}

/// X and Y can be moved even when paused (`:180-189`)
#[test]
fn test_jog_xy_states() {
    for (current, allowed) in [
        (State::Idle, true),
        (State::Paused, true),
        (State::Printing, false),
        (State::Attention, false),
    ] {
        let queue = Queue::default();
        assert_eq!(
            printhead(&queue, current, json!({"command": "jog", "x": 1})),
            if allowed { 204 } else { 400 },
            "{current:?}"
        );
        assert_eq!(!queue.gcodes().is_empty(), allowed);
    }
}

/// Homing is allowed only in the idle states (`:192-201`)
#[test]
fn test_home_states() {
    for (current, allowed) in [
        (State::Idle, true),
        (State::Ready, true),
        (State::Paused, false),
        (State::Printing, false),
    ] {
        let queue = Queue::default();
        assert_eq!(
            printhead(&queue, current, json!({"command": "home"})),
            if allowed { 204 } else { 400 },
            "{current:?}"
        );
        assert_eq!(!queue.gcodes().is_empty(), allowed);
    }
}

/// Homing all axes or only the chosen ones (`:204-215`)
#[test]
fn test_home_gcode_format() {
    for (axes, gcode) in [(None, "G28 X Y Z"), (Some(json!(["x"])), "G28 X")] {
        let queue = Queue::default();
        let mut request = data(json!({"command": "home"}));
        if let Some(axes) = axes {
            request.insert("axes".to_owned(), axes);
        }
        api_printhead(&request, State::Idle, &queue).unwrap();
        assert_eq!(queue.gcodes(), vec![gcode]);
    }
}

fn tool(queue: &Queue, temp: Option<f64>, state: State, value: Value) -> u16 {
    status(api_tool(&data(value), temp, state, queue))
}

/// Nozzle temperature (`:218-224`)
#[test]
fn test_tool_target() {
    let queue = Queue::default();
    assert_eq!(
        tool(
            &queue,
            None,
            State::Idle,
            json!({"command": "target", "targets": {"tool0": 215}})
        ),
        204
    );
    assert_eq!(queue.gcodes(), vec!["M104 S215"]);
}

/// Nozzle temperature has limits (`:227-237`)
#[test]
fn test_tool_target_limits() {
    for (temperature, expected) in [
        (LIMITS_MK3.temp_nozzle_min - 1, 400),
        (LIMITS_MK3.temp_nozzle_max + 1, 400),
        (LIMITS_MK3.temp_nozzle_max, 204),
    ] {
        let queue = Queue::default();
        assert_eq!(
            tool(
                &queue,
                None,
                State::Idle,
                json!({"command": "target", "targets": {"tool0": temperature}})
            ),
            expected
        );
    }
}

/// Extrusion needs a hot nozzle and no print (`:240-249`)
#[test]
fn test_tool_extrude() {
    let queue = Queue::default();
    assert_eq!(
        tool(
            &queue,
            Some(200.0),
            State::Idle,
            json!({"command": "extrude", "amount": 5})
        ),
        204
    );
    assert_eq!(queue.gcodes()[0], "M83");
    assert!(queue.gcodes()[1].starts_with("G1 F"));
    assert!(queue.gcodes()[1].ends_with("E5"));
}

/// Cold extrusion is refused (`:252-259`)
#[test]
fn test_tool_extrude_cold() {
    let queue = Queue::default();
    assert_eq!(
        tool(
            &queue,
            Some(20.0),
            State::Idle,
            json!({"command": "extrude", "amount": 5})
        ),
        400
    );
    assert!(queue.gcodes().is_empty());
}

/// Extrusion during a print is refused (`:262-269`)
#[test]
fn test_tool_extrude_printing() {
    let queue = Queue::default();
    assert_eq!(
        tool(
            &queue,
            Some(200.0),
            State::Printing,
            json!({"command": "extrude", "amount": 5})
        ),
        409
    );
    assert!(queue.gcodes().is_empty());
}

/// Flow rate in percent, with limits (`:272-280`)
#[test]
fn test_tool_flowrate() {
    let queue = Queue::default();
    tool(
        &queue,
        None,
        State::Idle,
        json!({"command": "flowrate", "factor": 95}),
    );
    assert_eq!(queue.gcodes(), vec!["M221 S95"]);
    assert_eq!(
        tool(
            &queue,
            None,
            State::Idle,
            json!({"command": "flowrate", "factor": LIMITS_MK3.print_flow_max + 1})
        ),
        400
    );
}

/// Bed temperature with limits (`:283-294`)
#[test]
fn test_bed_target() {
    let queue = Queue::default();
    assert_eq!(
        status(api_bed(
            &data(json!({"command": "target", "target": 60})),
            &queue
        )),
        204
    );
    assert_eq!(queue.gcodes(), vec!["M140 S60"]);
    assert_eq!(
        status(api_bed(
            &data(json!({"command": "target", "target": 200})),
            &queue
        )),
        400
    );
    assert_eq!(queue.gcodes(), vec!["M140 S60"]);
}
