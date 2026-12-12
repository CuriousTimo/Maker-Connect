use super::*;

/// The build plate on a 3D printer: which kind (smooth PEI, textured, satin…), so the queue
/// only sends it plates whose file wants that kind. Plates are swapped between printers by
/// hand; whoever does it says which is on now.
pub(super) fn sheet_card(machine: &Machine) -> String {
    if machine.kind != MachineKind::Fdm {
        return String::new();
    }
    let on = machine.sheet.as_deref().unwrap_or("");
    card(
        "Build plate",
        "Swapped one? Say which is on: the queue follows it",
        &format!(
            r#"<p>{now}</p><form method="post" action="{id}/sheet" data-async data-done="Build plate noted" data-then="reload" class="upkeep-form"><input name="sheet" value="{on}" maxlength="40" list="sheet-kinds" placeholder="Smooth PEI" aria-label="The build plate on it"><datalist id="sheet-kinds"><option value="Smooth PEI"><option value="Textured PEI"><option value="Satin"><option value="Glass"><option value="Garolite"><option value="PEO"></datalist><button class="ghost">Save</button></form>"#,
            now = if on.is_empty() {
                "Not said: a file that wants a certain plate does not go to it.".to_owned()
            } else {
                format!("<b>{}</b> is on.", escape(on))
            },
            id = escape(&machine.id),
            on = escape(on),
        ),
    )
}

/// A 3D printer's filament: the spool loaded (from Materials), and loading or unloading it,
/// hot to that spool's temperature first.
pub(super) fn filament_card(machine: &Machine, operate: bool) -> String {
    if machine.kind != MachineKind::Fdm || !store::takes_commands(&machine.link) {
        return String::new();
    }
    let loaded = machine.loaded.as_ref().map_or(
        r#"<p class="empty">No spool said to be loaded: <a href="../stock#board">choose one on the Materials board</a>.</p>"#.to_owned(),
        |l| {
            format!(
                r#"<p class="loaded-spool"><i class="m-swatch" style="background:{color}"></i><b>{name}</b> <small>{material}{temp} · {item}</small></p>"#,
                color = escape(l.color.as_deref().unwrap_or("transparent")),
                name = escape(&l.name),
                material = escape(l.material.as_deref().unwrap_or("")),
                temp = l.nozzle_c.map(|c| format!(" · {c:.0} °C")).unwrap_or_default(),
                item = escape(&l.item),
            )
        },
    );
    if !operate {
        return card(
            "Filament",
            "The spool on it, from Materials",
            &format!(r#"{loaded}<a class="ghost-link" href="../stock#board">Change spool</a>"#),
        );
    }
    // #208: while a print runs or is paused, Load, Unload and the spool choice are off, and
    // Filament change is offered. ponytail: drawn when the page loads; the hub refuses as well.
    let id = escape(&machine.id);
    if crate::commands::printing(machine) {
        let why = escape(crate::commands::NOT_WHILE_PRINTING);
        let change = match crate::commands::filament_change_refused(machine) {
            Some(no) => format!(
                r#"<button disabled title="{0}">Filament change</button></form><p class="note">{0}</p>"#,
                escape(no)
            ),
            None => {
                r#"<button name="action" value="filament-change">Filament change</button></form>"#
                    .to_owned()
            }
        };
        return card(
            "Filament",
            "A print runs: Load, Unload and the spool choice wait until it has ended",
            &format!(
                r#"{loaded}<form class="command" method="post" action="{id}/command"><button disabled title="{why}">Load</button><button disabled title="{why}" class="ghost">Unload</button> {change}<p class="note" data-command-status role="status"></p>"#
            ),
        );
    }
    card(
        "Filament",
        "Loaded, unloaded: it heats to the spool's temperature first",
        &format!(
            r#"{loaded}<form class="command" method="post" action="{id}/command"><button name="action" value="load-filament">Load</button><button name="action" value="unload-filament" class="ghost">Unload</button> <a class="ghost-link" href="../stock#board">Change spool</a></form><p class="note" data-command-status role="status"></p>"#
        ),
    )
}

/// `refused`: the notice shown instead of the buttons without 'operate' ([`no_operate`]).
pub(super) fn control(
    machine: &Machine,
    profile: Option<&Profile>,
    loaded: &str,
    operate: bool,
    refused: &str,
    spool: Option<&(String, f64, f64)>,
) -> String {
    let t = machine.telemetry.as_ref().filter(|_| machine.online);
    // An axis the machine has not told: "–".
    let position = t.and_then(|t| t.position_mm);
    let z_max = profile.map_or(0.0, |p| p.build_volume_mm[2]);
    let axis = |name: &str, key: &str, i: usize| {
        format!(
            r#"<span><small>{name}</small><b data-live="{key}">{}</b><small>mm</small></span>"#,
            position
                .and_then(|p| p[i])
                .map_or("–".to_owned(), |v| format!("{v:.1}"))
        )
    };
    // Firmware that does not report the head by itself: the numbers are the last M114's.
    let read = reads_position(machine);
    let note = if read {
        r#"<p class="hint" data-position-note>Last read (M114): this firmware does not report where the head is by itself (<code>Cap:AUTOREPORT_POS:0</code>).</p>"#
    } else {
        ""
    };
    let xyz = axis("X", "pos_x", 0)
        + &axis("Y", "pos_y", 1)
        + &if z_max > 0.0 {
            axis("Z", "pos_z", 2)
        } else {
            String::new()
        };
    // Z beside the bed, as a bar that fills to the head's height.
    let gauge = if z_max > 0.0 {
        let filled = position
            .and_then(|p| p[2])
            .map_or(0.0, |z| (z as f64 / z_max * 100.0).clamp(0.0, 100.0));
        format!(
            r#"<div class="zgauge" data-z-max="{z_max}" title="Z, of {z_max} mm"><span>{z_max}</span><div class="ztrack"><i data-z-fill style="height: {filled:.1}%"></i></div><span>0</span></div>"#
        )
    } else {
        String::new()
    };
    let bed = card(
        if heats(machine) { "Bed" } else { "Work area" },
        "The head where the machine says it is, live",
        &profile
            // a profile from its firmware has a bed only when the space or its M115 `area:` said one
            .filter(|p| p.build_volume_mm[0] > 0.0)
            .map_or(
                r#"<p class="empty">Choose a profile under Settings to see the bed.</p>"#
                    .to_owned(),
                |p| {
                    format!(
                        r#"<div class="xyz">{xyz}</div>{note}<div class="bed-row">{}{gauge}</div>"#,
                        profiles::bed_svg(p)
                    )
                },
            ),
    );
    // Without 'operate': where the head is, and one notice; no button that would be refused.
    if !operate && store::takes_commands(&machine.link) {
        return format!(
            r#"{refused}<div class="grid-control">{bed}<div class="stack">{loaded}</div></div>"#
        );
    }
    if !store::takes_commands(&machine.link) {
        return format!(
            r#"<div class="grid-control">{bed}{}</div>"#,
            card(
                "Control",
                "",
                r#"<p class="empty">Commands reach printers on built-in Prusa Connect and virtual machines for now; agents follow.</p>"#
            )
        );
    }
    let button = |action: &str, text: &str| {
        format!(r#"<button name="action" value="{action}">{text}</button>"#)
    };
    let fdm = heats(machine);
    let mut home = button("home", "Home all");
    if read {
        home += &button("read-position", "Read position");
    }
    if fdm {
        return printer_controls(
            machine, profile, t, loaded, &xyz, note, &gauge, &home, &button, spool,
        );
    }
    // laser.html: one card in two columns, as a printer's; the loaded job below.
    let area = profile
        // a profile from its firmware has a bed only when the space or its M115 `area:` said one
        .filter(|p| p.build_volume_mm[0] > 0.0)
        .map_or(
            r#"<p class="empty">Choose a profile under Machine to see the work area.</p>"#
                .to_owned(),
            |p| {
                format!(
                    r#"<div class="bed-row">{}{gauge}</div>"#,
                    profiles::bed_svg(p)
                )
            },
        );
    let left = format!(
        r#"<h4>Coordinates</h4><div class="xyz">{xyz}</div>{area}{}"#,
        jog_pad()
    );
    let right = format!(
        r#"<h4>Origin</h4><div class="buttons">{}{}</div><p class="hint">A job starts from its origin. Move the head to the corner of what you work on, then set it; the machine forgets it when it restarts.</p><h4>Machine</h4><div class="buttons">{}</div><p class="hint">Unlock after an alarm ($X). A laser has no console: nothing but Start burn switches the laser on.</p>"#,
        button("set-origin", "Set origin here"),
        button("go-origin", "Go to origin"),
        button("unlock", "Unlock"),
    );
    format!(
        r#"{}<div class="grid-2 control-below">{loaded}</div>"#,
        card(
            "Controls",
            "Sent one at a time; History lists how each went",
            &format!(
                r#"<form class="command" method="post" action="{}/command"><div class="ctl-cols"><div>{left}</div><div>{right}</div></div></form><p class="note" data-command-status role="status"></p>"#,
                escape(&machine.id)
            )
        ),
    )
}

/// A printer's Controls (Prusa Connect's layout, our own build): one card, moving, the
/// extruder and the fan on the left; temperatures, speed and flow on the right. One form, so
/// each button sends its own action as before. Below it the spool; what was sent is under History.
#[allow(clippy::too_many_arguments)]
fn printer_controls(
    machine: &Machine,
    profile: Option<&Profile>,
    t: Option<&maker_connect_protocol::Telemetry>,
    loaded: &str,
    xyz: &str,
    note: &str,
    gauge: &str,
    home: &str,
    button: &dyn Fn(&str, &str) -> String,
    spool: Option<&(String, f64, f64)>,
) -> String {
    let bed = profile
        // a profile from its firmware has a bed only when the space or its M115 `area:` said one
        .filter(|p| p.build_volume_mm[0] > 0.0)
        .map_or(
            r#"<p class="empty">Choose a profile under Machine to see the bed.</p>"#.to_owned(),
            |p| {
                format!(
                    r#"<div class="bed-row">{}{gauge}</div>"#,
                    profiles::bed_svg(p)
                )
            },
        );
    // Prusa's MK3 family: no fan control, as PrusaLink has none.
    let fan = if crate::prusa_mk3_machine(machine) {
        String::new()
    } else {
        format!(
            r#"<h4>Print fan</h4><div class="buttons">{}{}</div>"#,
            button("fan-on", "On"),
            button("fan-off", "Off")
        )
    };
    let pad = printer_pad();
    // A printer on Prusa Connect: the server's Mesh bed leveling beside Home (crate::probe_gcode);
    // others measure from their bed level section, where the mesh comes back.
    let level = if machine.link == "prusa-connect" {
        button(
            "probe-bed",
            crate::devices::legacy_gcode::MESH_BED_LEVELING.0,
        )
    } else {
        String::new()
    };
    let left = format!(
        r#"<h4>Coordinates</h4><div class="xyz">{xyz}</div>{note}{bed}{pad}<div class="buttons">{home}{level}{}</div><h4>Extruder</h4><div class="buttons">{}{}</div><p class="hint">10 mm at a time; the nozzle must be hot (the printer refuses a cold extrusion).</p>{fan}"#,
        button("motors-off", "Motors off"),
        button("extrude", "Extrude 10 mm"),
        button("retract", "Retract 10 mm"),
    );
    let right = format!(
        r#"<h4>Temperatures</h4><div class="buttons">{}{}{}{}</div>{}{}"#,
        spool.map_or(String::new(), |(name, nozzle, bed)| {
            format!(
                r#"<button name="action" value="preheat-spool" title="The spool on it: {nozzle:.0} °C nozzle, {bed:.0} °C bed">Preheat {}</button>"#,
                escape(name)
            )
        }),
        button("preheat-pla", "Preheat PLA"),
        button("preheat-petg", "Preheat PETG"),
        button("cooldown", "Cool down"),
        heat_inputs(t, profile),
        factor_inputs(t),
    );
    format!(
        r#"{}<div class="grid-2 control-below">{loaded}</div>"#,
        card(
            "Controls",
            "Sent one at a time; History lists how each went",
            &format!(
                r#"<form class="command" method="post" action="{}/command"><div class="ctl-cols"><div>{left}</div><div>{right}</div></div></form><p class="note" data-command-status role="status"></p>"#,
                escape(&machine.id)
            )
        ),
    )
}

/// A printer's arrow pad (Prusa Connect's Controls, our own build): X and Y in a cross, Z up
/// and down beside it, by the step chosen (0.1, 1 or 10 mm); the arrow keys move X and Y, Page
/// Up and Page Down Z (machine.js). Sent as `jog:<x>:<y>` and `jog:0:0:<z>` (crate::commands).
fn printer_pad() -> String {
    let arrow = |action: &str, text: &str, what: &str| {
        format!(
            r#"<button name="action" value="{action}" title="Move {what}" aria-label="Move {what}">{text}</button>"#
        )
    };
    let steps: String = [(0.1, "0.1"), (1.0, "1"), (10.0, "10")]
        .iter()
        .map(|(v, t)| {
            format!(
                r#"<label><input type="radio" name="step" value="{v}"{}><span>{t}</span></label>"#,
                if *v == 1.0 { " checked" } else { "" }
            )
        })
        .collect();
    format!(
        r#"<div class="jogpad printer-pad" tabindex="0" data-jogpad aria-label="Move the head: the arrow keys move X and Y, Page Up and Page Down Z, by the step">
  <div class="jog-steps" role="radiogroup" aria-label="Step in mm"><small>Step</small>{steps}<small>mm</small></div>
  <div class="pad-row"><div class="jog-grid"><span></span>{}<span></span>{}<span class="pad-xy">X/Y</span>{}<span></span>{}<span></span></div>
  <div class="jog-grid jog-z">{}<span class="pad-xy">Z</span>{}</div></div>
</div>"#,
        arrow("jog:0:1", "↑", "back (Y+)"),
        arrow("jog:-1:0", "←", "left (X−)"),
        arrow("jog:1:0", "→", "right (X+)"),
        arrow("jog:0:-1", "↓", "to the front (Y−)"),
        arrow("jog:0:0:1", "↑", "up (Z+)"),
        arrow("jog:0:0:-1", "↓", "down (Z−)"),
    )
}

/// The speed and flow factors: a field each with its button, filled with what the machine
/// says (or 100 %).
fn factor_inputs(t: Option<&maker_connect_protocol::Telemetry>) -> String {
    let field = |name: &str, label: &str, value: Option<f32>, min: u32, max: u32| {
        format!(
            r#"<label class="heat-set"><span>{label}</span><input type="number" name="{name}" value="{}" min="{min}" max="{max}" step="1" inputmode="numeric" aria-label="{label} in percent"><small>%</small><button name="action" value="set-{name}" class="ghost">Set</button></label>"#,
            // Empty when the machine does not tell it: a 100 here would claim what is not known.
            value.map_or(String::new(), |v| format!("{v:.0}"))
        )
    };
    format!(
        r#"<h4>Speed and flow</h4><div class="heat-sets">{}{}</div><p class="hint">100 % is as the file says. Speed 10 to 300 %, flow 50 to 150 %; they hold until the printer restarts.</p>"#,
        field("speed", "Speed", t.and_then(|t| t.speed_percent), 10, 300),
        field("flow", "Flow", t.and_then(|t| t.flow_percent), 50, 150),
    )
}

/// Own temperatures: a field each for the nozzle and the bed, up to the profile's maximum,
/// filled with what it is heating to (or PLA's), and a button that sets it (0 is off).
fn heat_inputs(t: Option<&maker_connect_protocol::Telemetry>, profile: Option<&Profile>) -> String {
    let field = |name: &str,
                 label: &str,
                 target: Option<f32>,
                 fallback: f32,
                 max: Option<f64>,
                 default_max: f64| {
        let value = target.filter(|v| *v > 0.0).unwrap_or(fallback);
        let max = max.unwrap_or(default_max);
        format!(
            r#"<label class="heat-set"><span>{label}</span><input type="number" name="{name}" value="{value:.0}" min="0" max="{max}" step="1" inputmode="numeric" aria-label="{label} temperature"><small>°C</small><button name="action" value="set-{name}" class="ghost">Set</button></label>"#
        )
    };
    format!(
        r#"<div class="heat-sets">{}{}</div><p class="hint">Your own temperature; 0 switches it off. Up to {} / {} °C on this machine.</p>"#,
        field(
            "nozzle",
            "Nozzle",
            t.and_then(|t| t.nozzle_target_c),
            215.0,
            profile.and_then(|p| p.max_nozzle_c),
            260.0
        ),
        field(
            "bed",
            "Bed",
            t.and_then(|t| t.bed_target_c),
            60.0,
            profile.and_then(|p| p.max_bed_c),
            100.0
        ),
        profile.and_then(|p| p.max_nozzle_c).unwrap_or(260.0),
        profile.and_then(|p| p.max_bed_c).unwrap_or(100.0),
    )
}

/// The terminal: the G-code sent from here and what the machine answered, and a line to
/// type more. The script fills it from the machine's commands.
pub(super) fn terminal(machine: &Machine) -> String {
    if !store::takes_commands(&machine.link) {
        return card(
            "Terminal",
            "",
            r#"<p class="empty">This machine takes no commands yet.</p>"#,
        );
    }
    // A printer on the agent sends its answers back (`gcode_output`, extension part 9); a printer
    // on its own firmware over Prusa Connect does not (#177).
    let sub = if machine.link == "prusa-connect" && !on_agent(machine) {
        "G-code you send runs on the printer; over Prusa Connect its answers do not come back, only whether it ran"
    } else {
        "G-code you send, and what the machine answers"
    };
    let quick = ["M115", "M105", "M114", "G28"]
        .map(|g| {
            format!(r#"<button type="button" class="ghost" data-gcode-quick="{g}">{g}</button>"#)
        })
        .concat();
    card(
        "Terminal",
        sub,
        &format!(
            r#"<pre class="terminal" data-terminal aria-live="polite"></pre>
<form class="gcode" data-gcode action="{}/command">
  <input name="gcode" placeholder="G-code, e.g. M115" autocomplete="off" spellcheck="false" aria-label="G-code to send">
  <button>Send</button>
</form>
<div class="buttons quick">{quick}</div>
<p class="note" data-gcode-status role="status"></p>"#,
            escape(&machine.id)
        ),
    )
}

/// The jog pad of a laser, CNC or plotter (printers keep their buttons): eight directions and
/// Home in the middle, a step and a speed to choose; the arrow keys move it too.
fn jog_pad() -> String {
    // (x, y, arrow) in the pad's order, row by row from the back.
    const PAD: [(i8, i8, &str); 9] = [
        (-1, 1, "↖"),
        (0, 1, "↑"),
        (1, 1, "↗"),
        (-1, 0, "←"),
        (0, 0, "⌂"),
        (1, 0, "→"),
        (-1, -1, "↙"),
        (0, -1, "↓"),
        (1, -1, "↘"),
    ];
    let pad: String = PAD
        .iter()
        .map(|&(x, y, arrow)| {
            if (x, y) == (0, 0) {
                format!(r#"<button name="action" value="home" class="jog-home" title="Home">{arrow}</button>"#)
            } else {
                let what = match (x, y) {
                    (0, 1) => "back (Y+)",
                    (0, -1) => "to the front (Y−)",
                    (1, 0) => "right (X+)",
                    (-1, 0) => "left (X−)",
                    _ => "diagonally",
                };
                format!(
                    r#"<button name="action" value="jog:{x}:{y}" title="Move {what}" aria-label="Move {what}">{arrow}</button>"#
                )
            }
        })
        .collect();
    let steps: String = [(0.1, "0.1"), (1.0, "1"), (10.0, "10"), (50.0, "50")]
        .iter()
        .map(|(v, t)| {
            format!(
                r#"<label><input type="radio" name="step" value="{v}"{}><span>{t}</span></label>"#,
                if *v == 10.0 { " checked" } else { "" }
            )
        })
        .collect();
    format!(
        r#"<div class="jogpad" tabindex="0" data-jogpad aria-label="Move the head: arrow keys move by the step">
  <div class="jog-grid">{pad}</div>
  <div class="jog-settings"><div class="jog-steps" role="radiogroup" aria-label="Step in mm">{steps}<small>mm</small></div>
    <label class="jog-speed">Speed <select name="feed"><option value="600">slow</option><option value="1500">medium</option><option value="3000" selected>normal</option><option value="6000">fast</option></select></label></div>
</div><p class="hint">Click the pad, then the arrow keys move it too. Home first. The laser stays off while it moves.</p>"#
    )
}
