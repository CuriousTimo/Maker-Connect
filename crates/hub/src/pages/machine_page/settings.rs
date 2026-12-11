use super::*;

/// Everything known of what the machine is: its profile's facts, and what it told about
/// itself (over Prusa Connect, or through its agent). For Settings.
/// What it is (from its profile) and what it told about itself: the Machine tab's Details.
fn machine_facts(machine: &Machine, profile: Option<&Profile>) -> (String, String) {
    let t = machine.telemetry.as_ref();
    let details = machine.details.clone().unwrap_or_default();
    let identity = t.and_then(|t| t.identity.as_ref());
    let label = machine.kind == MachineKind::Label;
    let from_profile = profile.map_or(String::new(), |p| {
        [
            row("Profile", Some(profile_name(machine, p))),
            row(
                if label {
                    "Takes"
                } else if p.build_volume_mm[2] > 0.0 {
                    "Build volume"
                } else {
                    "Work area"
                },
                (label || p.build_volume_mm[0] > 0.0).then(|| p.size()),
            ),
            row("Resolution", p.dpi.map(|d| format!("{d} dpi"))),
            row("Nozzle size", p.nozzle_mm.map(|n| format!("{n} mm"))),
            row("Extruders", p.extruders.map(|n| n.to_string())),
            row(
                "Laser",
                machine.laser_w.or(p.laser_w).map(|w| format!("{w} W")),
            ),
            row(
                "Max speed",
                p.max_speed_mm_min.map(|v| format!("{v} mm/min")),
            ),
            row("Max nozzle", p.max_nozzle_c.map(|c| format!("{c} °C"))),
            row("Max bed", p.max_bed_c.map(|c| format!("{c} °C"))),
            row("Capacity", p.capacity.clone()),
            row("Increments", p.increments.clone()),
        ]
        .concat()
    });
    let told = [
        row(
            "Firmware",
            details
                .firmware
                .clone()
                .or_else(|| t.and_then(|t| t.firmware.clone())),
        ),
        // As the printer says it (a Prusa on Connect: its INFO; Prusa's MK3 through an agent:
        // PRUSA SN, M862.1 Q, its MMU's M707, its EEPROM's counters).
        // A device on the agent: its `sn` is the agent's, shown with the connection.
        row(
            "Serial number",
            details
                .serial
                .clone()
                .filter(|_| !on_agent(machine))
                .or_else(|| identity.and_then(|i| i.serial.clone())),
        ),
        row(
            if matches!(
                machine.kind,
                MachineKind::Psu | MachineKind::CellTester | MachineKind::Instrument
            ) {
                "Type"
            } else {
                "Printer type"
            },
            details.printer_type.clone(),
        ),
        row(
            "Nozzle in it",
            details.nozzle_mm.map(|n| format!("{n} mm")).or_else(|| {
                identity
                    .and_then(|i| i.nozzle_mm.clone())
                    .map(|n| format!("{n} mm"))
            }),
        ),
        row(
            "MMU firmware",
            identity.and_then(|i| i.mmu_firmware.clone()),
        ),
        row(
            "Filament, all time",
            t.and_then(|t| t.total_filament_m).map(|m| format!("{m} m")),
        ),
        row(
            "Printing, all time",
            t.and_then(|t| t.total_print_min)
                .map(|m| format!("{} h {:02} min", m / 60, m % 60)),
        ),
        row(
            "Status bytes",
            t.filter(|_| machine.online)
                .and_then(|t| t.raw_status.clone()),
        ),
        // Part 4's `machine_state`, as the machine said it (part 15: an OpenEPaperLink radio's).
        row(
            "Machine state",
            t.filter(|_| machine.online)
                .and_then(|t| t.comm_state.clone()),
        ),
        // Part 14: what an SCPI instrument answered `*IDN?`, as it answered.
        row("*IDN?", details.idn.clone()),
        // Part 16: a ZOYI meter's mode and what it has, as it answered.
        row("SYST:MODE?", details.instrument_mode.clone()),
        row("SYST:CAP?", details.scpi_capabilities.clone()),
    ]
    .concat()
        + &m115(&details);
    // A power supply has no profile: the ranges our page lets it be set to (owner, 2026-11-29).
    let from_profile = if machine.kind == MachineKind::Psu && from_profile.is_empty() {
        [row("Settable", Some("0–60 V, 0–6 A".to_owned()))].concat()
    } else {
        from_profile
    };
    (from_profile, told)
}

/// What a Marlin printer answered M115 (extension part 9): each field of its first line as it
/// gave it, then its `Cap:` lines, those it supports and those it does not.
fn m115(details: &store::Details) -> String {
    let fields: String = details
        .firmware_info
        .iter()
        .flatten()
        // the key is the printer's: escaped, as `row` escapes the value
        .map(|(key, value)| row(&escape(key), value.as_str().map(str::to_owned)))
        .collect();
    let caps = |on: bool| {
        let names: Vec<&str> = details
            .firmware_capabilities
            .iter()
            .flatten()
            .filter(|(_, v)| v.as_bool() == Some(on))
            .map(|(k, _)| k.as_str())
            .collect();
        (!names.is_empty()).then(|| names.join(", "))
    };
    fields + &row("Supports", caps(true)) + &row("Does not support", caps(false))
}

/// A Marlin printer on the agent, for who manages it: Back up settings (`M503`) and the backups
/// kept, each a download of the lines as the printer said them; staff remove one (#150).
pub(super) fn settings_backups_card(machine: &Machine, extra: &Extra) -> String {
    if !extra.manage
        || !crate::prusa_connect::marlin_agent(machine)
        || !store::takes_commands(&machine.link)
    {
        return String::new();
    }
    let id = escape(&machine.id);
    let rows: String = extra
        .settings_backups
        .iter()
        .map(|b| {
            let remove = if extra.staff {
                format!(
                    r#" <form method="post" action="{id}/settings-backups/{n}/remove" data-async data-done="Backup removed" data-then="reload" data-confirm="Remove this settings backup?" style="display:inline"><button class="ghost">Remove</button></form>"#,
                    n = b.id
                )
            } else {
                String::new()
            };
            format!(
                r#"<li>{at} · {by} · <a href="{id}/settings-backups/{n}" download>Download (.txt)</a>{remove}</li>"#,
                at = crate::space_page::local_minute(b.at),
                by = escape(&b.by),
                n = b.id
            )
        })
        .collect();
    let list = if rows.is_empty() {
        r#"<p class="empty">No backup yet.</p>"#.to_owned()
    } else {
        format!("<ul>{rows}</ul>")
    };
    card(
        "Settings backups",
        "What the printer answers M503, kept as it said it",
        &format!(
            r#"<form method="post" action="{id}/settings-backup" data-async data-done="M503 sent: the backup is listed once the printer answers" data-then="reload"><button>Back up settings (M503)</button></form>
{list}"#
        ),
    )
}

/// Its upkeep: a service every so many printing hours; who manages it sets that, and says
/// when the service was done.
pub(super) fn upkeep_card(machine: &Machine, manage: bool) -> String {
    let hours = work_hours(machine.kind);
    let state = match &machine.upkeep {
        None => "No service interval set.".to_owned(),
        Some(u) if u.due => format!(
            "<b>Service due</b>: {:.0} of {:.0} {hours}. It takes no work from the queue until it is done.",
            u.since_h, u.every_h
        ),
        Some(u) => format!(
            "{:.0} of {:.0} {hours} since the last service: {:.0} h to go.",
            u.since_h,
            u.every_h,
            u.every_h - u.since_h
        ),
    };
    let forms = if manage {
        format!(
            r#"<form method="post" action="{id}/upkeep" data-async data-done="Saved" data-then="reload" class="upkeep-form"><label>Service every <input name="every_h" type="number" min="1" step="1" value="{every}" placeholder="200" style="width:7em"> {hours}</label><button class="ghost">Save</button></form>
<form method="post" action="{id}/serviced" data-async data-done="Maintenance noted: the count starts again" data-then="reload" data-confirm="The service is done: start counting again?"><button>Maintenance done</button></form>"#,
            id = escape(&machine.id),
            every = machine
                .upkeep
                .as_ref()
                .map(|u| format!("{:.0}", u.every_h))
                .unwrap_or_default(),
        )
    } else {
        String::new()
    };
    card(
        "Upkeep",
        match machine.kind {
            MachineKind::Fdm => "Cleaning, lubrication, belts, nozzle: every so many hours",
            MachineKind::Laser => "Cleaning the lens, belts, air assist: every so many hours",
            MachineKind::Label => "Cleaning the print head and rollers: every so many hours",
            _ => "Cleaning and checking: every so many hours",
        },
        &format!(r#"<p>{state}</p>{forms}"#),
    )
}

/// Gigabytes, as a USB stick's box says them (1000³).
fn gigabytes(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1e9)
}

/// A GRBL machine's own settings (`$$`), and what in them matters before a job.
fn controller(machine: &Machine) -> String {
    let Some(grbl) = machine.telemetry.as_ref().and_then(|t| t.grbl.as_ref()) else {
        return String::new();
    };
    let profile = machine.profile.as_deref().and_then(profiles::find);
    let mut notes = Vec::new();
    if grbl.laser_mode == Some(false) {
        notes.push("Laser mode is off ($32=0): the beam stays on where the head stops. Jobs are refused until it is on ($32=1).".to_owned());
    }
    if let (Some([x, y, _]), Some(p)) = (grbl.travel_mm, profile) {
        let [w, d, _] = p.build_volume_mm;
        if (x - w).abs() > 1.0 || (y - d).abs() > 1.0 {
            notes.push(format!(
                "Its travel ({x:.0} × {y:.0} mm) differs from the profile's work area ({w:.0} × {d:.0} mm): jobs are checked against its travel."
            ));
        }
    }
    let rows = [
        row(
            "Laser mode ($32)",
            grbl.laser_mode
                .map(|on| if on { "on" } else { "off" }.to_owned()),
        ),
        row(
            "Full power ($30)",
            grbl.max_power.map(|s| format!("S{s:.0}")),
        ),
        row(
            "Travel ($130–$132)",
            grbl.travel_mm
                .map(|[x, y, z]| format!("{x:.0} × {y:.0} × {z:.0} mm")),
        ),
    ]
    .concat();
    let notes: String = notes
        .iter()
        .map(|n| format!(r#"<p class="note">{}</p>"#, escape(n)))
        .collect();
    card(
        "Controller",
        "Its GRBL settings, as it reported them ($$)",
        &format!("<dl>{rows}</dl>{notes}"),
    )
}

/// Part 6a, "Whether they fit" (ours, UI only), for a device on the agent: the issue's short line,
/// then 6a's line per name; an agent whose `extensions` lack `server.info` does not say.
pub(super) fn fit(details: &crate::store::Details) -> Vec<String> {
    if !details.extensions.iter().any(|e| e == "server.info") {
        return vec!["the agent does not say what it knows".to_owned()];
    }
    let lines = maker_connect_protocol::fit_lines(
        &details.extensions,
        crate::prusa_connect::SERVER_EXTENSIONS,
        crate::prusa_connect::wants(details.printer_type.as_deref().unwrap_or_default()),
    );
    if lines.is_empty() {
        vec!["yes".to_owned()]
    } else {
        lines
    }
}

pub(super) fn fits(details: &crate::store::Details) -> String {
    let lines: Vec<String> = fit(details).iter().map(|l| escape(l)).collect();
    format!("<dt>Fits this hub</dt><dd>{}</dd>", lines.join("<br>"))
}

pub(super) fn connection(machine: &Machine) -> String {
    let way = match machine.link.as_str() {
        "prusa-connect" if on_agent(machine) => "Maker Connect agent (Prusa Connect protocol)",
        "prusa-connect" if crate::prusa_connect::prusalink(machine) => "PrusaLink (Prusa Connect)",
        "prusa-connect" => "Its own firmware (Prusa Connect)",
        "virtual" => "Virtual: simulated in the hub",
        "simplyprint" => "Moonraker, by itself (its SimplyPrint component)",
        other => other,
    };
    let agent = machine.agent.as_ref();
    let system = agent.map(|a| {
        let os = match a.os.as_str() {
            "windows" => "Windows",
            "macos" => "macOS",
            "linux" => "Linux",
            other => other,
        };
        format!("{os} ({})", a.arch)
    });
    let last = match machine.seen_seconds_ago {
        Some(_) if machine.online => "Now".to_owned(),
        Some(s) => ago(s),
        None => "Never".to_owned(),
    };
    // An agent on the Prusa Connect protocol says its release in every request
    // (`User-Agent-Version`), kept as the firmware: "Maker Connect agent v0.3.0-v2ui.9".
    let agent_release = machine
        .telemetry
        .as_ref()
        .and_then(|t| t.firmware.as_deref())
        .and_then(|f| f.strip_prefix("Maker Connect agent "))
        .map(str::to_owned);
    let rows = [
        row("Connected by", Some(way.to_owned())),
        row(
            "State",
            Some(
                if machine.online {
                    "Connected"
                } else {
                    "Not connected"
                }
                .to_owned(),
            ),
        ),
        row(
            "Agent version",
            agent
                .map(|a| match (&a.build, &a.built) {
                    (Some(build), Some(built)) => {
                        format!("{} · build {build}, {built}", a.version)
                    }
                    (Some(build), None) => format!("{} · build {build}", a.version),
                    _ => format!("{} (an agent from before builds were named)", a.version),
                })
                .or(agent_release),
        ),
        // The SDK's `sn`, which the agent makes for a device that has none to say (wire.md):
        // the hub's, to tell devices apart; not the machine's (a Marlin's own is M115's `UUID`).
        row(
            "Serial (made by the agent)",
            machine
                .details
                .as_ref()
                .and_then(|d| d.serial.clone())
                .filter(|_| on_agent(machine)),
        ),
        if on_agent(machine) {
            fits(&machine.details.clone().unwrap_or_default())
        } else {
            String::new()
        },
        row("Computer", agent.and_then(|a| a.hostname.clone())),
        row("System", system),
        row("Its address", agent.and_then(|a| a.address.clone())),
        row("Reports from", machine.peer.clone()),
        row("Last report", Some(last)),
    ]
    .concat();
    // A printer on Klipper: the lines for its moonraker.conf (the address filled in by the
    // page's script, from where it was opened).
    let moonraker = machine
        .moonraker_token
        .as_deref()
        .map_or(String::new(), |token| {
            format!(
                r#"<h4>On the printer</h4><p class="hint">Add this to <code>moonraker.conf</code> on the printer's computer (Mainsail or Fluidd: Machine, then moonraker.conf), save, and restart Moonraker. It then connects here by itself.</p><pre class="conf" data-moonraker-conf data-token="{token}">[simplyprint]
url: ws://…/simplyprint/{token}</pre><p class="hint" data-moonraker-local hidden>This page was opened as <b>localhost</b>: the printer cannot reach that. Open it by this computer's address on the network, or put that address in the line yourself.</p><p class="hint">It takes the place of SimplyPrint's own hub on that printer: a printer has one.</p>"#,
                token = escape(token)
            )
        });
    card(
        "Connection",
        "How it reaches the hub",
        &format!("<dl>{rows}</dl>{moonraker}"),
    )
}

pub(crate) fn settings(
    machine: &Machine,
    move_to: &[(String, String)],
    ppe_checks: bool,
) -> String {
    let details = machine.details.clone().unwrap_or_default();
    // The profile: chosen from all the machines known, by searching (the shell's picker).
    let chosen = machine
        .profile
        .as_deref()
        .filter(|_| machine.profile_chosen)
        .unwrap_or("");
    let id = escape(&machine.id);
    let name = escape(&machine.name);
    // The profile now, plainly: its drawing, name, size, and whether chosen or recognised.
    let found = machine.profile.as_deref().and_then(profiles::find);
    let told = found.is_none().then(|| told_profile(machine)).flatten();
    let current = match found.or(told.as_ref()) {
        Some(p) => format!(
            r#"<div class="current-profile"><div class="current-picture">{picture}</div><div><b>{brand} {model}</b><small>{size}{firmware}</small><span class="profile-how">{how}</span></div></div>"#,
            picture = p.image().unwrap_or(""),
            brand = escape(&p.brand),
            model = escape(&p.model),
            size = if p.kind == MachineKind::Label || p.build_volume_mm[0] > 0.0 {
                escape(&p.size())
            } else {
                "Its bed size is not known: fill it in below, or choose a profile".to_owned()
            },
            firmware = p
                .firmware_version
                .as_deref()
                .map(|v| {
                    // "marlin" as "Marlin".
                    let firmware = p.firmware.as_deref().unwrap_or("");
                    let mut name = firmware.chars();
                    let named = name
                        .next()
                        .map(|c| c.to_uppercase().chain(name).collect::<String>())
                        .unwrap_or_default();
                    format!(" · {} {}", escape(&named), escape(v))
                })
                .unwrap_or_default(),
            how = if found.is_none() && crate::prusa_connect::marlin_agent(machine) {
                "From its firmware (M115)"
            } else if found.is_none() {
                "From its controller"
            } else if machine.profile_chosen {
                "Chosen here"
            } else {
                "Recognised from what it says"
            },
        ),
        None => r#"<p class="empty">Not known yet: it is recognised when it says what it is, or choose it below.</p>"#.to_owned(),
    };
    let chosen = escape(chosen);
    let auto = escape(
        machine
            .profile
            .as_deref()
            .filter(|_| !machine.profile_chosen)
            .unwrap_or(""),
    );
    // Out of use: why, and back; or a reason to take it out.
    // The example reason fits the kind of machine (ours, UI only).
    let why_example = match machine.kind {
        MachineKind::Fdm => "Why: nozzle clogged, waiting for a part",
        MachineKind::Laser => "Why: lens dirty, waiting for a part",
        MachineKind::Cnc => "Why: spindle bearing worn, waiting for a part",
        MachineKind::Label => "Why: cutter stuck, waiting for a part",
        _ => "Why: broken, waiting for a part",
    };
    let in_use = match &machine.out_of_use {
        Some(o) => format!(
            r#"<p class="hint">Out of use{}{}.</p><form method="post" action="{id}/out-of-use" data-async data-done="Back in use" data-then="reload"><input type="hidden" name="action" value="back"><button>Back in use</button></form>"#,
            if o.reason.is_empty() {
                String::new()
            } else {
                format!(": {}", escape(&o.reason))
            },
            if o.since > 0 {
                format!(", {}", ago(store::now() - o.since))
            } else {
                String::new()
            }
        ),
        None => format!(
            r#"<form method="post" action="{id}/out-of-use" data-async data-done="Out of use" data-then="reload"><input type="hidden" name="action" value="out"><input name="reason" maxlength="200" placeholder="{why_example}" aria-label="Why it is out of use"><button class="ghost">Take out of use</button></form><p class="hint">A machine out of use takes no jobs; commands still reach it, to mend it.</p>"#
        ),
    };
    // A laser's module: the controller knows S1000 is full power, not how many watts.
    let laser = if machine.kind == MachineKind::Laser {
        let profile_w = machine
            .profile
            .as_deref()
            .and_then(profiles::find)
            .and_then(|p| p.laser_w);
        format!(
            r#"<h4>Laser module</h4><form method="post" action="{id}/laser" data-async data-done="Saved" data-then="reload"><input name="watts" inputmode="decimal" value="{}" placeholder="{}" aria-label="Optical power in watts" style="width:7em"><small>W</small><button class="ghost">Save</button></form><p class="hint">Its optical power, as on the module (a 10 W LU2-10A). The controller does not know it{}.</p>"#,
            machine.laser_w.map_or(String::new(), |w| w.to_string()),
            profile_w.map_or("watts".to_owned(), |w| w.to_string()),
            profile_w.map_or(String::new(), |w| format!("; empty is the profile's {w} W"))
        )
    } else {
        String::new()
    };
    // To another space of whoever manages it there too: a makerspace's other workshop.
    // Safety: what someone must have and wear to use it; ticked off before each use.
    let safety = {
        let laser = machine.kind == maker_connect_protocol::MachineKind::Laser;
        let boxes: String = crate::safety::CATALOGUE
            .iter()
            // Laser glasses are offered on a laser only (kept where someone chose them).
            .filter(|item| {
                laser
                    || **item != "Laser safety glasses"
                    || machine.ppe.iter().any(|p| p.eq_ignore_ascii_case(item))
            })
            .map(|item| {
                format!(
                    r#"<label class="ppe-item"><input type="checkbox" name="item" value="{v}"{c}> {v}</label>"#,
                    v = escape(item),
                    c = if machine.ppe.iter().any(|p| p.eq_ignore_ascii_case(item)) {
                        " checked"
                    } else {
                        ""
                    }
                )
            })
            .collect();
        let others: Vec<&str> = machine
            .ppe
            .iter()
            .filter(|p| {
                !crate::safety::CATALOGUE
                    .iter()
                    .any(|c| c.eq_ignore_ascii_case(p))
            })
            .map(String::as_str)
            .collect();
        format!(
            r#"<h4>Safety</h4>
<p class="muted">What someone must have and wear to use it. Before using it, they tick off each item; that holds for 12 hours. Stopping, pausing and switching off never wait for it.{off}</p>
<form method="post" action="{id}/safety" data-async data-done="Saved" data-then="reload" class="ppe-setting"><span class="ppe-items">{boxes}</span><input name="other" value="{others}" maxlength="120" placeholder="Something else (comma separated)" aria-label="Other PPE"><button class="ghost">Save</button></form>
"#,
            others = escape(&others.join(", ")),
            off = if ppe_checks {
                ""
            } else {
                r#" <b>The space does not ask for it now</b>: switch it on under <a href="../space#general">Space → General</a>."#
            },
        )
    };
    let move_section = if move_to.is_empty() {
        String::new()
    } else {
        format!(
            r#"<h4>Move to another space</h4>
<p class="muted">Its name, labels, build plate and service interval go along, and its agent keeps working. Its jobs, the permissions on it and the spool said to be loaded stay here; in the new space it takes no work from the queue until someone says so. Not while it has work under way.</p>
<form method="post" action="{id}/move" data-async data-done="Moved" data-then="../" data-confirm="Move this machine to the other space? You may no longer see it here." class="switch"><select name="space" aria-label="To which space" required>{options}</select><button class="ghost">Move</button></form>
"#,
            options = move_to
                .iter()
                .map(|(uid, label)| format!(
                    r#"<option value="{}">{}</option>"#,
                    escape(uid),
                    escape(label)
                ))
                .collect::<String>(),
        )
    };
    // A profile from its firmware: its size as the space says it (the form stays empty when only
    // its M115 `area:` said one, #152).
    let bed = if found.is_none() && told.is_some() && crate::prusa_connect::marlin_agent(machine) {
        let [x, y, z] = machine
            .bed_mm
            .map_or([String::new(), String::new(), String::new()], |b| {
                b.map(|v| v.to_string())
            });
        format!(
            r#"<form method="post" action="{id}/bed" data-async data-done="Saved" data-then="reload" class="bed-size"><label>X <input name="x" inputmode="decimal" value="{x}" placeholder="220" aria-label="Bed width X in mm" style="width:5em"></label> <label>Y <input name="y" inputmode="decimal" value="{y}" placeholder="220" aria-label="Bed depth Y in mm" style="width:5em"></label> <label>Z <input name="z" inputmode="decimal" value="{z}" placeholder="250" aria-label="Height Z in mm" style="width:5em"></label> <small>mm</small> <button class="ghost">Save</button></form><p class="hint">Its bed size: its firmware does not say it. X0 Y0 is the front left corner.</p>"#
        )
    } else {
        String::new()
    };
    // The name the printer gives itself in M115 (`MACHINE_TYPE`, extension part 9), beside the
    // profile choice (#148 step 1; UI only): its maker's name, which no profile may know yet.
    let calls_itself = details
        .firmware_info
        .as_ref()
        .and_then(|info| info.get("MACHINE_TYPE"))
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty() && crate::prusa_connect::marlin_agent(machine))
        .map(|name| {
            format!(
                r#"<p class="hint" data-calls-itself>This printer calls itself: <b>{}</b></p>"#,
                escape(name)
            )
        })
        .unwrap_or_default();
    let forms = format!(
        r#"<h4>Name</h4>
<form method="post" action="{id}/name" data-async data-done="Renamed" data-rename><input name="name" value="{name}" aria-label="Name" maxlength="60" required><button>Rename</button></form>
<h4>Profile</h4>
{current}
{calls_itself}{bed}<details class="change-profile"><summary class="ghost-button">Change profile</summary>
<div class="picker in-card" data-picker data-action="{id}/profile" data-selected="{chosen}" data-auto="{auto}" data-kind="{own_kind}"></div>
</details>
{laser}<h4>In use</h4>
{in_use}
{safety}{move_section}<h4>Remove</h4>
<form method="post" action="{id}/remove" data-async data-done="Machine removed" data-confirm="Remove this machine from the space?" data-then="../"><button class="danger">Remove machine</button></form>"#,
        // a machine's profile is one of its own kind (owner, 2026-11-17: a laser was offered every printer)
        own_kind = serde_json::to_value(machine.kind)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default(),
    );
    let about = machine_facts(machine, found.or(told.as_ref()));
    let storage: String = details
        .storages
        .iter()
        .map(|s| {
            let free = s
                .free_bytes
                .map_or("–".to_owned(), |b| format!("{} free", gigabytes(b)));
            let read_only = if s.read_only { ", read only" } else { "" };
            row(
                &format!("{} ({})", escape(&s.kind), escape(&s.path)),
                Some(format!("{free}{read_only}")),
            )
        })
        .collect();
    let network = details.network.unwrap_or_default();
    let network = [
        row("Hostname", network.hostname),
        row("LAN address", network.lan_ipv4),
        row("LAN MAC", network.lan_mac),
        row("Wi-Fi address", network.wifi_ipv4),
        row("Wi-Fi MAC", network.wifi_mac),
        row("Wi-Fi network", network.wifi_ssid),
    ]
    .concat();
    let mut info = connection(machine);
    info += &controller(machine);
    if !storage.is_empty() {
        info += &card("Storage", "", &format!("<dl>{storage}</dl>"));
    }
    if !network.is_empty() {
        info += &card("Network", "", &format!("<dl>{network}</dl>"));
    }
    // Details first (Prusa Connect's Printer tab, our own build): what it is beside what it told.
    let (spec, told) = about;
    let column = |title: &str, rows: &str| {
        format!(
            r#"<div><h4>{title}</h4>{}</div>"#,
            if rows.is_empty() {
                r#"<p class="empty">Not known yet.</p>"#.to_owned()
            } else {
                format!(r#"<dl class="kv">{rows}</dl>"#)
            }
        )
    };
    let details = card(
        "Details",
        "Its profile, and what it told about itself",
        &format!(
            r#"<div class="ctl-cols">{}{}</div>"#,
            column("Specification", &spec),
            column("This machine", &told)
        ),
    );
    format!(
        r#"{details}<div class="grid-settings">{}<div class="stack">{info}</div></div>"#,
        card("Settings", "", &forms)
    )
}
