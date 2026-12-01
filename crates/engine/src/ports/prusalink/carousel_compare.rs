//! Section L (`carousel.rs`) proved by running PrusaLink: `identical_to_prusalink` runs the same
//! operations through `driver_carousel.py` (PrusaLink's own `structures/carousel.py`,
//! `171148ce`, `time` patched as a clock the case sets) and through ours (`carousel.rs`, the same
//! clock as `now`), and compares per operation the line returned and the carousel's state.
//!
//! **Not covered:** screens of the same priority and `order` (a Python `set`'s order, difference 1
//! of `carousel.rs`: the cases give each screen of a priority its own `order`); `verify_tracked`
//! (difference 3).

use serde_json::{Value, json};

use super::carousel::{Carousel, LCDLine, Screen};
use crate::ports::prusalink::python;

fn line_json(line: Option<&LCDLine>) -> Value {
    line.map_or(Value::Null, |l| {
        json!([l.text, l.delay, l.chime_gcode, l.resets_idle, l.ends_at])
    })
}

fn chime(value: &Value) -> Option<Vec<String>> {
    value.as_array().map(|items| {
        items
            .iter()
            .map(|g| g.as_str().unwrap().to_owned())
            .collect()
    })
}

fn run(case: &Value) -> Value {
    let mut now = 0.0;
    let screens = case["screens"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            Screen::new(
                s[0].as_bool().unwrap(),
                chime(&s[1]),
                s[2].as_i64().unwrap(),
            )
        })
        .collect();
    let mut carousel = Carousel::new(screens);
    let ids = |set: &std::collections::BTreeSet<usize>| json!(set.iter().collect::<Vec<_>>());
    let mut steps = vec![];
    for op in case["ops"].as_array().unwrap() {
        let screen = || op[1].as_u64().unwrap() as usize;
        let f = |i: usize| op[i].as_f64().unwrap();
        let result = match op[0].as_str().unwrap() {
            "now" => {
                now = f(1);
                Value::Null
            }
            "set_text" => {
                carousel.set_text(
                    screen(),
                    op[2].as_str().unwrap(),
                    f(3),
                    f(4),
                    op[5].as_u64().unwrap() as usize,
                    f(6),
                );
                Value::Null
            }
            "enable" => {
                carousel.enable(screen(), op[2].as_bool().unwrap());
                Value::Null
            }
            "disable" => {
                carousel.disable(screen());
                Value::Null
            }
            "set_priority" => {
                carousel.set_priority(screen(), op[2].as_i64().unwrap());
                Value::Null
            }
            "add_message" => {
                carousel.add_message(LCDLine::new(
                    op[1].as_str().unwrap(),
                    f(2),
                    op[3].as_bool().unwrap(),
                    chime(&op[4]),
                    now,
                ));
                Value::Null
            }
            "set_rewind" => {
                carousel.set_rewind();
                Value::Null
            }
            "get_next" => line_json(carousel.get_next(now).as_ref()),
            "is_enabled" => json!(carousel.is_enabled(screen())),
            "get_set_to_show" => ids(&carousel.get_set_to_show()),
            other => panic!("{other}"),
        };
        steps.push(json!([result, {
            "enabled": ids(&carousel.enabled_screens),
            "active_set": ids(&carousel.active_set),
            "active_screens": carousel.active_screens,
            "current": carousel.current_screen,
            "to_rewind": carousel.to_rewind,
            "messages": carousel.messages.iter().map(|m| line_json(Some(m))).collect::<Vec<_>>(),
            "screens": carousel.screens.iter().map(|s| json!([s.text, s.changed, s.priority,
                s.to_chime, s.scroll_delay, s.first_line_extra, s.scroll_amount,
                s.last_line_extra])).collect::<Vec<_>>(),
        }]));
    }
    json!(steps)
}

fn cases() -> Vec<Value> {
    let chime = json!(["M300 P100 S3200", "M300 P50 S0"]);
    // the LCD printer's screens: error, upload, wizard (chimes), print (order 1), the rest
    let screens = json!([
        [true, chime, 0],
        [true, ["M300 P12 S440"], 2],
        [true, null, 3],
        [true, null, 1],
        [false, null, 4],
    ]);
    let next = || json!(["get_next"]);
    let long = "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJ";
    vec![
        // nothing enabled; one screen, short and long texts, scroll settings; a chime once
        json!({"screens": screens, "ops": [
            next(), ["get_set_to_show"],
            ["set_text", 0, "short", 2.0, 2.0, 10, 1.0], ["enable", 0, false], ["is_enabled", 0],
            next(), next(), ["now", 3.5], next(),
            ["set_text", 0, long, 2.0, 2.0, 10, 1.0], next(), next(), next(), next(), next(),
            ["set_text", 0, long, 4.0, 0.0, 19, 5.0], next(), next(), next(), next(),
            ["set_text", 0, long, 0.3, 2.0, 1, 5.0], next(), next(), next(),
            ["set_text", 0, "", 2.0, 2.0, 10, 1.0], next(), next(),
            ["set_text", 0, "exactly nineteen ch", 2.0, 2.0, 10, 1.0], next(), next(),
            ["set_text", 0, "exactly twenty chars", 2.0, 2.0, 10, 1.0], next(), next(), next(),
            ["disable", 0], ["disable", 0], next(), ["is_enabled", 0],
            ["enable", 0, true], next(),
        ]}),
        // priorities and order: the highest priority shown, the same priority by order,
        // set_priority with no change, rewinds
        json!({"screens": screens, "ops": [
            ["set_text", 0, "error", 2.0, 2.0, 10, 1.0],
            ["set_text", 1, "upload", 2.0, 2.0, 10, 1.0],
            ["set_text", 3, "print", 2.0, 2.0, 10, 1.0],
            ["set_text", 4, "idle text that is longer than a line", 2.0, 2.0, 10, 1.0],
            ["enable", 4, true], ["set_priority", 4, 10], next(), next(),
            ["enable", 3, false], ["set_priority", 3, 50], ["get_set_to_show"], next(), next(),
            ["enable", 0, false], ["set_priority", 0, 30], next(),
            ["set_priority", 0, 50], ["get_set_to_show"], next(), next(), next(), next(),
            ["set_priority", 0, 50], next(),
            ["enable", 1, false], ["set_priority", 1, 50], next(), next(), next(), next(),
            ["disable", 3], next(), next(), next(),
            ["set_priority", 4, 60], next(), next(), next(),
            ["set_rewind"], next(),
            ["disable", 4], ["disable", 0], ["disable", 1], next(), ["get_set_to_show"],
            ["set_priority", 2, -5], ["enable", 2, true], ["get_set_to_show"], next(),
        ]}),
        // messages go first and rewind; a text set mid-screen rewinds; text on a screen not shown
        json!({"screens": screens, "ops": [
            ["set_text", 4, long, 2.0, 2.0, 10, 1.0], ["enable", 4, false], next(),
            ["add_message", "Errors resolved", 5.0, false, null],
            ["add_message", "beep", 1.0, true, ["M300 P1 S1"]],
            next(), next(), next(), next(),
            ["now", 10.0], next(), ["set_text", 4, long, 2.0, 2.0, 10, 1.0], next(),
            ["set_text", 2, "not shown", 2.0, 2.0, 10, 1.0], next(),
            ["set_text", 2, "not shown", 2.0, 2.0, 10, 1.0], ["enable", 2, false], next(), next(),
            ["add_message", "", 5.0, false, null], next(), next(),
        ]}),
    ]
}

#[test]
fn identical_to_prusalink() {
    let cases = cases();
    let Some(theirs) = python::run(
        include_str!("driver_carousel.py"),
        &json!({ "cases": cases }),
    ) else {
        return;
    };
    for (number, (case, their)) in cases.iter().zip(theirs.as_array().unwrap()).enumerate() {
        let ours = run(case);
        for (step, (a, b)) in their
            .as_array()
            .unwrap()
            .iter()
            .zip(ours.as_array().unwrap())
            .enumerate()
        {
            assert_eq!(a, b, "case {number} op {step}: {}", case["ops"][step]);
        }
        assert_eq!(their, &ours, "case {number}");
    }
}
