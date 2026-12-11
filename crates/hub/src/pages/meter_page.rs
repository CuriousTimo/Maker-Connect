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
  <div data-view="SCOP" hidden><div class="card"><p>The meter is in Scope. The scope page comes with a later step.</p></div></div>
  <div data-view="" hidden><div class="card"><p data-m="problem">Waiting for the meter…</p></div></div>
  </section>
  <section class="tab" id="settings" role="tabpanel" hidden>
{settings}
  </section>
</main>
<script>
{SCRIPT}</script>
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
        settings = machine_page::settings(machine, move_to, false),
    )
}

/// The page's script: the meter's answers from the machines' stream, read as zoyi_gui reads them
/// (`dmmpanel.cpp:344-492`, `genpanel.cpp:162-177`, `:202-275`), and the trend of what it saw.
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
  for (const o of document.querySelectorAll('select[data-live-select="SOUR:FUNC?"] option')) if (pin && o.value !== "SQU") o.disabled = true;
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
  }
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
  };
  draw();
})();
"##;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_functions_and_their_conf_words_line_up() {
        assert_eq!(FUNCTIONS.len(), CONF.len());
        assert_eq!(FUNCTIONS[0].0, "V DC");
        assert_eq!(CONF[0], "VOLT:DC");
        assert_eq!(FUNCTIONS[12].0, "Temp");
        assert_eq!(CONF[12], "TEMP");
    }
}
