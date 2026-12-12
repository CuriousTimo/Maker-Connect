use super::*;

/// A battery's tile: how full, as the machine says it, and a battery that fills, green,
/// amber under 30 %, red under 15 % (the label page's script keeps it live).
fn battery_tile(percent: Option<u8>) -> String {
    let level = match percent {
        None => "none",
        Some(p) if p < 15 => "low",
        Some(p) if p < 30 => "mid",
        Some(_) => "ok",
    };
    let fill = f32::from(percent.unwrap_or(0)) * 19.0 / 100.0;
    format!(
        r#"<div class="tile"><div class="label">Battery</div><div class="value battery-value"><svg class="battery" data-battery data-level="{level}" viewBox="0 0 28 14" aria-hidden="true"><rect x="1" y="1" width="23" height="12" rx="2.5" class="shell"/><rect x="25" y="4.5" width="2" height="5" rx="1" class="nub"/><rect x="3" y="3" width="{fill:.1}" height="8" rx="1.2" class="charge" data-battery-fill/></svg><span data-live="battery_pct">{pct}</span><small>%</small></div><div class="sub" data-live="battery_note">{note}</div></div>"#,
        pct = percent.map_or("–".to_owned(), |p| p.to_string()),
        note = if percent.is_some() {
            "asked every 15 s"
        } else {
            "not reported"
        },
    )
}

/// A heater's line under its temperature: what it heats to, and how it is getting there.
/// (Whether it has power now is the flame beside its name.) As the page's script says it.
pub(super) fn heat_note(now: Option<f32>, target: Option<f32>) -> String {
    let Some(now) = now else {
        return "not reported".to_owned();
    };
    match target {
        Some(target) if target > 0.0 => {
            if (now - target).abs() < 2.0 {
                format!("target {target:.0} °C")
            } else if now < target {
                format!("▲ heating to {target:.0} °C")
            } else {
                format!("▼ cooling to {target:.0} °C")
            }
        }
        Some(_) if now > 40.0 => "target off · ▼ cooling".to_owned(),
        Some(_) => "target off".to_owned(),
        None if now > 40.0 => "no target told · ▼ cooling".to_owned(),
        None => "no target told".to_owned(),
    }
}

/// A heater's tile: its temperature, a flame beside its name while it has power (outlined
/// while it has none, none when the machine does not tell), what it heats to below.
fn heater_tile(
    label: &str,
    key: &str,
    now: Option<f32>,
    target: Option<f32>,
    heating: Option<bool>,
) -> String {
    format!(
        r#"<div class="tile"><div class="label heat-label">{label}{}</div><div class="value"><span data-live="{key}_n">{}</span><small>°C</small></div><div class="sub" data-live="{key}_note">{}</div></div>"#,
        flame(key, heating),
        escape(&now.map_or("–".to_owned(), |v| format!("{v:.1}"))),
        escape(&heat_note(now, target)),
    )
}

/// The tiles every tab can show: temperatures for a printer, position for a laser.
fn heater_tiles(machine: &Machine) -> String {
    let t = machine.telemetry.as_ref().filter(|_| machine.online);
    heater_tile(
        "Nozzle",
        "nozzle",
        t.and_then(|t| t.nozzle_c),
        t.and_then(|t| t.nozzle_target_c),
        t.and_then(|t| t.nozzle_heating),
    ) + &heater_tile(
        "Bed",
        "bed",
        t.and_then(|t| t.bed_c),
        t.and_then(|t| t.bed_target_c),
        t.and_then(|t| t.bed_heating),
    ) + &t
        // A chamber or enclosure (Prusa's CORE One, the XL's enclosure), where it tells.
        .filter(|t| t.chamber_c.is_some())
        .map(|t| heater_tile("Chamber", "chamber", t.chamber_c, t.chamber_target_c, None))
        .unwrap_or_default()
        // Each tool, where it has several (the XL's heads, an INDX's tools).
        + &t
            .filter(|t| !t.tools.is_empty())
            .map(|t| {
                format!(
                    r#"<div class="tile"><div class="label">Tools</div><div class="sub" data-live="tools">{}</div></div>"#,
                    escape(&tools_line(&t.tools))
                )
            })
            .unwrap_or_default()
}

/// "1 ▸ 215/215 · 2 30 · 3 off": each tool's nozzle, the active one marked.
fn tools_line(tools: &[maker_connect_protocol::ToolHeat]) -> String {
    tools
        .iter()
        .map(|tool| {
            let now = tool.nozzle_c.map_or("–".to_owned(), |c| format!("{c:.0}"));
            let target = tool
                .nozzle_target_c
                .filter(|c| *c > 0.0)
                .map(|c| format!("/{c:.0}"))
                .unwrap_or_default();
            let mark = if tool.active { " ▸" } else { "" };
            format!("{}{mark} {now}{target} °C", tool.number)
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// "1 h 02 min", "12 min", "45 s".
fn duration(seconds: u64) -> String {
    match seconds {
        s if s < 60 => format!("{s} s"),
        s if s < 3600 => format!("{} min", s / 60),
        s => format!("{} h {:02} min", s / 3600, s % 3600 / 60),
    }
}

/// How far the machine's job is: percent done, and a line about it. The script says the
/// same from the live list.
/// A job now: how far (percent), what (its state and file; this line scrolls when long),
/// and how long still (top right, never scrolled; machine.js adds the clock).
fn job_now(machine: &Machine) -> (Option<String>, String, String) {
    let progress = machine.telemetry.as_ref().and_then(|t| t.job.as_ref());
    let left = progress
        .and_then(|p| p.remaining_s)
        .map(|s| format!("{} left", duration(s)))
        .unwrap_or_default();
    let Some(job) = &machine.job else {
        return (None, "no job".to_owned(), String::new());
    };
    let percent = progress
        .filter(|p| p.total > 0)
        .map(|p| format!("{:.0}", p.done as f64 / p.total as f64 * 100.0));
    let state = serde_json::to_value(job.state)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default();
    (percent, format!("{state} · {}", job.file_name), left)
}

fn job_tile(machine: &Machine) -> String {
    let (percent, note, left) = job_now(machine);
    format!(
        r#"<div class="tile"><div class="tile-head"><div class="label">Job</div><span class="corner" data-live="job_eta">{}</span></div><div class="value"><span data-live="job_pct">{}</span><small>%</small></div><div class="sub ticker"><span data-live="job_note">{}</span></div></div>"#,
        escape(&left),
        escape(percent.as_deref().unwrap_or("–")),
        escape(&note)
    )
}

/// HS7b (owner, 2026-11-17): a laser's loaded job: sent to the laser and ready, not started. The
/// person frames it, sets the origin and frames again where needed, jogs, then presses Start burn
/// (`files.rs` `start_burn` checks it all again). Ours: the card, its texts and the confirm.
pub(super) fn loaded_card(machine: &Machine, extra: &Extra) -> String {
    let Some(job) = machine
        .job
        .as_ref()
        .filter(|j| j.state == store::JobState::Loaded)
    else {
        // Nothing loaded: a laser the person may use links to the laser design tool (Prepare), when
        // this hub has it. The tool itself is not on the machine page.
        if machine.kind == maker_connect_protocol::MachineKind::Laser
            && extra.may_use
            && !crate::laser_design::ASSETS.is_empty()
        {
            return r#"<div class="card loaded-card"><div class="card-head"><div class="card-title"><h3>Loaded job</h3><p class="card-sub">Nothing loaded</p></div></div><p>Load a file from <a href="../files">Files</a>, or design one: <a href="../laser-design/">Laser design</a> (also under <a href="../prepare">Prepare</a>).</p></div>"#.to_owned();
        }
        return String::new();
    };
    let id = escape(&machine.id);
    let framed = if extra.laser_framed {
        "Framed"
    } else if extra.laser_origin_set {
        "Not framed since the last Set origin"
    } else {
        "Not framed yet"
    };
    let confirm = if extra.laser_origin_set {
        crate::files::ORIGIN_CONFIRM.to_owned()
    } else {
        crate::files::start_confirm(&job.file_name)
    };
    format!(
        r#"<div class="card loaded-card">
  <div class="card-head"><div class="card-title"><h3>Loaded job</h3><p class="card-sub">Sent to the laser, not started</p></div></div>
  <p><b>{name}</b>{by}</p>
  <ol class="loaded-steps">
    <li>Frame it: the head runs its outline with the laser off. <b data-loaded-framed>{framed}</b></li>
    <li>Set origin and jog where it has to go, then frame again (after a Set origin it must be framed again).</li>
    <li>Start burn, at the laser, glasses on.</li>
  </ol>
  <div class="buttons">
    <form method="post" action="../files/{file}/frame" data-async data-done="Framing"><input type="hidden" name="machine" value="{id}"><button class="ghost">Frame</button></form>
    <form method="post" action="{id}/start-burn" data-async data-done="Burning" data-then="reload" data-confirm="{confirm}" data-confirm-ok="Start burn" data-confirm-danger><input type="hidden" name="confirm" value="true"><button class="danger" data-start-burn{disabled}>Start burn</button></form>
  </div>
  <form method="post" action="{id}/job" data-async data-done="Taken off" data-then="reload" data-confirm="Take {name} off the laser? It was never started."><input type="hidden" name="action" value="unload"><button class="ghost">Take it off</button></form>
  <p class="hint">Another file sent to this laser replaces this one only after you confirm.</p>
</div>"#,
        name = escape(&job.file_name),
        by = job.by.as_deref().map_or(String::new(), |b| format!(
            " <small>loaded by {}</small>",
            escape(b)
        )),
        file = escape(&job.file_id),
        framed = framed,
        confirm = escape(&confirm),
        disabled = if !extra.may_burn {
            " disabled title=\"Start burn is a permission of its own; the space's staff give it\""
        } else if extra.laser_framed {
            ""
        } else {
            " disabled title=\"Frame the loaded job first\""
        },
    )
}

/// The job card: the file, how far, how long, and pause, resume, stop.
pub(super) fn job_card(machine: &Machine) -> String {
    let job = machine.job.as_ref();
    let progress = machine.telemetry.as_ref().and_then(|t| t.job.as_ref());
    let (percent, note, left) = job_now(machine);
    // A print the printer runs itself (its USB stick or SD card, or started at its screen):
    // no job of the hub's, but stopped, paused and resumed from here all the same.
    let own = job.is_none()
        && progress.is_some()
        && machine.telemetry.as_ref().is_some_and(|t| {
            matches!(
                t.state,
                maker_connect_protocol::MachineState::Busy
                    | maker_connect_protocol::MachineState::Paused
                    | maker_connect_protocol::MachineState::Attention
            )
        });
    let laser = machine.kind == maker_connect_protocol::MachineKind::Laser;
    // HS7b: a loaded laser job is not running: the "Loaded job" card shows it, not this one.
    let loaded = job.is_some_and(|j| j.state == store::JobState::Loaded);
    let running = (job.is_some() && !loaded) || own;
    let width = percent.clone().unwrap_or_else(|| "0".to_owned());
    let time = |s: Option<u64>| s.map_or("–".to_owned(), duration);
    let thumbnail = job.map_or(String::new(), |j| {
        format!(
            r#"<img class="job-thumb" data-job-thumb src="../files/{}/thumbnail.png" alt="" onerror="this.hidden=true">"#,
            escape(&j.file_id)
        )
    });
    format!(
        r#"<div class="card job-card">
  <div class="card-head"><div class="card-title"><h3>This print</h3><p class="card-sub" data-live="job_state">{state}</p></div><span class="corner" data-live="job_eta">{left}</span></div>
  <div class="job" data-job{hidden}>
    {thumbnail}
    <div class="job-main">
      <b data-live="job_name">{name}</b>
      <div class="progress"><i data-job-bar style="width: {width}%"></i></div>
      <div class="job-times">
        <span><small>Done</small><b data-live="job_done">{done}</b></span>
        <span><small>Elapsed</small><b data-live="job_elapsed">{elapsed}</b></span>
        <span><small>Left</small><b data-live="job_remaining">{remaining}</b></span>
      </div>
    </div>
  </div>
  <form class="job-actions" data-job-actions action="{id}/job"{actions_hidden}>
    <button name="action" value="pause" data-job-only{only_hidden}>Pause</button>
    <button name="action" value="resume" data-job-only{only_hidden}>Resume</button>
    <button name="action" value="stop" class="danger">{stop_label}</button>
  </form>
  <div class="objects" data-objects></div>
  <p class="empty no-job" data-no-job{shown}>{no_job}</p>
  <p class="hint" data-laser-stop{stop_hint_hidden}>Emergency stop halts the laser at once (LaserFoundry's Stop, a soft reset): motion stops and the laser goes off.</p>
  <div class="resume" data-resume{resume_hidden}>
    <p><b>Interrupted:</b> <span data-live="resume_name">{resume_name}</span> ({resume_why}). It can start again from line <b data-live="resume_line">{resume_line}</b>, a little before where it stopped; the head goes there with the laser off first.</p>
    <form data-restart action="{id}/job"><button name="action" value="restart">Start again from there</button></form>
  </div>
</div>"#,
        // Its state only: the file is in the card itself.
        state = escape(note.split(" · ").next().unwrap_or_default()),
        left = escape(&left),
        no_job = if laser {
            r#"Nothing loaded. <a href="../files">Load a file</a> on this laser from Files."#
        } else {
            r#"No job. <a href="../files">Print a file</a> on this machine."#
        },
        hidden = if running { "" } else { " hidden" },
        // Only while a job runs: with no job or a loaded one the hub has nothing to stop.
        actions_hidden = if running { "" } else { " hidden" },
        // A loaded job is shown in its own card above, so no "nothing loaded" here.
        shown = if running || loaded { " hidden" } else { "" },
        only_hidden = if running { "" } else { " hidden" },
        stop_hint_hidden = if laser && running { "" } else { " hidden" },
        stop_label = if laser {
            "Emergency stop (soft reset)"
        } else {
            "Stop"
        },
        name = escape(match job {
            Some(j) => j.file_name.as_str(),
            None if own => progress
                .map(|p| p.file.as_str())
                .filter(|f| !f.is_empty())
                .unwrap_or("a print the printer runs itself"),
            None => "",
        }),
        done = percent.map_or("–".to_owned(), |p| format!("{p} %")),
        elapsed = time(progress.and_then(|p| p.elapsed_s)),
        remaining = time(progress.and_then(|p| p.remaining_s)),
        id = escape(&machine.id),
        resume_hidden = if machine.resumable.is_some() {
            ""
        } else {
            " hidden"
        },
        resume_name = escape(
            machine
                .resumable
                .as_ref()
                .map_or("", |j| j.file_name.as_str())
        ),
        resume_why = escape(
            machine
                .resumable
                .as_ref()
                .and_then(|j| j.reason.as_deref())
                .unwrap_or("stopped")
        ),
        resume_line = machine
            .resumable
            .as_ref()
            .and_then(|j| j.restart_line)
            .unwrap_or(0),
    )
}

/// Its jobs: the numbers, and the latest, newest first.
/// Its queue (crate::queue): drawn by machine.js from the live data, next first; dragged to
/// another order, taken out with ×.
pub(super) fn queue_card(machine: &Machine) -> String {
    if machine.kind == maker_connect_protocol::MachineKind::Label {
        return String::new();
    }
    // A laser's queue never starts by itself (crate::store::StartedBy).
    let laser = machine.kind == maker_connect_protocol::MachineKind::Laser;
    // HS7b: a laser takes one loaded job and has no queue; what waits here is from before.
    let (sub, empty) = if laser {
        (
            "A laser takes one loaded job, no queue. What still waits here is from before: Load one, or take it out.",
            r#"Nothing waits, and nothing new comes here: <a href="../files">Load a file</a> from Files; it shows on Control."#,
        )
    } else {
        (
            "Next first; it starts by itself when the machine is available and its bed clear. Drag your own prints to change their order; staff move any.",
            r#"Nothing waits. "Print on" a busy machine puts a file here."#,
        )
    };
    card(
        &format!("Queue on {}", escape(&machine.name)),
        sub,
        &format!(
            r#"<p class="notice q-held" data-queue-held hidden><span>The last job <b data-held-why></b>: nothing starts until the bed is clear. Is it?</span><button type="button" data-bed-clear>Bed clear: go on</button></p><ol class="queue" data-queue></ol><p class="empty" data-queue-empty>{empty}</p>"#
        ),
    )
}

pub(super) fn jobs_card(machine: &Machine, extra: &Extra) -> String {
    if machine.kind == maker_connect_protocol::MachineKind::Label {
        return String::new();
    }
    let s = &extra.stats;
    let ended = s.finished + s.stopped + s.failed;
    let numbers = if ended == 0 {
        r#"<p class="empty">No job has ended on it yet.</p>"#.to_owned()
    } else {
        let hours = s.seconds as f64 / 3600.0;
        let rate = format!("{:.0} %", s.finished as f64 * 100.0 / ended as f64);
        format!(
            r#"<div class="stats"><span><b>{rate}</b><small>succeeded</small></span><span><b>{ended}</b><small>jobs run</small></span>{parts}<span><b>{hours}</b><small>printing</small></span>{grams}{service}</div>"#,
            parts = if s.parts > 0 {
                format!(
                    r#"<span><b>{}</b><small>parts made</small></span>"#,
                    s.parts
                )
            } else {
                String::new()
            },
            service = machine.upkeep.as_ref().map_or(String::new(), |u| {
                let left = u.every_h - u.since_h;
                if left <= 0.0 {
                    r#"<span class="due"><b>now</b><small>service due</small></span>"#.to_owned()
                } else {
                    format!(r#"<span><b>{left:.0} h</b><small>to the next service</small></span>"#)
                }
            }),
            rate = rate,
            hours = if hours < 10.0 {
                format!("{hours:.1} h")
            } else {
                format!("{hours:.0} h")
            },
            grams = if s.grams > 0.0 {
                format!(
                    r#"<span><b>{:.0} g</b><small>filament (slicer)</small></span>"#,
                    s.grams
                )
            } else {
                String::new()
            },
        )
    };
    let rows: String = extra
        .jobs
        .iter()
        .map(|j| {
            let state = j.state.name();
            let took = match (j.started_at, j.ended_at) {
                (Some(a), Some(b)) => duration((b - a).max(0) as u64),
                _ => String::new(),
            };
            format!(
                r#"<li><span class="j-name" title="{name}">{name}</span><b class="badge {state}">{state}</b><small>{when}{by}{took}{why}</small></li>"#,
                name = escape(&j.file_name),
                by = j.by.as_deref().map(|b| format!(" · {}", escape(b))).unwrap_or_default(),
                when = crate::space_page::local_minute(j.created_at),
                took = if took.is_empty() { took } else { format!(" · {took}") },
                why = j.reason.as_deref().map(|r| format!(" · {}", reason_text(machine.kind, r))).unwrap_or_default(),
            )
        })
        .collect();
    card(
        "History",
        "What ran on it, newest first",
        &format!(
            r#"{numbers}<ol class="job-history">{}</ol>"#,
            if rows.is_empty() {
                r#"<li class="empty">None yet</li>"#.to_owned()
            } else {
                rows
            }
        ),
    )
}

pub(crate) fn overview(machine: &Machine, profile: Option<&Profile>, side: &str) -> String {
    let t = machine.telemetry.as_ref().filter(|_| machine.online);
    let label = machine.kind == MachineKind::Label;
    let material = t
        .and_then(|t| t.material.clone())
        .or_else(|| machine.details.as_ref().and_then(|d| d.material.clone()));
    // A label printer without a profile: the hub does not know which kind, so no cassette or roll tiles.
    let tiles = if label && profile.is_none() {
        job_tile(machine)
    } else if label {
        let media = profile.and_then(|p| profiles::media(p, machine.media.as_deref()?));
        // A LabelWriter: a roll of die-cut labels, mains power; a LabelManager: a cassette
        // of tape, and a battery.
        let die_cut = profiles::ppd_page_printer(profile);
        // A Brother QL: a roll, and brother_ql does not say whether one is in.
        let brother = profile.is_some_and(|p| p.firmware.as_deref() == Some("brother-ql"));
        let has_battery =
            profile.is_some_and(|p| p.battery) || t.is_some_and(|t| t.battery_percent.is_some());
        let roll = t.map(|t| {
            let empty = t
                .problem
                .as_deref()
                .is_some_and(|p| p.starts_with("no labels"));
            if empty { "Empty" } else { "Loaded" }.to_owned()
        });
        (if brother {
            String::new()
        } else {
            tile(
                if die_cut { "Roll" } else { "Cassette" },
                if die_cut { "roll" } else { "cassette" },
                if die_cut {
                    roll
                } else {
                    t.and_then(|t| t.cassette)
                        .map(|on| if on { "Loaded" } else { "Empty" }.to_owned())
                },
                "",
                "problem",
                t.and_then(|t| t.problem.clone()).unwrap_or_default(),
            )
        }) + &tile(
            if die_cut || brother { "Labels" } else { "Tape" },
            "none",
            media.map(|m| match m.length_mm {
                Some(length) => format!("{} × {length}", m.width_mm),
                None => m.width_mm.to_string(),
            }),
            "mm",
            "none",
            media.map_or("say which under Label".to_owned(), |m| {
                format!("{} · {}", m.name, m.id)
            }),
        ) + &(if has_battery {
            battery_tile(t.and_then(|t| t.battery_percent))
        } else {
            String::new()
        }) + &tile(
            "Job",
            "job",
            machine.job.as_ref().map(|j| j.file_name.clone()),
            "",
            "none",
            String::new(),
        )
    } else if machine.kind == MachineKind::Scale {
        // E11: one live line, as the scale says it (the page's script builds the same).
        tile(
            "Scale",
            "scale",
            t.and_then(|t| t.scale.as_ref()).map(scale_line),
            "",
            "none",
            String::new(),
        )
    } else if heats(machine) {
        // The material and the job have cards of their own (printer.html): the heaters here.
        let _ = material;
        heater_tiles(machine) + &fan_tiles(machine)
    } else {
        position_tiles(machine)
            + &tile(
                "Laser",
                "none",
                machine
                    .laser_w
                    .or(profile.and_then(|p| p.laser_w))
                    .map(|w| w.to_string()),
                "W",
                "none",
                if machine.laser_w.is_some() {
                    "optical power, as you said".to_owned()
                } else {
                    "optical power".to_owned()
                },
            )
    };
    let picture = profile
        .and_then(Profile::image)
        .or_else(|| profiles::generic_image(machine.kind))
        .unwrap_or(r#"<div class="no-picture">No picture yet</div>"#);
    // A small summary here; everything it is and told is under Settings (`machine_facts`).
    let nozzle = t
        .and_then(|t| t.identity.as_ref())
        .and_then(|i| i.nozzle_mm.clone())
        .map(|n| format!("{n} mm"))
        .or_else(|| profile.and_then(|p| p.nozzle_mm).map(|n| format!("{n} mm")));
    let facts = match profile {
        Some(p) => [
            row("Profile", Some(profile_name(machine, p))),
            row("Firmware", t.and_then(|t| t.firmware.clone())),
            row("Nozzle", nozzle),
        ]
        .concat(),
        None => "<dt>Profile</dt><dd>Not known yet: choose one under Settings</dd>".to_owned(),
    };
    let machine_card = card(
        "Machine",
        "",
        &format!(
            r#"<div class="machine-card"><div class="picture">{picture}</div><dl class="kv">{facts}</dl></div>"#
        ),
    );
    let notice = if profile.is_none() {
        no_profile_notice()
    } else {
        String::new()
    };
    // A label printer or a scale: its tiles and the machine, as before.
    if label || machine.kind == MachineKind::Scale {
        return format!(
            r#"{notice}<div class="tiles">{tiles}</div>
<div class="grid-2">{machine_card}{side}</div>"#
        );
    }
    // printer.html: This print and Live on the left; the material, what is next, the machine
    // on the right.
    let side_cards = next_card(machine);
    format!(
        r#"{notice}<div class="cols"><div class="stack">{job}<div class="card"><h3>Live</h3><div class="tiles">{tiles}</div></div></div><div class="stack">{side_cards}{machine_card}{side}</div></div>"#,
        job = job_card(machine),
    )
}

/// A printer's Now tab (printer.html "Now"): its camera beside this print; what waits in its
/// queue (kept live by machine.js) beside what ran last.
pub(super) fn now(machine: &Machine, profile: Option<&Profile>, extra: &Extra) -> String {
    let notice = if profile.is_none() {
        no_profile_notice()
    } else {
        String::new()
    };
    // No camera on it: no card (owner 2026-11-28); the print takes the row.
    let camera = extra.camera_now.clone().unwrap_or_default();
    let queue = if machine.queue.is_empty() {
        r#"<li class="empty">Nothing waits.</li>"#.to_owned()
    } else {
        machine
            .queue
            .iter()
            .take(NOW_QUEUE)
            .enumerate()
            .map(|(i, q)| {
                format!(
                    r#"<li><span class="q-n">{}</span><span class="q-name"><b>{}</b><small>{}</small></span></li>"#,
                    i + 1,
                    escape(&q.file_name),
                    escape(q.by.as_deref().unwrap_or(""))
                )
            })
            .collect()
    };
    let recent: String = extra
        .jobs
        .iter()
        .take(NOW_RECENT)
        .map(|j| {
            let state = j.state.name();
            format!(
                r#"<li><span class="j-name" title="{name}">{name}</span><b class="badge {state}">{state}</b><small>{when}{by}</small></li>"#,
                name = escape(&j.file_name),
                when = crate::space_page::local_minute(j.created_at),
                by = j
                    .by
                    .as_deref()
                    .map(|b| format!(" · {}", escape(b)))
                    .unwrap_or_default(),
            )
        })
        .collect();
    // OctoPrint's G-code viewer (#113) on the running job's file, following the print by
    // `printing_file_byte` (machine.js). ponytail: the job at page load; a job started later
    // shows after a reload.
    let viewer = machine
        .job
        .as_ref()
        .filter(|j| {
            machine.kind == MachineKind::Fdm
                && j.state != store::JobState::Loaded
                && [".gcode", ".gco", ".g", ".bgcode"]
                    .iter()
                    .any(|ext| j.file_name.to_lowercase().ends_with(ext))
        })
        .map_or(String::new(), |j| {
            format!(
                r#"<div class="now-row"><div class="card now-viewer"><h3>Layers</h3><iframe data-gcode-viewer src="../files/{}/viewer" title="Layers of the file"></iframe></div></div>"#,
                escape(&j.file_id)
            )
        });
    format!(
        r##"{notice}<div class="now-row">{camera}{job}</div>{viewer}
<div class="now-row"><div class="card"><div class="card-head"><h3>Next in its queue</h3><a href="#queue">The whole queue</a></div><ol class="now-queue" data-now-queue>{queue}</ol></div><div class="card"><div class="card-head"><h3>Recent jobs</h3><a href="#queue">All jobs</a></div><ol class="job-history">{recent}</ol></div></div>"##,
        job = if machine.kind == MachineKind::Laser {
            laser_job(machine, extra)
        } else {
            job_card(machine)
        },
        recent = if recent.is_empty() {
            r#"<li class="empty">None yet</li>"#.to_owned()
        } else {
            recent
        },
    )
}

/// A laser's job on Now (laser.html): its loaded job and the steps to burn it, above the job
/// card, which is always there: it carries the laser's Stop (a soft reset, only while a job runs)
/// and shows a job's progress live once it burns.
fn laser_job(machine: &Machine, extra: &Extra) -> String {
    format!(
        r#"<div class="stack">{}{}</div>"#,
        loaded_card(machine, extra),
        job_card(machine)
    )
}

/// How many of its queue and its last jobs the Now tab lists (the Queue tab has them all).
const NOW_QUEUE: usize = 3;
const NOW_RECENT: usize = 5;

/// What starts next here (printer.html "Next in its queue").
fn next_card(machine: &Machine) -> String {
    let next = match machine.queue.first() {
        Some(q) => format!(
            "<p>{}{}</p>",
            escape(&q.file_name),
            q.by.as_deref()
                .map_or(String::new(), |b| format!(" · {}", escape(b)))
        ),
        None => r#"<p class="muted">Nothing waits.</p>"#.to_owned(),
    };
    format!(
        r##"<div class="card"><h3>Next in its queue</h3>{next}<p><a href="#queue">All jobs on {}</a></p></div>"##,
        escape(&machine.name)
    )
}

/// A machine without a profile: said plainly at the top, with the way to choose one (owner,
/// 2026-11-17: a LabelWriter without its profile got the LabelManager's page and looked off).
pub(crate) fn no_profile_notice() -> String {
    r##"<div class="notices" style="margin: 0 0 16px"><div class="notice ask"><span><b>No profile yet.</b> Choose what this machine is under Settings: its pages are made for it (a label printer its labels, a printer its bed).</span><div class="notice-buttons"><a class="button" href="#settings">Choose a profile</a></div></div></div>"##.to_owned()
}

/// A printer's fans, as tiles (printer.html "Live").
fn fan_tiles(machine: &Machine) -> String {
    let t = machine.telemetry.as_ref().filter(|_| machine.online);
    let rpm = |v: Option<u32>| v.map(|v| v.to_string());
    // Where a printer tells its fans only while it prints, that is said while none is told.
    let fan_note = |rpm: Option<u32>| {
        if rpm.is_some() {
            String::new()
        } else {
            "reported while printing".to_owned()
        }
    };
    tile(
        "Print fan",
        "print_fan_n",
        rpm(t.and_then(|t| t.print_fan_rpm)),
        "rpm",
        "none",
        fan_note(t.and_then(|t| t.print_fan_rpm)),
    ) + &tile(
        "Hotend fan",
        "hotend_fan_n",
        rpm(t.and_then(|t| t.hotend_fan_rpm)),
        "rpm",
        "none",
        fan_note(t.and_then(|t| t.hotend_fan_rpm)),
    )
}
