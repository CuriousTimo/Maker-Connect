//! A measurement's report (#296): what a cell tester's slot did, as kept in the database
//! (crate::store::measurements): the results, a graph of V and A over the whole test, every state
//! the charger went through, and the measurement as a Battery Data Format file. Ours, UI only; the
//! values as the charger sent them.

use crate::store::Store;
use crate::store::measurements::{Measurement, Reading, bdf_csv, bdf_metadata};
use crate::{STYLE, escape, failed};
use axum::{
    Form, Json, Router,
    extract::{Path, State},
    http::{StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};

pub fn routes() -> Router<Store> {
    Router::new()
        .route("/api/machines/{id}/measurements", get(list))
        .route("/measurements/{id}", get(page))
        .route("/measurements/{id}/bdf", get(bdf))
        .route("/measurements/{id}/metadata", get(metadata))
        .route("/measurements/{id}/cell", post(set_cell))
        .route("/api/measurements/{id}/readings", get(readings))
}

/// A machine's measurements, newest first.
async fn list(
    access: crate::access::Access,
    State(store): State<Store>,
    Path(id): Path<String>,
) -> Response {
    match store.measurements(access.space, &id).await {
        Ok(list) => Json(list).into_response(),
        Err(error) => failed(error),
    }
}

/// A measurement's file name, BDF README `:153-155` "Recommended format:
/// `InstitutionCode__CellName__YYYYMMDD_XXX`": the institution ours (`MakerConnect`, not given by
/// BDF), the cell as typed in (`unknown` until then), the day it started, the measurement's number;
/// the extension `.bdf.csv` (crate::store::measurements::bdf_csv).
fn file_stem(m: &Measurement) -> String {
    let date = jiff::Timestamp::from_second(m.started)
        .map(|t| t.strftime("%Y%m%d").to_string())
        .unwrap_or_default();
    let cell: String = m
        .cell
        .as_deref()
        .unwrap_or("unknown")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    format!("MakerConnect__{cell}__{date}_{:03}", m.id)
}

fn download(name: String, kind: &str, body: String) -> Response {
    (
        [
            (header::CONTENT_TYPE, kind.to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
        ],
        body,
    )
        .into_response()
}

/// The measurement as `<stem>.bdf.csv`.
async fn bdf(
    access: crate::access::Access,
    State(store): State<Store>,
    Path(id): Path<i64>,
) -> Response {
    match store.measurement(access.space, id).await {
        Ok(Some((m, readings))) => download(
            format!("{}.bdf.csv", file_stem(&m)),
            "text/csv; charset=utf-8",
            bdf_csv(&readings),
        ),
        Ok(None) => (StatusCode::NOT_FOUND, "no such measurement").into_response(),
        Err(error) => failed(error),
    }
}

/// Its metadata as `<stem>.bdf.metadata.json`, the name batterydf reads beside the `.bdf.csv`.
async fn metadata(
    access: crate::access::Access,
    State(store): State<Store>,
    Path(id): Path<i64>,
) -> Response {
    match store.measurement(access.space, id).await {
        Ok(Some((m, _))) => download(
            format!("{}.bdf.metadata.json", file_stem(&m)),
            "application/json",
            bdf_metadata(&m).to_string(),
        ),
        Ok(None) => (StatusCode::NOT_FOUND, "no such measurement").into_response(),
        Err(error) => failed(error),
    }
}

#[derive(serde::Deserialize)]
struct CellForm {
    cell: String,
}

/// The cell typed in on the report; at most 40 characters (ours, UI only).
async fn set_cell(
    access: crate::access::Access,
    State(store): State<Store>,
    Path(id): Path<i64>,
    Form(form): Form<CellForm>,
) -> Response {
    if form.cell.trim().chars().count() > 40 {
        return (StatusCode::BAD_REQUEST, "at most 40 characters").into_response();
    }
    match store
        .set_measurement_cell(access.space, id, &form.cell)
        .await
    {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => (StatusCode::NOT_FOUND, "no such measurement").into_response(),
        Err(error) => failed(error),
    }
}

/// What a report says of a test, from its readings.
#[derive(Debug, PartialEq)]
struct Summary {
    /// The last discharge's mAh, and its mean current in mA.
    discharged: Option<(f64, i64)>,
    /// The last charge's mAh.
    charged: Option<f64>,
    /// The last ESR measured (ohm).
    esr: Option<f64>,
    /// Each state in turn, with when it began.
    states: Vec<(f64, String)>,
    /// Mean and max temperature (°C) over all `Started Charging` / `Started Discharging` readings.
    temp_charging: Option<(i64, i64)>,
    temp_discharging: Option<(i64, i64)>,
}

/// megacnc 1d4ea31 `tasks.py:78-90` (`cell_test_complete`): `filter(status='Started Charging')`
/// `.aggregate(Avg('temperature'))` and `Max(...)`, the same for `'Started Discharging'`, stored in
/// `IntegerField`s (`models.py:61-64`), which Django 5.0.2 (`requirements.txt:1`) writes as
/// `int(value)` (`django/db/models/fields/__init__.py:2117`): cut toward zero. None where megacnc
/// gives `or 0` (no reading in that state).
fn temps(readings: &[Reading], state: &str) -> Option<(i64, i64)> {
    let t: Vec<f64> = readings
        .iter()
        .filter(|r| r.state == state)
        .map(|r| r.temperature)
        .collect();
    if t.is_empty() {
        return None;
    }
    let mean = t.iter().sum::<f64>() / t.len() as f64;
    let max = t.iter().copied().fold(f64::MIN, f64::max);
    Some((mean.trunc() as i64, max.trunc() as i64))
}

/// Charging and discharging as the charger names them (megacnc `API_README.md:168`, `:176`).
const CHARGING: [&str; 2] = ["Started Charging", "LVC Charging"];
const DISCHARGING: &str = "Started Discharging";

fn summary(readings: &[Reading]) -> Summary {
    let mut states: Vec<(f64, String)> = Vec::new();
    for r in readings {
        if states.last().is_none_or(|(_, s)| *s != r.state) {
            states.push((r.t, r.state.clone()));
        }
    }
    // The last run of a state: its readings.
    let last_run = |pick: &dyn Fn(&str) -> bool| -> Vec<&Reading> {
        let end = readings.iter().rposition(|r| pick(&r.state));
        end.map_or(Vec::new(), |end| {
            let start = readings[..end]
                .iter()
                .rposition(|r| !pick(&r.state))
                .map_or(0, |k| k + 1);
            readings[start..=end].iter().collect()
        })
    };
    let dis = last_run(&|s| s == DISCHARGING);
    let chg = last_run(&|s| CHARGING.contains(&s));
    Summary {
        discharged: dis.last().map(|last| {
            let mean = dis.iter().map(|r| r.current_ma).sum::<i64>() / dis.len() as i64;
            (last.discharge_mah, mean)
        }),
        charged: chg.last().map(|r| r.charge_mah),
        esr: readings.iter().rev().map(|r| r.esr_ohm).find(|e| *e > 0.0),
        states,
        temp_charging: temps(readings, "Started Charging"),
        temp_discharging: temps(readings, DISCHARGING),
    }
}

/// The readings as columns for the page's script: `t` Unix seconds, `v` V, `a` A, `c` °C, `s` the
/// index of the state in `names`. `<` written as `<`, so it can stand inside `<script>`.
fn columns(readings: &[Reading]) -> String {
    let mut names: Vec<&str> = Vec::new();
    let mut s = Vec::with_capacity(readings.len());
    for r in readings {
        let k = names.iter().position(|n| *n == r.state).unwrap_or_else(|| {
            names.push(&r.state);
            names.len() - 1
        });
        s.push(k);
    }
    serde_json::json!({
        "t": readings.iter().map(|r| r.t).collect::<Vec<_>>(),
        "v": readings.iter().map(|r| r.voltage).collect::<Vec<_>>(),
        "a": readings.iter().map(|r| r.current_ma as f64 / 1000.0).collect::<Vec<_>>(),
        "c": readings.iter().map(|r| r.temperature).collect::<Vec<_>>(),
        "s": s,
        "names": names,
    })
    .to_string()
    .replace('<', "\\u003c")
}

/// A measurement's readings as columns (the cell tester's page draws a running one whole).
async fn readings(
    access: crate::access::Access,
    State(store): State<Store>,
    Path(id): Path<i64>,
) -> Response {
    match store.measurement(access.space, id).await {
        Ok(Some((_, readings))) => (
            [(header::CONTENT_TYPE, "application/json")],
            columns(&readings),
        )
            .into_response(),
        Ok(None) => (StatusCode::NOT_FOUND, "no such measurement").into_response(),
        Err(error) => failed(error),
    }
}

/// Seconds as "3 h 35 min".
fn duration(seconds: f64) -> String {
    let m = (seconds / 60.0).round() as i64;
    match (m / 60, m % 60) {
        (0, m) => format!("{m} min"),
        (h, m) => format!("{h} h {m} min"),
    }
}

async fn page(
    access: crate::access::Access,
    State(store): State<Store>,
    Path(id): Path<i64>,
) -> Response {
    let (m, readings) = match store.measurement(access.space, id).await {
        Ok(Some(found)) => found,
        Ok(None) => return (StatusCode::NOT_FOUND, "no such measurement").into_response(),
        Err(error) => return failed(error),
    };
    let space = store.space_name(access.space).await.unwrap_or_default();
    let machine = match store.machine(access.space, &m.device_id).await {
        Ok(Some(machine)) => machine.name,
        _ => m.device_id.clone(),
    };
    let s = summary(&readings);
    let stat = |label: &str, value: String, note: String| {
        format!(
            "<div class=\"stat card\"><span>{}</span><b>{}</b><small>{}</small></div>",
            escape(label),
            escape(&value),
            escape(&note)
        )
    };
    let span = match (readings.first(), readings.last()) {
        (Some(a), Some(b)) => b.t - a.t,
        _ => 0.0,
    };
    let mut stats = String::new();
    stats += &match s.discharged {
        Some((mah, ma)) => stat(
            "Discharge capacity",
            format!("{mah:.0} mAh"),
            format!("at {} mA", ma.abs()),
        ),
        None => stat("Discharge capacity", "–".into(), "no discharge yet".into()),
    };
    stats += &match s.esr {
        Some(esr) => stat(
            "ESR (DC)",
            format!("{:.0} mΩ", esr * 1000.0),
            "as the charger measured".into(),
        ),
        None => stat("ESR (DC)", "–".into(), "not measured yet".into()),
    };
    stats += &match s.charged {
        Some(mah) => stat(
            "Charge capacity",
            format!("{mah:.0} mAh"),
            "last charge".into(),
        ),
        None => stat("Charge capacity", "–".into(), "no charge yet".into()),
    };
    let temp = |t: Option<(i64, i64)>, none: &str| {
        t.map_or(none.to_owned(), |(mean, max)| format!("{mean} / {max} °C"))
    };
    stats += &stat(
        "Temperature (mean / max)",
        temp(s.temp_discharging, "no discharge"),
        format!("charging {}", temp(s.temp_charging, "no charge")),
    );
    stats += &stat(
        "Duration",
        duration(span),
        format!("{} readings", readings.len()),
    );
    let (status, status_class) = match m.ended {
        None => ("Running", "busy"),
        Some(_) => ("Done", "idle"),
    };
    let cell = m.cell.as_deref().unwrap_or("");
    let title = if cell.is_empty() {
        format!("Measurement {id}")
    } else {
        format!("Cell {cell}")
    };
    Html(format!(
        r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title_text} · Maker Connect</title>
<link rel="icon" href="../logo.svg" type="image/svg+xml">
<style>
{STYLE}
.rp-head {{ display: flex; flex-wrap: wrap; gap: var(--s-3); align-items: flex-end; justify-content: space-between; margin-bottom: var(--s-4); }}
.rp-head h1 {{ display: flex; align-items: center; gap: var(--s-3); flex-wrap: wrap; margin: 0; }}
.rp-head p {{ margin: var(--s-1) 0 0; color: var(--muted); font-size: var(--fs-2); }}
.rp-head .btns {{ display: flex; gap: var(--s-2); flex-wrap: wrap; }}
.report .stats > .card + .card {{ margin-top: 0; }}
.rp-key i {{ display: inline-block; width: 10px; height: 10px; margin: 0 4px 0 8px; vertical-align: -1px; }}
.report .stat small {{ display: block; color: var(--muted); font-size: var(--fs-1); margin-top: 2px; }}
.report .stat b {{ font-size: var(--fs-5); }}
.rp-cols {{ display: grid; gap: var(--s-4); grid-template-columns: minmax(0, 1fr) 300px; align-items: start; }}
@media (max-width: 999px) {{ .rp-cols {{ grid-template-columns: minmax(0, 1fr); }} }}
.rp-read {{ display: flex; flex-wrap: wrap; gap: 2px var(--s-4); min-height: 1.5em; font-size: var(--fs-2); font-variant-numeric: tabular-nums; margin: 0 0 var(--s-2); }}
.rp-read b {{ font-weight: 600; }}
.rp-read .k {{ display: inline-block; width: 10px; height: 3px; vertical-align: middle; margin-right: 4px; }}
.rp-chart svg {{ display: block; width: 100%; touch-action: pan-y; }}
.rp-chart text {{ font: 11px var(--font); fill: var(--muted); font-variant-numeric: tabular-nums; }}
.rp-chart .ttl {{ font-weight: 600; fill: var(--ink); }}
.rp-phases {{ font-size: var(--fs-2); }}
.rp-phases td {{ padding: 6px 4px; }}
.rp-phases td:last-child {{ text-align: right; color: var(--muted); white-space: nowrap; font-variant-numeric: tabular-nums; }}
.rp-phases i {{ display: inline-block; width: 10px; height: 10px; margin-right: 6px; vertical-align: -1px; }}
.rp-cell {{ display: flex; gap: var(--s-2); }}
.rp-cell input {{ flex: 1; min-width: 0; }}
</style>
</head>
<body>
{header}
<main id="main" tabindex="-1" class="report">
  <p class="crumbs"><a href="../machines">Machines</a> › <a href="../machines/{device}">{machine}</a> › Measurement {id}</p>
  <div class="rp-head">
    <div><h1>{title_text} <span class="st {status_class}">{status}</span></h1>
    <p>Measurement {id} · {machine}, slot {slot} · <time data-t="{started}"></time>{ended}</p></div>
    <div class="btns"><a class="btn primary" href="{id}/bdf" download>Download .bdf.csv</a><a class="btn" href="{id}/metadata" download>Metadata .json</a></div>
  </div>
  <div class="stats">{stats}</div>
  <div class="rp-cols">
    <div class="card rp-chart">
      <p class="rp-read" data-read aria-live="off"></p>
      <svg data-chart role="img" aria-label="Voltage, current and temperature over the measurement, with its phases"></svg>
      <p class="hint rp-key">Shaded:<i style="background: var(--st-info); opacity: .35"></i>charging<i style="background: var(--st-warn); opacity: .35"></i>discharging. The readings the charger sent (each 5 s) while a test runs, as megacnc keeps them; point at the graph for the values.</p>
    </div>
    <div>
      <div class="card"><h3>Phases</h3><table class="rp-phases" data-phases></table></div>
      {profile}
      <div class="card"><h3><label for="cell">Cell</label></h3>
        <form class="rp-cell" data-cell><input id="cell" name="cell" maxlength="40" value="{cell}" placeholder="e.g. the sticker's ID"><button class="btn">Save</button></form>
        <span class="status" data-cell-state role="status"></span>
        <p class="hint">Names the file (BDF's CellName) and its metadata.</p>
      </div>
    </div>
  </div>
</main>
<script type="application/json" id="data">{data}</script>
<script>
{SCRIPT}
document.querySelector("[data-cell]").addEventListener("submit", async (e) => {{
  e.preventDefault();
  const said = document.querySelector("[data-cell-state]");
  const r = await fetch("{id}/cell", {{ method: "POST", body: new URLSearchParams(new FormData(e.target)), headers: {{ "x-requested-with": "fetch" }} }});
  said.className = "status " + (r.ok ? "ok" : "bad");
  said.textContent = r.ok ? "Saved" : await r.text();
  if (r.ok) location.reload();
}});
</script>
</body>
</html>
"##,
        title_text = escape(&title),
        header = crate::header(&space, "../", "machines"),
        device = escape(&m.device_id),
        machine = escape(&machine),
        slot = m.slot,
        started = m.started,
        ended = m
            .ended
            .map_or(String::new(), |t| format!(" – <time data-t=\"{t}\"></time>")),
        cell = escape(cell),
        profile = profile_card(m.profile.as_ref()),
        data = columns(&readings),
    ))
    .into_response()
}

/// The charger's profile for the slot as read at the mCap start: megacnc's fields and labels
/// (1d4ea31 `megacellcnc_views.py:962-970`, `templates/megacellcnc/devices.html:309-408`), the
/// voltages from mV as megacnc's `round(dev_data[n] / 1000, 2)`; the name `[1]` as sent (megacnc
/// does not use it). Nothing when none was read.
fn profile_card(profile: Option<&serde_json::Value>) -> String {
    let Some(p) = profile.and_then(|p| p.as_array()) else {
        return String::new();
    };
    let num = |i: usize| p.get(i).and_then(|v| v.as_f64());
    let volt = |i: usize| num(i).map(|v| format!("{:.2} V", v / 1000.0));
    let plain = |i: usize, unit: &str| num(i).map(|v| format!("{v}{unit}"));
    let mode = num(11).map(|m| match m as i64 {
        0 => "Constant Current".to_owned(),
        1 => "Constant Voltage".to_owned(),
        2 => "Constant Resistance".to_owned(),
        other => format!("unknown ({other})"),
    });
    let rows = [
        ("Max Voltage", volt(2)),
        ("Store Voltage", volt(4)),
        ("Min Voltage", volt(3)),
        ("Chg Crnt", plain(6, " mA")),
        ("Dischg Crnt", plain(9, " mA")),
        ("Max Temp °C", plain(12, "")),
        ("Cycles", plain(15, "")),
        ("Chg Timeout", plain(14, " min")),
        ("PreChg Curr", plain(7, "")),
        ("End Curr", plain(8, "")),
        ("Dchg Res", plain(10, " Ω")),
        ("Discharge Mode", mode),
        ("Max Low Volt Time", plain(13, " min")),
        ("Max Capacity", plain(5, "")),
    ];
    let body: String = rows
        .iter()
        .map(|(k, v)| {
            format!(
                "<tr><td>{}</td><td>{}</td></tr>",
                escape(k),
                escape(v.as_deref().unwrap_or("–"))
            )
        })
        .collect();
    let name = p.get(1).and_then(|v| v.as_str()).unwrap_or("");
    format!(
        "<div class=\"card\"><h3>Test profile</h3><p class=\"hint\">{}</p><table class=\"rp-phases\">{body}</table><p class=\"hint\">As the charger had it when the capacity test started.</p></div>",
        escape(name)
    )
}

/// The report's graph: voltage, current and temperature in three bands over one time axis, the
/// charging and discharging phases shaded behind them, and the values under the pointer.
const SCRIPT: &str = r##"(() => {
  const D = JSON.parse(document.getElementById("data").textContent);
  const n = D.t.length, svg = document.querySelector("[data-chart]"), read = document.querySelector("[data-read]");
  const css = (v) => getComputedStyle(document.body).getPropertyValue(v).trim();
  const fmtT = (t, sec) => new Date(t * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: sec ? "2-digit" : undefined });
  for (const el of document.querySelectorAll("time[data-t]")) {
    const d = new Date(+el.dataset.t * 1000);
    el.textContent = d.toLocaleString([], { dateStyle: "medium", timeStyle: "short" });
  }
  const dur = (s) => { if (s < 60) return `${Math.round(s)} s`; const m = Math.round(s / 60); return m < 60 ? `${m} min` : `${m / 60 | 0} h ${m % 60} min`; };
  // The charger's state names (megacnc API_README.md): charging, discharging, the rest.
  const kind = (name) => /Charging/.test(name) ? "chg" : /Discharging/.test(name) ? "dis" : "";
  const KC = { chg: "--st-info", dis: "--st-warn" };
  const runs = [];
  for (let i = 0; i < n; i++) if (!runs.length || D.s[i] !== runs[runs.length - 1].s) runs.push({ s: D.s[i], a: i, b: i }); else runs[runs.length - 1].b = i;
  document.querySelector("[data-phases]").innerHTML = runs.map((r, k) => {
    const end = k + 1 < runs.length ? D.t[runs[k + 1].a] : D.t[r.b];
    const c = KC[kind(D.names[r.s])];
    return `<tr><td><i style="background:${c ? `var(${c})` : "var(--line-strong)"}"></i>${D.names[r.s].replace(/[&<>]/g, "")}</td><td>${fmtT(D.t[r.a])}</td><td>${dur(end - D.t[r.a])}</td></tr>`;
  }).join("");
  if (n < 2) { svg.outerHTML = '<p class="muted">Not enough readings for a graph yet.</p>'; return; }
  const BANDS = [["Voltage", "V", D.v, 2, "--accent-text"], ["Current", "A", D.a, 2, "--ink"], ["Temperature", "°C", D.c, 1, "--st-bad"]];
  const nice = (lo, hi) => {
    if (hi === lo) { lo -= 1; hi += 1; }
    const raw = (hi - lo) / 3, p = 10 ** Math.floor(Math.log10(raw)), step = [1, 2, 2.5, 5, 10].map((m) => m * p).find((s) => s >= raw);
    const a = Math.floor(lo / step) * step, b = Math.ceil(hi / step) * step, ticks = [];
    for (let v = a; v <= b + step / 2; v += step) ticks.push(+v.toFixed(6));
    return { a, b, ticks };
  };
  const t0 = D.t[0], t1 = D.t[n - 1];
  let W, x, geo;
  function draw() {
    W = svg.clientWidth || 600;
    const L = 46, R = 12, TOP = 22, BH = W < 500 ? 96 : 130, GAP = 36, H = TOP + 3 * BH + 2 * GAP + 22;
    svg.setAttribute("viewBox", `0 0 ${W} ${H}`); svg.setAttribute("height", H);
    x = (t) => L + (W - L - R) * (t - t0) / (t1 - t0);
    let g = "";
    // Phases behind everything.
    for (const r of runs) {
      const c = KC[kind(D.names[r.s])]; if (!c) continue;
      const xa = x(D.t[r.a]), xb = x(runs[runs.indexOf(r) + 1] ? D.t[runs[runs.indexOf(r) + 1].a] : D.t[r.b]);
      g += `<rect x="${xa}" y="${TOP}" width="${Math.max(1, xb - xa)}" height="${3 * BH + 2 * GAP}" fill="${css(c)}" fill-opacity=".12"/>`;
    }
    // Hours (or 10 minutes for a short one) across all bands.
    const span = t1 - t0, step = span > 4 * 3600 ? 3600 : span > 2 * 3600 ? 1800 : span > 1800 ? 600 : 60;
    for (let s = 0; s <= span; s += step) {
      const xx = x(t0 + s);
      g += `<line x1="${xx}" x2="${xx}" y1="${TOP}" y2="${TOP + 3 * BH + 2 * GAP}" stroke="${css("--line")}"/>`;
      g += `<text x="${xx}" y="${H - 4}" text-anchor="middle">${s % 3600 ? `${s / 3600 | 0}:${String(s % 3600 / 60).padStart(2, "0")}` : `${s / 3600} h`}</text>`;
    }
    geo = BANDS.map(([name, unit, vals, p, col], k) => {
      const top = TOP + k * (BH + GAP), lo = Math.min(...vals), hi = Math.max(...vals), sc = nice(lo, hi);
      const y = (v) => top + BH * (1 - (v - sc.a) / (sc.b - sc.a));
      for (const v of sc.ticks) g += `<line x1="${L}" x2="${W - R}" y1="${y(v)}" y2="${y(v)}" stroke="${css("--line")}"/><text x="${L - 6}" y="${y(v) + 4}" text-anchor="end">${v}</text>`;
      g += `<text class="ttl" x="${L}" y="${top - 8}">${name} (${unit})</text>`;
      let d = "";
      for (let i = 0; i < n; i++) d += `${i ? "L" : "M"}${x(D.t[i]).toFixed(1)},${y(vals[i]).toFixed(1)}`;
      g += `<path d="${d}" fill="none" stroke="${css(col)}" stroke-width="1.5" stroke-linejoin="round"/>`;
      return { y, vals, p, unit, col, name };
    });
    g += `<line data-x y1="${TOP}" y2="${TOP + 3 * BH + 2 * GAP}" stroke="${css("--ink")}" stroke-opacity=".5" visibility="hidden"/>`;
    g += geo.map((b, k) => `<circle data-dot="${k}" r="3.5" fill="${css(b.col)}" visibility="hidden"/>`).join("");
    svg.innerHTML = g;
    show(n - 1, false);
  }
  function show(i, on) {
    read.innerHTML = `<span><b>${fmtT(D.t[i], true)}</b> · ${dur(D.t[i] - t0)}</span>` +
      geo.map((b) => `<span><i class="k" style="background:${css(b.col)}"></i>${b.vals[i].toFixed(b.p)} ${b.unit}</span>`).join("") +
      `<span class="muted">${D.names[D.s[i]].replace(/[&<>]/g, "")}</span>`;
    const line = svg.querySelector("[data-x]"), xx = x(D.t[i]);
    line.setAttribute("x1", xx); line.setAttribute("x2", xx); line.setAttribute("visibility", on ? "visible" : "hidden");
    geo.forEach((b, k) => { const c = svg.querySelector(`[data-dot="${k}"]`); c.setAttribute("cx", xx); c.setAttribute("cy", b.y(b.vals[i])); c.setAttribute("visibility", on ? "visible" : "hidden"); });
  }
  svg.addEventListener("pointermove", (e) => {
    const r = svg.getBoundingClientRect(), t = t0 + (t1 - t0) * (((e.clientX - r.left) * W / r.width - 46) / (W - 58));
    let lo = 0, hi = n - 1;
    while (hi - lo > 1) { const m = (lo + hi) >> 1; if (D.t[m] < t) lo = m; else hi = m; }
    show(Math.abs(D.t[lo] - t) < Math.abs(D.t[hi] - t) ? lo : hi, true);
  });
  svg.addEventListener("pointerleave", () => show(n - 1, false));
  draw();
  new ResizeObserver(() => { if (Math.abs(svg.clientWidth - W) > 4) draw(); }).observe(svg);
})();
"##;

#[cfg(test)]
mod tests {
    use super::*;

    /// The profile .70 sent (2026-12-04) on the report, as megacnc's config page shows it.
    #[test]
    fn the_profile_as_megacnc_shows_it() {
        let p = serde_json::json!([
            2, "Li-Ion-1", 4240, 2800, 3700, 5000, 1000, 128, 128, 1000, 1.0, 0, 50, 120, 240, 1
        ]);
        let card = profile_card(Some(&p));
        for row in [
            "<td>Max Voltage</td><td>4.24 V</td>",
            "<td>Store Voltage</td><td>3.70 V</td>",
            "<td>Min Voltage</td><td>2.80 V</td>",
            "<td>Discharge Mode</td><td>Constant Current</td>",
            "<td>Chg Timeout</td><td>240 min</td>",
            "Li-Ion-1",
        ] {
            assert!(card.contains(row), "{row} in {card}");
        }
        assert_eq!(profile_card(None), "");
    }

    fn r(t: f64, state: &str, ma: i64, cap: f64, cca: f64, esr: f64) -> Reading {
        Reading {
            t,
            voltage: 3.5,
            current_ma: ma,
            discharge_mah: cap,
            charge_mah: cca,
            state: state.to_owned(),
            esr_ohm: esr,
            temperature: 6.0,
            cycles: 0,
        }
    }

    #[test]
    fn temperatures_as_megacnc_cell_test_complete() {
        let t = |state: &str, c: f64| Reading {
            temperature: c,
            ..r(0.0, state, 0, 0.0, 0.0, 0.0)
        };
        let rows = [
            t("Started Charging", 6.4),
            t("Started Charging", 7.9),
            t("LVC Charging", 30.0),
            t("Cooldown", 40.0),
            t("Started Discharging", -0.97),
            t("Started Discharging", -0.5),
        ];
        // mean 7.15 -> 7, max 7.9 -> 7; mean -0.735 -> 0, max -0.5 -> 0 (int() cuts toward zero)
        assert_eq!(temps(&rows, "Started Charging"), Some((7, 7)));
        assert_eq!(temps(&rows, DISCHARGING), Some((0, 0)));
        assert_eq!(temps(&rows[2..4], "Started Charging"), None);
    }

    #[test]
    fn a_report_takes_the_last_charge_and_discharge() {
        let rows = [
            r(0.0, "Started Charging", 500, 0.0, 100.0, 0.0),
            r(5.0, "Started Charging", 400, 0.0, 531.0, 0.0),
            r(10.0, "ESR Reading", -900, 0.0, 531.0, 0.0),
            r(15.0, "Started Discharging", -900, 500.0, 0.0, 0.66),
            r(20.0, "Started Discharging", -800, 960.0, 0.0, 0.66),
            r(25.0, "Stored", 0, 960.0, 0.0, 0.66),
        ];
        let s = summary(&rows);
        assert_eq!(s.discharged, Some((960.0, -850)));
        assert_eq!(s.charged, Some(531.0));
        assert_eq!(s.esr, Some(0.66));
        assert_eq!(s.temp_charging, Some((6, 6)));
        assert_eq!(s.temp_discharging, Some((6, 6)));
        let names: Vec<&str> = s.states.iter().map(|(_, s)| s.as_str()).collect();
        assert_eq!(
            names,
            [
                "Started Charging",
                "ESR Reading",
                "Started Discharging",
                "Stored"
            ]
        );
    }
}
