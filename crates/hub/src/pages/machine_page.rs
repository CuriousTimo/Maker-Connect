//! A machine's page: four tabs (overview, control, telemetry, settings) of tiles and cards,
//! rendered here and kept live by its script (`machine.js`) from the server-sent events.
//! Every value the script updates carries `data-live="<key>"`, rendered here the same way.

use crate::profiles::{self, Profile};
use crate::store::{self, Machine};
use crate::{STYLE, escape};
use maker_connect_protocol::MachineKind;

mod control;
mod overview;
mod settings;
mod telemetry;
use control::*;
use overview::*;
pub(crate) use overview::{no_profile_notice, overview};
pub(crate) use settings::settings;
use settings::*;
use telemetry::*;

const MACHINE_STYLE: &str = include_str!("../machine.css");
const MACHINE_SCRIPT: &str = include_str!("../machine.js");

/// The design's badge class for a state class: as shell.js `ST`.
fn st_class(cls: &str) -> &'static str {
    match cls {
        "idle" | "cooling" | "loaded" => "idle",
        "busy" => "busy",
        "paused" | "attention" => "warn",
        "error" => "bad",
        "offline" | "disconnected" | "out" => "off",
        _ => "unk",
    }
}

/// How a machine's state is shown, and its badge's class: as the pages' `shownState` does.
/// A machine that is ready but waits for something (no cassette) shows that as a notice.
pub(crate) fn shown_state(machine: &Machine) -> (String, String) {
    if machine.out_of_use.is_some() {
        return ("Out of use".to_owned(), "out".to_owned());
    }
    let t = machine.telemetry.as_ref().filter(|_| machine.online);
    // A finished print on the bed: cooling, then it waits for someone to take it.
    if machine.on_bed.is_some()
        && let Some(t) = t.filter(|t| t.state == maker_connect_protocol::MachineState::Idle)
    {
        return if t.bed_c.is_some_and(|c| c > store::TAKE_BELOW_C) {
            ("Cooling".to_owned(), "cooling".to_owned())
        } else {
            ("Take the print".to_owned(), "attention".to_owned())
        };
    }
    match t {
        None => ("Offline".to_owned(), "offline".to_owned()),
        Some(t) => match (&t.problem, t.state) {
            (problem, maker_connect_protocol::MachineState::Attention) => (
                problem.clone().unwrap_or_else(|| "Attention".to_owned()),
                "attention".to_owned(),
            ),
            (Some(problem), maker_connect_protocol::MachineState::Idle) => {
                (problem.clone(), "attention".to_owned())
            }
            // HS7b: a laser with a job loaded, idle: it waits to be framed and started there.
            (None, maker_connect_protocol::MachineState::Idle)
                if machine
                    .job
                    .as_ref()
                    .is_some_and(|j| j.state == store::JobState::Loaded) =>
            {
                ("Loaded".to_owned(), "loaded".to_owned())
            }
            // Marlin's `busy:` keepalive on an idle printer (a home, a mesh): shown only.
            (None, maker_connect_protocol::MachineState::Idle) if t.firmware_busy => {
                ("Busy".to_owned(), "busy".to_owned())
            }
            _ => (t.state.label().to_owned(), t.state.label().to_lowercase()),
        },
    }
}

/// What the page shows beyond the machine itself: whether who looks may manage it, and its
/// latest jobs with their numbers.
pub struct Extra {
    /// Its Camera tab (crate::cameras): the cameras on it the person may watch.
    pub camera_tab: Option<String>,
    /// Its first camera, for the Now tab beside this print.
    pub camera_now: Option<String>,
    /// Who looks at it, and whether they are staff (admin, owner): they may change
    /// everyone's prints in its queue; others only their own (crate::queue).
    pub me: i64,
    pub staff: bool,
    pub manage: bool,
    /// Whether the person may use it (jobs and more): by permission, whatever their role.
    pub may_use: bool,
    /// May they move, heat and send G-code ('operate', crate::access): without it the controls
    /// that send commands are hidden, and one notice says so (ui.md, the control rule).
    pub may_operate: bool,
    /// The damaging actions given them by name (#314): typed G-code, Start burn.
    pub may_gcode: bool,
    pub may_burn: bool,
    /// When they asked the staff for permission, while nobody answered.
    pub asked: Option<i64>,
    /// When they asked the staff to operate it, while nobody answered.
    pub asked_operate: Option<i64>,
    /// Until when they confirmed having and wearing its PPE (crate::safety).
    pub ppe_until: Option<i64>,
    /// Whether the space asks for PPE before use.
    pub ppe_checks: bool,
    /// Spaces it could be moved to: (uid, label).
    pub move_to: Vec<(String, String)>,
    pub jobs: Vec<store::Job>,
    pub stats: store::JobStats,
    /// HS7b: a laser's loaded job was framed completely after its last Set origin.
    pub laser_framed: bool,
    /// HS7b: a Set origin was done on this laser since the hub started.
    pub laser_origin_set: bool,
    /// The spool on its tool, for Controls' `Preheat <material>`: the material's name, nozzle and
    /// bed °C (crate::materials::tools::spool_preheat).
    pub spool_preheat: Option<(String, f64, f64)>,
    /// A Host, Admin or Owner: approves or refuses what waits for approval in its queue (item 5).
    pub may_approve: bool,
    /// A laser's *Laser materials* card for its Control tab (crate::materials::laser, item 8); empty
    /// when there is none.
    pub laser_materials: String,
    /// A Marlin printer on the agent: its settings backups, newest first (#150).
    pub settings_backups: Vec<store::SettingsBackup>,
}

/// A machine without a profile: one from what it says of itself. A laser: its work area from
/// its controller; a Marlin printer on the agent: what its firmware says (M115, extension part 9).
fn told_profile(machine: &Machine) -> Option<Profile> {
    if crate::prusa_connect::marlin_agent(machine) {
        let details = machine.details.as_ref()?;
        let mut profile = profiles::from_firmware(details.firmware_info.as_ref()?);
        // The bed: the space's, when it said it (Settings, Profile); otherwise the one its M115
        // `area:` line said (part 9, `firmware_area`, #152).
        if let Some(bed) = machine.bed_mm.or_else(|| details.said_bed_mm()) {
            profile.build_volume_mm = bed;
        }
        return Some(profile);
    }
    let travel = machine.telemetry.as_ref()?.grbl.as_ref()?.travel_mm?;
    Some(profiles::from_controller(machine.kind, travel))
}

/// The whole page.
pub fn render(space: &str, machine: &Machine, extra: &Extra) -> String {
    let found = machine.profile.as_deref().and_then(profiles::find);
    let told = found.is_none().then(|| told_profile(machine)).flatten();
    let profile = found.or(told.as_ref());
    let (state, state_class) = shown_state(machine);
    let state_class = st_class(&state_class);
    let kind = profile.map_or(machine.kind.label(), |p| p.model.as_str());
    let link = link_label(machine);
    // the agent's release ("Maker Connect agent v…") follows as the firmware: the way once
    let shown_firmware = machine
        .telemetry
        .as_ref()
        .and_then(|t| t.firmware.as_deref())
        .or_else(|| machine.details.as_ref().and_then(|d| d.firmware.as_deref()));
    let link = if on_agent(machine)
        && shown_firmware.is_some_and(|f| f.starts_with("Maker Connect agent"))
    {
        ""
    } else {
        link
    };
    let laser = machine.kind == MachineKind::Laser;
    let subtitle = if machine.name.to_lowercase().contains(&kind.to_lowercase()) {
        link.to_owned()
    } else if link.is_empty() {
        kind.to_owned()
    } else {
        format!("{kind} · {link}")
    };
    format!(
        r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{name} · Maker Connect</title>
<link rel="icon" href="../logo.svg" type="image/svg+xml">
<style>
{STYLE}{MACHINE_STYLE}</style>
</head>
<body>
{header}
<main id="main" tabindex="-1" class="wide" data-id="{id}" data-me="{me}" data-staff="{staff}" data-approver="{approver}"{alarms}>
  <p class="crumbs"><a href="../machines">Machines</a> › {name}</p>
{head}
  {labels}
  {no_use}<div class="notices" data-notices>{notices}</div><div class="notices" data-question></div>
  <nav class="tabs" role="tablist">
    <a href="#now" role="tab">Now</a>
    {queue_tab}<a href="#controls" role="tab">Controls</a>
    {usb_tab}{camera_link}<a href="#machine" role="tab">Machine</a>
    <a href="#history" role="tab">History</a>
    {advanced_tab}</nav>
  <section class="tab" id="overview" role="tabpanel">
{overview}
  </section>
  <section class="tab" id="queue" role="tabpanel" hidden>
{queue}
  </section>
  <section class="tab" id="jobs" role="tabpanel" hidden>
{jobs}
  </section>
  <section class="tab" id="control" role="tabpanel" hidden>
{control}
<div class="grid-2 control-more">{filament}{sheet}</div>
  </section>
  <section class="tab" id="terminal" role="tabpanel" hidden>
{terminal}
  </section>
  <section class="tab" id="telemetry" role="tabpanel" hidden>
{telemetry}
  </section>
  {bed_level}
  {usb}
  {camera_panel}<section class="tab" id="settings" role="tabpanel" hidden>
{settings}
{upkeep}
{backups}
  </section>
</main>
<script>
{MACHINE_SCRIPT}</script>
</body>
</html>
"##,
        name = escape(&machine.name),
        header = crate::header(space, "../", "machines"),
        id = escape(&machine.id),
        head = head(
            machine,
            profile,
            &state,
            state_class,
            &subtitle,
            extra.may_operate
        ),
        queue_tab = if machine.kind == maker_connect_protocol::MachineKind::Label {
            ""
        } else {
            r##"<a href="#queue" role="tab">Queue <small class="tab-count" data-queue-count></small></a>
    "##
        },
        notices = notices(machine),
        me = extra.me,
        staff = extra.staff,
        approver = extra.may_approve,
        alarms = if laser {
            format!(r#" data-alarms="{}""#, escape(&crate::grbl_alarms::json()))
        } else {
            String::new()
        },
        queue = if machine.kind == maker_connect_protocol::MachineKind::Label {
            String::new()
        } else {
            queue_card(machine)
        },
        no_use = before_use(machine, extra),
        overview = if heats(machine) || laser {
            now(machine, profile, extra)
        } else {
            overview(machine, profile, "")
        },
        jobs = jobs_card(machine, extra),
        labels = labels_line(machine, extra.manage),
        filament = filament_card(machine, extra.may_operate),
        sheet = sheet_card(machine),
        upkeep = upkeep_card(machine, extra.manage),
        backups = settings_backups_card(machine, extra),
        control = control(
            machine,
            profile,
            &loaded_card(machine, extra),
            extra.may_operate,
            &no_operate(machine, extra),
            extra.spool_preheat.as_ref(),
        ) + &extra.laser_materials,
        telemetry = telemetry_tab(machine),
        settings = settings(machine, &extra.move_to, extra.ppe_checks),
        // A laser has no console (decision 20261119-no-raw-gcode-on-a-laser): no Advanced tab.
        advanced_tab = if laser {
            ""
        } else {
            r##"<a href="#advanced" role="tab">Advanced</a>
  "##
        },
        terminal = if laser {
            String::new()
        } else if extra.may_gcode || !store::takes_commands(&machine.link) {
            terminal(machine)
        } else if extra.may_operate {
            // #314: typed G-code is given by name, not by 'operate'.
            card(
                "Terminal",
                "",
                r#"<p class="empty">Typed G-code is a permission of its own on this machine; the space's staff give it.</p>"#,
            )
        } else {
            no_operate(machine, extra)
        },
        usb_tab = if machine.link == "prusa-connect" {
            r##"<a href="#files" role="tab">Files</a>
    "##
        } else {
            ""
        },
        usb = if machine.link == "prusa-connect" {
            storage_tab(machine)
        } else {
            String::new()
        },
        camera_link = if extra.camera_tab.is_some() {
            r##"<a href="#cameras" role="tab">Cameras</a>
    "##
        } else {
            ""
        },
        camera_panel = match &extra.camera_tab {
            Some(tab) => format!(
                r#"<section class="tab" id="camera" role="tabpanel" hidden>
<style>{}</style>{tab}
  </section>
  "#,
                crate::cameras_style()
            ),
            None => String::new(),
        },
        bed_level = if shows_bed_mesh(machine) {
            format!(
                r#"<section class="tab" id="bedlevel" role="tabpanel" hidden>
{}
  </section>"#,
                bed_level(machine, profile, extra.may_operate)
            )
        } else {
            String::new()
        },
    )
}

/// The head's and the machine list's icons (ui.md "Head", "The card"): our own drawings.
const ICON_NOZZLE: &str = r#"<svg class="ico" viewBox="0 0 20 20" aria-hidden="true"><path d="M5 3h10v6H5zM7 9h6l-2 5H9z" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round"/><path d="M10 14v3" stroke="currentColor" stroke-width="1.6"/></svg>"#;
const ICON_BED: &str = r#"<svg class="ico" viewBox="0 0 20 20" aria-hidden="true"><path d="M3 15h14" stroke="currentColor" stroke-width="1.8"/><path d="M6 12c-1-1.5 1-2.5 0-4M10 12c-1-1.5 1-2.5 0-4M14 12c-1-1.5 1-2.5 0-4" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/></svg>"#;
const ICON_SPEED: &str = r#"<svg class="ico" viewBox="0 0 20 20" aria-hidden="true"><path d="M3.5 14a6.5 6.5 0 0 1 13 0" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/><path d="M10 14l3.5-4" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/></svg>"#;
const ICON_FLOW: &str = r#"<svg class="ico" viewBox="0 0 20 20" aria-hidden="true"><path d="M10 3c3 4 5 6.5 5 9a5 5 0 0 1-10 0c0-2.5 2-5 5-9z" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round"/></svg>"#;

/// The page's head (Prusa Connect's printer head, our own build): the machine's picture; its
/// name, state and a pencil to rename it; what it is, its firmware and its material; for a
/// printer a row of live chips (nozzle, bed, speed, flow); and Set ready on the right.
fn head(
    machine: &Machine,
    profile: Option<&Profile>,
    state: &str,
    state_class: &str,
    subtitle: &str,
    may_operate: bool,
) -> String {
    let t = machine.telemetry.as_ref().filter(|_| machine.online);
    // Who may operate a machine that takes commands sets a heater from its value (Prusa Connect's
    // head): Off, the firmware's preheat presets, a value of one's own; up to the profile's maximum.
    let settable = may_operate && t.is_some() && crate::store::takes_commands(&machine.link);
    let menu = |key: &str, max: f64, pick: PresetColumn, now: f64| {
        let item = |text: &str, celsius: f64| {
            format!(
                r#"<span class="heat-set"><input type="hidden" name="{key}" value="{celsius:.0}"><button name="action" value="set-{key}">{text}</button></span>"#
            )
        };
        let mut items = item("Off", 0.0);
        for preset in crate::commands::PREHEAT_PRESETS
            .iter()
            .filter(|p| pick(p) <= max)
        {
            items.push_str(&item(
                &format!("{} <span>{:.0} °C</span>", preset.0, pick(preset)),
                pick(preset),
            ));
        }
        format!(
            r#"<form class="command temp-menu" method="post" action="{id}/command">{items}<label class="heat-set">Other <input type="number" name="{key}" min="0" max="{max:.0}" step="1" value="{now:.0}" inputmode="numeric"> °C <button name="action" value="set-{key}" class="btn small">Set</button></label></form>"#,
            id = escape(&machine.id),
        )
    };
    let picture = profile
        .and_then(Profile::image)
        .or_else(|| profiles::generic_image(machine.kind))
        .unwrap_or(r#"<div class="no-picture">No picture</div>"#);
    // printer.html: one muted line, what it is and its firmware.
    let firmware = t
        .and_then(|t| t.firmware.clone())
        .or_else(|| machine.details.as_ref().and_then(|d| d.firmware.clone()))
        .map(|v| format!(r#" · <span data-live="firmware">{}</span>"#, escape(&v)))
        .unwrap_or_default();
    let material = if heats(machine) {
        let (swatch, what) = match &machine.loaded {
            Some(l) => (
                l.color
                    .as_deref()
                    .filter(|c| {
                        c.starts_with('#')
                            && c.len() <= 9
                            && c[1..].chars().all(|ch| ch.is_ascii_hexdigit())
                    })
                    .map(str::to_owned),
                escape(&l.material.clone().unwrap_or_else(|| l.name.clone())),
            ),
            None => (
                None,
                format!(
                    r#"<span data-live="material">{}</span>"#,
                    escape(
                        &t.and_then(|t| t.material.clone())
                            .or_else(|| machine.details.as_ref().and_then(|d| d.material.clone()))
                            .unwrap_or_else(|| "None set".to_owned())
                    )
                ),
            ),
        };
        format!(
            r#"<a class="st val" href="../stock" aria-label="Material" title="Set a spool in Materials"><span class="swatch" style="background:{}"></span>{what}<span aria-hidden="true">▾</span></a>"#,
            swatch.as_deref().unwrap_or("transparent")
        )
    } else {
        String::new()
    };
    let chips = if heats(machine) {
        // printer.html: "Nozzle 215 °C / 215", the target only while one is set.
        let heat = |label: &str,
                    key: &str,
                    icon: &str,
                    now: Option<f32>,
                    target: Option<f32>,
                    on: Option<bool>| {
            let value = format!(
                r#"{icon}<b><span data-live="{key}_n">{}</span> °C</b><span data-live="{key}_t">{}</span>{}"#,
                escape(&now.map_or("–".to_owned(), |v| format!("{v:.1}"))),
                target_note(target),
                flame(key, on),
            );
            if !settable {
                return format!(
                    r#"<span class="st val" title="{label}" aria-label="{label}">{value}</span>"#
                );
            }
            let (max, pick, fallback): (f64, PresetColumn, f64) = if key == "bed" {
                (
                    profile.and_then(|p| p.max_bed_c).unwrap_or(100.0),
                    |p| p.2,
                    60.0,
                )
            } else {
                (
                    profile.and_then(|p| p.max_nozzle_c).unwrap_or(260.0),
                    |p| p.1,
                    215.0,
                )
            };
            let now = target.filter(|v| *v > 0.0).map_or(fallback, f64::from);
            format!(
                r#"<details class="temp-pick"><summary class="st val" title="{label}: set its temperature" aria-label="{label}: set its temperature">{value} <span aria-hidden="true">▾</span></summary>{}</details>"#,
                menu(key, max, pick, now)
            )
        };
        let pct = |label: &str, key: &str, icon: &str, v: Option<f32>| {
            format!(
                // Hidden while the machine does not tell it (a Marlin: OctoPrint reads no M220/M221);
                // machine.js shows it once it does.
                r#"<span class="st val" title="{label}" aria-label="{label}"{}>{icon}<b data-live="{key}">{}</b></span>"#,
                if v.is_none() { " hidden" } else { "" },
                v.map_or("–".to_owned(), |v| format!("{v} %"))
            )
        };
        format!(
            "{}{}{}{}",
            heat(
                "Nozzle",
                "nozzle",
                ICON_NOZZLE,
                t.and_then(|t| t.nozzle_c),
                t.and_then(|t| t.nozzle_target_c),
                t.and_then(|t| t.nozzle_heating),
            ),
            heat(
                "Bed",
                "bed",
                ICON_BED,
                t.and_then(|t| t.bed_c),
                t.and_then(|t| t.bed_target_c),
                t.and_then(|t| t.bed_heating),
            ),
            pct(
                "Speed",
                "speed",
                ICON_SPEED,
                t.and_then(|t| t.speed_percent)
            ),
            pct("Flow", "flow", ICON_FLOW, t.and_then(|t| t.flow_percent)),
        )
    } else if machine.kind == MachineKind::Laser {
        laser_chips(machine, profile)
    } else {
        String::new()
    };
    // Set ready (Prusa Connect's head button): the print is taken off the bed, so the next
    // job may start; once ready, it can be taken back. Greyed out while there is nothing to say.
    let id = escape(&machine.id);
    let ready = if machine.kind == MachineKind::Scale {
        String::new()
    } else if machine.ready.is_some() && machine.job.is_none() && machine.on_bed.is_none() {
        format!(
            r#"<form method="post" action="{id}/not-ready" data-async data-done="Not ready" data-then="reload"><span class="fw"><button class="btn small">Ready · undo</button></span></form>"#
        )
    } else {
        // A Prusa on its own Connect: as Prusa Connect, in IDLE, READY, STOPPED and FINISHED
        // (`xbuddy/states.go:45-46`), all of which the hub shows as idle. Kept up to date on
        // the page as the state changes (machine.js, `data-set-ready`).
        let may = machine.on_bed.is_some()
            || (machine.link == "prusa-connect"
                && machine.job.is_none()
                && machine.online
                && machine
                    .telemetry
                    .as_ref()
                    .is_some_and(|t| t.state == maker_connect_protocol::MachineState::Idle));
        format!(
            r#"<form method="post" action="{id}/taken" data-async data-done="Ready" data-then="reload"><span class="fw"><button class="btn small" data-set-ready{}>Set ready</button></span></form>"#,
            if may {
                ""
            } else {
                r#" disabled title="Ready once a finished print is taken off""#
            }
        )
    };
    // The one thing to do on a machine that does nothing: give it a file (the same link as the
    // empty "This print" card's).
    let start = match machine.kind {
        _ if machine.job.is_some() || machine.on_bed.is_some() => "",
        MachineKind::Fdm => {
            r#"<span class="fw"><a class="btn primary small" href="../files">Print a file</a></span>"#
        }
        MachineKind::Laser => {
            r#"<span class="fw"><a class="btn primary small" href="../files">Load a file</a></span>"#
        }
        _ => "",
    };
    format!(
        r##"<div class="mhead card">
    <div class="mhead-pic picture">{picture}</div>
    <div class="mhead-main">
      <div class="mhead-title"><h1>{name}</h1><a class="rename" href="#machine" title="Rename" aria-label="Rename"><svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true"><path d="M4 20h4L19 9l-4-4L4 16v4zM14 6l4 4" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round"/></svg></a><span class="st {state_class}" data-live="state">{state}</span>{chips}{material}</div>
      <p class="muted">{subtitle}{firmware}</p>
    </div>
    <div class="mhead-act">{start}{ready}</div>
  </div>"##,
        name = escape(&machine.name),
        state = escape(state),
        subtitle = escape(subtitle),
    )
}

/// The printer's storage on its Connect, filled by the page's script: a Prusa's USB stick, a
/// Marlin printer's agent storage (`docs/design/prusa-sdk-extension.md` part 9), the root
/// `printer_files::storage_root` gives.
fn storage_tab(machine: &Machine) -> String {
    let first = crate::printer_files::storages_of(machine)
        .swap_remove(0)
        .path;
    let root = first.as_str();
    let name = if crate::prusa_connect::marlin_agent(machine) {
        "agent's storage"
    } else if crate::prusa_connect::prusalink(machine) {
        "storage"
    } else {
        "USB stick"
    };
    USB_TAB
        .replace("{root}", &escape(root))
        .replace("{name}", name)
        .replace("{Name}", &(name[..1].to_uppercase() + &name[1..]))
}

const USB_TAB: &str = r#"<section class="tab" id="usb" role="tabpanel" hidden>
  <div class="card usb" data-usb data-usb-root="{root}" data-usb-name="{name}">
    <div class="card-head"><div><h3 data-usb-crumbs>{Name}</h3><p class="card-sub" data-usb-status></p><p class="card-sub" data-usb-transfer role="status" hidden></p></div><div class="usb-storages" data-usb-storages role="group" aria-label="Storage" hidden></div></div>
    <div class="usb-tools" data-usb-tools>
      <form data-usb-send class="usb-send"><select data-usb-file aria-label="A file from Files"><option value="">A file from Files…</option></select><button>Send here</button><label class="button ghost" data-usb-pick-label>From this computer…<input type="file" accept=".gcode,.gco,.g,.bgcode" data-usb-pick hidden></label></form>
      <form data-usb-folder class="usb-new"><input name="name" required maxlength="60" pattern="[A-Za-z0-9 _\-]+" placeholder="New folder" aria-label="Name of a new folder"><button class="ghost">Make</button></form>
    </div>
    <div class="usb-uploads" data-usb-uploads></div>
    <div class="usb-list" data-usb-list><p class="empty">Waiting for the printer…</p></div>
    <p class="hint">Files come from the printer one by one, with the picture the slicer put in them. A file sent here is fetched by the printer itself; printing a file from Files on this printer sends it here first.</p>
  </div>
</section>"#;

/// What someone should know before anything else, under the title: the machine is out of
/// use, or a finished print waits on its bed. As the page's script draws them, live.
fn notices(machine: &Machine) -> String {
    let id = escape(&machine.id);
    let mut out = String::new();
    if let Some(o) = &machine.out_of_use {
        let why = if o.reason.is_empty() {
            String::new()
        } else {
            format!(": {}", escape(&o.reason))
        };
        out += &format!(
            r#"<div class="notice out"><span><b>Out of use</b>{why}. It takes no jobs until it is back.</span><form method="post" action="{id}/out-of-use" data-async data-done="Back in use" data-then="reload"><input type="hidden" name="action" value="back"><button class="ghost">Back in use</button></form></div>"#
        );
    }
    if let Some(u) = machine.upkeep.as_ref().filter(|u| u.due) {
        out += &format!(
            r##"<div class="notice bed"><span><b>Service due</b>: {:.0} of {:.0} {}. It takes no work from the queue until it is done.</span><a href="#settings">Upkeep</a></div>"##,
            u.since_h,
            u.every_h,
            work_hours(machine.kind)
        );
    }
    // A plate for a project waits for someone: the same as the script draws (confirmHtml).
    if let Some(c) = &machine.confirm {
        let ok = c.state == "finished";
        out += &format!(
            r#"<div class="notice confirm"><span><b>{file}</b>{part} {how}</span>
      <form data-confirm action="{id}/ready"><input type="hidden" name="job" value="{job}">
        <label>Good <input name="good" type="number" min="0" max="10000" value="{good}" aria-label="Parts that came off good"> / {per}</label>
        <button>Set ready</button><button class="danger" formaction="{id}/bad">Bad print</button></form></div>"#,
            file = escape(&c.file_name),
            part = if c.part.is_empty() {
                String::new()
            } else {
                format!(
                    " for <b>{}</b>{}",
                    escape(&c.part),
                    if c.project.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", escape(&c.project))
                    }
                )
            },
            how = if ok {
                "is done: how many came off good?"
            } else if c.state == "failed" {
                "failed: did any come off good?"
            } else {
                "was stopped: did any come off good?"
            },
            job = c.job,
            good = if ok { c.per_plate } else { 0 },
            per = c.per_plate,
        );
    }
    if let Some(bed) = &machine.on_bed {
        let t = machine.telemetry.as_ref().filter(|_| machine.online);
        let warm = t.and_then(|t| t.bed_c).filter(|c| *c > store::TAKE_BELOW_C);
        let how = match warm {
            Some(c) => format!(
                "the bed cools ({c:.0} °C); take it at {:.0} °C or below",
                store::TAKE_BELOW_C
            ),
            None => "the bed is cool: take it off".to_owned(),
        };
        out += &format!(
            r#"<div class="notice bed"><span><b>{}</b> is done and on the bed: {how}. The next job waits until it is taken.</span><form method="post" action="{id}/taken" data-async data-done="Print taken" data-then="reload"><button>Print taken</button></form></div>"#,
            escape(&bed.file_name)
        );
    }
    // A file by that name on the stick: the file waits until the user replaces it (B5).
    for taken in &machine.name_taken {
        out += &format!(
            r#"<div class="notice taken"><span><b>{}</b> waits: {}. Replace it with this file?</span><form method="post" action="{id}/usb/replace" data-async data-done="Replacing" data-then="reload"><input type="hidden" name="transfer" value="{}"><button>Replace</button></form></div>"#,
            escape(&taken.file_name),
            escape(
                taken
                    .reason
                    .as_deref()
                    .unwrap_or("a file by that name is on the stick")
            ),
            escape(&taken.transfer)
        );
    }
    // Ready for the next job, until it starts; taken back as PrusaLink's "cancel ready".
    if machine.on_bed.is_none()
        && machine.job.is_none()
        && let Some(ready) = &machine.ready
    {
        out += &format!(
            r#"<div class="notice ready"><span>Ready for the next job: <b>{}</b> was taken off.</span><form method="post" action="{id}/not-ready" data-async data-done="Not ready" data-then="reload"><button>Not ready after all</button></form></div>"#,
            escape(&ready.file_name)
        );
    }
    out
}

/// The bed level tab: the last mesh as numbers, and as a surface, a map and a table.
fn bed_level(machine: &Machine, profile: Option<&Profile>, operate: bool) -> String {
    let mesh = machine.mesh.as_ref();
    let range = mesh.and_then(|m| {
        maker_connect_protocol::Mesh {
            rows: m.rows.clone(),
        }
        .range()
    });
    let mm = |v: f32| format!("{v:+.3}");
    let tiles = tile(
        "Range",
        "mesh_range",
        range.map(|(low, high)| format!("{:.3}", high - low)),
        "mm",
        "none",
        "highest minus lowest".to_owned(),
    ) + &tile(
        "Lowest",
        "mesh_low",
        range.map(|(low, _)| mm(low)),
        "mm",
        "none",
        "below where it should be".to_owned(),
    ) + &tile(
        "Highest",
        "mesh_high",
        range.map(|(_, high)| mm(high)),
        "mm",
        "none",
        "above where it should be".to_owned(),
    ) + &tile(
        "Measured",
        "mesh_age",
        mesh.map(|m| ago(store::now() - m.taken_at)),
        "",
        "mesh_points",
        mesh.map_or("never".to_owned(), |m| {
            format!(
                "{} × {} points",
                m.rows.first().map_or(0, Vec::len),
                m.rows.len()
            )
        }),
    );
    let probe = match crate::probe_gcode(machine) {
        Ok(_) if store::takes_commands(&machine.link) && operate => format!(
            r#"<form class="command" method="post" action="{}/command"><button name="action" value="probe-bed">Probe bed</button></form>"#,
            escape(&machine.id)
        ),
        Ok(_) => String::new(),
        Err(why) => format!(r#"<p class="card-sub">{}</p>"#, escape(why)),
    };
    let [width, depth, _] = profile
        .map(|p| p.build_volume_mm)
        .filter(|v| v[0] > 0.0)
        .unwrap_or([200.0; 3]);
    let data = serde_json::to_string(&mesh).unwrap_or_else(|_| "null".to_owned());
    format!(
        r#"<div class="tiles">{tiles}</div>
<div class="card">
  <div class="card-head">
    <div><h3>Bed mesh</h3><p class="card-sub">How far each point is from where the machine expects the bed · seen from the front · drag to turn</p></div>
    <div class="views" role="group" aria-label="View">
      <button type="button" class="ghost" data-mesh-view="surface" aria-pressed="true">3D</button>
      <button type="button" class="ghost" data-mesh-view="map" aria-pressed="false">Map</button>
      <button type="button" class="ghost" data-mesh-view="table" aria-pressed="false">Table</button>
    </div>
  </div>
  <div class="mesh-scale"><span data-scale-low>–</span><i></i><span data-scale-high>–</span><small data-exaggeration></small></div>
  <div class="mesh-empty" data-mesh-empty{empty_hidden}>No mesh yet.</div>
  <canvas id="mesh3d" data-bed-width="{width}" data-bed-depth="{depth}" aria-label="The bed mesh as a surface"></canvas>
  <div data-mesh-map hidden></div>
  <div class="table-wrap" data-mesh-table hidden></div>
  <div class="probe">{probe}<p class="note" data-command-status role="status"></p></div>
</div>
<script type="application/json" id="mesh-data">{data}</script>"#,
        empty_hidden = if mesh.is_some() { " hidden" } else { "" },
    )
}

/// "12 s ago", "5 min ago", "3 h ago", "2 days ago".
pub(crate) fn ago(seconds: i64) -> String {
    match seconds {
        s if s < 60 => format!("{s} s ago"),
        s if s < 3600 => format!("{} min ago", s / 60),
        s if s < 86_400 => format!("{} h ago", s / 3600),
        s => format!("{} days ago", s / 86_400),
    }
}

/// A scale's live line (Step 3e, E11): the status in usbscale's words (none for 4, where usbscale
/// prints the weight), then the weight and the unit as the scale says them.
pub(crate) fn scale_line(reading: &maker_connect_protocol::ScaleReading) -> String {
    let weight = format!("{} {}", reading.weight, reading.unit_name);
    if reading.status_text.is_empty() {
        weight
    } else {
        format!("{} · {weight}", reading.status_text)
    }
}

fn heats(machine: &Machine) -> bool {
    machine.kind == MachineKind::Fdm
}

/// Whether the page has the bed mesh (its view and Probe bed): a printer that heats, and not one
/// on Prusa Connect, whose protocol carries no mesh. Buddy's Connect client sends none
/// (Prusa-Firmware-Buddy v9.1.0 `src/connect`: no mesh in its telemetry, `render.cpp:128-310`,
/// nor in its events), and Prusa's server keeps none (`reference/prusa-connect`
/// `internal/connector/xbuddy/inbound.go:136-159`, the telemetry it keeps). Ours: hiding the
/// section (the server has no page to hide it on).
pub(crate) fn shows_bed_mesh(machine: &Machine) -> bool {
    if crate::prusa_connect::marlin_agent(machine) {
        // A Marlin printer on the agent: when its M115 says it keeps a mesh (`Cap:LEVELING_DATA`,
        // extension part 9; ui.md "Bed level").
        return machine
            .details
            .as_ref()
            .is_some_and(|d| d.can("LEVELING_DATA"));
    }
    // A printer on PrusaLink: PrusaLink sends its mesh (`MESH_BED_DATA`, `prusa_link.py:680-685`).
    if crate::prusa_connect::prusalink(machine) {
        return true;
    }
    heats(machine) && machine.link != "prusa-connect"
}

/// A tile: a label, a big live value with its unit, and a live line below.
fn tile(
    label: &str,
    key: &str,
    value: Option<String>,
    unit: &str,
    sub_key: &str,
    sub: String,
) -> String {
    format!(
        r#"<div class="tile"><div class="label">{label}</div><div class="value"><span data-live="{key}">{}</span><small>{unit}</small></div><div class="sub ticker"><span data-live="{sub_key}">{}</span></div></div>"#,
        escape(value.as_deref().unwrap_or("–")),
        escape(&sub)
    )
}

/// A laser's head chips (laser.html): X and Y where the controller says the head is, live, and
/// the laser's optical power (as said under Machine, else its profile's).
fn laser_chips(machine: &Machine, profile: Option<&Profile>) -> String {
    let t = machine.telemetry.as_ref().filter(|_| machine.online);
    let axis = |name: &str, key: &str, what: &str, i: usize| {
        format!(
            r#"<span class="st val" title="{name}, {what}" aria-label="{name}"><small>{name}</small><b data-live="{key}">{}</b> mm</span>"#,
            t.and_then(|t| t.position_mm)
                .and_then(|p| p[i])
                .map_or("–".to_owned(), |v| format!("{v:.1}"))
        )
    };
    let power = machine
        .laser_w
        .or(profile.and_then(|p| p.laser_w))
        .map_or(String::new(), |w| {
            format!(
                r#"<span class="st val" title="Optical power" aria-label="Laser"><small>Laser</small><b>{w} W</b></span>"#
            )
        });
    axis("X", "pos_x", "from the left", 0) + &axis("Y", "pos_y", "from the front", 1) + &power
}

/// Which of a preset's temperatures a heater takes (its nozzle's or its bed's).
type PresetColumn = fn(&(&str, f64, f64)) -> f64;

/// A head chip's target: " / 215" while one is set (printer.html), else nothing.
fn target_note(target: Option<f32>) -> String {
    match target {
        Some(target) if target > 0.0 => format!(" / {target:.0}"),
        _ => String::new(),
    }
}

/// The flame of a heater: `data-on` says whether it has power ("" when not told).
fn flame(key: &str, heating: Option<bool>) -> String {
    let (on, said) = match heating {
        Some(true) => ("true", "Heater on"),
        Some(false) => ("false", "Heater off"),
        None => ("", ""),
    };
    format!(
        r#"<span class="flame" data-heater="{key}" data-on="{on}" role="img" aria-label="{said}" title="{said}"><svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true"><path d="M12 2.5c.6 3.2 2.6 4.9 4.2 6.9 1.4 1.8 2.3 3.6 2.3 5.8A6.5 6.5 0 0 1 12 21.7a6.5 6.5 0 0 1-6.5-6.5c0-2.3 1-4.2 2.6-5.7.2 1.6.9 2.8 2.1 3.5-.4-3.9.5-7.3 1.8-10.5z" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round"/></svg></span>"#
    )
}

fn position_tiles(machine: &Machine) -> String {
    let t = machine.telemetry.as_ref().filter(|_| machine.online);
    let axis = |i: usize| {
        t.and_then(|t| t.position_mm)
            .and_then(|p| p[i])
            .map(|v| format!("{v:.1}"))
    };
    tile(
        "X",
        "pos_x",
        axis(0),
        "mm",
        "none",
        "from the left".to_owned(),
    ) + &tile(
        "Y",
        "pos_y",
        axis(1),
        "mm",
        "none",
        "from the front".to_owned(),
    )
}

/// A card: a title, a line under it, and what it holds.
fn card(title: &str, sub: &str, body: &str) -> String {
    format!(
        r#"<div class="card"><div class="card-head"><div><h3>{title}</h3>{}</div></div>{body}</div>"#,
        if sub.is_empty() {
            String::new()
        } else {
            format!(r#"<p class="card-sub">{sub}</p>"#)
        }
    )
}

/// A row of a definition list; nothing when there is no value.
fn row(label: &str, value: Option<String>) -> String {
    value.map_or(String::new(), |v| {
        format!("<dt>{label}</dt><dd>{}</dd>", escape(&v))
    })
}

/// The machine's profile as shown: its model, and whether it was recognised or chosen.
fn profile_name(machine: &Machine, p: &Profile) -> String {
    format!(
        "{}{}",
        p.model,
        if p.id.is_empty() {
            ": $130 to $132; choose a profile under Settings"
        } else if machine.profile_chosen {
            ""
        } else {
            " (recognised)"
        }
    )
}

/// Its labels under the title; who may manage it edits them there.
fn labels_line(machine: &Machine, manage: bool) -> String {
    let tags: String = machine
        .labels
        .iter()
        .map(|l| format!(r#"<span class="tag">{}</span>"#, escape(l)))
        .chain(machine.induction_required.then(|| {
            if machine.training {
                r#"<span class="tag induction" title="Only who had the training may use it">training</span>"#.to_owned()
            } else {
                r#"<span class="tag induction" title="Only who has permission may use it">permission</span>"#.to_owned()
            }
        }))
        .collect();
    let edit = if manage {
        format!(
            r#"<details class="label-edit"><summary>{}</summary><form method="post" action="{id}/labels" data-async data-then="reload" data-done="Labels saved"><input name="labels" value="{value}" maxlength="300" placeholder="MK4-BL, Room 2" aria-label="Labels, separated by commas"><button>Save</button></form></details>"#,
            if machine.labels.is_empty() {
                "Add labels"
            } else {
                "Edit labels"
            },
            id = escape(&machine.id),
            value = escape(&machine.labels.join(", ")),
        )
    } else {
        String::new()
    };
    if tags.is_empty() && edit.is_empty() {
        return String::new();
    }
    format!(r#"<div class="tags head-tags">{tags}{edit}</div>"#)
}

/// What its upkeep counts, in the words of its kind (ours, UI only): hours of its jobs.
fn work_hours(kind: MachineKind) -> &'static str {
    match kind {
        MachineKind::Laser => "burning hours",
        MachineKind::Cnc | MachineKind::Cutter => "cutting hours",
        _ => "printing hours",
    }
}

/// Where the controls would be, for someone without 'operate' on this machine (ui.md, the
/// control rule and Ask for permission): one notice of what they may not do, no buttons that
/// would be refused; for who may use it, Ask for permission (a request for 'operate'), or when
/// they asked. Who may not use it asks for that first, in the notice above the tabs.
fn no_operate(machine: &Machine, extra: &Extra) -> String {
    let ask = if !extra.may_use {
        String::new()
    } else {
        match extra.asked_operate {
            Some(at) => format!(
                "<small>Asked on {}.</small>",
                crate::space_page::local_day(at)
            ),
            None => format!(
                r#"<form method="post" action="{}/ask" data-async data-then="reload" data-done="Asked"><input type="hidden" name="level" value="operate"><button>Ask for permission</button></form>"#,
                escape(&machine.id)
            ),
        }
    };
    format!(
        r##"<div class="notices"><div class="notice before-use"><span><b>You may not move, heat or send G-code to {}.</b> That takes 'operate' permission on it ('use' is jobs only); the space's staff give it.</span>{ask}</div></div>"##,
        escape(&machine.name)
    )
}

/// Above the tabs, when it matters: may this person use it (else: ask the staff), and the
/// PPE to have and wear before they do (crate::safety).
fn before_use(machine: &Machine, extra: &Extra) -> String {
    let id = escape(&machine.id);
    if !extra.may_use {
        let (says, button) = if machine.training {
            ("This machine needs a training.", "Ask for a training")
        } else {
            (
                "You don't have permission to use this machine.",
                "Ask for permission",
            )
        };
        let ask = match extra.asked {
            Some(at) => format!(
                "<small>Asked on {}.</small>",
                crate::space_page::local_day(at)
            ),
            None => format!(
                r#"<form method="post" action="{id}/ask" data-async data-then="reload" data-done="Asked"><button>{button}</button></form>"#
            ),
        };
        return format!(r#"<div class="notice before-use"><span>{says}</span>{ask}</div>"#);
    }
    if machine.ppe.is_empty() || !extra.ppe_checks {
        return String::new();
    }
    match extra.ppe_until {
        Some(until) => format!(
            r#"<div class="notice before-use ok"><span>✓ You have and wear: {items}. <small class="muted">Until <time data-local-time="{until}"></time>.</small></span></div>"#,
            items = escape(&machine.ppe.join(", ").to_lowercase()),
        ),
        None => {
            let boxes: String = machine
                .ppe
                .iter()
                .map(|item| {
                    format!(
                        r#"<label class="ppe-item"><input type="checkbox" name="have" value="{v}" required> {v}</label>"#,
                        v = escape(item)
                    )
                })
                .collect();
            format!(
                r#"<form class="notice before-use ppe" method="post" action="{id}/ppe" data-async data-then="reload" data-done="Thank you: be safe"><span><b>Before you use it:</b> I have and wear</span><span class="ppe-items">{boxes}</span><button>Confirm</button></form>"#
            )
        }
    }
}

fn commands(machine: &Machine) -> String {
    if machine.commands.is_empty() {
        return r#"<li class="empty">None yet</li>"#.to_owned();
    }
    machine
        .commands
        .iter()
        .map(|c| command_item(machine, c))
        .collect()
}

/// A refused command's or a job's reason, escaped; on a laser with GRBL's `ALARM:X` in it, the
/// gnea/grbl wiki's text for that alarm beside it ([`crate::grbl_alarms`]). The script does the same.
fn reason_text(kind: MachineKind, reason: &str) -> String {
    let meaning = (kind == MachineKind::Laser)
        .then(|| crate::grbl_alarms::meaning(reason))
        .flatten();
    match meaning {
        Some(text) => format!("{}: {}", escape(reason), escape(text)),
        None => escape(reason),
    }
}

/// One command in a list; the script builds the same.
fn command_item(machine: &Machine, command: &store::Command) -> String {
    let state = serde_json::to_value(command.state)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default();
    format!(
        r#"<li><span>{}</span><b class="badge {state}">{state}</b>{}</li>"#,
        escape(&command.label),
        command
            .reason
            .as_deref()
            .map(|r| format!(" <small>{}</small>", reason_text(machine.kind, r)))
            .unwrap_or_default()
    )
}

/// How a device reaches the hub, the same card for every kind: the way (its own firmware,
/// Moonraker, simulated), the computer it runs on as it tells, the address its reports come
/// from, and when the last came.
/// Whether a device on the Prusa Connect protocol is one of the agent's (a label printer, a
/// scale, a Marlin printer), not a Prusa's own firmware.
/// A Marlin printer on the agent whose M115 says it does not report the head by itself
/// (`Cap:AUTOREPORT_POS:0`, Marlin's `AUTO_REPORT_POSITION` left out): X, Y and Z are what its
/// last M114 answered, and Controls offers to read them (ui.md "Controls").
pub(crate) fn reads_position(machine: &Machine) -> bool {
    crate::prusa_connect::marlin_agent(machine)
        && machine.details.as_ref().is_some_and(|d| {
            d.firmware_capabilities
                .as_ref()
                .is_some_and(|caps| caps.get("AUTOREPORT_POS").is_some())
                && !d.can("AUTOREPORT_POS")
        })
}

/// The way a device reaches the hub, under its name: a device on the agent is the agent's, whatever
/// protocol it speaks (owner, 2026-11-23: "staat nog Prusa connect in").
pub(crate) fn link_label(machine: &Machine) -> &str {
    match machine.link.as_str() {
        "prusa-connect" if on_agent(machine) => "Maker Connect agent",
        "prusa-connect" => "Built-in Prusa Connect",
        "virtual" => "Virtual, in the hub",
        "simplyprint" => "Klipper, through Moonraker",
        other => other,
    }
}

fn on_agent(machine: &Machine) -> bool {
    machine.link == "prusa-connect"
        && (machine.kind != MachineKind::Fdm || crate::prusa_connect::marlin_agent(machine))
}

#[cfg(test)]
mod tests;
