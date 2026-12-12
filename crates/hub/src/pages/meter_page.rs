//! A ZOYI meter's page (`openosc.meter`, `docs/design/prusa-sdk-extension.md` part 16, steps 4 and 5),
//! as the owner's mockup (`docs/design/ui/mockups/meter.html`, owner 2026-12-11: "ja, bouw het, trend
//! en loggen meteen erbij"): the mode, the DMM page and the generator page as zoyi_gui shows them
//! (`dmmpanel.cpp`, `genpanel.cpp`, `cfb0c0d`, MIT). The values are the agent's telemetry as it sends
//! them, read on the page as zoyi_gui reads them; the trend keeps the readings this page has seen, as
//! zoyi_gui's (`DmmTrend`, 600 points); the log is kept at the hub (crate::store::meter_logs).

use crate::machine_page;
use crate::store::meter_logs::{FUNCTIONS, MeterLog};
use crate::store::{Machine, Store};
use crate::{STYLE, escape};
use axum::Router;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};

const MACHINE_STYLE: &str = include_str!("../machine.css");

/// The `CONF:` word of each function, in `dmm::Function` order (`dmmpanel.cpp:31-37`).
const CONF: [&str; 13] = [
    "VOLT:DC", "VOLT:AC", "RES", "CONT", "DIOD", "CAP", "CURR:DC", "CURR:AC", "MVOL:DC", "MVOL:AC",
    "MCUR:DC", "MCUR:AC", "TEMP",
];

pub fn routes() -> Router<Store> {
    Router::new()
        .route("/machines/{id}/meter-log/start", post(start))
        .route("/machines/{id}/meter-log/stop", post(stop))
        .route("/meter-logs/{id}/csv", get(csv))
        .route("/machines/{id}/waveform", get(waveform))
}

/// The meter's waveforms as its agent serves them (`stream_url`, part 16, step 6), passed on as they
/// come. The hub dials the agent only while this is open; the agent reads frames only while some
/// reader is there. ponytail: one agent connection per viewer, not one shared; share it when a
/// meter has several viewers at once.
async fn waveform(
    access: crate::access::Access,
    State(store): State<Store>,
    Path(id): Path<String>,
) -> Response {
    let machine = match store.machine(access.space, &id).await {
        Ok(Some(m)) => m,
        Ok(None) => return (StatusCode::NOT_FOUND, "no such machine").into_response(),
        Err(error) => return crate::failed(error),
    };
    let Some(url) = machine.details.and_then(|d| d.stream_url) else {
        return (StatusCode::NOT_FOUND, "no waveform stream").into_response();
    };
    let reader = match tokio::task::spawn_blocking(move || {
        // Ours: how long the agent may take to answer at all; a frame can take minutes at slow
        // timebases, so no read timeout.
        ureq::AgentBuilder::new()
            .timeout_connect(std::time::Duration::from_secs(5))
            .build()
            .get(&url)
            .call()
            .map(|r| r.into_reader())
            .map_err(|e| e.to_string())
    })
    .await
    {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => return (StatusCode::BAD_GATEWAY, e).into_response(),
        Err(e) => return crate::failed(e),
    };
    let (tx, rx) = tokio::sync::mpsc::channel::<std::io::Result<Vec<u8>>>(4);
    tokio::task::spawn_blocking(move || {
        let mut reader = reader;
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let chunk = match std::io::Read::read(&mut reader, &mut buf) {
                Ok(0) => return,
                Ok(n) => Ok(buf[..n].to_vec()),
                Err(e) => Err(e),
            };
            let end = chunk.is_err();
            // The viewer gone: dropping `reader` closes the agent's connection.
            if tx.blocking_send(chunk).is_err() || end {
                return;
            }
        }
    });
    let body = axum::body::Body::from_stream(futures_util::stream::unfold(rx, |mut rx| async {
        rx.recv().await.map(|c| (c, rx))
    }));
    (
        [
            (header::CONTENT_TYPE, "application/octet-stream"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        body,
    )
        .into_response()
}

async fn start(
    access: crate::access::Access,
    State(store): State<Store>,
    Path(id): Path<String>,
) -> Response {
    match store.start_meter_log(access.space, &id).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => (StatusCode::CONFLICT, "a log runs already").into_response(),
        Err(error) => crate::failed(error),
    }
}

async fn stop(
    access: crate::access::Access,
    State(store): State<Store>,
    Path(id): Path<String>,
) -> Response {
    match store.stop_meter_log(access.space, &id).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => (StatusCode::CONFLICT, "no log runs").into_response(),
        Err(error) => crate::failed(error),
    }
}

/// A log as zoyi_gui's CSV, named as its default (`zoyi_dmm_<yyyyMMdd_HHmmss>.csv`, `dmmpanel.cpp:505`)
/// at the log's start.
async fn csv(
    access: crate::access::Access,
    State(store): State<Store>,
    Path(id): Path<i64>,
) -> Response {
    match store.meter_log_csv(access.space, id).await {
        Ok(Some((started, body))) => (
            [
                (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_owned()),
                (
                    header::CONTENT_DISPOSITION,
                    format!("attachment; filename=\"zoyi_dmm_{started}.csv\""),
                ),
            ],
            body,
        )
            .into_response(),
        Ok(None) => (StatusCode::NOT_FOUND, "no such log").into_response(),
        Err(error) => crate::failed(error),
    }
}

fn when(seconds: i64) -> String {
    jiff::Timestamp::from_second(seconds)
        .map(|t| {
            t.to_zoned(jiff::tz::TimeZone::system())
                .strftime("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

fn logs_card(id: &str, logs: &[MeterLog], may_operate: bool) -> String {
    let running = logs.iter().any(|l| l.ended.is_none());
    let button = match (may_operate, running) {
        (false, _) => String::new(),
        (true, false) => format!(
            r#"<form method="post" action="{id}/meter-log/start" data-async data-done="Log started" data-then="reload"><button>Start log</button></form>"#
        ),
        (true, true) => format!(
            r#"<form method="post" action="{id}/meter-log/stop" data-async data-done="Log stopped" data-then="reload"><button class="ghost">Stop log</button></form>"#
        ),
    };
    let rows: String = logs
        .iter()
        .map(|l| {
            format!(
                r#"<li><span>{from}{to}</span><span class="muted">{n} readings</span><a href="../meter-logs/{lid}/csv">CSV</a></li>"#,
                from = escape(&when(l.started)),
                to = l
                    .ended
                    .map_or(" · running".to_owned(), |e| format!(" – {}", escape(&when(e)))),
                n = l.readings,
                lid = l.id,
            )
        })
        .collect();
    format!(
        r#"<div class="card"><div class="card-head"><div><h3>Log</h3><p class="card-sub">Every new reading while a log runs, as zoyi_gui's CSV: time, function, value, unit</p></div>{button}</div>{list}</div>"#,
        list = if rows.is_empty() {
            r#"<p class="hint">No logs yet.</p>"#.to_owned()
        } else {
            format!(r#"<ul class="mtr-logs">{rows}</ul>"#)
        },
    )
}

/// Step 7's scope view, as the mockup (`meter.html#v-scope`): the plot fed by the waveform stream,
/// the measurements, and zoyi_gui's controls (`controldock.cpp`, `mainwindow.cpp:120-124`). Every
/// control posts one `meter-scope_*` through the one form; what shows is the meter's read-back.
/// ponytail: no overview strip, cursors, drag or wheel, and a channel sent whole is not measured on
/// the page (zoyi_gui's `MeasBar`); add them when the scope is used at the bench.
fn scope_view(id: &str, may_operate: bool) -> String {
    let controls = if may_operate {
        let channel = |c: u8| {
            format!(
                r#"<h3 class="c{c}t" data-chname="{c}">CH{c}</h3>
<div class="mtr-row"><button type="button" class="ghost" data-sc="{c}" data-set="DISP" aria-pressed="false">On</button><label class="mtr-field">V/div<select data-sc="{c}" data-set="SCAL"></select></label></div>
<div class="mtr-row"><label class="mtr-field">Probe<select data-sc="{c}" data-set="PROB">{probes}</select></label><label class="mtr-field">Position (div)<span class="mtr-in"><input type="number" step="0.05" min="-4" max="4" data-sc="{c}" data-set="OFFS"><button type="button" data-go>Set</button></span></label></div>
<div class="mtr-row"><button type="button" class="ghost" data-sc="{c}" data-set="COUP" data-v="AC" aria-pressed="false">AC</button><button type="button" class="ghost" data-sc="{c}" data-set="COUP" data-v="DC" aria-pressed="false">DC</button></div>"#,
                // controldock.cpp:28 `kProbes`.
                probes = [1, 10, 20, 50, 100, 200, 500, 1000, 10000]
                    .iter()
                    .map(|p| format!(r#"<option value="{p}">{p}x</option>"#))
                    .collect::<String>(),
            )
        };
        format!(
            r#"<div class="card"><form method="post" action="{id}/command" data-async data-done="Sent" data-meter-set data-scope-form hidden><input name="action"><input name="text"></form>
{ch1}<div data-ch2>{ch2}</div>
<p class="hint" data-one hidden>The ZT702S has one input.</p>
<h3>Trigger</h3>
<div class="mtr-row"><label class="mtr-field">Type<select data-tr="MODE"><option value="EDGE">Edge</option><option value="PULS">Pulse</option><option value="RUNT">Runt</option><option value="SLOP">Slope</option><option value="VID">Video</option></select></label><label class="mtr-field">Sweep<select data-tr="SWE"><option value="AUTO">Auto</option><option value="NORM">Normal</option><option value="SING">Single</option></select></label></div>
<div class="mtr-row"><button type="button" class="ghost" data-tr="EDGE:SOUR" data-v="CHAN1" aria-pressed="false" data-chname="1">CH1</button><button type="button" class="ghost" data-tr="EDGE:SOUR" data-v="CHAN2" aria-pressed="false" data-chname="2">CH2</button><button type="button" class="ghost" data-tr="EDGE:SLOP" data-v="POS" aria-pressed="false">Rising</button><button type="button" class="ghost" data-tr="EDGE:SLOP" data-v="NEG" aria-pressed="false">Falling</button></div>
<div class="mtr-row"><label class="mtr-field">Level (V)<span class="mtr-in"><input type="number" step="any" data-tr="EDGE:LEV"><button type="button" data-go>Set</button></span></label></div>
<div class="mtr-row"><button type="button" class="ghost" data-tr="EDGE:NREJ" aria-pressed="false">Noise reject</button></div>
<h3>Horizontal</h3>
<div class="mtr-row"><label class="mtr-field">Time/div<select data-k="scope_timebase"></select></label><label class="mtr-field">Trigger position (%)<span class="mtr-in"><input type="number" step="0.1" min="0" max="100" data-k="scope_position"><button type="button" data-go>Set</button></span></label></div>
</div>"#,
            ch1 = channel(1),
            ch2 = channel(2),
        )
    } else {
        r#"<div class="card"><p class="hint">Setting this meter takes 'operate' on it.</p></div>"#
            .to_owned()
    };
    let buttons = if may_operate {
        r#"<button type="button" data-k="scope_run" data-run>Stop</button><button type="button" class="ghost" data-k="scope_single">Single</button><button type="button" class="ghost" data-k="scope_force">Force</button><button type="button" class="ghost" data-k="scope_auto">Auto</button><button type="button" class="ghost" data-k="scope_center">Center</button><button type="button" class="ghost" data-shot title="The meter's screen as a PNG (Ctrl+P)">Screenshot</button>"#
    } else {
        ""
    };
    // analysispanel.cpp:280-378: FFT and Bode tabs, the Bode buttons and its six setup rows.
    let analysis_ctl = if may_operate {
        let rows = [
            ("START", "Start"),
            ("STOP", "Stop"),
            ("DENSITY", "Points/dec"),
            ("SETTLE", "Settle"),
            ("AVERAGES", "Averages"),
            ("DRIVE", "Drive"),
        ]
        .iter()
        .map(|(r, l)| {
            format!(r#"<label class="mtr-field">{l}<select data-bode-row="{r}" disabled></select></label>"#)
        })
        .collect::<String>();
        format!(
            r#"<div class="scp-bar" role="group" aria-label="Analysis"><button type="button" class="ghost" data-an="FFT" aria-pressed="false">FFT</button><button type="button" class="ghost" data-an="BODE" aria-pressed="false">Bode</button><button type="button" class="ghost" data-an="OFF" aria-pressed="true">Off</button></div>
<div data-bode-ctl hidden><div class="scp-bar"><button type="button" class="ghost" data-bode-act="OPEN" title="Open Analyze > Bode on the meter (Scope in RUN, both channels on)">Open</button><button type="button" class="ghost" data-bode-act="RUN" title="Start a sweep with this setup">Run</button><button type="button" class="ghost" data-bode-act="STOP" title="Stop the sweep; the generator and the capture are restored">Stop</button><button type="button" class="ghost" data-bode-act="EXIT" title="Close the Bode panel on the meter">Close</button></div>
<div class="scp-setup">{rows}</div><p class="hint" data-bode-setup-info></p></div>"#
        )
    } else {
        String::new()
    };
    let calibration = if may_operate {
        r#"<div class="card"><h3>Calibration</h3><div data-calwizard></div></div>"#
    } else {
        ""
    };
    format!(
        r#"<div class="mtr"><div><div class="card">
<div class="scp-bar"><span class="st idle" data-s="stat">–</span>{buttons}<span class="grow"></span><small class="muted" data-s="acq"></small></div>
<canvas class="scp-ov" width="600" height="56" data-ov role="img" aria-label="Whole record, box on the part on screen"></canvas>
<canvas class="scp-plot" width="600" height="320" data-plot role="img" aria-label="Waveforms"></canvas>
<p class="hint" style="display:flex;gap:8px;align-items:center;flex-wrap:wrap;margin:6px 0 0"><button type="button" class="ghost small" data-cursors aria-pressed="false">Cursors</button><button type="button" class="ghost small" data-csv="frame">CSV frame</button><button type="button" class="ghost small" data-csv="record">CSV record</button><button type="button" class="ghost small" data-clean title="The plot only; F11 or Esc back">Clean view</button><span data-cur-read></span><span data-scope-note></span></p>
<table class="scp-meas"><thead><tr><th></th><th>f</th><th>Vpp</th><th>RMS</th><th>T</th><th>Avg</th><th>Min</th><th>Max</th><th>Duty</th></tr></thead><tbody data-meas></tbody></table>
</div><div class="card" data-an-card><h3>Analysis</h3>{analysis_ctl}
<p class="hint"><span data-an-info></span> <label class="dec-c" data-an-log hidden><input type="checkbox"> Log f</label></p>
<canvas class="scp-an" width="600" height="300" data-an-plot role="img" aria-label="FFT or Bode plot"></canvas>
</div></div>{controls}<div class="card"><h3>Protocol decoder</h3><div data-decoder></div></div>{calibration}</div>"#
    )
}

pub fn render(
    space: &str,
    machine: &Machine,
    may_operate: bool,
    logs: &[MeterLog],
    move_to: &[(String, String)],
) -> String {
    let (state, state_class) = machine_page::shown_state(machine);
    let id = escape(&machine.id);
    let details = machine.details.as_ref();
    let caps = details
        .and_then(|d| d.scpi_capabilities.clone())
        .unwrap_or_default();
    let model = caps
        .split(',')
        .find_map(|f| f.strip_prefix("MODEL="))
        .unwrap_or("ZOYI meter");
    let form = |action: &str, done: &str, inner: &str| {
        format!(
            r#"<form method="post" action="{id}/command" data-async data-done="{done}" data-meter-set><input type="hidden" name="action" value="meter-{action}">{inner}</form>"#
        )
    };
    let modes: String = [("SCOP", "Scope"), ("DMM", "DMM"), ("GEN", "Generator")]
        .iter()
        .map(|(word, label)| {
            form(
                "instrument_mode",
                "Mode sent; the meter restarts its USB link",
                &format!(
                    r#"<button class="ghost" name="text" value="{word}" data-mode="{word}" aria-pressed="false">{label}</button>"#
                ),
            )
        })
        .collect();
    let fns: String = FUNCTIONS
        .iter()
        .zip(CONF)
        .enumerate()
        .map(|(i, ((label, _), conf))| {
            form(
                "dmm_function",
                "Function sent",
                &format!(
                    r#"<button class="ghost" name="text" value="{conf}" data-fn="{i}" aria-pressed="false">{label}</button>"#
                ),
            )
        })
        .collect();
    let toggle = |key: &str, label: &str, live: &str| {
        form(
            key,
            &format!("{label} sent"),
            &format!(
                r#"<input type="hidden" name="text" value="1" data-flip="{live}"><button class="ghost" data-toggle="{live}" aria-pressed="false">{label}</button>"#
            ),
        )
    };
    let select = |key: &str, label: &str, options: &[(&str, &str)], live: &str| {
        let opts: String = options
            .iter()
            .map(|(v, l)| format!(r#"<option value="{v}">{l}</option>"#))
            .collect();
        form(
            key,
            &format!("{label} sent"),
            &format!(
                r#"<label class="mtr-field">{label}<select name="text" data-auto-submit data-live-select="{live}">{opts}</select></label>"#
            ),
        )
    };
    let number = |key: &str, label: &str, attrs: &str, live: &str| {
        form(
            key,
            &format!("{label} sent"),
            &format!(
                r#"<label class="mtr-field">{label}<span class="mtr-in"><input type="number" name="text" {attrs} data-live-input="{live}" required><button>Set</button></span></label>"#
            ),
        )
    };
    let dmm_controls = if may_operate {
        format!(
            r#"<h3>Function</h3><div class="mtr-fns" role="group" aria-label="Function">{fns}</div>
<div class="mtr-row">{auto}{range}</div>
<div class="mtr-row">{hold}{rel}{hz}</div>
<div class="mtr-row">{unit}{reset}</div>"#,
            auto = toggle("dmm_auto", "Auto", "auto"),
            range = form(
                "dmm_range",
                "Range sent",
                r#"<label class="mtr-field">Range<select name="text" data-auto-submit data-ranges></select></label>"#
            ),
            hold = toggle("dmm_hold", "Hold", "hold"),
            rel = toggle("dmm_relative", "Rel", "rel"),
            hz = form(
                "dmm_secondary",
                "Hz sent",
                r#"<input type="hidden" name="text" value="FREQ" data-hz><button class="ghost" data-toggle="hz" aria-pressed="false">Hz</button>"#
            ),
            unit = select(
                "dmm_temperature_unit",
                "Temperature",
                &[("C", "°C"), ("F", "°F")],
                "unit"
            ),
            reset = form(
                "dmm_statistics_reset",
                "Reset sent",
                r#"<button class="ghost">Reset stats</button>"#
            ),
        )
    } else {
        r#"<p class="hint">Setting this meter takes 'operate' on it.</p>"#.to_owned()
    };
    let gen_controls = if may_operate {
        format!(
            r#"{shape}{freq}{duty}<div data-dac>{prof}<div class="mtr-row">{low}{high}</div>{drive}</div><p class="hint" data-pin hidden>Logic level, about 3 V (fixed). The ZT702S generator plays a square only.</p>{startup}"#,
            shape = select(
                "generator_shape",
                "Shape",
                &[
                    ("SIN", "Sine"),
                    ("SQU", "Square"),
                    ("TRI", "Triangle"),
                    ("HALF", "Half sine"),
                    ("POS", "Positive sine"),
                    ("RAMP", "Ramp")
                ],
                "SOUR:FUNC?"
            ),
            freq = number(
                "generator_frequency",
                "Frequency (Hz)",
                r#"step="0.001" min="0.001" max="10000000" inputmode="decimal""#,
                "SOUR:FREQ?"
            ),
            duty = number(
                "generator_duty",
                "Duty (%)",
                r#"step="0.1" min="0.1" max="99.9" inputmode="decimal""#,
                "SOUR:PULS:DCYC?"
            ),
            prof = select(
                "generator_profile",
                "Level",
                &[
                    ("DED", "Dedicated"),
                    ("LOW", "Low"),
                    ("HIGH", "High"),
                    ("CUST", "Custom")
                ],
                "SOUR:LEV:PROF?"
            ),
            low = number(
                "generator_low",
                "Code low",
                r#"step="1" min="0" max="4095""#,
                "SOUR:LEV:LOW?"
            ),
            high = number(
                "generator_high",
                "Code high",
                r#"step="1" min="0" max="4095""#,
                "SOUR:LEV:HIGH?"
            ),
            drive = select(
                "generator_drive",
                "Square drive",
                &[("FACT", "Factory"), ("PWM", "PWM")],
                "SOUR:SQU:DRIV?"
            ),
            startup = select(
                "generator_startup",
                "At startup",
                &[("OFF", "Off"), ("REST", "Restore last")],
                "OUTP:STAR?"
            ),
        )
    } else {
        r#"<p class="hint">Setting this meter takes 'operate' on it.</p>"#.to_owned()
    };
    let output = if may_operate {
        format!(
            r#"<div class="mtr-row">{on}{off}</div>"#,
            on = form(
                "generator_output",
                "Output on sent",
                r#"<input type="hidden" name="text" value="1"><button data-out-on>Output on</button>"#
            )
            .replace(
                "data-meter-set>",
                r#"data-meter-set data-confirm="Switch the generator output on? It puts the signal on whatever is connected to the generator output." data-confirm-ok="Output on" data-confirm-danger>"#
            ),
            off = form(
                "generator_output",
                "Output off sent",
                r#"<input type="hidden" name="text" value="0"><button class="ghost">Output off</button>"#
            ),
        )
    } else {
        String::new()
    };
    let modes = if may_operate {
        format!(r#"<div class="mtr-modes" role="group" aria-label="Mode">{modes}</div>"#)
    } else {
        String::new()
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
{STYLE}{MACHINE_STYLE}
.mtr {{ display: grid; gap: 16px; grid-template-columns: minmax(0, 1fr) 320px; align-items: start; }}
.mtr > div > .card, .mtr > .card {{ margin: 0 0 16px; }}
.mtr > * {{ min-width: 0; }}
.mtr-fns form {{ min-width: 0; }}
@media (max-width: 899px) {{ .mtr {{ grid-template-columns: minmax(0, 1fr); }} }}
.mtr h3 {{ margin: 0 0 8px; }}
.mtr-modes {{ display: flex; gap: 6px; margin: 0 0 16px; flex-wrap: wrap; }}
.mtr-read {{ display: flex; align-items: baseline; gap: 8px; }}
.mtr-read b {{ font-size: 3.2rem; font-variant-numeric: tabular-nums; line-height: 1; }}
.mtr-read span {{ font-size: 1.4rem; color: var(--muted); }}
.mtr-flags {{ display: flex; gap: 6px; flex-wrap: wrap; margin: 8px 0; min-height: 1.5em; }}
.mtr-flags b {{ font-size: 12px; padding: 2px 8px; border: 1px solid var(--line); border-radius: 4px; }}
.mtr dl {{ display: grid; grid-template-columns: auto 1fr; gap: 6px 16px; margin: 12px 0 0; }}
.mtr dt {{ color: var(--muted); }}
.mtr dd {{ margin: 0; font-variant-numeric: tabular-nums; }}
.mtr-fns {{ display: grid; grid-template-columns: repeat(auto-fill, minmax(72px, 1fr)); gap: 6px; margin-bottom: 12px; }}
.mtr-fns button, .mtr-modes button {{ width: 100%; }}
.mtr button[aria-pressed="true"] {{ background: var(--accent, #93A682); color: #fff; border-color: transparent; }}
.mtr-row {{ display: flex; gap: 8px; align-items: end; flex-wrap: wrap; margin: 8px 0; }}
.mtr-row > form {{ flex: 1 1 0; min-width: 0; }}
.mtr-row > form > button {{ width: 100%; min-height: 40px; }}
.mtr-field {{ display: grid; gap: 4px; color: var(--muted); font-size: 13px; font-weight: 600; margin: 8px 0; }}
.mtr-in {{ display: flex; gap: 8px; }}
.mtr-in input {{ flex: 1; min-width: 0; }}
.mtr svg {{ width: 100%; height: auto; display: block; }}
.mtr-logs {{ list-style: none; padding: 0; margin: 0; display: grid; gap: 6px; }}
.mtr-logs li {{ display: flex; gap: 12px; flex-wrap: wrap; }}
.mtr-logs li span:first-child {{ flex: 1; }}
.title {{ flex-wrap: wrap; }}
.scp-plot {{ display: block; width: 100%; height: auto; aspect-ratio: 600 / 320; background: #0b0f0a; border-radius: 4px; touch-action: none; }}
.scp-ov {{ display: block; width: 100%; height: auto; aspect-ratio: 600 / 56; background: #0d1526; border-radius: 4px; margin-bottom: 4px; }}
.scp-meas {{ width: 100%; margin-top: 8px; border-collapse: collapse; font-variant-numeric: tabular-nums; font-size: 13px; display: block; overflow-x: auto; }}
.scp-meas th, .scp-meas td {{ padding: 2px 6px; text-align: right; white-space: nowrap; }}
.scp-meas tbody th {{ text-align: left; }}
.c1t {{ color: #b88f00; }} .c2t {{ color: #0e93a8; }}
.scp-bar {{ display: flex; gap: 6px; flex-wrap: wrap; align-items: center; margin: 0 0 8px; }}
.scp-bar .grow {{ flex: 1; }}
.dec [hidden] {{ display: none; }}
.dec {{ display: flex; gap: 12px; flex-wrap: wrap; }}
.dec-side {{ flex: 0 1 380px; min-width: 0; display: grid; gap: 6px; align-content: start; }}
.dec-main {{ flex: 1 1 360px; min-width: 0; display: grid; gap: 6px; align-content: start; }}
.dec-f {{ display: grid; grid-template-columns: 9em 1fr; gap: 8px; align-items: center; font-size: 13px; }}
.dec-f > span {{ color: var(--muted); text-align: right; }}
.dec-f input, .dec-f select {{ min-width: 0; }}
.dec-c {{ display: inline-flex; gap: 4px; align-items: center; font-size: 13px; }}
.dec-line {{ display: flex; gap: 6px; align-items: center; flex-wrap: wrap; font-size: 13px; }}
.dec-line [data-name] {{ width: 3.5em; color: var(--muted); font-weight: 600; }}
.dec-line [data-thr] {{ width: 6em; }}
.dec-cap, .dec-find {{ display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }}
.dec-find input[type=search] {{ flex: 1; min-width: 8em; }}
.dec-notes {{ color: var(--st-warn); white-space: pre-line; margin: 0; }}
.dec-table {{ max-height: 420px; overflow: auto; }}
.dec-table table {{ width: 100%; border-collapse: collapse; font: 12px ui-monospace, monospace; }}
.dec-table th, .dec-table td {{ padding: 1px 6px; text-align: left; white-space: nowrap; }}
.dec-table td:nth-child(-n+3) {{ text-align: right; }}
.dec-table thead th {{ position: sticky; top: 0; background: var(--card, Canvas); }}
.dec-err td {{ color: var(--st-bad); }} .dec-warn td {{ color: var(--st-warn); }}
.cw {{ width: min(900px, calc(100vw - 32px)); max-height: calc(100vh - 32px); }}
.cw fieldset {{ border: 1px solid var(--line); border-radius: 4px; margin: 8px 0; }}
.cw-f {{ display: grid; grid-template-columns: 11em 1fr; gap: 6px 8px; align-items: center; margin-top: 6px; }}
.cw-b {{ display: flex; gap: 8px; justify-content: flex-end; margin-top: 12px; }}
.cw-b .grow {{ flex: 1; }}
.cw-run {{ display: grid; grid-template-columns: minmax(0, 240px) minmax(0, 1fr); gap: 16px; }}
@media (max-width: 640px) {{ .cw-run {{ grid-template-columns: minmax(0, 1fr); }} .cw-f {{ grid-template-columns: minmax(0, 1fr); }} }}
.cw-run ol {{ margin: 0; padding-left: 1.4em; }}
.cw-run li.on {{ font-weight: 700; }}
.cw-run img {{ max-width: 100%; image-rendering: pixelated; }}
.cw-table {{ max-height: 300px; overflow: auto; }}
.cw table {{ border-collapse: collapse; font-variant-numeric: tabular-nums; font-size: 13px; }}
.cw td, .cw th {{ padding: 2px 8px; text-align: right; }}
.scp-an {{ display: block; width: 100%; height: auto; aspect-ratio: 600 / 300; border-radius: 4px; }}
.scp-setup {{ display: grid; grid-template-columns: repeat(auto-fill, minmax(130px, 1fr)); gap: 0 8px; }}
.scp-clean header.top, .scp-clean aside.side, .scp-clean nav.bottom, .scp-clean main > :not(#now), .scp-clean #now > :not([data-view="SCOP"]), .scp-clean [data-view="SCOP"] .mtr > :not(:first-child), .scp-clean [data-view="SCOP"] .mtr > :first-child > :not(:first-child), .scp-clean .scp-bar, .scp-clean .scp-plot ~ * {{ display: none !important; }}
.scp-clean .mtr {{ grid-template-columns: minmax(0, 1fr); }}
.mtr [data-out-on] {{ background: var(--st-wait); border-color: var(--st-wait); color: #fff; }}
</style>
</head>
<body>
{header}
<main id="main" tabindex="-1" class="wide" data-id="{id}" data-caps="{caps}">
  <p class="crumbs"><a href="../machines">Machines</a> › {name}</p>
  <div class="title">
    <h2>{name}</h2>
    <span class="state {state_class}" data-live="state">{state}</span>
  </div>
  <p class="subtitle">ZOYI {model} · {link}</p>
  <nav class="tabs" role="tablist">
    <a href="#now" role="tab">Now</a>
    <a href="#settings" role="tab">Machine</a>
  </nav>
  <section class="tab" id="now" role="tabpanel">
  {modes}
  <div data-view="DMM" hidden>
  <div class="mtr">
    <div>
    <div class="card">
      <h3 data-m="function">–</h3>
      <div class="mtr-read"><b data-m="value">-----</b><span data-m="unit"></span></div>
      <div class="mtr-flags" data-m="flags"></div>
      <p class="hint" data-m="second"></p>
      <dl><dt>n</dt><dd data-m="n">–</dd><dt>min</dt><dd data-m="min">–</dd><dt>max</dt><dd data-m="max">–</dd><dt>avg</dt><dd data-m="avg">–</dd></dl>
    </div>
    <div class="card">
      <div class="card-head"><div><h3>Trend</h3><p class="card-sub" data-m="trend-at">The last 600 readings since this page opened</p></div></div>
      <svg data-trend viewBox="0 0 640 200" role="img" aria-label="Trend of the reading"></svg>
    </div>
    {logs}
    </div>
    <div class="card">{dmm_controls}</div>
  </div>
  </div>
  <div data-view="GEN" hidden>
  <div class="mtr">
    <div class="card">
      <h3>Generator</h3>
      {output}
      <dl><dt>Output</dt><dd data-g="OUTP?">–</dd><dt>Shape</dt><dd data-g="SOUR:FUNC?">–</dd><dt>Frequency</dt><dd data-g="SOUR:FREQ?">–</dd><dt>Duty</dt><dd data-g="SOUR:PULS:DCYC?">–</dd><dt data-dac>Level</dt><dd data-dac data-g="SOUR:LEV:PROF?">–</dd><dt data-dac>Path</dt><dd data-dac data-g="SOUR:LEV:PATH?">–</dd><dt>At startup</dt><dd data-g="OUTP:STAR?">–</dd></dl>
    </div>
    <div class="card">{gen_controls}</div>
  </div>
  </div>
  <div data-view="SCOP" hidden>{scope}</div>
  <div data-view="" hidden><div class="card"><p data-m="problem">Waiting for the meter…</p></div></div>
  </section>
  <section class="tab" id="settings" role="tabpanel" hidden>
{settings}
  </section>
</main>
<script>
{MEASURE}{DECODE}{CALWIZARD}{SCRIPT}</script>
</body>
</html>
"##,
        name = escape(&machine.name),
        header = crate::header(space, "../", "machines"),
        state = escape(&state),
        state_class = escape(&state_class),
        link = escape(machine_page::link_label(machine)),
        model = escape(model),
        caps = escape(&caps),
        logs = logs_card(&id, logs, may_operate),
        scope = scope_view(&id, may_operate),
        settings = machine_page::settings(machine, move_to, false),
    )
}

/// The page's script: the meter's answers from the machines' stream, read as zoyi_gui reads them
/// (`dmmpanel.cpp:344-492`, `genpanel.cpp:162-177`, `:202-275`), and the trend of what it saw.
/// zoyi_gui's measurement engine (`measure.cpp`), ported to the page.
const MEASURE: &str = include_str!("measure.js");
/// zoyi_gui's protocol decoders (`core/decode*.cpp`) and its decoder panel (`ui/decoderpanel.cpp`),
/// ported to the page (part 16 step 8).
const DECODE: &str = concat!(
    include_str!("decode/decode.js"),
    include_str!("decode/decode_uart.js"),
    include_str!("decode/decode_i2c.js"),
    include_str!("decode/decode_spi.js"),
    include_str!("decode/decode_can.js"),
    include_str!("decode/decode_lin.js"),
    include_str!("decode/decode_dmx.js"),
    include_str!("decode/decode_modbus.js"),
    include_str!("decode/decode_onewire.js"),
    include_str!("decode/decode_mdio.js"),
    include_str!("decode/decode_ws2812.js"),
    include_str!("decode/decode_ir.js"),
    include_str!("decode/panel.js"),
);

/// zoyi_gui's scope calibration guide (`ui/calwizard.cpp`), ported to the page (part 16 step 10).
const CALWIZARD: &str = include_str!("calwizard.js");

const SCRIPT: &str = r##"(() => {
  const main = document.querySelector("main"), ID = main.dataset.id;
  const TABS = ["now", "settings"];
  function show() {
    const id = TABS.includes(location.hash.slice(1)) ? location.hash.slice(1) : "now";
    for (const tab of document.querySelectorAll(".tab")) tab.hidden = tab.id !== id;
    for (const a of document.querySelectorAll(".tabs a")) a.setAttribute("aria-selected", a.hash === "#" + id);
  }
  for (const a of document.querySelectorAll(".tabs a")) a.addEventListener("click", (event) => {
    event.preventDefault(); history.replaceState(null, "", a.hash); show();
  });
  addEventListener("hashchange", show);
  show();
  // dmmpanel.cpp:31-37, :42-43.
  const FNS = [["V DC", "V"], ["V AC", "V"], ["Ohm", "Ohm"], ["Cont", "Ohm"], ["Diode", "V"], ["Cap", "F"], ["A DC", "A"], ["A AC", "A"], ["mV DC", "V"], ["mV AC", "V"], ["mA DC", "A"], ["mA AC", "A"], ["Temp", "C"]];
  const HEALTH = ["OK", "NO DATA", "BUSY", "BAD ARG", "UNSUPPORTED", "BAD PACKET", "OVERLOAD", "STALE", "IO ERROR"];
  const SHAPES = { SIN: "Sine", SQU: "Square", TRI: "Triangle", HALF: "Half sine", POS: "Positive sine", RAMP: "Ramp" };
  const PROFS = { DED: "Dedicated", LOW: "Low", HIGH: "High", CUST: "Custom" };
  // siText (dmmpanel.cpp:46-67): mantissa 1..999, 5 significant digits.
  function si(v) {
    const ps = [[1e9, "G"], [1e6, "M"], [1e3, "k"], [1, ""], [1e-3, "m"], [1e-6, "u"], [1e-9, "n"], [1e-12, "p"]];
    const a = Math.abs(v); let use = ps[3];
    if (a > 0) { use = ps.find((p) => a >= p[0] * 0.9999) || ps[7]; if (a < 1e-12) use = ps[7]; }
    const m = v / use[0], am = Math.abs(m);
    return [m.toFixed(am >= 100 ? 2 : am >= 10 ? 3 : 4), use[1]];
  }
  const set = (key, text) => { for (const el of document.querySelectorAll(`[data-m="${key}"]`)) el.textContent = text; };
  const caps = Object.fromEntries((main.dataset.caps || "").split(",").map((f) => f.split("=")));
  const pin = caps.GEN === "PIN";
  // setGenerator (genpanel.cpp:162-177).
  for (const el of document.querySelectorAll("[data-dac]")) el.hidden = pin;
  for (const el of document.querySelectorAll("[data-pin]")) el.hidden = !pin;
  for (const o of document.querySelectorAll('select[data-live-select="SOUR:FUNC?"] option')) if (pin && o.value !== "SQU") { o.disabled = true; o.title = "The ZT702S generator plays a square only"; }
  const freq = document.querySelector('[data-live-input="SOUR:FREQ?"]');
  if (freq && pin) { freq.min = "0.1"; freq.max = "5000000"; }
  // A chosen option goes at once, as zoyi_gui's combo boxes (`activated`).
  for (const s of document.querySelectorAll("select[data-auto-submit]")) s.addEventListener("change", () => s.form.requestSubmit());
  // A toggle sends the other state (zoyi_gui's checkable buttons).
  for (const b of document.querySelectorAll("[data-toggle]")) b.addEventListener("click", () => {
    const on = b.getAttribute("aria-pressed") !== "true";
    const flip = b.form.querySelector("[data-flip]"); if (flip) flip.value = on ? "1" : "0";
    const hz = b.form.querySelector("[data-hz]"); if (hz) hz.value = on ? "FREQ" : "NONE";
  });
  let fn = -1, unit = "", lastSeq = null, ranges = "";
  const trend = []; // DmmTrend: 600 points
  const svg = document.querySelector("[data-trend]");
  function draw() {
    if (!svg) return;
    const W = 640, H = 200, L = 64, T = 8, B = 8;
    const fin = trend.filter(Number.isFinite);
    if (!fin.length) { svg.innerHTML = `<text x="${W / 2}" y="${H / 2}" text-anchor="middle" font-size="13" fill="currentColor" opacity=".6">Waiting for readings…</text>`; return; }
    let lo = Math.min(...fin), hi = Math.max(...fin);
    if (hi - lo < 1e-12) { hi += 0.5 * Math.max(Math.abs(hi), 1e-6); lo -= 0.5 * Math.max(Math.abs(lo), 1e-6); }
    const pad = (hi - lo) * 0.08; lo -= pad; hi += pad;
    const n = trend.length, x = (i) => W - 1 - (n - 1 - i) * (W - 1 - L) / 599, y = (v) => T + (hi - v) / (hi - lo) * (H - T - B);
    let g = "", d = "", pen = false;
    for (let q = 1; q < 4; q++) g += `<line x1="${L}" x2="${W}" y1="${T + (H - T - B) * q / 4}" y2="${T + (H - T - B) * q / 4}" stroke="currentColor" opacity=".15"/>`;
    trend.forEach((v, i) => { if (!Number.isFinite(v)) { pen = false; return; } d += `${pen ? "L" : "M"}${x(i).toFixed(1)},${y(v).toFixed(1)}`; pen = true; });
    const [ht, hp] = si(hi), [lt, lp] = si(lo);
    g += `<text x="4" y="${T + 10}" font-size="11" fill="currentColor" opacity=".7">${ht} ${hp}${unit}</text><text x="4" y="${H - B}" font-size="11" fill="currentColor" opacity=".7">${lt} ${lp}${unit}</text>`;
    g += `<path d="${d}" fill="none" stroke="var(--accent, #93A682)" stroke-width="2"/>`;
    svg.innerHTML = g;
  }
  function unitFor(f, tunit) { if (f === 12) return tunit === "F" ? "deg F" : "deg C"; return FNS[f] ? FNS[f][1] : ""; }
  // applyResult (dmmpanel.cpp:344-446).
  function result(text, tunit) {
    const p = text.split(",");
    if (p.length < 10) return;
    const f = parseInt(p[0], 10);
    if (Number.isNaN(f)) return;
    if (f !== fn) { fn = f; trend.length = 0; ranges = ""; }
    unit = unitFor(f, tunit);
    for (const b of document.querySelectorAll("[data-fn]")) b.setAttribute("aria-pressed", +b.dataset.fn === f);
    set("function", FNS[f] ? FNS[f][0].toUpperCase() : "UNKNOWN FUNCTION");
    const v = parseFloat(p[1]), health = parseInt(p[2], 10);
    let logged = NaN;
    if (health === 6) { set("value", "OL"); set("unit", unit); }
    else if (Number.isFinite(v)) {
      if (f === 12) { set("value", v.toFixed(1)); set("unit", unit); }
      else { const [t, pre] = si(v); set("value", t); set("unit", pre + unit); }
      logged = v;
    } else { set("value", "-----"); set("unit", unit); }
    const v2 = parseFloat(p[3]);
    if (Number.isFinite(v2) && parseInt(p[4], 10) === 5) { const [t, pre] = si(v2); set("second", `${t} ${pre}Hz`); } else set("second", "");
    const autoR = parseInt(p[6], 10), hold = parseInt(p[7], 10) !== 0, rel = parseInt(p[8], 10) !== 0, hz = parseInt(p[4], 10) === 5;
    for (const [k, on] of [["auto", autoR === 1], ["hold", hold], ["rel", rel], ["hz", hz]]) for (const b of document.querySelectorAll(`[data-toggle="${k}"]`)) b.setAttribute("aria-pressed", on);
    const flags = [];
    if (autoR === 1) flags.push("AUTO"); else if (autoR === 0) flags.push("MANUAL");
    if (hold) flags.push("HOLD");
    if (rel) flags.push("REL");
    if (health !== 0 && health !== 6 && health >= 0 && health < 9) flags.push(HEALTH[health]);
    const fl = document.querySelector('[data-m="flags"]'); fl.innerHTML = ""; for (const t of flags) { const b = document.createElement("b"); b.textContent = t; fl.append(b); }
    const r = document.querySelector("[data-ranges]"), rIdx = parseInt(p[5], 10);
    if (r && rIdx >= 1 && rIdx <= r.options.length && document.activeElement !== r) r.selectedIndex = rIdx - 1;
    if (p[9] !== lastSeq) { lastSeq = p[9]; trend.push(logged); if (trend.length > 600) trend.splice(0, trend.length - 600); draw(); }
  }
  // applyRanges (dmmpanel.cpp:471-492).
  function rangeList(text) {
    if (text === ranges) return; ranges = text;
    const r = document.querySelector("[data-ranges]"); if (!r) return;
    r.innerHTML = "";
    text.split(",").slice(1).forEach((s, i) => {
      const v = parseFloat(s); if (Number.isNaN(v)) return;
      let [t, pre] = si(v); if (t.includes(".")) t = t.replace(/0+$/, "").replace(/\.$/, "");
      const o = document.createElement("option"); o.value = i + 1; o.textContent = `${t} ${pre}${unit}`; r.append(o);
    });
    r.disabled = !r.options.length;
  }
  // applyStats (dmmpanel.cpp:448-468).
  function stats(text) {
    const p = text.split(","); if (p.length < 4) return;
    const val = (s) => { const v = parseFloat(s); if (!Number.isFinite(v)) return "--"; if (fn === 12) return `${v.toFixed(1)} ${unit}`; const [t, pre] = si(v); return `${t} ${pre}${unit}`; };
    set("n", p[0]); set("min", val(p[1])); set("max", val(p[2])); set("avg", val(p[3]));
  }
  // GenPanel::onReply (genpanel.cpp:202-275).
  function generator(g) {
    const up = (k) => (g[k] ?? "").trim().toUpperCase();
    const gs = (k, t) => { for (const el of document.querySelectorAll(`[data-g="${k}"]`)) el.textContent = t; };
    const out = up("OUTP?").startsWith("1");
    gs("OUTP?", "OUTP?" in g ? (out ? "on" : "off") : "–");
    gs("SOUR:FUNC?", SHAPES[up("SOUR:FUNC?")] ?? (up("SOUR:FUNC?") || "–"));
    const fq = parseFloat(up("SOUR:FREQ?")); gs("SOUR:FREQ?", Number.isFinite(fq) ? `${fq.toFixed(3)} Hz` : "–");
    const dt = parseFloat(up("SOUR:PULS:DCYC?")); gs("SOUR:PULS:DCYC?", Number.isFinite(dt) ? `${dt.toFixed(1)} %` : "–");
    const pf = Object.keys(PROFS).find((k) => up("SOUR:LEV:PROF?").startsWith(k)); gs("SOUR:LEV:PROF?", pf ? PROFS[pf] : "–");
    gs("SOUR:LEV:PATH?", up("SOUR:LEV:PATH?") || "--");
    gs("OUTP:STAR?", up("OUTP:STAR?").startsWith("REST") ? "Restore last" : "OUTP:STAR?" in g ? "Off" : "–");
    const pick = (k, v) => { const s = document.querySelector(`select[data-live-select="${k}"]`); if (s && v != null && document.activeElement !== s) s.value = v; };
    if (up("SOUR:FUNC?") in SHAPES) pick("SOUR:FUNC?", up("SOUR:FUNC?"));
    if (pf) pick("SOUR:LEV:PROF?", pf);
    if ("SOUR:SQU:DRIV?" in g) pick("SOUR:SQU:DRIV?", up("SOUR:SQU:DRIV?").startsWith("PWM") ? "PWM" : "FACT");
    if ("OUTP:STAR?" in g) pick("OUTP:STAR?", up("OUTP:STAR?").startsWith("REST") ? "REST" : "OFF");
    for (const k of ["SOUR:FREQ?", "SOUR:PULS:DCYC?", "SOUR:LEV:LOW?", "SOUR:LEV:HIGH?"]) {
      const i = document.querySelector(`input[data-live-input="${k}"]`), v = parseFloat(up(k));
      if (i && Number.isFinite(v) && document.activeElement !== i) i.value = k === "SOUR:FREQ?" ? v.toFixed(3) : k === "SOUR:PULS:DCYC?" ? v.toFixed(1) : String(v);
    }
  }
  function view(mode) {
    // The page zoyi_gui shows for SYST:MODE? (mainwindow.cpp:1535-1541).
    const t = (mode || "").trim().toUpperCase();
    const page = !mode ? "" : t.startsWith("DMM") ? "DMM" : t.startsWith("GEN") ? "GEN" : "SCOP";
    for (const el of document.querySelectorAll("[data-view]")) el.hidden = el.dataset.view !== page;
    for (const b of document.querySelectorAll("[data-mode]")) b.setAttribute("aria-pressed", b.dataset.mode === page);
    watch(page === "SCOP");
  }
  // Step 7, the scope (framepump.cpp, controldock.cpp, mainwindow.cpp:1462-1475).
  const plot = document.querySelector("[data-plot]"), sform = document.querySelector("[data-scope-form]");
  const one = caps.CHAN === "1";
  // applyBoard (mainwindow.cpp:1417-1429): CH2, Bode and the other shapes greyed out with the reason.
  const ONE = "The ZT702S has one input";
  for (const el of document.querySelectorAll("[data-ch2]")) { el.title = one ? ONE : ""; el.style.opacity = one ? ".5" : ""; for (const c of el.querySelectorAll("button, select, input")) c.disabled = one; }
  for (const el of document.querySelectorAll("[data-one]")) el.hidden = !one;
  for (const b of document.querySelectorAll('[data-v="CHAN2"]')) { b.disabled = one; b.title = one ? ONE : ""; }
  const send = (key, value) => {
    if (!sform) return;
    sform.elements.action.value = "meter-" + key;
    sform.elements.text.value = typeof value === "object" ? JSON.stringify(value) : String(value);
    sform.requestSubmit();
  };
  const ctl = (el) => el.dataset.sc ? ["scope_channel", { channel: +el.dataset.sc, setting: el.dataset.set }]
    : el.dataset.tr ? ["scope_trigger", { setting: el.dataset.tr }] : [el.dataset.k, null];
  function go(el, v) {
    const [key, obj] = ctl(el);
    if (obj) { obj.value = v; send(key, obj); } else send(key, v);
  }
  for (const el of document.querySelectorAll("[data-sc], [data-tr], [data-k]")) {
    if (el.tagName === "SELECT") el.addEventListener("change", () => {
      const n = parseFloat(el.value);
      go(el, el.dataset.set === "SCAL" || el.dataset.set === "PROB" || el.dataset.k ? n : el.value);
    });
    else if (el.tagName === "BUTTON") el.addEventListener("click", () => {
      if (el.dataset.k === "scope_center") { shift = 0; holdC = null; } // `center`, framepump.cpp:1815
      if (el.dataset.v) return go(el, el.dataset.v);
      if (el.hasAttribute("aria-pressed")) return go(el, el.getAttribute("aria-pressed") !== "true");
      if (el.dataset.k === "scope_run") return send("scope_run", el.dataset.on === "1" ? "0" : "1");
      send(el.dataset.k, "");
    });
  }
  // A typed value goes with its Set button or Enter; position is in divisions, sent in volts.
  for (const i of document.querySelectorAll("input[data-sc], input[data-tr], input[data-k]")) {
    const fire = () => {
      let v = parseFloat(i.value); if (!Number.isFinite(v)) return;
      if (i.dataset.set === "OFFS") v = Math.max(-4, Math.min(4, v)) * (vdiv[+i.dataset.sc] || 0);
      go(i, v);
    };
    i.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); fire(); } });
    i.parentElement.querySelector("[data-go]")?.addEventListener("click", fire);
  }
  // controldock.cpp:25 `kMv`, times the probe; the 1-2-5 timebase ladder 10 ns..20 s.
  const KMV = [20, 40, 50, 100, 200, 500, 1000, 2000, 2500, 5000, 10000];
  const LADDER = []; for (let e = -8; e <= 1; e++) for (const m of [1, 2, 5]) LADDER.push(+(m * 10 ** e).toPrecision(1)); LADDER.push(20);
  const unitText = (v, u) => { const [t, p] = si(v); return `${t.replace(/\.?0+$/, "")} ${p}${u}`; };
  const tb = document.querySelector('select[data-k="scope_timebase"]');
  if (tb) tb.innerHTML = LADDER.map((s) => `<option value="${s}">${unitText(s, "s")}</option>`).join("");
  const vdiv = { 1: 0, 2: 0 };
  const nearest = (sel, v) => { let best = null, d = Infinity; for (const o of sel.options) { const x = Math.abs(Math.log(parseFloat(o.value) / v)); if (x < d) { d = x; best = o.value; } } return best; };
  let lastSt = {};
  const stUp = (k) => (lastSt[k] ?? "").trim().toUpperCase();
  // Step 7e: the meter's swapped channels (applySwap, mainwindow.cpp:1406-1422; channelNumber,
  // theme.cpp:542-545) and its sample reduction, 0 Peak, 1 HD mean, 2 Auto (waveview.cpp:354-369).
  let swapped = false, meterReduce = -1;
  const chNum = (c) => (swapped ? 3 - c : c), chCol = (c) => (chNum(c) === 1 ? "#facc15" : "#22d3ee");
  function scopeState(st) {
    lastSt = st;
    const up = (k) => (st[k] ?? "").trim().toUpperCase(), num = (k) => parseFloat(up(k));
    const sw = up("DISP:SWAP?"), swOn = caps.CHAN !== "1" && (sw.startsWith("1") || sw.startsWith("TRUE"));
    if ((sw.startsWith("1") || sw.startsWith("TRUE") || sw.startsWith("0") || sw.startsWith("FALSE")) && swOn !== swapped) {
      swapped = swOn;
      for (const el of document.querySelectorAll("[data-chname]")) { const c = +el.dataset.chname; el.textContent = `CH${chNum(c)}`; if (el.tagName === "H3") el.className = `c${chNum(c)}t`; }
      paintMeas(); draw2(last);
    }
    const rd = parseInt(up("DISP:CONT? REDUCTION").split(",")[0], 10);
    if (rd >= 0 && rd <= 2) meterReduce = rd;
    const press = (sel, on) => { for (const b of document.querySelectorAll(sel)) b.setAttribute("aria-pressed", on); };
    const idle = (el) => document.activeElement !== el;
    for (const c of [1, 2]) {
      const p = `CHAN${c}:`, probe = num(p + "PROB?") || 1, sc = num(p + "SCAL?");
      vdiv[c] = Number.isFinite(sc) ? sc : 0;
      press(`button[data-sc="${c}"][data-set="DISP"]`, up(p + "DISP?").startsWith("1"));
      for (const cp of ["AC", "DC"]) press(`[data-sc="${c}"][data-set="COUP"][data-v="${cp}"]`, up(p + "COUP?") === cp);
      const ps = document.querySelector(`select[data-sc="${c}"][data-set="PROB"]`); if (ps && idle(ps) && Number.isFinite(probe)) ps.value = String(probe);
      const vs = document.querySelector(`select[data-sc="${c}"][data-set="SCAL"]`);
      if (vs) {
        if (vs.dataset.probe !== String(probe)) { vs.dataset.probe = probe; vs.innerHTML = KMV.map((m) => { const v = +(m / 1000 * probe).toPrecision(6); return `<option value="${v}">${unitText(v, "V")}</option>`; }).join(""); }
        if (idle(vs) && sc > 0) vs.value = nearest(vs, sc);
      }
      const os = document.querySelector(`input[data-sc="${c}"][data-set="OFFS"]`), of = num(p + "OFFS?");
      if (os && idle(os) && Number.isFinite(of) && sc > 0) os.value = (of / sc).toFixed(2);
    }
    for (const v of ["CHAN1", "CHAN2"]) press(`[data-tr="EDGE:SOUR"][data-v="${v}"]`, up("TRIG:EDGE:SOUR?") === v);
    for (const v of ["POS", "NEG"]) press(`[data-tr="EDGE:SLOP"][data-v="${v}"]`, up("TRIG:EDGE:SLOP?").startsWith(v));
    press('button[data-tr="EDGE:NREJ"]', up("TRIG:EDGE:NREJ?").startsWith("1"));
    for (const k of ["MODE", "SWE"]) { const s = document.querySelector(`select[data-tr="${k}"]`); const v = up(`TRIG:${k}?`); if (s && idle(s) && v) for (const o of s.options) if (v.startsWith(o.value)) s.value = o.value; }
    const lv = document.querySelector('input[data-tr="EDGE:LEV"]'), l = num("TRIG:EDGE:LEV?"); if (lv && idle(lv) && Number.isFinite(l)) lv.value = +l.toPrecision(6);
    if (dec) dec.depth(parseInt(up("ACQ:MDEP?"), 10) || 0, up("CHAN1:DISP?").startsWith("1"), up("CHAN2:DISP?").startsWith("1"));
    const ts = num("TIM:SCAL?"); if (ts > 0) tscal = ts; if (tb && idle(tb) && ts > 0) tb.value = nearest(tb, ts);
    trigSrc = up("TRIG:EDGE:SOUR?") === "CHAN2" ? 2 : 1; trigLev = l;
    const tp = document.querySelector('input[data-k="scope_position"]'), pos = num("TRIG:POS?"); if (tp && idle(tp) && Number.isFinite(pos)) tp.value = pos.toFixed(1); if (Number.isFinite(pos)) tpos = pos;
    // TRIG:STAT? -> the chip (mainwindow.cpp:1462-1475); 
    const stat = up("TRIG:STAT?"), stopped = stat.startsWith("STOP") || !stat;
    if (stopped && roll) { roll = null; if (rollRaf) cancelAnimationFrame(rollRaf); rollRaf = 0; }
    if (wasStopped && !stopped) { shift = 0; holdC = null; } // RUN starts on the device screen (framepump.cpp:1610-1637)
    wasStopped = stopped;
    // zoyi_gui's chip states ok / wait / stop as the house chip's wait (green) / warn / idle.
    const [word, cls] = !stopped && roll ? ["ROLL", "wait"] : stat.startsWith("TD") ? ["TRIGGERED", "wait"] : stat.startsWith("WAIT") ? ["WAITING", "warn"] : stat.startsWith("AUTO") ? ["AUTO", "warn"] : stat.startsWith("RUN") ? ["RUNNING", "wait"] : stat ? ["STOP", "idle"] : ["–", "idle"];
    const chip = document.querySelector('[data-s="stat"]'); if (chip) { chip.textContent = word; chip.className = "st " + cls; }
    const run = document.querySelector("[data-run]"); if (run) { run.dataset.on = stopped ? "0" : "1"; run.textContent = stopped ? "Run" : "Stop"; }
    const sr = num("ACQ:SRAT?"), md = up("ACQ:MDEP?");
    const acq = document.querySelector('[data-s="acq"]'); if (acq) acq.textContent = [Number.isFinite(sr) ? unitText(sr, "Sa/s") : "", md ? `${md} pts` : ""].filter(Boolean).join(" · ");
  }
  // MeasBar (measbar.cpp:250-277): per channel the firmware's WAV:MEAS? while its frame was thinned,
  // else zoyi_gui's own engine over the screen's codes (measure.js); at most every 250 ms.
  const COLS = [0, 1, 2, 3, 4, 5, 6, 8];
  const res = { 1: null, 2: null }, fw = { 1: null, 2: null }, thin = { 1: false, 2: false };
  let measAt = -Infinity, tpos = NaN;
  function scopeMeas(m) {
    for (const c of [1, 2]) if (m[`CHAN${c}`]) { fw[c] = MEAS.firmware(m[`CHAN${c}`]); if (thin[c]) res[c] = fw[c]; }
    paintMeas();
  }
  // screenCodes (measbar.cpp:19-55): the screen's span of the window as signed codes.
  function screenCodes(ch) {
    if (ch.n < 2 || !(ch.yinc > 0) || !(ch.xinc > 0) || !(tscal > 0)) return null;
    const t0 = -(Math.max(0, Math.min(100, tpos)) / 100) * 10 * tscal, t1 = t0 + 10 * tscal;
    const i0 = Math.max(0, Math.ceil((t0 - ch.xorig) / ch.xinc - 1e-6)), i1 = Math.min(ch.n - 1, Math.floor((t1 - ch.xorig) / ch.xinc + 1e-6));
    const want = Math.round(10 * tscal / ch.xinc) + 1;
    if (i1 - i0 + 1 < Math.trunc(want * 9 / 10)) return null;
    // round(v / yinc + yorg + yref - 128) with v = (byte - yorg - yref) * yinc: byte - 128.
    const out = new Int8Array(i1 - i0 + 1);
    for (let i = i0; i <= i1; ++i) out[i - i0] = ch.d[i] - 128;
    return out;
  }
  function measure(chans) {
    const now = performance.now();
    if (now - measAt < 250 || !Number.isFinite(tpos)) return;
    measAt = now;
    for (const c of [1, 2]) {
      const ch = chans.find((x) => x.c === c);
      if (!ch) { res[c] = null; continue; }
      // As the agent's `thinned` (a peak frame, or POIN points): the meter measures it.
      thin[c] = ch.type === 1 || ch.n >= 4000;
      if (thin[c]) { res[c] = fw[c]; continue; }
      const codes = screenCodes(ch);
      res[c] = codes ? MEAS.screenBasis(codes, codes.length, 1 / ch.xinc, ch.yorg + ch.yref - 128, ch.yinc) : null;
    }
    paintMeas();
  }
  function paintMeas() {
    const body = document.querySelector("[data-meas]"); if (!body) return;
    body.innerHTML = "";
    for (const c of [1, 2]) {
      const r = res[c]; if (!r || !r.valid) continue;
      const tr = document.createElement("tr"), th = document.createElement("th");
      th.className = `c${chNum(c)}t`; th.textContent = `CH${chNum(c)}`; tr.append(th);
      for (const k of COLS) { const td = document.createElement("td"), [t, m] = MEAS.text(r, k); td.textContent = m ? `${m}${t}` : t; tr.append(td); }
      body.append(tr);
    }
  }
  // A WAV:FRAM? block: "seq,nch\n", nch "CHANc,0,type,points,1,xinc,xorig,0,yinc,yorg,yref\n", then
  // the points, one byte each, or min,max pairs for type 1 (framepump.cpp:1069-1158, :978-993).
  function frame(data) {
    let at = 0; const line = () => { const e = data.indexOf(10, at); const t = new TextDecoder().decode(data.subarray(at, e)); at = e + 1; return t; };
    const head = line().split(",");
    if (head[0] === "REC") return held(data, head, line, () => at, (n) => { at += n; });
    if (head[0] === "SPEC") return spectrum(inner(data, at));
    if (head[0] === "BODE") return bode(inner(data, at));
    if (head[0] === "SHOT") return shot(inner(data, at));
    if (head[0] === "ENV") return envStrip(inner(data, at));
    if (head[0] === "ROLL") return rollFrame(inner(data, at));
    if (head[0] === "OV") return ovStrip(data, head, line, () => at);
    lastSeq2 = head[0];
    lastRec = null; holdC = null;
    if (dec) dec.record(null); // acquiring again: the held record is gone (decoderpanel.cpp:736-745)
    const nch = parseInt(head[1], 10), chans = [];
    for (let i = 0; i < nch; i++) { const f = line().split(","); chans.push({ c: parseInt(f[0].slice(4), 10), type: +f[2], n: +f[3], xinc: +f[5], xorig: +f[6], yinc: +f[8], yorg: +f[9], yref: +f[10] }); }
    for (const ch of chans) { const len = ch.n * (ch.type === 1 ? 2 : 1); ch.d = data.subarray(at, at + len); at += len; }
    roll = null; frameSeq++;
    last = chans; draw2(chans); measure(chans); lastFrameAt = performance.now(); if (cw) cw.frame(chans);
    // The frame already holds the record (the agent sends no strip then, framepump.cpp:1376-1386):
    // the record as ACQ:MDEP? points at ACQ:SRAT? (:744-749), within 1 % at each end; else the box moves.
    const sr = parseFloat(stUp("ACQ:SRAT?")), md = parseInt(stUp("ACQ:MDEP?"), 10), c0 = chans[0];
    if (c0 && sr > 0 && md > 0 && c0.n * c0.xinc >= 0.98 * md / sr) strip = chans;
    drawStrip();
  }
  // Step 7b: zoyi_gui's overview strip (ui/overview.cpp:106-237) and its box (waveview.cpp:1520-1543).
  // The strip's channels hold codes as a WAV:FRAM? frame does: { c, type, n, d, xinc, xorig, yref }.
  let strip = null;
  const ovc = document.querySelector("[data-ov]");
  const recStart = (x, n, xi) => (tpos > 0 && Math.abs(x) <= 0.5 * xi ? -(tpos / 100) * n * xi : x); // recordStart (:339-354)
  // WAV:ENV? 400: a WAV:FRAM? block of min,max pairs (parseBlock, :1069-1158).
  function envStrip(raw) {
    if (!raw) return;
    let at = 0; const line = () => { const e = raw.indexOf(10, at); const t = new TextDecoder().decode(raw.subarray(at, e)); at = e + 1; return t; };
    const nch = parseInt(line().split(",")[1], 10), chans = [];
    for (let i = 0; i < nch; i++) { const f = line().split(","); chans.push({ c: parseInt(f[0].slice(4), 10), type: +f[2], n: +f[3], xinc: +f[5], xorig: +f[6], yref: +f[10] }); }
    for (const ch of chans) { const len = ch.n * (ch.type === 1 ? 2 : 1); ch.d = raw.subarray(at, at + len); at += len; ch.xorig = recStart(ch.xorig, ch.n, ch.xinc); }
    strip = chans; drawStrip();
  }
  // Our OV block: "OV,seq,nch\n", the frame's line per channel, then each channel's WAV:DATA? points.
  function ovStrip(data, head, line, pos) {
    const nch = parseInt(head[2], 10), chans = [];
    for (let i = 0; i < nch; i++) { const f = line().split(","); chans.push({ c: parseInt(f[0].slice(4), 10), type: 0, n: +f[3], xinc: +f[5], xorig: +f[6], yref: +f[10] }); }
    let at = pos();
    for (const ch of chans) { ch.d = data.subarray(at, at + ch.n); at += ch.n; ch.xorig = recStart(ch.xorig, ch.n, ch.xinc); }
    strip = chans; drawStrip();
  }
  // Step 7d: the roll history (waveview.cpp:1435-1508): 1200 columns of codes over four screens, the
  // newest at the right; the plot is the newest screen, scrolled on by the clock (:416-430, :739-746).
  let roll = null, rollRaf = 0;
  function rollFrame(raw) {
    if (!raw || !(tscal > 0)) return;
    let at = 0; const line = () => { const e = raw.indexOf(10, at); const t = new TextDecoder().decode(raw.subarray(at, e)); at = e + 1; return t; };
    const nch = parseInt(line().split(",")[1], 10), chans = [];
    for (let i = 0; i < nch; i++) { const f = line().split(","); chans.push({ c: parseInt(f[0].slice(4), 10), type: +f[2], n: +f[3], xinc: +f[5], yref: +f[10] }); }
    for (const ch of chans) { const len = ch.n * (ch.type === 1 ? 2 : 1); ch.d = raw.subarray(at, at + len); at += len; }
    const N = 1200, span = 10 * tscal * 4, bs = span / N, now = performance.now();
    if (!roll || Math.abs(roll.bs * N - span) > 1e-9 * span) {
      roll = { bs, head: 0, base: now, lo: [new Float32Array(N).fill(NaN), new Float32Array(N).fill(NaN)], hi: [new Float32Array(N).fill(NaN), new Float32Array(N).fill(NaN)], yref: [128, 128], on: [false, false], target: 120, d: 120, prev: 0 };
    } else {
      const need = now - roll.prev + 10;
      roll.target = Math.max(30, Math.min(380, need > roll.target ? need : roll.target + 0.05 * (need - roll.target)));
    }
    roll.prev = now;
    const snap = (now - roll.base) / 1000;
    if (snap > roll.head) {
      const adv = Math.ceil((snap - roll.head) / bs), k = Math.min(N, adv);
      for (const a of [...roll.lo, ...roll.hi]) { a.copyWithin(0, k); a.fill(NaN, N - k); }
      roll.head += adv * bs;
    }
    const idx = (t) => N - 1 - Math.floor((roll.head - t) / bs);
    roll.on = [false, false];
    for (const ch of chans) {
      const c = ch.c - 1; if (c < 0 || c > 1 || !(ch.xinc > 0) || ch.n < 1) continue;
      roll.on[c] = true; roll.yref[c] = ch.yref;
      const a0 = snap - (ch.n - 1) * ch.xinc, j0 = Math.max(0, idx(a0)), j1 = Math.min(N - 1, idx(snap));
      const lo = roll.lo[c], hi = roll.hi[c], peak = ch.type === 1;
      for (let j = j0; j <= j1; j++) lo[j] = hi[j] = NaN;
      for (let i = 0; i < ch.n; i++) {
        const j = idx(a0 + i * ch.xinc); if (j < 0) continue; if (j >= N) break;
        const vl = ch.d[peak ? 2 * i : i], vh = ch.d[peak ? 2 * i + 1 : i];
        if (Number.isNaN(lo[j])) { lo[j] = vl; hi[j] = vh; } else { lo[j] = Math.min(lo[j], vl); hi[j] = Math.max(hi[j], vh); }
      }
    }
    if (!rollRaf) rollRaf = requestAnimationFrame(rollTick);
  }
  function rollTick() {
    rollRaf = 0;
    if (!roll || !plot) return;
    roll.d += Math.max(-0.5, Math.min(2, roll.target - roll.d));
    const right = (performance.now() - roll.base - roll.d) / 1000;
    drawRoll(right); drawStrip();
    rollRaf = requestAnimationFrame(rollTick);
  }
  function drawRoll(right) {
    const g = plot.getContext("2d"), W = plot.width, H = plot.height, N = 1200;
    g.fillStyle = "#0b0f0a"; g.fillRect(0, 0, W, H);
    g.strokeStyle = "#2a3326"; g.lineWidth = 1; g.beginPath();
    for (let i = 1; i < 10; i++) { g.moveTo(i * W / 10 + .5, 0); g.lineTo(i * W / 10 + .5, H); }
    for (let i = 1; i < 8; i++) { g.moveTo(0, i * H / 8 + .5); g.lineTo(W, i * H / 8 + .5); }
    g.stroke();
    const t0 = right - 10 * tscal;
    for (const c of [0, 1]) {
      if (!roll.on[c]) continue;
      const y = (code) => H / 2 - (code - roll.yref[c]) / 25 * (H / 8);
      g.strokeStyle = chCol(c + 1); g.lineWidth = 2; g.beginPath();
      for (let j = 0; j < N; j++) {
        const lo = roll.lo[c][j]; if (Number.isNaN(lo)) continue;
        const t = roll.head - (N - 1 - j) * roll.bs; if (t < t0 || t > right) continue;
        const x = (t - t0) / (10 * tscal) * W;
        g.moveTo(x, y(lo)); g.lineTo(x, y(roll.hi[c][j]) + .01);
      }
      g.stroke();
    }
  }
  // Step 7c, the pan (waveview.cpp:485-546, :1667-1812; overview.cpp:311-360): running, a shift in s
  // from the meter's own window, sent at most every 80 ms and on release; stopped, the view's centre
  // inside the held record, the page's only.
  let shift = 0, holdC = null, shiftAt = -Infinity, wasStopped = false;
  const devC = () => (0.5 - Math.max(0, Math.min(100, tpos)) / 100) * 10 * tscal;
  const held2 = () => !!lastRec && wasStopped;
  const viewC = () => (held2() ? holdC ?? devC() : devC() + shift);
  function clampC(c) {
    const span = 10 * tscal, h = strip && strip[0];
    if (!h) return Math.max(-span / 2, Math.min(span / 2, c));
    const t0 = h.xorig, t1 = h.xorig + (h.n - 1) * h.xinc, lo = t0 + span / 2, hi = t1 - span / 2;
    return lo > hi ? (t0 + t1) / 2 : Math.max(lo, Math.min(hi, c));
  }
  function panTo(c, final) {
    if (!(tscal > 0) || roll) return; // ignored in roll (framepump.cpp:1544)
    c = clampC(c);
    if (held2()) { holdC = c; drawHeld(); return; }
    shift = c - devC(); drawStrip();
    const now = performance.now();
    if (final || now - shiftAt >= 80) { shiftAt = now; send("scope_shift", +shift.toPrecision(9)); }
  }
  // The held record's screen, as a frame for draw2.
  function drawHeld() {
    drawStrip();
    if (!held2() || !(tscal > 0)) return;
    const c = viewC(), out = [];
    for (const h of lastRec.ch) {
      if (!h) continue;
      const i0 = Math.max(0, Math.round((c - 5 * tscal - h.xorig) / h.xinc)), i1 = Math.min(h.raw.length - 1, Math.round((c + 5 * tscal - h.xorig) / h.xinc));
      if (i1 > i0) out.push({ c: h.c, type: 0, n: i1 - i0 + 1, d: h.raw.subarray(i0, i1 + 1), xinc: h.xinc, xorig: h.xorig + i0 * h.xinc, yinc: h.yinc, yorg: h.yorg, yref: h.yref });
    }
    if (out.length) { last = out; draw2(out); }
  }
  if (ovc) {
    let grab = null;
    const frac = (e) => { const r = ovc.getBoundingClientRect(), gw = ovc.width - 58; return ((e.clientX - r.left) * ovc.width / r.width - 40) / gw; };
    const box = () => { const h = strip && strip[0], span = h ? (h.n - 1) * h.xinc : 0; return span > 0 && tscal > 0 ? [h.xorig, span, (viewC() - 5 * tscal - h.xorig) / span, Math.min(1, 10 * tscal / span)] : null; };
    const moveTo = (e, final) => { const b = box(); if (b) panTo(b[0] + (frac(e) - grab) * b[1] + 5 * tscal, final); };
    ovc.addEventListener("pointerdown", (e) => {
      const b = box(); if (!b || e.button !== 0) return;
      const f = frac(e), half = Math.max(6 / (ovc.width - 58), b[3] / 2);
      // Beside the box: the view centred there, then dragged from the middle; on it: grabbed there.
      if (Math.abs(f - (b[2] + b[3] / 2)) > half) { grab = b[3] / 2; moveTo(e, false); } else grab = f - b[2];
      ovc.setPointerCapture(e.pointerId); e.preventDefault();
    });
    ovc.addEventListener("pointermove", (e) => { if (grab !== null) moveTo(e, false); });
    ovc.addEventListener("pointerup", (e) => { if (grab !== null) { moveTo(e, true); grab = null; } });
  }
  function drawStrip() {
    if (!ovc) return;
    const g = ovc.getContext("2d"), W = ovc.width, H = ovc.height, gx = 40, gw = W - 40 - 18, top = 12, bot = H - 4;
    g.fillStyle = "#0d1526"; g.fillRect(0, 0, W, H);
    g.strokeStyle = "#243449"; g.lineWidth = 1; g.beginPath(); g.moveTo(0, 0.5); g.lineTo(W, 0.5); g.stroke();
    g.fillStyle = "rgba(255,255,255,0.03)"; g.fillRect(gx, top, gw, bot - top);
    if (roll) {
      // Roll: the strip holds the four screens, the box the newest at the right (overviewBox, :1524-1530).
      const mid = (top + bot) / 2, N = 1200;
      g.save(); g.beginPath(); g.rect(gx, top, gw, bot - top); g.clip();
      for (const c of [0, 1]) {
        if (!roll.on[c]) continue;
        g.strokeStyle = chCol(c + 1); g.lineWidth = 1.4; g.beginPath();
        for (let j = 0; j < N; j++) {
          const lo = roll.lo[c][j]; if (Number.isNaN(lo)) continue;
          const x = gx + gw * j / (N - 1), yl = mid - (lo - roll.yref[c]) / 25 * ((bot - top) / 8), yh = mid - (roll.hi[c][j] - roll.yref[c]) / 25 * ((bot - top) / 8);
          g.moveTo(x, yl); g.lineTo(x, Math.min(yh, yl - 1));
        }
        g.stroke();
      }
      g.restore();
      const bx = gx + gw * 0.75, bw = gw * 0.25;
      g.fillStyle = "rgba(4,9,18,0.55)"; g.fillRect(gx, top, bx - gx, bot - top);
      g.strokeStyle = "rgba(226,232,240,0.85)"; g.lineWidth = 1; g.strokeRect(bx + 0.5, top + 0.5, bw - 1, bot - top - 1);
      return;
    }
    if (!strip || !strip.length) return;
    // mapY (overview.cpp:88-98) in codes: 25 a division, 8 divisions, clamped 4 px past the trace area.
    const mid = (top + bot) / 2, my = (code, ch) => Math.max(top - 4, Math.min(bot + 4, mid - (code - ch.yref) / 25 * ((bot - top) / 8)));
    g.save(); g.beginPath(); g.rect(gx, top, gw, bot - top); g.clip();
    for (const ch of strip) {
      const n = ch.n, peak = ch.type === 1, lo = (k) => ch.d[peak ? 2 * k : k], hi = (k) => ch.d[peak ? 2 * k + 1 : k];
      if (n < 1) continue;
      const cols = Math.max(1, Math.floor(gw)), up = [], dn = [];
      for (let i = 0; i <= cols; i++) {
        const a = Math.trunc(i * (n - 1) / cols), b = Math.max(a, Math.trunc((i + 1) * (n - 1) / cols));
        let l = lo(a), h = hi(a);
        for (let k = a; k <= Math.min(b, n - 1); k++) { l = Math.min(l, lo(k)); h = Math.max(h, hi(k)); }
        let yh = my(h, ch), yl = my(l, ch);
        if (yl - yh < 1.5) { const m = (yh + yl) / 2; yh = m - 0.75; yl = m + 0.75; }
        up.push([gx + gw * i / cols, yh]); dn.push([gx + gw * i / cols, yl]);
      }
      const col = chNum(ch.c) === 1 ? "250,204,21" : "34,211,238";
      g.beginPath(); up.forEach(([x, y], i) => (i ? g.lineTo(x, y) : g.moveTo(x, y))); for (let i = dn.length - 1; i >= 0; i--) g.lineTo(dn[i][0], dn[i][1]); g.closePath();
      g.strokeStyle = `rgba(${col},0.16)`; g.lineWidth = 4; g.stroke();
      g.fillStyle = `rgba(${col},0.3)`; g.fill();
      g.strokeStyle = `rgb(${col})`; g.lineWidth = 1.4; g.stroke();
    }
    g.restore();
    // overviewBox: the screen's span and the trigger as fractions of the record's.
    const ch = strip[0], t0 = ch.xorig, span = (ch.n - 1) * ch.xinc;
    if (!(span > 0) || !(tscal > 0) || !Number.isFinite(tpos)) return;
    const s0 = viewC() - 5 * tscal;
    const width = Math.min(1, 10 * tscal / span), start = Math.max(0, Math.min(1, (s0 - t0) / span)), trig = -t0 / span;
    const bx = gx + gw * start, bw = Math.max(2, gw * width);
    g.fillStyle = "rgba(4,9,18,0.55)"; g.fillRect(gx, top, bx - gx, bot - top); g.fillRect(bx + bw, top, gx + gw - bx - bw, bot - top);
    g.strokeStyle = "rgba(226,232,240,0.85)"; g.lineWidth = 1; g.strokeRect(bx + 0.5, top + 0.5, bw - 1, bot - top - 1);
    if (trig >= 0 && trig <= 1) { const tx = gx + gw * trig; g.fillStyle = "#fb923c"; g.beginPath(); g.moveTo(tx - 4, top - 6); g.lineTo(tx + 4, top - 6); g.lineTo(tx, top); g.closePath(); g.fill(); }
  }
  // Step 8's REC block: "REC,seq,nch\n", nch "CHANc,<PRE?>\n", then each channel's WAV:DATA? points;
  // volts and record start as zoyi_gui's KPre/KData (framepump.cpp:648-663, :955-971, :339-354).
  function held(data, head, line, pos, skip) {
    const nch = parseInt(head[2], 10), ch = [null, null], pre = [];
    for (let i = 0; i < nch; i++) { const f = line().split(","); pre.push([parseInt(f[0].slice(4), 10), f.slice(1)]); }
    for (const [c, f] of pre) {
      const count = parseInt(f[2], 10), xinc = +f[4], yinc = Math.fround(+f[7]), yorg = Math.fround(+f[8]), yref = Math.fround(+f[9]);
      const raw = data.subarray(pos(), pos() + count); skip(count);
      if (!(yinc > 0 && xinc > 0 && count > 0)) continue;
      const v = new Float32Array(count);
      for (let i = 0; i < count; i++) v[i] = (raw[i] - yorg - yref) * yinc;
      let xorig = +f[5];
      if (tpos > 0 && Math.abs(xorig) <= 0.5 * xinc) xorig = -(tpos / 100) * count * xinc;
      if (c === 1 || c === 2) ch[c - 1] = { v, xinc, xorig, c, raw, yinc, yorg, yref };
    }
    lastRec = { seq: +head[1], ch };
    if (dec) dec.record({ seq: +head[1], ch });
    // The strip and the view show the held record from now on (waveview.cpp:270-289).
    const full = ch.filter(Boolean).map((h) => ({ c: h.c, type: 0, n: h.raw.length, d: h.raw, xinc: h.xinc, xorig: h.xorig, yinc: h.yinc, yorg: h.yorg, yref: h.yref }));
    if (full.length) { strip = full; drawHeld(); }
  }
  const decRoot = document.querySelector("[data-decoder]");
  const dec = decRoot && typeof DECODER !== "undefined" ? DECODER.panel(decRoot, (n) => send("scope_depth", n)) : null;
  if (dec) dec.channels(caps.CHAN === "1" ? 1 : 2);
  // The plot as control (waveview.cpp:1384-1428, :1634-1771): the wheel steps TIM:SCAL on the ladder,
  // at most one step per 150 ms; a channel's tag (left) drags its offset in 1/20 div, the trigger's
  // tag (right) its level in 1/25 div, both within ±4 div; cursors are the page's only, no command.
  let last = [], lastSeq2 = 0, drag = null, preview = null, wheelSum = 0, wheelAt = 0, curs = null, trigSrc = 1, trigLev = NaN, tscal = 0;
  const chOf = (c) => last.find((ch) => ch.c === c);
  const zeroDiv = (ch) => ch.yorg / 25;
  const levDiv = (ch, v) => (v + ch.yorg * ch.yinc) / (ch.yinc * 25);
  const pt = (e) => { const r = plot.getBoundingClientRect(); return [(e.clientX - r.left) * plot.width / r.width, (e.clientY - r.top) * plot.height / r.height]; };
  if (plot && sform) {
    plot.addEventListener("wheel", (e) => {
      e.preventDefault();
      wheelSum += e.deltaY;
      const need = e.deltaMode === 0 ? 40 : 1, now = performance.now();
      if (Math.abs(wheelSum) < need || now - wheelAt < 150 || !(tscal > 0)) return;
      const i = LADDER.findIndex((s) => s >= tscal * 0.999), j = Math.max(0, Math.min(LADDER.length - 1, (i < 0 ? LADDER.length - 1 : i) + (wheelSum > 0 ? 1 : -1)));
      wheelSum = 0; wheelAt = now;
      if (LADDER[j] !== tscal) { tscal = LADDER[j]; send("scope_timebase", tscal); }
    }, { passive: false });
    plot.addEventListener("pointerdown", (e) => {
      const [x, y] = pt(e), W = plot.width, H = plot.height;
      if (x < 28) {
        const near = last.map((ch) => [ch, Math.abs(H / 2 - zeroDiv(ch) * H / 8 - y)]).sort((a, b) => a[1] - b[1])[0];
        if (near && near[1] < 20) drag = { kind: "ch", c: near[0].c };
      } else if (x > W - 28 && chOf(trigSrc) && Number.isFinite(trigLev)) {
        drag = { kind: "trig" };
      } else if (curs) {
        const k = Math.abs(curs.a - x) < Math.abs(curs.b - x) ? "a" : "b";
        if (Math.abs(curs[k] - x) < 16) drag = { kind: "cur", k };
      }
      if (!drag && e.button === 0 && last.length) drag = { kind: "pan", x };
      if (drag) { plot.setPointerCapture(e.pointerId); e.preventDefault(); }
    });
    plot.addEventListener("pointermove", (e) => {
      if (!drag) return;
      if (drag.kind === "pan") { const [x] = pt(e); panTo(viewC() - (x - drag.x) * 10 * tscal / plot.width, false); drag.x = x; return; }
      const [x, y] = pt(e), H = plot.height, d = Math.max(-4, Math.min(4, (H / 2 - y) / (H / 8)));
      if (drag.kind === "ch") preview = { kind: "ch", c: drag.c, div: Math.round(d * 20) / 20 };
      else if (drag.kind === "trig") preview = { kind: "trig", div: Math.round(d * 25) / 25 };
      else { curs[drag.k] = Math.max(0, Math.min(plot.width, x)); preview = null; }
      draw2(last);
    });
    plot.addEventListener("pointerup", () => {
      if (drag && drag.kind === "pan") { if (!held2()) panTo(viewC(), true); drag = null; return; }
      if (preview && preview.kind === "ch") {
        const ch = chOf(preview.c);
        // the channel's 0 V at `div`: offs = div × V/div (framepump.cpp:2316-2330).
        if (ch) go({ dataset: { sc: String(preview.c), set: "OFFS" } }, +(preview.div * ch.yinc * 25).toPrecision(6));
      } else if (preview && preview.kind === "trig") {
        const ch = chOf(trigSrc);
        if (ch) go({ dataset: { tr: "EDGE:LEV" } }, +(preview.div * ch.yinc * 25 - ch.yorg * ch.yinc).toPrecision(6));
      }
      drag = null; preview = null; draw2(last);
    });
  }
  // Keys while the scope shows (mainwindow.cpp:478-487): Space run/stop, A single, C center; text
  // fields keep their own keys.
  addEventListener("keydown", (e) => {
    if (e.ctrlKey || e.metaKey || e.altKey || e.target.closest("input, select, textarea, button")) return;
    if (document.querySelector('[data-view="SCOP"]')?.hidden) return;
    const k = { " ": "scope_run", a: "scope_single", c: "scope_center" }[e.key.toLowerCase()];
    const b = k && document.querySelector(`button[data-k="${k}"]`);
    if (b && !b.disabled) { e.preventDefault(); b.click(); }
  });
  const cbtn = document.querySelector("[data-cursors]");
  if (cbtn) cbtn.addEventListener("click", () => {
    curs = curs ? null : { a: plot.width * 0.35, b: plot.width * 0.65 };
    cbtn.setAttribute("aria-pressed", !!curs); draw2(last);
  });
  function readout() {
    const out = document.querySelector("[data-cur-read]"); if (!out) return;
    const ch = last[0];
    if (!curs || !ch || ch.n < 2) { out.textContent = ""; return; }
    const at = (x) => Math.round(x / plot.width * (ch.n - 1)), t = (x) => ch.xorig + at(x) * ch.xinc;
    const dt = t(curs.b) - t(curs.a), parts = [`Δt ${unitText(dt, "s")}`];
    if (dt) parts.push(`1/Δt ${unitText(1 / Math.abs(dt), "Hz")}`);
    for (const c of last) {
      if (c.type === 1) continue;
      const v = (x) => (c.d[at(x)] - c.yorg - c.yref) * c.yinc, va = v(curs.a), vb = v(curs.b);
      parts.push(`A${c.c} ${unitText(va, "V")} · B${c.c} ${unitText(vb, "V")} · ΔV${c.c} ${unitText(vb - va, "V")}`);
    }
    out.textContent = parts.join(" · ");
  }
  // AutoMean (waveview.cpp:371-387, :1003-1025), in codes: the mean only after 8 noise-only frames in a
  // row, peaks again as soon as a frame has an edge or a pulse; a new scale decides afresh. Roll keeps
  // its band.
  const autoM = { 1: null, 2: null };
  let autoSeq = { 1: -1, 2: -1 }, frameSeq = 0;
  function useMean(ch) {
    if (meterReduce === 1) return true;
    if (meterReduce !== 2) return false;
    const W = plot.width, cols = [];
    for (let i = 0; i < ch.n; i++) {
      const px = Math.floor(ch.n > 1 ? i * W / (ch.n - 1) : 0), lo = ch.d[2 * i], hi = ch.d[2 * i + 1], mid = (lo + hi) / 2;
      const s = cols[cols.length - 1];
      if (s && s.x === px) { s.lo = Math.min(s.lo, lo); s.hi = Math.max(s.hi, hi); s.last = mid; } else cols.push({ x: px, lo, hi, first: mid, last: mid });
    }
    if (cols.length < 2) return false;
    const key = `${tscal},${ch.yinc}`;
    let a = autoM[ch.c];
    if (!a || a.key !== key) a = autoM[ch.c] = { key, decided: false, mean: false, clean: 0 };
    const spans = cols.map((s) => Math.round(s.hi - s.lo)).sort((p, q) => p - q);
    let lo = cols[0].lo, hi = cols[0].hi, exc = 0;
    for (const s of cols) { lo = Math.min(lo, s.lo); hi = Math.max(hi, s.hi); exc = Math.max(exc, Math.round(s.hi - s.lo - Math.abs(s.last - s.first))); }
    const noise = spans[Math.floor(spans.length / 2)], band = Math.round(hi - lo), noiseOnly = band >= 2 * noise && exc <= 2 * noise + 4;
    const fresh = autoSeq[ch.c] !== frameSeq; autoSeq[ch.c] = frameSeq;
    if (!a.decided) { a.decided = true; a.mean = noiseOnly; a.clean = 0; }
    else if (fresh && !noiseOnly) { a.mean = false; a.clean = 0; }
    else if (fresh && !a.mean && ++a.clean >= 8) a.mean = true;
    return a.mean;
  }
  function draw2(chans) {
    if (!plot) return;
    const g = plot.getContext("2d"), W = plot.width, H = plot.height;
    g.fillStyle = "#0b0f0a"; g.fillRect(0, 0, W, H);
    g.strokeStyle = "#2a3326"; g.lineWidth = 1; g.beginPath();
    for (let i = 1; i < 10; i++) { g.moveTo(i * W / 10 + .5, 0); g.lineTo(i * W / 10 + .5, H); }
    for (let i = 1; i < 8; i++) { g.moveTo(0, i * H / 8 + .5); g.lineTo(W, i * H / 8 + .5); }
    g.stroke();
    // screen divisions = (volts + yorg*yinc) / (yinc*25) = (code - yref) / 25 (waveview.cpp:828-831).
    const y = (code, ch) => H / 2 - (code - ch.yref) / 25 * (H / 8);
    for (const ch of chans) {
      g.strokeStyle = chCol(ch.c); g.lineWidth = 2; g.beginPath();
      const n = ch.n, x = (i) => n > 1 ? i * W / (n - 1) : 0;
      if (ch.type === 1 && useMean(ch)) {
        // HD mean, or Auto on a noise-only run: each pixel column at the mean of its pair midpoints
        // (waveview.cpp:847-861, :1027-1033).
        let col = -1, sum = 0, k = 0, started = false;
        const flush = () => { if (!k) return; const yy = y(sum / k, ch); if (started) g.lineTo(col, yy); else g.moveTo(col, yy); started = true; };
        for (let i = 0; i < n; i++) {
          const px = Math.floor(x(i)), mid = (ch.d[2 * i] + ch.d[2 * i + 1]) / 2;
          if (px !== col) { flush(); col = px; sum = 0; k = 0; }
          sum += mid; k++;
        }
        flush(); g.stroke(); continue;
      }
      for (let i = 0; i < n; i++) {
        if (ch.type === 1) { g.moveTo(x(i), y(ch.d[2 * i], ch)); g.lineTo(x(i), y(ch.d[2 * i + 1], ch) + .01); }
        else if (i) g.lineTo(x(i), y(ch.d[i], ch)); else g.moveTo(0, y(ch.d[0], ch));
      }
      g.stroke();
    }
    // The tags: each channel's 0 V on the left, the trigger level on the right (WaveView's tags).
    g.font = "12px monospace";
    for (const ch of chans) {
      const d = preview && preview.kind === "ch" && preview.c === ch.c ? preview.div : zeroDiv(ch);
      g.fillStyle = chCol(ch.c); g.fillText(`${chNum(ch.c)}▸`, 4, H / 2 - d * H / 8 + 4);
    }
    const tch = chOf(trigSrc);
    if (tch && Number.isFinite(trigLev)) {
      const d = preview && preview.kind === "trig" ? preview.div : levDiv(tch, trigLev), yy = H / 2 - d * H / 8;
      g.strokeStyle = "#fb923c"; g.lineWidth = 1; g.setLineDash([4, 4]); g.beginPath(); g.moveTo(0, yy); g.lineTo(W, yy); g.stroke(); g.setLineDash([]);
      g.fillStyle = "#fb923c"; g.fillText("◂T", W - 20, yy + 4);
    }
    if (curs) {
      g.strokeStyle = "#a78bfa"; g.setLineDash([2, 3]); g.beginPath();
      for (const x of [curs.a, curs.b]) { g.moveTo(x, 0); g.lineTo(x, H); }
      g.stroke(); g.setLineDash([]);
    }
    readout();
  }
  // The stream only while the scope shows (step 6: the agent reads frames only while watched).
  let wave = null;
  async function watch(on) {
    if (!plot || on === !!wave) return;
    if (!on) { wave.abort(); wave = null; return; }
    const ac = wave = new AbortController();
    try {
      const r = await fetch(`${ID}/waveform`, { signal: ac.signal });
      if (!r.ok) throw new Error(await r.text());
      const rd = r.body.getReader(); let buf = new Uint8Array(0); freshStream = true;
      for (;;) {
        const { value, done } = await rd.read(); if (done) break;
        const b = new Uint8Array(buf.length + value.length); b.set(buf); b.set(value, buf.length); buf = b;
        while (buf.length >= 11 && buf[0] === 35) {
          const d = buf[1] - 48, len = parseInt(new TextDecoder().decode(buf.subarray(2, 2 + d)), 10), end = 2 + d + len + 1;
          if (buf.length < end) break;
          // A new stream is a new agent page: what it should poll, again.
          if (freshStream) { freshStream = false; if (anView !== "OFF") send("scope_analysis_view", anView); }
          frame(buf.subarray(2 + d, 2 + d + len)); buf = buf.slice(end);
        }
      }
    } catch (e) { if (!ac.signal.aborted) console.warn("waveform", e); }
    if (wave === ac) { wave = null; setTimeout(() => { if (!document.querySelector('[data-view="SCOP"]').hidden) watch(true); }, 2000); }
  }
  // Step 9: zoyi_gui's analysis panel (analysispanel.cpp), its screenshot and CSV (mainwindow.cpp:1717-1797,
  // :1852-1872) and clean view (:488-503).
  const anPlot = document.querySelector("[data-an-plot]"), dataCaps = (caps.DATA || "").split(";");
  const hasSpec = dataCaps.includes("SPEC"), hasBode = dataCaps.includes("BODE"), hasCtl = hasBode && dataCaps.includes("BODECTL");
  let anView = "OFF", anTraces = [], anLog = false, anMarker = null, anHover = -1, lastRec = null, freshStream = false;
  const anInfo = (t) => { const el = document.querySelector("[data-an-info]"); if (el) el.textContent = t; };
  const siHz = (v) => { const a = Math.abs(v); return a >= 1e6 ? gfmt(v / 1e6, 4) + "M" : a >= 1e3 ? gfmt(v / 1e3, 4) + "k" : gfmt(v, 4); };
  // QString::number(v, 'g', p), as C's %g.
  function gfmt(v, p) {
    if (!Number.isFinite(v)) return String(v);
    if (v === 0) return "0";
    const [m, e] = v.toExponential(p - 1).split("e"), x = +e;
    if (x < -4 || x >= p) return m.replace(/\.?0+$/, "") + "e" + (x < 0 ? "-" : "+") + String(Math.abs(x)).padStart(2, "0");
    const f = v.toFixed(Math.max(0, p - 1 - x));
    return f.includes(".") ? f.replace(/\.?0+$/, "") : f;
  }
  const niceStep = (span, ticks) => { const raw = span / Math.max(1, ticks), mag = 10 ** Math.floor(Math.log10(raw)); for (const m of [1, 2, 5, 10]) if (m * mag >= raw) return m * mag; return 10 * mag; };
  // AnalysisPlot::paintEvent (:133-266).
  function anDraw() {
    if (!anPlot) return;
    const g = anPlot.getContext("2d"), W = anPlot.width, H = anPlot.height;
    g.fillStyle = "#0b1120"; g.fillRect(0, 0, W, H); g.font = "12px sans-serif"; const lh = 15;
    if (!anTraces.some((t) => t.x.length)) {
      const msg = anView === "FFT" ? "Open the FFT view on the meter:\nAnalyze > Display > FFT"
        : anView === "BODE" ? (hasCtl ? "No Bode sweep since the meter started.\nOpen, then Run (CH1 on the generator, CH2 on the output)." : "No Bode sweep since the meter started.\nRun one on the meter: Analyze > Bode (CH1 on the generator, CH2 on the output).")
        : "FFT or Bode: choose one above.";
      g.fillStyle = "#94a3b8"; g.textAlign = "center"; msg.split("\n").forEach((l, i) => g.fillText(l, W / 2, H / 2 + (i - 0.5) * lh)); g.textAlign = "left";
      return;
    }
    const logX = anLog;
    let x0 = Infinity, x1 = -Infinity;
    for (const t of anTraces) for (const x of t.x) if (Number.isFinite(x) && (!logX || x > 0)) { x0 = Math.min(x0, x); x1 = Math.max(x1, x); }
    if (!(x1 > x0)) { x0 = logX ? 1 : 0; x1 = logX ? 10 : 1; }
    const right = anTraces.some((t) => t.right);
    const r = { l: 56, t: 10, w: W - 56 - (right ? 52 : 12), h: H - 10 - 26 }; r.r = r.l + r.w; r.b = r.t + r.h;
    const toX = (v) => r.l + (logX ? (Math.log10(v) - Math.log10(x0)) / (Math.log10(x1) - Math.log10(x0)) : (v - x0) / (x1 - x0)) * r.w;
    const fromX = (px) => { const f = (px - r.l) / r.w; return logX ? 10 ** (Math.log10(x0) + f * (Math.log10(x1) - Math.log10(x0))) : x0 + f * (x1 - x0); };
    const y0 = [Infinity, Infinity], y1 = [-Infinity, -Infinity];
    for (const t of anTraces) for (const y of t.y) if (Number.isFinite(y)) { const a = +!!t.right; y0[a] = Math.min(y0[a], y); y1[a] = Math.max(y1[a], y); }
    for (const a of [0, 1]) {
      if (!Number.isFinite(y0[a])) { y0[a] = -1; y1[a] = 1; }
      if (y1[a] - y0[a] < 1) { y0[a] -= .5; y1[a] += .5; }
      const st = niceStep(y1[a] - y0[a], 6); y0[a] = Math.floor(y0[a] / st) * st; y1[a] = Math.ceil(y1[a] / st) * st;
    }
    const toY = (v, a) => r.b - (v - y0[a]) / (y1[a] - y0[a]) * r.h;
    g.textBaseline = "middle";
    for (let a = 0; a < (right ? 2 : 1); a++) {
      const st = niceStep(y1[a] - y0[a], 6);
      for (let v = y0[a]; v <= y1[a] + st / 2; v += st) {
        const y = toY(v, a);
        if (a === 0) { g.strokeStyle = "#1e293b"; g.beginPath(); g.moveTo(r.l, y); g.lineTo(r.r, y); g.stroke(); }
        g.fillStyle = "#94a3b8"; g.textAlign = a === 0 ? "right" : "left"; g.fillText(gfmt(v, 4), a === 0 ? r.l - 4 : r.r + 4, y);
      }
    }
    const ticks = [];
    if (logX) { for (let d = 10 ** Math.floor(Math.log10(x0)); d <= x1 * 1.0001; d *= 10) for (const m of [1, 2, 5]) if (d * m >= x0 * 0.9999 && d * m <= x1 * 1.0001) ticks.push(d * m); }
    else { const st = niceStep(x1 - x0, 8); for (let v = Math.ceil(x0 / st) * st; v <= x1 + st / 1000; v += st) ticks.push(v); }
    g.textAlign = "center"; g.textBaseline = "top";
    for (const v of ticks) { const x = toX(v); g.strokeStyle = "#1e293b"; g.beginPath(); g.moveTo(x, r.t); g.lineTo(x, r.b); g.stroke(); g.fillStyle = "#94a3b8"; g.fillText(siHz(v), x, r.b + 4); }
    g.strokeStyle = "#3b506e"; g.strokeRect(r.l, r.t, r.w, r.h);
    g.save(); g.beginPath(); g.rect(r.l, r.t, r.w, r.h); g.clip();
    for (const t of anTraces) {
      g.strokeStyle = t.color; g.lineWidth = 1.3; g.beginPath(); let pen = false;
      for (let i = 0; i < t.x.length && i < t.y.length; i++) {
        if (!Number.isFinite(t.y[i]) || (logX && t.x[i] <= 0)) { pen = false; continue; }
        const px = toX(t.x[i]), py = toY(t.y[i], +!!t.right);
        if (pen) g.lineTo(px, py); else g.moveTo(px, py); pen = true;
      }
      g.stroke();
    }
    g.lineWidth = 1; g.textAlign = "left";
    if (anMarker) { const x = toX(anMarker.x); g.strokeStyle = "#fb923c"; g.setLineDash([4, 4]); g.beginPath(); g.moveTo(x, r.t); g.lineTo(x, r.b); g.stroke(); g.setLineDash([]); g.fillStyle = "#fb923c"; g.fillText(anMarker.text, x + 4, r.t + 2); }
    g.restore();
    if (anHover >= r.l && anHover <= r.r) {
      const xv = fromX(anHover), lines = [siHz(xv) + "Hz"];
      g.strokeStyle = "#3b506e"; g.beginPath(); g.moveTo(anHover, r.t); g.lineTo(anHover, r.b); g.stroke();
      for (const t of anTraces) {
        let best = -1, bd = Infinity;
        t.x.forEach((x, i) => { const d = logX ? Math.abs(Math.log(Math.max(x, 1e-30) / xv)) : Math.abs(x - xv); if (d < bd) { bd = d; best = i; } });
        if (best >= 0) lines.push((Number.isFinite(t.y[best]) ? t.y[best].toFixed(2) : "--") + " " + t.unit);
      }
      const text = lines.join("   "), w = g.measureText(text).width + 12, bx = Math.min(anHover + 8, r.r - w), by = r.t + 4 + lh + 4;
      g.fillStyle = "rgba(13,23,38,.9)"; g.strokeStyle = "#243449"; g.beginPath(); g.roundRect(bx, by, w, lh + 6, 4); g.fill(); g.stroke();
      g.fillStyle = "#e2e8f0"; g.textBaseline = "middle"; g.fillText(text, bx + 6, by + (lh + 6) / 2);
    }
  }
  if (anPlot) {
    anPlot.addEventListener("pointermove", (e) => { const b = anPlot.getBoundingClientRect(); anHover = (e.clientX - b.left) * anPlot.width / b.width; anDraw(); });
    anPlot.addEventListener("pointerleave", () => { anHover = -1; anDraw(); });
  }
  const logBox = document.querySelector("[data-an-log] input");
  if (logBox) logBox.addEventListener("change", () => { anLog = logBox.checked; anDraw(); });
  // The meter's block inside our tagged block: "#<d><len>" and its payload.
  function inner(data, at) {
    if (data[at] !== 35) return null;
    const d = data[at + 1] - 48, len = parseInt(new TextDecoder().decode(data.subarray(at + 2, at + 2 + d)), 10);
    return Number.isFinite(len) ? data.subarray(at + 2 + d, at + 2 + d + len) : null;
  }
  // splitTable (:63-72).
  function table(raw) { const lf = raw.indexOf(10); return lf < 0 ? null : [new TextDecoder("latin1").decode(raw.subarray(0, lf)).split(","), raw.subarray(lf + 1)]; }
  const f32 = (b, o) => new DataView(b.buffer, b.byteOffset + o, 4).getFloat32(0, true);
  // showSpectrum (:596-644): "rev,CHANn,bins,binHz,peakHz,voltsPerCode,window,averaged", then bins float32 LE.
  function spectrum(raw) {
    if (anView !== "FFT") return;
    const t = raw && table(raw); if (!t || t[0].length < 8) return;
    const [h, body] = t, bins = parseInt(h[2], 10), binHz = parseFloat(h[3]), vpc = parseFloat(h[5]);
    if (!(bins >= 2) || bins > body.length / 4 || !(binHz > 0)) { anInfo("Spectrum block too short"); return; }
    const ch = h[1].endsWith("2") ? 1 : 0, tr = { color: ch ? "#38bdf8" : "#facc15", unit: vpc > 0 ? "dBV" : "dB codes", x: [], y: [] };
    for (let k = 1; k < bins; k++) { const a = f32(body, 4 * k) * (vpc > 0 ? vpc / Math.SQRT2 : 1); tr.x.push(k * binHz); tr.y.push(a > 0 ? 20 * Math.log10(a) : NaN); }
    const top = Math.max(...tr.y.filter(Number.isFinite));
    tr.y = tr.y.map((y) => Number.isFinite(y) ? Math.max(y, top - 100) : y);
    anTraces = [tr];
    const peak = h[4] !== "NAN", peakHz = parseFloat(h[4]);
    anMarker = peak ? { x: peakHz, text: `Pk ${siHz(peakHz)}Hz` } : null;
    anInfo(`CH${ch + 1}  ${h[6]}  ${bins} bins of ${siHz(binHz)}Hz  Pk ${peak ? siHz(peakHz) + "Hz" : "--"}  avg ${h[7]}`);
    anDraw();
  }
  // showBode (:646-686): 16 bytes a point, f Hz, gain dB, phase deg (float32), flags (uint32).
  let bodeBad = 0, bodeShown = 0, bodeGen = "";
  function bode(raw) {
    if (anView !== "BODE") return;
    const t = raw && table(raw); if (!t || t[0].length < 4) { bodeGen = ""; bodeBad = 0; return; }
    const [h, body] = t, gain = { color: "#38bdf8", unit: "dB", x: [], y: [] }, phase = { color: "#a78bfa", unit: "deg", right: true, x: [], y: [] };
    let bad = 0;
    for (let i = 0; i < Math.floor(body.length / 16); i++) {
      const o = 16 * i, flags = new DataView(body.buffer, body.byteOffset + o + 12, 4).getUint32(0, true), f = f32(body, o);
      if (!(f > 0)) continue;
      const valid = !(flags & 0x3f7); bad += !valid;
      gain.x.push(f); gain.y.push(valid ? f32(body, o + 4) : NaN);
      phase.x.push(f); phase.y.push(valid && !(flags & 8) ? f32(body, o + 8) : NaN);
    }
    bodeGen = h[3]; bodeBad = bad; bodeShown = gain.x.length;
    anTraces = [gain, phase]; anMarker = null; anDraw();
  }
  // onReply's KStat line (:575-590).
  function bodeStat(text) {
    if (anView !== "BODE" || !text) return;
    const f = text.split(",");
    if (f.length < 4) { anInfo(`BODE:STAT? gave ${text}`); return; }
    let line = `${f[0]}  ${f[2]} of ${f[1]} points  sweep ${f[3]}`;
    if (bodeBad && f[3] === bodeGen) line += `  ${bodeBad} of the ${bodeShown} shown invalid (gaps)`;
    anInfo(line);
  }
  // setupReply (:513-560), from the agent's telemetry.
  function bodeSetup(a) {
    const info = document.querySelector("[data-bode-setup-info]");
    for (const box of document.querySelectorAll("[data-bode-row]")) {
      const row = box.dataset.bodeRow, opt = (a[`BODE:CONT:OPT? ${row}`] || "").trim(), val = (a[`BODE:CONT? ${row}`] || "").trim();
      if (!opt || opt === "NAN" || !val || val === "NAN") {
        box.disabled = true;
        if (info) info.textContent = "Open the Bode panel to change the setup (the meter refuses it in HOLD, with a channel off or in interleave: see its screen).";
        continue;
      }
      const names = [...opt.matchAll(/"([^"]*)"/g)].map((m) => m[1]);
      if (box.dataset.opts !== opt) { box.dataset.opts = opt; box.innerHTML = ""; names.forEach((n, i) => { const o = document.createElement("option"); o.value = i; o.textContent = n; box.append(o); }); }
      const idx = parseInt(val, 10);
      if (document.activeElement !== box && idx >= 0 && idx < box.options.length) box.selectedIndex = idx;
      box.disabled = false;
      if (info) info.textContent = "Setup on the meter: changes are saved there as from its keys.";
    }
  }
  for (const box of document.querySelectorAll("[data-bode-row]")) box.addEventListener("change", () => send("scope_bode_setup", { row: box.dataset.bodeRow, index: box.selectedIndex }));
  for (const b of document.querySelectorAll("[data-bode-act]")) b.addEventListener("click", () => {
    send("scope_bode_action", b.dataset.bodeAct);
    if (b.dataset.bodeAct === "EXIT") { for (const box of document.querySelectorAll("[data-bode-row]")) box.disabled = true; const i = document.querySelector("[data-bode-setup-info]"); if (i) i.textContent = "Bode panel closed on the meter."; }
  });
  function setView(v) {
    anView = v; anTraces = []; anMarker = null; bodeGen = ""; bodeBad = 0;
    for (const b of document.querySelectorAll("[data-an]")) b.setAttribute("aria-pressed", b.dataset.an === v);
    const ctl = document.querySelector("[data-bode-ctl]"); if (ctl) ctl.hidden = !(v === "BODE" && hasCtl);
    const lg = document.querySelector("[data-an-log]"); if (lg) lg.hidden = v !== "FFT";
    anLog = v === "BODE" ? true : !!(logBox && logBox.checked);
    anInfo(""); anDraw();
  }
  for (const b of document.querySelectorAll("[data-an]")) {
    if (b.dataset.an === "FFT" && !hasSpec) { b.disabled = true; b.title = "This firmware has no WAV:SPEC?"; }
    if (b.dataset.an === "BODE" && !hasBode) { b.disabled = true; b.title = one ? "Bode needs a sine generator and CH2: the ZT702S has neither" : "This firmware has no BODE:DATA?"; }
    b.addEventListener("click", () => { setView(b.dataset.an); send("scope_analysis_view", b.dataset.an); });
  }
  // saveScreenshot (:1852-1872): the meter's BMP as PNG, copied and saved as zoyi_<yyyyMMdd_HHmmss>.png.
  const stamp = () => { const d = new Date(), p = (n) => String(n).padStart(2, "0"); return `${d.getFullYear()}${p(d.getMonth() + 1)}${p(d.getDate())}_${p(d.getHours())}${p(d.getMinutes())}${p(d.getSeconds())}`; };
  const note = (t) => { const el = document.querySelector("[data-scope-note]"); if (el) el.textContent = t; };
  const save = (blob, name) => { const a = document.createElement("a"); a.href = URL.createObjectURL(blob); a.download = name; a.click(); setTimeout(() => URL.revokeObjectURL(a.href), 1000); };
  async function shot(raw) {
    // During a calibration step on the meter the screen shows in the guide (calwizard.cpp:892-896).
    if (cw) { const url = URL.createObjectURL(new Blob([raw], { type: "image/bmp" })); if (cw.screen(url)) { setTimeout(() => URL.revokeObjectURL(url), 5000); return; } URL.revokeObjectURL(url); }
    try {
      const img = await createImageBitmap(new Blob([raw], { type: "image/bmp" }));
      const c = document.createElement("canvas"); c.width = img.width; c.height = img.height; c.getContext("2d").drawImage(img, 0, 0);
      const png = await new Promise((ok) => c.toBlob(ok, "image/png"));
      try { await navigator.clipboard.write([new ClipboardItem({ "image/png": png })]); } catch (_) { /* no clipboard here: saved only */ }
      save(png, `zoyi_${stamp()}.png`); note("Screenshot saved");
    } catch (_) { note("Screenshot failed: no image from the meter"); }
  }
  const shotBtn = document.querySelector("[data-shot]");
  if (shotBtn) shotBtn.addEventListener("click", () => send("scope_screenshot", ""));
  // saveCsv (:1717-1797).
  function csv(whole) {
    let f;
    if (whole) {
      if (!lastRec) return note("No whole record fetched yet");
      f = { seq: lastRec.seq, ch: lastRec.ch.map((c) => c && { v: c.v, xinc: c.xinc, xorig: c.xorig }) };
    } else {
      if (!last.length) return note("No frame yet");
      f = { seq: lastSeq2, ch: [1, 2].map((n) => {
        const c = last.find((x) => x.c === n); if (!c) return null;
        const volt = (b) => (b - c.yorg - c.yref) * c.yinc, peak = c.type === 1;
        const v = new Float64Array(c.n), hi = peak ? new Float64Array(c.n) : null;
        for (let i = 0; i < c.n; i++) { if (peak) { v[i] = volt(c.d[2 * i]); hi[i] = volt(c.d[2 * i + 1]); } else v[i] = volt(c.d[i]); }
        return { v, hi, xinc: c.xinc, xorig: c.xorig };
      }) };
    }
    const chans = [0, 1].filter((c) => f.ch[c] && f.ch[c].v.length);
    if (!chans.length) return note("The frame holds no channel data");
    const a = f.ch[chans[0]];
    const shared = chans.every((c) => { const b = f.ch[c]; return b.v.length === a.v.length && Math.abs(b.xinc - a.xinc) <= 1e-15 && Math.abs(b.xorig - a.xorig) <= 1e-12; });
    const d = new Date(), p = (n) => String(n).padStart(2, "0");
    const iso = `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}T${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
    const out = [`# ZOYI ${whole ? "whole record" : "shown frame"}, ${iso}, timebase ${gfmt(tscal, 6)} s/div, seq ${f.seq}`];
    const head = shared ? ["time_s"] : [];
    for (const c of chans) { if (!shared) head.push(`time${c + 1}_s`); if (f.ch[c].hi) head.push(`ch${c + 1}_min_V`, `ch${c + 1}_max_V`); else head.push(`ch${c + 1}_V`); }
    out.push(head.join(","));
    const rows = Math.max(...chans.map((c) => f.ch[c].v.length));
    for (let i = 0; i < rows; i++) {
      const cells = shared ? [gfmt(a.xorig + i * a.xinc, 12)] : [];
      for (const c of chans) {
        const ch = f.ch[c], have = i < ch.v.length;
        if (!shared) cells.push(have ? gfmt(ch.xorig + i * ch.xinc, 12) : "");
        cells.push(have ? gfmt(ch.v[i], 7) : "");
        if (ch.hi) cells.push(have ? gfmt(ch.hi[i], 7) : "");
      }
      out.push(cells.join(","));
    }
    save(new Blob([out.join("\n") + "\n"], { type: "text/csv" }), `zoyi_${whole ? "record" : "frame"}_${stamp()}.csv`);
    note(`Saved ${rows} rows`);
  }
  for (const b of document.querySelectorAll("[data-csv]")) b.addEventListener("click", () => csv(b.dataset.csv === "record"));
  const clean = (on) => document.body.classList.toggle("scp-clean", on);
  const cleanBtn = document.querySelector("[data-clean]");
  if (cleanBtn) cleanBtn.addEventListener("click", () => clean(true));
  addEventListener("keydown", (e) => {
    if (document.querySelector('[data-view="SCOP"]')?.hidden) return;
    if (e.key === "F11" || (e.key === "Escape" && document.body.classList.contains("scp-clean"))) { e.preventDefault(); clean(e.key === "F11" ? !document.body.classList.contains("scp-clean") : false); }
    else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "p" && shotBtn && !shotBtn.disabled) { e.preventDefault(); shotBtn.click(); }
  });
  setView("OFF");
  // Step 10: the calibration guide; its sets one after the other, quietly (the form sends one at a time).
  let cwChain = Promise.resolve(), scopeSt = {}, calSt = {}, lastFrameAt = 0;
  const cwSend = (key, value) => {
    const body = new URLSearchParams({ action: "meter-" + key, text: typeof value === "object" ? JSON.stringify(value) : String(value) });
    cwChain = cwChain.then(() => fetch(`${ID}/command`, { method: "POST", body, headers: { "x-requested-with": "fetch" } })
      .then(async (r) => { if (!r.ok) console.warn("calibration", key, await r.text()); }).catch((e) => console.warn("calibration", key, e)));
  };
  const cwRoot = document.querySelector("[data-calwizard]");
  const cw = cwRoot && typeof CALWIZARD !== "undefined" ? CALWIZARD.create(cwRoot, {
    send: cwSend, state: () => scopeSt, cal: () => calSt, caps, oneCh: one,
    model: (caps.MODEL || "").trim(), shown: () => !!wave && !document.querySelector('[data-view="SCOP"]').hidden,
    lastFrame: () => performance.now() - lastFrameAt < 5000,
  }) : null;
  draw2([]);
  view("");
  const stream = new EventSource("../api/machines/stream");
  stream.onmessage = (event) => {
    const machine = JSON.parse(event.data).find((m) => m.id === ID);
    if (!machine) return;
    if (typeof showState === "function") showState(machine);
    const t = machine.online ? machine.telemetry : null;
    view(t && machine.details ? machine.details.instrument_mode : "");
    if (t && t.problem) set("problem", t.problem); else set("problem", machine.online ? "Waiting for the meter…" : "The agent is offline.");
    const o = t && t.openosc;
    if (!o) return;
    if (o.dmm_result) result(o.dmm_result, o.dmm_temperature_unit);
    if (o.dmm_ranges) rangeList(o.dmm_ranges);
    if (o.dmm_statistics) stats(o.dmm_statistics);
    if (o.dmm_temperature_unit) { const s = document.querySelector('select[data-live-select="unit"]'); if (s && document.activeElement !== s) s.value = o.dmm_temperature_unit.trim().toUpperCase(); }
    if (o.generator) generator(o.generator);
    if (o.scope_state) { scopeSt = o.scope_state; scopeState(o.scope_state); }
    if (o.scope_calibration) calSt = o.scope_calibration;
    if (cw) cw.update();
    if (o.scope_measurements) scopeMeas(o.scope_measurements);
    if (o.scope_analysis) { bodeStat(o.scope_analysis["BODE:STAT?"]); bodeSetup(o.scope_analysis); }
  };
  draw();
})();
"##;

#[cfg(test)]
mod tests {
    use super::*;

    /// measure.js on known signals (measure.check.js), where node is installed.
    #[test]
    fn the_measurement_engine_on_known_signals() {
        let check = concat!(env!("CARGO_MANIFEST_DIR"), "/src/pages/measure.check.js");
        match std::process::Command::new("node").arg(check).output() {
            Ok(out) => assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            ),
            Err(_) => eprintln!("node not found: measure.check.js not run"),
        }
    }

    /// zoyi_gui's decoder tests (decode/*_test.js) through decode/check.js, where node is installed.
    #[test]
    fn the_protocol_decoders_on_known_signals() {
        let check = concat!(env!("CARGO_MANIFEST_DIR"), "/src/pages/decode/check.js");
        match std::process::Command::new("node").arg(check).output() {
            Ok(out) => assert!(
                out.status.success(),
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ),
            Err(_) => eprintln!("node not found: decode/check.js not run"),
        }
    }

    #[test]
    fn the_functions_and_their_conf_words_line_up() {
        assert_eq!(FUNCTIONS.len(), CONF.len());
        assert_eq!(FUNCTIONS[0].0, "V DC");
        assert_eq!(CONF[0], "VOLT:DC");
        assert_eq!(FUNCTIONS[12].0, "Temp");
        assert_eq!(CONF[12], "TEMP");
    }
}
