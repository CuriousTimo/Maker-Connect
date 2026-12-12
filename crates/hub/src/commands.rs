use crate::{Store, action, failed, jog_command, jog_move, probe_gcode, profiles, store};
use axum::{
    Form,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Redirect, Response},
};
use maker_connect_protocol as protocol;

/// Why a command may not go now, by the machine's state (PrusaLink's rules for an MK3,
/// `web/controls.py`): paused, no homing, Z or extruding; extruding needs 170 °C and no
/// print running.
fn refused_now(
    action: &str,
    gcode: &str,
    machine: &store::Machine,
    mk3: bool,
) -> Option<&'static str> {
    use protocol::MachineState::{Idle, Paused};
    let t = machine.telemetry.as_ref()?;
    let paused = t.state == protocol::MachineState::Paused;
    let z_move = gcode
        .lines()
        .any(|l| l.starts_with("G1") && l.split_whitespace().any(|w| w.starts_with('Z')));
    let xy_move = gcode.lines().any(|l| {
        l.starts_with("G1")
            && l.split_whitespace()
                .any(|w| w.starts_with('X') || w.starts_with('Y'))
    });
    let extrude = matches!(action, "extrude" | "retract");
    // PrusaLink's `api_printhead`: homing only idle or ready; Z only idle (ready, finished,
    // stopped); X and Y also paused.
    if mk3 && action == "home" && t.state != Idle {
        return Some("homes only when idle");
    }
    if mk3 && z_move && t.state != Idle {
        return Some("moves Z only when idle");
    }
    if mk3 && xy_move && !extrude && !matches!(t.state, Idle | Paused) {
        return Some("moves X and Y only when idle or paused");
    }
    if paused && action == "home" {
        return Some("not while a print is paused: homing would spoil it");
    }
    if paused && z_move {
        return Some("not while a print is paused: only X and Y move then");
    }
    // #208: no load or unload while a print runs or is paused; Filament change does it then.
    if matches!(action, "load-filament" | "unload-filament") && printing(machine) {
        return Some(NOT_WHILE_PRINTING);
    }
    if extrude {
        if matches!(
            t.state,
            protocol::MachineState::Busy | protocol::MachineState::Paused
        ) {
            return Some("not while it prints");
        }
        if t.nozzle_c.is_none_or(|c| c < 170.0) {
            return Some("the nozzle must be at least 170 °C to extrude");
        }
    }
    None
}

/// Why Load, Unload and the spool choice are off (#208, our UI's words).
pub(crate) const NOT_WHILE_PRINTING: &str =
    "not while a print runs or is paused: use Filament change";

/// Whether a print runs or is paused on it (#208's lock; lifted when the job ends).
pub(crate) fn printing(machine: &store::Machine) -> bool {
    machine.online
        && machine.telemetry.as_ref().is_some_and(|t| {
            matches!(
                t.state,
                protocol::MachineState::Busy | protocol::MachineState::Paused
            )
        })
}

/// Why Filament change (`M600`, #208; owner 2026-12-12, "1, alleen Buddy") may not go now. Behind
/// PrusaLink never: it runs no G-code while printing ("Can't run '{self.gcode}' while in
/// {state.name} state.", `command_handlers.py:352-354`, 3eb1917). On the Marlin agent the same rule
/// holds (`agent/src/marlin.rs` `execute_gcode`), so only once the print is paused.
pub(crate) fn filament_change_refused(machine: &store::Machine) -> Option<&'static str> {
    if crate::prusa_connect::prusalink(machine) {
        return Some(
            "PrusaLink runs no G-code while it prints, so it cannot change filament mid-print",
        );
    }
    let busy = machine
        .telemetry
        .as_ref()
        .is_some_and(|t| t.state == protocol::MachineState::Busy);
    if crate::prusa_connect::marlin_agent(machine) && busy {
        return Some("pause the print first: the agent runs G-code only then");
    }
    None
}

/// The preheat presets (material, nozzle °C, bed °C): one list for the head's menu and Controls'
/// Preheat buttons. Prusa Connect's `PREHEAT_PRESETS` (packages/svelte/src/domain/preheat.ts
/// @2e8c62b), the firmware's own list.
pub(crate) const PREHEAT_PRESETS: [(&str, f64, f64); 10] = [
    ("PLA", 215.0, 60.0),
    ("PETG", 230.0, 85.0),
    ("ASA", 260.0, 100.0),
    ("ABS", 255.0, 100.0),
    ("PC", 275.0, 100.0),
    ("FLEX", 240.0, 50.0),
    ("HIPS", 220.0, 100.0),
    ("PP", 240.0, 100.0),
    ("PVB", 215.0, 75.0),
    ("PA", 285.0, 100.0),
];

#[derive(serde::Deserialize, Default)]
pub(crate) struct CommandForm {
    /// One of the website's buttons ([`action`]).
    #[serde(default)]
    action: String,
    /// G-code typed in the terminal.
    #[serde(default)]
    gcode: String,
    /// The jog pad's step (mm) and speed (mm/min).
    #[serde(default)]
    step: Option<f64>,
    #[serde(default)]
    feed: Option<f64>,
    /// A temperature typed for the nozzle or the bed (°C).
    #[serde(default)]
    nozzle: Option<f64>,
    #[serde(default)]
    bed: Option<f64>,
    /// The speed and flow factors typed (%); empty when the machine does not tell them and
    /// nobody typed one (the form sends `speed=`, which must not refuse the form's other buttons).
    #[serde(default, deserialize_with = "blank_is_none")]
    speed: Option<f64>,
    #[serde(default, deserialize_with = "blank_is_none")]
    flow: Option<f64>,
    /// A power supply's value typed: V for `psu-voltage`, A for `psu-current` (part 11).
    #[serde(default, deserialize_with = "blank_is_none")]
    value: Option<f64>,
    /// A ZOYI meter's value (part 16, step 3): a word or a number as the form sends it.
    #[serde(default)]
    text: String,
    /// A cell tester's slot, 1 to 16 (part 12).
    #[serde(default, deserialize_with = "blank_is_none")]
    slot: Option<f64>,
}

/// A number field of the form: empty (or only spaces) is `None`, else the number it holds.
fn blank_is_none<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
    let text: Option<String> = serde::Deserialize::deserialize(d)?;
    match text.as_deref().map(str::trim) {
        None | Some("") => Ok(None),
        Some(n) => n.parse().map(Some).map_err(serde::de::Error::custom),
    }
}

/// A speed or flow factor someone typed, as G-code: whole percents in a range a print
/// survives (speed 10 to 300 %, flow 50 to 150 %).
fn factor_command(
    action: &str,
    speed: Option<f64>,
    flow: Option<f64>,
) -> Option<Result<(String, String), String>> {
    let (what, code, value, low, high) = match action {
        "set-speed" => ("Speed", "M220", speed, 10.0, 300.0),
        "set-flow" => ("Flow", "M221", flow, 50.0, 150.0),
        _ => return None,
    };
    let Some(value) = value.filter(|v| v.is_finite()).map(f64::round) else {
        return Some(Err(format!("{what}: type a percentage")));
    };
    if !(low..=high).contains(&value) {
        return Some(Err(format!("{what}: {low} to {high} %")));
    }
    Some(Ok((
        format!("{what} {value} %"),
        format!("{code} S{value}"),
    )))
}

/// The SDK's SET_VALUE for a speed, flow or target that `factor_command` or `heat_command`
/// made: the key PrusaLink's `SetValue` takes and the whole number of its `S`.
fn set_value(action: &str, gcode: &str) -> Option<serde_json::Value> {
    let key = match action {
        "set-speed" => "speed",
        "set-flow" => "flow",
        "set-nozzle" => "nozzle_temperature",
        "set-bed" => "bed_temperature",
        _ => return None,
    };
    let value: i64 = gcode.split_once(" S")?.1.parse().ok()?;
    Some(serde_json::json!({"command": "SET_VALUE", "kwargs": {key: value}}))
}

/// A temperature someone typed, as G-code: whole degrees from 0 (off) to the profile's
/// maximum (or a safe one without a profile).
fn heat_command(
    action: &str,
    nozzle: Option<f64>,
    bed: Option<f64>,
    profile: Option<&profiles::Profile>,
) -> Option<Result<(String, String), String>> {
    let (what, code, value, max) = match action {
        "set-nozzle" => (
            "Nozzle",
            "M104",
            nozzle,
            profile.and_then(|p| p.max_nozzle_c).unwrap_or(260.0),
        ),
        "set-bed" => (
            "Bed",
            "M140",
            bed,
            profile.and_then(|p| p.max_bed_c).unwrap_or(100.0),
        ),
        _ => return None,
    };
    let Some(value) = value.filter(|v| v.is_finite()) else {
        return Some(Err(format!("{what}: type a temperature")));
    };
    let value = value.round();
    if !(0.0..=max).contains(&value) {
        return Some(Err(format!("{what}: 0 to {max} °C on this machine")));
    }
    let label = if value == 0.0 {
        format!("{what} off")
    } else {
        format!("{what} to {value} °C")
    };
    Some(Ok((label, format!("{code} S{value}"))))
}

/// `Preheat <material>` for the spool (name, nozzle °C, bed °C): Preheat PLA's two lines with the
/// spool's temperatures, each checked as a typed one.
fn preheat_spool(
    (name, nozzle, bed): &(String, f64, f64),
    profile: Option<&profiles::Profile>,
) -> Result<(String, String), String> {
    let (_, heat) = heat_command("set-nozzle", Some(*nozzle), None, profile).expect("a heater")?;
    let (_, bed_heat) = heat_command("set-bed", None, Some(*bed), profile).expect("a heater")?;
    Ok((
        format!(
            "Preheat {name} ({:.0}/{:.0} °C)",
            nozzle.round(),
            bed.round()
        ),
        format!("{heat}\n{bed_heat}"),
    ))
}

/// G-code from the terminal: checked, and a label (its first non-blank line, trimmed). The
/// G-code itself is returned unchanged (no trim, no dropping of blank lines): the port splits it
/// as OctoPrint's terminal does. Short enough for every machine: a Prusa on built-in Connect
/// takes 512 bytes.
fn typed_gcode(text: &str) -> Result<(String, String), &'static str> {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.is_empty() {
        return Err("no G-code");
    }
    if lines.len() > 20 || text.len() > 480 {
        return Err("too long: at most 20 lines, 480 characters");
    }
    if lines
        .iter()
        .any(|l| l.chars().any(|c| c.is_control() || !c.is_ascii()))
    {
        return Err("G-code is plain text: letters, numbers, spaces");
    }
    let label = match lines.len() {
        1 => lines[0].to_owned(),
        n => format!("{} (+{} lines)", lines[0], n - 1),
    };
    Ok((label, text.to_owned()))
}

/// Why typed G-code to a laser is refused (our text).
pub(crate) const LASER_NO_GCODE: &str =
    "a laser takes no typed G-code: only Start burn switches it on";

pub(crate) async fn command(
    access: crate::access::Access,
    State(store): State<Store>,
    axum::extract::Path(id): axum::extract::Path<String>,
    headers: HeaderMap,
    Form(form): Form<CommandForm>,
) -> Response {
    let ppe_checks = store.ppe_rule(access.space, &id).await;
    // The machine as it is now, read once (the website's commands go into memory below).
    let found_machine = store
        .machine(access.space, &id)
        .await
        .map_err(|e| e.to_string());
    let machine_now = || found_machine.clone();
    // Controls' `Preheat <material>`: the spool on its tool, read before the lock.
    let spool = if form.action == "preheat-spool" {
        crate::materials::tools::spool_preheat(&store, access.space, &id).await
    } else {
        Ok(None)
    };
    // How it is reached, for queueing (None: not in the space).
    let link = found_machine
        .as_ref()
        .ok()
        .and_then(|m| m.as_ref())
        .map(|m| m.link.clone());
    let link = link.as_deref();
    // A laser takes no typed G-code: a line could switch it on without a frame, PPE or a person's
    // Start (docs/design/decisions/20261119-no-raw-gcode-on-a-laser.md).
    if !form.gcode.trim().is_empty()
        && let Ok(Some(machine)) = &found_machine
        && machine.kind == protocol::MachineKind::Laser
    {
        return (StatusCode::BAD_REQUEST, LASER_NO_GCODE).into_response();
    }
    // Typed G-code is damaging: its own grant by name (#314), whatever the role.
    if !form.gcode.trim().is_empty() {
        let gcode = crate::access::actions::DEVICE_GCODE;
        let held = match store.grants_of(&access).await {
            Ok(grants) => store.lock().unwrap().holds(&access, &id, gcode, &grants),
            Err(error) => return failed(error),
        };
        if held != Some(true) {
            let why = crate::access::action_refusal(gcode);
            return (StatusCode::FORBIDDEN, why).into_response();
        }
    }
    let mut store = store.lock().unwrap();
    // Switching things off never waits for PPE; everything else does.
    let off = form.gcode.trim().is_empty()
        && matches!(form.action.as_str(), "cooldown" | "fan-off" | "motors-off");
    if !off && let Err(refused) = crate::safety::check_ppe(&store, &ppe_checks, &access, &id) {
        return *refused;
    }
    if !form.gcode.trim().is_empty() {
        let (label, gcode) = match typed_gcode(&form.gcode) {
            Ok(typed) => typed,
            Err(why) => return (StatusCode::BAD_REQUEST, why).into_response(),
        };
        return match store.queue_command(link, &id, &label, &gcode) {
            Some(_) => StatusCode::NO_CONTENT.into_response(),
            None => (
                StatusCode::NOT_FOUND,
                "no such machine, or it takes no commands",
            )
                .into_response(),
        };
    }
    let step = form.step.unwrap_or(10.0);
    let feed = form.feed.unwrap_or(3000.0);
    // A laser on the agent: Part 4's commands, typed (docs/design/prusa-sdk-extension.md).
    if let Ok(Some(machine)) = machine_now()
        && crate::prusa_connect::laser_agent(&machine)
    {
        let Some((label, command)) = laser_command(&form.action, step, feed) else {
            return (StatusCode::BAD_REQUEST, "no such command").into_response();
        };
        let queued = store.queue_connect_command(link, &id, &label, &command, false);
        return queued_response(queued, &headers, &id);
    }
    // A cell tester on the agent: part 12's `SLOT_ACTION` (owner 2026-12-04).
    if let Ok(Some(machine)) = machine_now()
        && crate::prusa_connect::cells_agent(&machine)
    {
        let (label, command) = match slot_command(&form.action, form.slot) {
            Ok(found) => found,
            Err(why) => return (StatusCode::BAD_REQUEST, why).into_response(),
        };
        let queued = store.queue_connect_command(link, &id, &label, &command, false);
        return queued_response(queued, &headers, &id);
    }
    // A ZOYI meter on the agent: part 16's `SET_VALUE`, one kwarg per command.
    if let Ok(Some(machine)) = machine_now()
        && crate::prusa_connect::meter_agent(&machine)
    {
        let (label, command) = match meter_command(&form.action, &form.text) {
            Ok(found) => found,
            Err(why) => return (StatusCode::BAD_REQUEST, why).into_response(),
        };
        let queued = store.queue_connect_command(link, &id, &label, &command, false);
        return queued_response(queued, &headers, &id);
    }
    // A power supply on the agent: part 11's `SET_VALUE`, one kwarg per command.
    if let Ok(Some(machine)) = machine_now()
        && crate::prusa_connect::psu_agent(&machine)
    {
        let (label, command) = match psu_command(&form.action, form.value) {
            Ok(found) => found,
            Err(why) => return (StatusCode::BAD_REQUEST, why).into_response(),
        };
        let queued = store.queue_connect_command(link, &id, &label, &command, false);
        return queued_response(queued, &headers, &id);
    }
    let owned = |(l, g): (&str, &str)| (l.to_owned(), g.to_owned());
    let found = if form.action.starts_with("jog") {
        jog_command(&form.action, step, feed)
    } else if let Some(found) = factor_command(&form.action, form.speed, form.flow) {
        match found {
            Ok(found) => Some(found),
            Err(why) => return (StatusCode::BAD_REQUEST, why).into_response(),
        }
    } else if matches!(form.action.as_str(), "set-nozzle" | "set-bed") {
        let machine = match machine_now() {
            Ok(Some(machine)) => machine,
            Ok(None) => return (StatusCode::NOT_FOUND, "no such machine").into_response(),
            Err(error) => return failed(error),
        };
        let profile = machine.profile.as_deref().and_then(profiles::find);
        match heat_command(&form.action, form.nozzle, form.bed, profile) {
            Some(Ok(found)) => Some(found),
            Some(Err(why)) => return (StatusCode::BAD_REQUEST, why).into_response(),
            None => None,
        }
    } else if matches!(form.action.as_str(), "load-filament" | "unload-filament") {
        // Hot first, to the loaded spool's temperature (215 °C when it is not known), then the
        // firmware's own load or unload (Marlin's and Prusa's M701, M702).
        let machine = match machine_now() {
            Ok(Some(machine)) => machine,
            Ok(None) => return (StatusCode::NOT_FOUND, "no such machine").into_response(),
            Err(error) => return failed(error),
        };
        if machine.kind != protocol::MachineKind::Fdm {
            return (StatusCode::BAD_REQUEST, "filament goes into a 3D printer").into_response();
        }
        // A Prusa on its own firmware (Buddy): what Prusa's server sends (#215, owner 2026-11-27).
        if machine.link == "prusa-connect" && !crate::prusa_connect::marlin_agent(&machine) {
            let material = machine.loaded.as_ref().and_then(|l| l.material.as_deref());
            match buddy_filament(form.action == "load-filament", material) {
                Ok(found) => Some(found),
                Err(why) => return (StatusCode::BAD_REQUEST, why).into_response(),
            }
        } else {
            let hot = machine
                .loaded
                .as_ref()
                .and_then(|l| l.nozzle_c)
                .filter(|c| (150.0..=320.0).contains(c))
                .unwrap_or(215.0);
            let load = form.action == "load-filament";
            let label = if load {
                "Load filament"
            } else {
                "Unload filament"
            };
            Some((
                format!("{label} ({hot:.0} °C)"),
                format!("M109 S{hot:.0}\n{}", if load { "M701" } else { "M702" }),
            ))
        }
    } else if form.action == "filament-change" {
        // #208: `M600`, the owner's choice; on a Buddy printer as Connect's GCODE command. How the
        // firmware takes it mid-print: not checked.
        let machine = match machine_now() {
            Ok(Some(machine)) => machine,
            Ok(None) => return (StatusCode::NOT_FOUND, "no such machine").into_response(),
            Err(error) => return failed(error),
        };
        if machine.kind != protocol::MachineKind::Fdm {
            return (StatusCode::BAD_REQUEST, "filament goes into a 3D printer").into_response();
        }
        if let Some(why) = filament_change_refused(&machine) {
            return (StatusCode::CONFLICT, why).into_response();
        }
        Some(owned(("Filament change", "M600")))
    } else if form.action == "preheat-spool" {
        // Controls' `Preheat <material>` (owner, 2026-12-08, item 1): the spool on its tool, nozzle
        // at its OpenPrintTag preheat temperature, bed at its minimum; each within the machine as
        // a typed temperature is ([`heat_command`]), then sent as Preheat PLA's two lines are.
        let machine = match machine_now() {
            Ok(Some(machine)) => machine,
            Ok(None) => return (StatusCode::NOT_FOUND, "no such machine").into_response(),
            Err(error) => return failed(error),
        };
        let spool = match spool {
            Ok(Some(spool)) => spool,
            Ok(None) => {
                return (
                    StatusCode::BAD_REQUEST,
                    "no spool with a preheat and a bed temperature on this printer",
                )
                    .into_response();
            }
            Err(error) => return failed(error),
        };
        match preheat_spool(&spool, machine.profile.as_deref().and_then(profiles::find)) {
            Ok(found) => Some(found),
            Err(why) => return (StatusCode::BAD_REQUEST, why).into_response(),
        }
    } else if form.action == "probe-bed" {
        match machine_now() {
            Ok(Some(machine)) => match probe_gcode(&machine) {
                Ok(found) => Some(owned(found)),
                Err(why) => return (StatusCode::BAD_REQUEST, why).into_response(),
            },
            Ok(None) => return (StatusCode::NOT_FOUND, "no such machine").into_response(),
            Err(error) => return failed(error),
        }
    } else if form.action == "home"
        && machine_now()
            .ok()
            .flatten()
            .is_some_and(|m| crate::prusa_connect::prusalink(&m))
    {
        // PrusaLink's own Home (`web/controls.py:91-98`, 3eb1917): `G28 X Y Z`. A bare `G28` on
        // Prusa-Firmware also levels the bed ("Using `G28` without any parameters will perfom
        // homing of all axes AND mesh bed leveling", `Marlin_main.cpp:4190`).
        Some(owned(("Home", "G28 X Y Z")))
    } else {
        action(&form.action).map(owned)
    };
    let Some((label, gcode)) = found else {
        return (StatusCode::BAD_REQUEST, "no such command").into_response();
    };
    // As PrusaLink allows them (web/controls.py, api_printhead and api_tool): while paused
    // (a print it runs itself, from its card or its menu) no homing, no Z move and no
    // extruding, which would spoil the print; X and Y may move. Extruding wants a hot
    // nozzle (170 °C, PrusaLink's `min_temp_nozzle_e`).
    if let Ok(Some(machine)) = machine_now()
        && let Some(why) = refused_now(&form.action, &gcode, &machine, false)
    {
        return (StatusCode::CONFLICT, why).into_response();
    }
    // A Marlin printer on the agent takes no G-code while it prints (PrusaLink's rule,
    // `prusa_link.py:545-552`): speed, flow and the targets go as the SDK's SET_VALUE
    // (`command_handlers.py:395-415`; docs/design/prusa-sdk-extension.md part 9).
    let set_value = match machine_now() {
        Ok(Some(machine)) if crate::prusa_connect::marlin_agent(&machine) => {
            set_value(&form.action, &gcode)
        }
        _ => None,
    };
    let queued = match set_value {
        Some(command) => store.queue_connect_command(link, &id, &label, &command, false),
        None => store.queue_command(link, &id, &label, &gcode),
    };
    queued_response(queued, &headers, &id)
}

/// Load and unload on a Buddy printer, as Prusa's server sends them (`reference/prusa-connect`
/// 2e8c62b, `internal/connector/xbuddy`): load `M701 W2`, or `M701 S"<name>" W2` with the loaded
/// spool's material as the name (`gcode.go:184-203`); unload `M702 W2` (`verbs.go:314`). "W2 asks
/// the firmware to preheat the nozzle for the filament before it loads" (`gcode.go:174`), so no
/// `M109` first. A name with another character than "A-Z a-z 0-9 - _" (`gcode.go:208`) or longer
/// than seven (`verbs.go:99`, `maxFilamentNameLength = 7`) is refused with Prusa's words.
fn buddy_filament(load: bool, material: Option<&str>) -> Result<(String, String), &'static str> {
    if !load {
        return Ok(("Unload filament".to_owned(), "M702 W2".to_owned()));
    }
    let Some(name) = material.filter(|n| !n.is_empty()) else {
        return Ok(("Load filament".to_owned(), "M701 W2".to_owned()));
    };
    if name.chars().count() > 7
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(
            "A filament name holds only letters A to Z and a to z, digits, dash and underscore, and at most seven of them.",
        );
    }
    Ok((
        format!("Load filament ({name})"),
        format!("M701 S\"{name}\" W2"),
    ))
}

/// The G-code of a settings backup (#150): `M503` as typed in the terminal, sent the terminal's
/// way ([`typed_gcode`], `queue_command`): nothing of its own on the wire.
const SETTINGS_GCODE: &str = "M503";

/// Back up settings (#150): a Marlin printer on the agent is sent `M503` as typed G-code; the
/// command is marked a backup, and what the printer answers (its record's output) is the backup.
/// Who may press it is our UI's choice: the route needs `device.manage` (crate::access).
pub(crate) async fn settings_backup(
    access: crate::access::Access,
    State(store): State<Store>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Response {
    let machine = match store.machine(access.space, &id).await {
        Ok(Some(machine)) => machine,
        Ok(None) => return (StatusCode::NOT_FOUND, "no such machine").into_response(),
        Err(error) => return failed(error),
    };
    if !crate::prusa_connect::marlin_agent(&machine) {
        return (
            StatusCode::BAD_REQUEST,
            "settings backups are for a Marlin printer on the agent",
        )
            .into_response();
    }
    let (label, gcode) = typed_gcode(SETTINGS_GCODE).expect("M503 is typed G-code");
    let queued = {
        let mut legacy = store.lock().unwrap();
        let queued = legacy.queue_command(Some(&machine.link), &id, &label, &gcode);
        if let Some(queued) = queued {
            legacy.command_by(&id, queued, &access.actor);
        }
        queued
    };
    let Some(queued) = queued else {
        return (
            StatusCode::NOT_FOUND,
            "no such machine, or it takes no commands",
        )
            .into_response();
    };
    match store
        .mark_settings_backup(access.space, &id, queued, &access.actor)
        .await
    {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => failed(error),
    }
}

/// A settings backup as a text file: its lines as the printer said them, one per line.
pub(crate) async fn settings_backup_file(
    access: crate::access::Access,
    State(store): State<Store>,
    axum::extract::Path((id, backup)): axum::extract::Path<(String, i64)>,
) -> Response {
    match store.settings_backup(access.space, &id, backup).await {
        Ok(Some(found)) => {
            let mut text = found.lines.join("\n");
            text.push('\n');
            let day: String = crate::dates::iso(found.at).chars().take(10).collect();
            (
                [
                    ("content-type", "text/plain; charset=utf-8".to_owned()),
                    (
                        "content-disposition",
                        format!(r#"attachment; filename="m503-{day}-{backup}.txt""#),
                    ),
                ],
                text,
            )
                .into_response()
        }
        Ok(None) => (StatusCode::NOT_FOUND, "no such backup").into_response(),
        Err(error) => failed(error),
    }
}

/// Removes a settings backup (the command's record stays in the machine's history).
pub(crate) async fn remove_settings_backup(
    access: crate::access::Access,
    State(store): State<Store>,
    axum::extract::Path((id, backup)): axum::extract::Path<(String, i64)>,
) -> Response {
    // Staff (admin, owner) remove one; who manages the printer makes them (our UI's choice).
    if access.role < crate::access::Role::Admin {
        return (StatusCode::FORBIDDEN, "the space's staff remove a backup").into_response();
    }
    match store
        .remove_settings_backup(access.space, &id, backup)
        .await
    {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => (StatusCode::NOT_FOUND, "no such backup").into_response(),
        Err(error) => failed(error),
    }
}

/// The answer to a command queued (or not) from the website.
fn queued_response(queued: Option<u32>, headers: &HeaderMap, id: &str) -> Response {
    match queued {
        // The page sends it without leaving; a plain form comes back to the page.
        Some(_) if headers.contains_key("x-requested-with") => {
            StatusCode::NO_CONTENT.into_response()
        }
        Some(_) => Redirect::to(&format!("/machines/{id}#control")).into_response(),
        None => (
            StatusCode::NOT_FOUND,
            "no such machine, or it takes no commands",
        )
            .into_response(),
    }
}

/// Part 4's commands for a laser on the agent: a button as the SDK command, and its label. A jog
/// by the pad's steps and speeds only (`jog_move`: the hub's UI limits), X and Y only.
fn laser_command(action: &str, step: f64, feed: f64) -> Option<(String, serde_json::Value)> {
    let (label, name) = match action {
        "home" => ("Home", "HOME"),
        "unlock" => ("Unlock", "UNLOCK"),
        "set-origin" => ("Set origin here", "SET_ORIGIN"),
        "go-origin" => ("Go to origin", "GO_TO_ORIGIN"),
        _ => {
            let (label, [x, y, z], feed) = jog_move(action, step, feed)?;
            if z != 0.0 {
                return None;
            }
            let kwargs = serde_json::json!({"x": x, "y": y, "feed": feed});
            return Some((
                label,
                serde_json::json!({"command": "JOG", "kwargs": kwargs}),
            ));
        }
    };
    Some((label.to_owned(), serde_json::json!({"command": name})))
}

/// Part 12's `SLOT_ACTION` for a cell tester on the agent: megacnc's capacity test (`mCap`) or
/// its stop, on one slot of 16.
fn slot_command(
    action: &str,
    slot: Option<f64>,
) -> Result<(String, serde_json::Value), &'static str> {
    let slot = match slot {
        Some(s) if s.fract() == 0.0 && (1.0..=16.0).contains(&s) => s as u8,
        _ => return Err("The slot is from 1 to 16."),
    };
    let (what, macro_name) = match action {
        "cells-mcap" => ("Capacity test", "mCap"),
        "cells-stop" => ("Stop test", "stop"),
        _ => return Err("no such command"),
    };
    Ok((
        format!("{what}, slot {slot}"),
        serde_json::json!({"command": "SLOT_ACTION", "kwargs": {"slots": [slot], "action": macro_name}}),
    ))
}

#[cfg(test)]
#[test]
fn slot_commands() {
    assert_eq!(
        slot_command("cells-mcap", Some(1.0)).unwrap().1,
        serde_json::json!({"command": "SLOT_ACTION", "kwargs": {"slots": [1], "action": "mCap"}})
    );
    assert_eq!(
        slot_command("cells-stop", Some(16.0)).unwrap().0,
        "Stop test, slot 16"
    );
    assert!(slot_command("cells-mcap", Some(17.0)).is_err());
    assert!(slot_command("cells-mcap", None).is_err());
    assert!(slot_command("cells-ach", Some(1.0)).is_err());
}

/// Part 16's `SET_VALUE` for a ZOYI meter on the agent: the page's `meter-<kwarg>` with the value as
/// typed or chosen; the agent checks the word, as the meter does the range (`SYST:ERR?`). Numbers in
/// zoyi_gui's ranges (`genpanel.cpp:70`, `:82`, `:106`, `:168`), ours on the page only.
fn meter_command(action: &str, text: &str) -> Result<(String, serde_json::Value), String> {
    let key = action
        .strip_prefix("meter-")
        .ok_or_else(|| "no such command".to_owned())?;
    let text = text.trim();
    let number = || text.parse::<f64>().ok().filter(|v| v.is_finite());
    let value: serde_json::Value = match key {
        "instrument_mode"
        | "dmm_function"
        | "dmm_secondary"
        | "dmm_temperature_unit"
        | "generator_shape"
        | "generator_profile"
        | "generator_drive"
        | "generator_startup" => {
            if text.is_empty() {
                return Err(format!("'{key}' needs a value"));
            }
            text.into()
        }
        // Step 7: the form's text is the kwarg's object; the agent checks its fields.
        "scope_channel" | "scope_trigger" => match serde_json::from_str(text) {
            Ok(v @ serde_json::Value::Object(_)) => v,
            _ => return Err(format!("'{key}' needs an object")),
        },
        "scope_timebase" | "scope_position" | "scope_shift" => match number() {
            Some(v) => v.into(),
            None => return Err(format!("'{key}' is a number")),
        },
        // Step 9.
        // Step 10: a gain start is an object, the other starts a word.
        "scope_calibration_start" if text.starts_with('{') => match serde_json::from_str(text) {
            Ok(v @ serde_json::Value::Object(_)) => v,
            _ => return Err(format!("'{key}' needs an object")),
        },
        "scope_analysis_view"
        | "scope_bode_action"
        | "scope_calibration_start"
        | "scope_calibration_action"
        | "scope_interleave" => {
            if text.is_empty() {
                return Err(format!("'{key}' needs a value"));
            }
            text.into()
        }
        "scope_bode_setup" => match serde_json::from_str(text) {
            Ok(v @ serde_json::Value::Object(_)) => v,
            _ => return Err(format!("'{key}' needs an object")),
        },
        "dmm_statistics_reset"
        | "scope_single"
        | "scope_force"
        | "scope_auto"
        | "scope_center"
        | "scope_screenshot"
        | "scope_calibration_take" => true.into(),
        "dmm_auto"
        | "dmm_hold"
        | "dmm_relative"
        | "generator_output"
        | "scope_run"
        | "scope_interleave_watch"
        | "scope_output" => match text {
            "1" => true.into(),
            "0" => false.into(),
            _ => return Err(format!("'{key}' is 1 or 0")),
        },
        // Step 8: the agent checks it is one of zoyi_gui's depths.
        "scope_depth" => match text.parse::<u64>() {
            Ok(n) => n.into(),
            _ => return Err("'scope_depth' is a number of points".to_owned()),
        },
        "dmm_range" => match text.parse::<u64>() {
            Ok(n) if n >= 1 => n.into(),
            _ => return Err("The range is 1 or more.".to_owned()),
        },
        "generator_low" | "generator_high" => match text.parse::<u64>() {
            Ok(n) if n <= 4095 => n.into(),
            _ => return Err("A DAC code is from 0 to 4095.".to_owned()),
        },
        "generator_frequency" => match number() {
            Some(v) if (0.001..=10e6).contains(&v) => v.into(),
            _ => return Err("The frequency is from 0.001 Hz to 10 MHz.".to_owned()),
        },
        "generator_duty" => match number() {
            Some(v) if (0.1..=99.9).contains(&v) => v.into(),
            _ => return Err("The duty is from 0.1 to 99.9 %.".to_owned()),
        },
        _ => return Err("no such command".to_owned()),
    };
    let label = match &value {
        serde_json::Value::Bool(b) => format!("{key} {}", if *b { "on" } else { "off" }),
        v => format!(
            "{key} {}",
            v.as_str().map_or_else(|| v.to_string(), str::to_owned)
        ),
    };
    Ok((
        label,
        serde_json::json!({"command": "SET_VALUE", "kwargs": {key: value}}),
    ))
}

#[cfg(test)]
#[test]
fn meter_commands() {
    let kw = |a: &str, t: &str| meter_command(a, t).map(|(_, c)| c["kwargs"].clone());
    assert_eq!(
        kw("meter-dmm_hold", "1").unwrap(),
        serde_json::json!({"dmm_hold": true})
    );
    assert_eq!(
        kw("meter-dmm_function", "VOLT:DC").unwrap(),
        serde_json::json!({"dmm_function": "VOLT:DC"})
    );
    assert_eq!(
        kw("meter-generator_frequency", "1000").unwrap(),
        serde_json::json!({"generator_frequency": 1000.0})
    );
    assert_eq!(
        kw("meter-dmm_statistics_reset", "").unwrap(),
        serde_json::json!({"dmm_statistics_reset": true})
    );
    assert_eq!(
        kw("meter-scope_depth", "65536").unwrap(),
        serde_json::json!({"scope_depth": 65536})
    );
    assert_eq!(
        kw("meter-scope_analysis_view", "FFT").unwrap(),
        serde_json::json!({"scope_analysis_view": "FFT"})
    );
    assert_eq!(
        kw("meter-scope_bode_setup", r#"{"row":"START","index":2}"#).unwrap(),
        serde_json::json!({"scope_bode_setup": {"row": "START", "index": 2}})
    );
    assert_eq!(
        kw("meter-scope_screenshot", "").unwrap(),
        serde_json::json!({"scope_screenshot": true})
    );
    assert!(kw("meter-scope_bode_action", "").is_err());
    assert_eq!(
        kw("meter-scope_calibration_start", "ZERO HARD").unwrap(),
        serde_json::json!({"scope_calibration_start": "ZERO HARD"})
    );
    assert_eq!(
        kw(
            "meter-scope_calibration_start",
            r#"{"channel":1,"vdiv":1,"reference":3.3}"#
        )
        .unwrap(),
        serde_json::json!({"scope_calibration_start": {"channel": 1, "vdiv": 1, "reference": 3.3}})
    );
    assert_eq!(
        kw("meter-scope_output", "0").unwrap(),
        serde_json::json!({"scope_output": false})
    );
    assert!(kw("meter-scope_bode_setup", "3").is_err());
    assert!(kw("meter-generator_high", "4096").is_err());
    assert!(kw("meter-generator_duty", "100").is_err());
    assert_eq!(
        kw(
            "meter-scope_channel",
            r#"{"channel":1,"setting":"SCAL","value":0.5}"#
        )
        .unwrap(),
        serde_json::json!({"scope_channel": {"channel": 1, "setting": "SCAL", "value": 0.5}})
    );
    assert_eq!(
        kw("meter-scope_run", "0").unwrap(),
        serde_json::json!({"scope_run": false})
    );
    assert_eq!(
        kw("meter-scope_auto", "").unwrap(),
        serde_json::json!({"scope_auto": true})
    );
    assert!(kw("meter-scope_trigger", "SWE").is_err());
    assert!(kw("meter-scope_timebase", "x").is_err());
    assert!(kw("meter-dmm_range", "0").is_err());
    assert!(kw("meter-nope", "1").is_err());
    assert!(kw("psu-on", "").is_err());
}

/// Part 11's `SET_VALUE` for a power supply on the agent: Output on or off, or a typed voltage or
/// current limit, one kwarg each, in the UI's ranges (owner, 2026-11-29: 0–60 V, 0–6 A); the
/// register's steps, 0.01 V and 0.001 A (riden-dongle writes `value * 100` and `* 1000`, cut).
fn psu_command(
    action: &str,
    value: Option<f64>,
) -> Result<(String, serde_json::Value), &'static str> {
    let set = |key: &str, v: serde_json::Value| serde_json::json!({"command": "SET_VALUE", "kwargs": {key: v}});
    match action {
        "psu-on" => Ok(("Output on".to_owned(), set("output_on", true.into()))),
        "psu-off" => Ok(("Output off".to_owned(), set("output_on", false.into()))),
        "psu-voltage" => match value {
            Some(v) if (0.0..=60.0).contains(&v) => Ok((
                format!("Voltage {v:.2} V"),
                set("voltage_set", ((v * 100.0).round() / 100.0).into()),
            )),
            _ => Err("The voltage is from 0 to 60 V."),
        },
        "psu-current" => match value {
            Some(v) if (0.0..=6.0).contains(&v) => Ok((
                format!("Current limit {v:.3} A"),
                set("current_set", ((v * 1000.0).round() / 1000.0).into()),
            )),
            _ => Err("The current limit is from 0 to 6 A."),
        },
        "psu-ovp" => match value {
            Some(v) if (0.0..=60.0).contains(&v) => Ok((
                format!("OVP {v:.2} V"),
                set(
                    "over_voltage_protection",
                    ((v * 100.0).round() / 100.0).into(),
                ),
            )),
            _ => Err("OVP is from 0 to 60 V."),
        },
        "psu-ocp" => match value {
            Some(v) if (0.0..=6.0).contains(&v) => Ok((
                format!("OCP {v:.3} A"),
                set(
                    "over_current_protection",
                    ((v * 1000.0).round() / 1000.0).into(),
                ),
            )),
            _ => Err("OCP is from 0 to 6 A."),
        },
        _ => Err("no such command"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::link::tests::call;

    /// #215: a Buddy's Load and Unload as Prusa's server renders them: every case of its
    /// `internal/connector/xbuddy/loadfilament_test.go` (`:29-33`, `:63`), the eight-character
    /// name its host refuses (`verbs.go:99`), and `M702 W2` (`verbs.go:314`).
    #[test]
    fn a_buddys_filament_as_prusas_server() {
        let g = |load, m| buddy_filament(load, m).map(|(_, g)| g);
        assert_eq!(g(false, Some("PLA")), Ok("M702 W2".to_owned()));
        for (name, want) in [
            (Some("PETG"), r#"M701 S"PETG" W2"#),
            (Some("My_PLA-"), r#"M701 S"My_PLA-" W2"#),
            (None, "M701 W2"),
            (Some(""), "M701 W2"),
            (Some("ABCDEFG"), r#"M701 S"ABCDEFG" W2"#),
        ] {
            assert_eq!(g(true, name), Ok(want.to_owned()), "{name:?}");
        }
        for bad in [
            "PE\"TG",
            "PLA\r\nM502",
            "\n",
            "\r",
            "\t",
            "\\",
            "PL A",
            "PLA;x",
            "PLÁ",
            "PLA\x00",
            "ABCDEFGH",
        ] {
            assert!(g(true, Some(bad)).is_err(), "{bad:?}");
        }
    }

    /// A laser on the agent: its buttons as Part 4's commands; the pad's steps and speeds only,
    /// no Z, nothing else.
    #[test]
    fn a_laser_on_the_agent_gets_part_4s_commands() {
        let json = |a: &str| laser_command(a, 10.0, 3000.0).map(|(_, c)| c);
        assert_eq!(json("home"), Some(serde_json::json!({"command": "HOME"})));
        assert_eq!(
            json("unlock"),
            Some(serde_json::json!({"command": "UNLOCK"}))
        );
        assert_eq!(
            json("set-origin"),
            Some(serde_json::json!({"command": "SET_ORIGIN"}))
        );
        assert_eq!(
            json("go-origin"),
            Some(serde_json::json!({"command": "GO_TO_ORIGIN"}))
        );
        assert_eq!(
            laser_command("jog:1:-1", 0.1, 600.0),
            Some((
                "Move X+0.1 Y−0.1 mm".to_owned(),
                serde_json::json!({"command": "JOG", "kwargs": {"x": 0.1, "y": -0.1, "feed": 600.0}})
            ))
        );
        assert_eq!(json("jog:0:0:1"), None, "no Z");
        assert_eq!(
            laser_command("jog:1:0", 500.0, 3000.0),
            None,
            "not a step offered"
        );
        assert_eq!(json("settings"), None, "no Read settings");
        assert_eq!(json("cooldown"), None);
    }

    /// A power supply on the agent: its buttons as part 11's `SET_VALUE`, one kwarg each, only
    /// within 0–60 V and 0–6 A.
    #[test]
    fn a_power_supply_gets_part_11s_set_value() {
        let json = |a: &str, v| psu_command(a, v).map(|(_, c)| c);
        assert_eq!(
            json("psu-on", None),
            Ok(serde_json::json!({"command": "SET_VALUE", "kwargs": {"output_on": true}}))
        );
        assert_eq!(
            json("psu-off", None),
            Ok(serde_json::json!({"command": "SET_VALUE", "kwargs": {"output_on": false}}))
        );
        assert_eq!(
            psu_command("psu-voltage", Some(5.0)),
            Ok((
                "Voltage 5.00 V".to_owned(),
                serde_json::json!({"command": "SET_VALUE", "kwargs": {"voltage_set": 5.0}})
            ))
        );
        assert_eq!(
            json("psu-current", Some(0.4125)),
            Ok(serde_json::json!({"command": "SET_VALUE", "kwargs": {"current_set": 0.413}}))
        );
        for (action, bad) in [
            ("psu-voltage", Some(60.01)),
            ("psu-voltage", Some(-0.1)),
            ("psu-voltage", None),
            ("psu-current", Some(6.001)),
            ("psu-current", Some(f64::NAN)),
        ] {
            assert!(json(action, bad).is_err(), "{action} {bad:?}");
        }
        assert!(json("home", None).is_err());
    }

    /// `Preheat <material>`: the spool's nozzle and minimum bed temperature, as Preheat PLA's two
    /// lines; refused past the machine's maximum, as a typed temperature.
    #[test]
    fn the_spool_preheat_uses_its_temperatures() {
        let mk3s = profiles::find("prusa/mk3s");
        let spool = ("Prusament PETG".to_owned(), 240.0, 70.0);
        assert_eq!(
            preheat_spool(&spool, mk3s),
            Ok((
                "Preheat Prusament PETG (240/70 °C)".to_owned(),
                "M104 S240\nM140 S70".to_owned()
            ))
        );
        assert!(preheat_spool(&("Hot".to_owned(), 999.0, 60.0), mk3s).is_err());
    }

    /// Controls' Preheat buttons and the legacy G-code follow PREHEAT_PRESETS (one list).
    #[test]
    fn the_preheat_buttons_are_the_presets() {
        for (action, material) in [("preheat-pla", "PLA"), ("preheat-petg", "PETG")] {
            let (_, nozzle, bed) = PREHEAT_PRESETS.iter().find(|p| p.0 == material).unwrap();
            let (label, gcode) = crate::devices::legacy_gcode::action(action).unwrap();
            assert_eq!(gcode, format!("M104 S{nozzle}\nM140 S{bed}"), "{action}");
            assert!(label.contains(&format!("({nozzle}/{bed} °C)")), "{label}");
        }
    }

    use axum::body::Body;
    use axum::http::Request;

    /// Typed temperatures: whole degrees, up to the profile's maximum, 0 is off.
    #[test]
    fn typed_temperatures_stay_within_the_machine() {
        let mk3s = profiles::find("prusa/mk3s");
        assert!(mk3s.is_some());
        assert_eq!(
            heat_command("set-nozzle", Some(212.6), None, mk3s),
            Some(Ok(("Nozzle to 213 °C".to_owned(), "M104 S213".to_owned())))
        );
        assert_eq!(
            heat_command("set-bed", None, Some(0.0), mk3s),
            Some(Ok(("Bed off".to_owned(), "M140 S0".to_owned())))
        );
        assert!(matches!(
            heat_command("set-bed", None, Some(121.0), mk3s),
            Some(Err(_))
        ));
        assert!(matches!(
            heat_command("set-nozzle", Some(-5.0), None, mk3s),
            Some(Err(_))
        ));
        assert!(matches!(
            heat_command("set-nozzle", None, None, mk3s),
            Some(Err(_))
        ));
        assert!(matches!(
            heat_command("set-nozzle", Some(270.0), None, None),
            Some(Err(_))
        ));
        assert_eq!(heat_command("set-origin", None, None, mk3s), None);
        assert_eq!(
            factor_command("set-speed", Some(149.6), None),
            Some(Ok(("Speed 150 %".to_owned(), "M220 S150".to_owned())))
        );
        assert!(matches!(
            factor_command("set-flow", None, Some(30.0)),
            Some(Err(_))
        ));
        assert!(matches!(
            factor_command("set-speed", None, None),
            Some(Err(_))
        ));
        assert_eq!(factor_command("set-bed", None, None), None);
    }

    /// An empty speed field (the machine does not tell it) does not refuse the form: its other
    /// buttons still work, and Set on the empty field asks for a percentage.
    #[tokio::test]
    async fn an_empty_factor_field_is_none() {
        use axum::extract::{Form, FromRequest};
        let form = |body: &'static str| async move {
            let request = axum::http::Request::post("/")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(axum::body::Body::from(body))
                .unwrap();
            Form::<CommandForm>::from_request(request, &())
                .await
                .map(|Form(f)| f)
        };
        let f = form("action=set-flow&speed=&flow=120").await.ok().unwrap();
        assert_eq!((f.speed, f.flow), (None, Some(120.0)));
        let f = form("action=cooldown&speed=+&flow=").await.ok().unwrap();
        assert_eq!((f.speed, f.flow), (None, None));
        assert!(form("action=set-speed&speed=fast").await.is_err());
        assert!(matches!(
            factor_command("set-speed", f.speed, f.flow),
            Some(Err(_))
        ));
    }

    /// "Set speed" sends M220 S with whole percents from 10 to 300.
    /// Proves the row `M220 S` of docs/audits/prusalink.md.
    #[test]
    fn the_speed_goes_by_m220_s() {
        let sent = |v| factor_command("set-speed", Some(v), None);
        assert_eq!(sent(10.0).unwrap().unwrap().1, "M220 S10");
        assert_eq!(sent(300.0).unwrap().unwrap().1, "M220 S300");
        assert_eq!(sent(120.4).unwrap().unwrap().1, "M220 S120");
        assert!(sent(9.0).unwrap().is_err(), "M220 below 10 %");
        assert!(sent(301.0).unwrap().is_err(), "M220 above 300 %");
    }

    /// "Set flow" sends M221 S with whole percents from 50 to 150.
    /// Proves the row `M221 S` of docs/audits/prusalink.md.
    #[test]
    fn the_flow_goes_by_m221_s() {
        let sent = |v| factor_command("set-flow", None, Some(v));
        assert_eq!(sent(50.0).unwrap().unwrap().1, "M221 S50");
        assert_eq!(sent(150.0).unwrap().unwrap().1, "M221 S150");
        assert!(sent(49.0).unwrap().is_err(), "M221 below 50 %");
        assert!(sent(151.0).unwrap().is_err(), "M221 above 150 %");
    }

    /// Typed G-code is tidied and kept short enough for every machine.
    #[test]
    fn typed_gcode_is_checked() {
        assert_eq!(
            typed_gcode(" G28 \n\nG1 X10\n"),
            Ok(("G28 (+1 lines)".to_owned(), " G28 \n\nG1 X10\n".to_owned()))
        );
        assert!(typed_gcode("   ").is_err());
        assert!(typed_gcode(&"G4 P0\n".repeat(21)).is_err());
        assert!(typed_gcode("M117 \u{7}").is_err());
    }

    /// A machine the signed-in tester may use (not operate): a virtual machine of `profile`, idle.
    async fn usable(store: &crate::Store, profile: &str) -> String {
        let (space, id, _) = store.add_test_machine(profile, None).await;
        let user = store.user_id("tester").await.unwrap().unwrap();
        store
            .set_grant(space, &id, user, crate::access::Level::Use, user, None)
            .await
            .unwrap();
        store.idle_test_machine(&id).await;
        id
    }

    /// Home on a printer on PrusaLink is PrusaLink's own `G28 X Y Z`: a bare `G28` would also
    /// level its bed (Prusa-Firmware `Marlin_main.cpp:4190`); another printer keeps `G28`.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn home_on_prusalink_levels_no_bed(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let app = crate::auth::signed_in_app(store.clone()).await;
        let (space, id, _) = store
            .add_test_machine("prusa/mk3s", Some("prusa-connect"))
            .await;
        let user = store.user_id("tester").await.unwrap().unwrap();
        store
            .set_grant(space, &id, user, crate::access::Level::Operate, user, None)
            .await
            .unwrap();
        store.idle_test_machine(&id).await;
        let details = crate::store::Details {
            printer_type: Some("1.3.1".into()),
            ..Default::default()
        };
        store
            .set_details(&store.token_of(&id).await, &details)
            .await
            .unwrap();
        let home = Request::post(format!("/machines/{id}/command"))
            .header("content-type", "application/x-www-form-urlencoded")
            .body(Body::from("action=home"))
            .unwrap();
        call(&app, home).await;
        let open = store.lock().unwrap().open_commands(&id);
        assert_eq!(open, [r#"G28 X Y Z"#], "{open:?}");
    }

    /// The control rule (ui.md): without 'operate' the page shows no button that sends a command
    /// (pad, terminal, probe), one notice instead; with it, the pad is there.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn without_operate_the_controls_are_hidden(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let app = crate::auth::signed_in_app(store.clone()).await;
        let id = usable(&store, "prusa/mk3s").await;
        let page = || {
            Request::get(format!("/machines/{id}"))
                .body(Body::empty())
                .unwrap()
        };
        let html = call(&app, page()).await.1;
        assert!(
            html.contains("You may not move, heat or send G-code"),
            "{html}"
        );
        for sends in [r#"value="jog:0:1""#, "data-gcode ", r#"value="probe-bed""#] {
            assert!(!html.contains(sends), "{sends} shown without operate");
        }
        crate::auth::tester_may_operate(&store, &id).await;
        let html = call(&app, page()).await.1;
        assert!(!html.contains("You may not move, heat or send G-code"));
        assert!(html.contains(r#"value="jog:0:1""#));
        assert!(html.contains(r#"value="jog:0:0:-1""#));
    }

    /// A laser takes no typed G-code, also for whoever may operate it (decision
    /// 20261119-no-raw-gcode-on-a-laser); its page has no terminal and no Advanced tab, and its
    /// Controls are one card (laser.html): Coordinates with the pad, Origin and Machine.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_laser_takes_no_typed_gcode(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let app = crate::auth::signed_in_app(store.clone()).await;
        let laser = usable(&store, "ortur/lm2-pro-s2").await;
        let user = store.user_id("tester").await.unwrap().unwrap();
        let space = store.default_space().await.unwrap().0;
        store
            .set_grant(
                space,
                &laser,
                user,
                crate::access::Level::Operate,
                user,
                None,
            )
            .await
            .unwrap();
        for gcode in ["M3 S1000", "M105"] {
            let typed = Request::post(format!("/machines/{laser}/command"))
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(format!("gcode={gcode}")))
                .unwrap();
            let (status, why) = call(&app, typed).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{gcode}");
            assert_eq!(why, LASER_NO_GCODE);
        }
        assert!(
            store.lock().unwrap().open_commands(&laser).is_empty(),
            "nothing sent"
        );
        let page = call(
            &app,
            Request::get(format!("/machines/{laser}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .1;
        assert!(!page.contains(r#"<pre class="terminal""#), "no terminal");
        assert!(!page.contains(r##"href="#advanced""##), "no Advanced tab");
        assert!(page.contains("<h4>Coordinates</h4>") && page.contains(r#"class="ctl-cols""#));
        assert!(page.contains(r#"value="set-origin""#) && page.contains(r#"value="jog:1:1""#));
        assert!(page.contains(r#"data-live="pos_x""#), "X in the head");
        // Idle: nothing to stop (control_job answers 404), so no Stop and no hint.
        let actions = page
            .split(r#"<form class="job-actions""#)
            .nth(1)
            .unwrap()
            .split('>')
            .next()
            .unwrap();
        assert!(actions.contains("hidden"), "no Stop for an idle laser");
        let hint = page
            .split("data-laser-stop")
            .nth(1)
            .unwrap()
            .split('>')
            .next()
            .unwrap();
        assert!(hint.contains("hidden"), "no Stop hint for an idle laser");
    }
}
