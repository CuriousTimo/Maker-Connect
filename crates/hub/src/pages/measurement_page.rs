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
        .route("/api/measurements/{id}/print", get(print))
        .route("/api/cell-printers", get(cell_printers))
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

/// megacnc's chart timeframes (`chart-timeframe.js:7`, `OPTIONS = ['5m', '1m', '30s', '10s']`) and
/// their buckets in seconds (`megacellcnc_views.py:1282-1289`); 5m first, its default.
const TIMEFRAMES: [(&str, i64); 4] = [("5m", 300), ("1m", 60), ("30s", 30), ("10s", 10)];

/// One timeframe of the graph: bucket start (Unix seconds), V, mA, °C.
#[derive(Debug, Default, PartialEq, serde::Serialize)]
struct History {
    t: Vec<i64>,
    volts: Vec<f64>,
    current: Vec<f64>,
    temp: Vec<i64>,
}

/// megacnc 1d4ea31 `get_history` (`megacellcnc_views.py:1258-1316`, pandas >= 2.2.2), ported:
/// `df.resample(freq).mean()` of voltage, current (mA, as `AmP`) and temperature; the empty buckets
/// dropped (`dropna(subset=["voltage", "current"])`); `round(2)`, `round(2)`, `round(0).astype(int)`.
///
/// - Buckets: pandas puts them on the local day's midnight (`tz_convert(local_timezone)`, origin
///   `start_day`); every zone's offset is a whole number of 5 minutes, so that is the bucket floored
///   on Unix time, the same in every zone (scripts/megacell-history-check.py runs it in three).
/// - The mean: pandas' `group_mean` sums with Kahan's compensation (`_libs/groupby.pyx`), then
///   divides by the count; numpy's `round` is `rint(x * 10**n) / 10**n`, ties to even.
/// - The temperature's `ffill().bfill().fillna(0)` and the last `dropna()` change nothing here: a
///   reading always has all three (`measurement_sample`'s columns are NOT NULL).
/// - An unknown timeframe is 5m (`else: resampled_df = df.resample("5min").mean()`); `rt_10s` (the
///   last 30 minutes, megacnc's realtime chart) is not ported: the report has no realtime chart.
fn history(readings: &[Reading], timeframe: &str) -> History {
    let step = TIMEFRAMES
        .iter()
        .find(|(name, _)| *name == timeframe)
        .map_or(300, |(_, s)| *s);
    // Kahan's sum as pandas' group_mean: (sum, compensation).
    fn add(acc: &mut (f64, f64), val: f64) {
        let y = val - acc.1;
        let t = acc.0 + y;
        acc.1 = t - acc.0 - y;
        acc.0 = t;
    }
    let rint = |x: f64, n: i32| (x * 10f64.powi(n)).round_ties_even() / 10f64.powi(n);
    let mut out = History::default();
    let mut k = 0;
    while k < readings.len() {
        let bucket = (readings[k].t.floor() as i64).div_euclid(step) * step;
        let (mut v, mut a, mut c, mut n) = ((0.0, 0.0), (0.0, 0.0), (0.0, 0.0), 0.0);
        while k < readings.len() && (readings[k].t.floor() as i64).div_euclid(step) * step == bucket
        {
            add(&mut v, readings[k].voltage);
            add(&mut a, readings[k].current_ma as f64);
            add(&mut c, readings[k].temperature);
            n += 1.0;
            k += 1;
        }
        out.t.push(bucket);
        out.volts.push(rint(v.0 / n, 2));
        out.current.push(rint(a.0 / n, 2));
        out.temp.push(rint(c.0 / n, 0) as i64);
    }
    out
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

/// The state megacnc's pills name "Stored" (`cells_page.rs` `PILLS`): the cell is at its store
/// voltage.
const STORED: &str = "Stored";

/// What a cell's sticker and receipt print (ours, UI only; `cellprint.js` draws them): the report's
/// values, plus the first reading's voltage, the last "Stored" reading's voltage (none when the
/// cell never got there), the last reading's cycles, the phases and the 5-minute graph.
#[derive(Debug, PartialEq, serde::Serialize)]
struct Print {
    id: i64,
    cell: Option<String>,
    machine: String,
    slot: i32,
    started: i64,
    ended: Option<i64>,
    /// mAh and the mean mA of the last discharge.
    discharged: Option<(f64, i64)>,
    charged: Option<f64>,
    esr_mohm: Option<f64>,
    /// Mean and max °C.
    temp_discharging: Option<(i64, i64)>,
    temp_charging: Option<(i64, i64)>,
    /// From the first reading to the last, in seconds.
    duration: f64,
    start_v: Option<f64>,
    stored_v: Option<f64>,
    cycles: Option<i64>,
    phases: Vec<Phase>,
    volts: Vec<(i64, f64)>,
}

#[derive(Debug, PartialEq, serde::Serialize)]
struct Phase {
    state: String,
    t: f64,
    seconds: f64,
    /// "chg", "dis" or "": as the report shades them (any state with Charging or Discharging in
    /// its name).
    kind: &'static str,
}

fn print_data(m: &Measurement, readings: &[Reading], machine: String) -> Print {
    let s = summary(readings);
    let end = readings.last().map_or(0.0, |r| r.t);
    let phases = s
        .states
        .iter()
        .enumerate()
        .map(|(k, (t, state))| Phase {
            state: state.clone(),
            t: *t,
            seconds: s.states.get(k + 1).map_or(end, |(next, _)| *next) - t,
            kind: if state.contains("Discharging") {
                "dis"
            } else if state.contains("Charging") {
                "chg"
            } else {
                ""
            },
        })
        .collect();
    let h = history(readings, "5m");
    Print {
        id: m.id,
        cell: m.cell.clone(),
        machine,
        slot: m.slot,
        started: m.started,
        ended: m.ended,
        discharged: s.discharged,
        charged: s.charged,
        esr_mohm: s.esr.map(|e| (e * 1000.0).round()),
        temp_discharging: s.temp_discharging,
        temp_charging: s.temp_charging,
        duration: match (readings.first(), readings.last()) {
            (Some(a), Some(b)) => b.t - a.t,
            _ => 0.0,
        },
        start_v: readings.first().map(|r| r.voltage),
        stored_v: readings
            .iter()
            .rev()
            .find(|r| r.state == STORED)
            .map(|r| r.voltage),
        cycles: readings.last().map(|r| r.cycles),
        phases,
        volts: h.t.into_iter().zip(h.volts).collect(),
    }
}

/// A measurement as its sticker and receipt print it (`print_data`).
async fn print(
    access: crate::access::Access,
    State(store): State<Store>,
    Path(id): Path<i64>,
) -> Response {
    let (m, readings) = match store.measurement(access.space, id).await {
        Ok(Some(found)) => found,
        Ok(None) => return (StatusCode::NOT_FOUND, "no such measurement").into_response(),
        Err(error) => return failed(error),
    };
    let machine = match store.machine(access.space, &m.device_id).await {
        Ok(Some(machine)) => machine.name,
        _ => m.device_id.clone(),
    };
    Json(print_data(&m, &readings, machine)).into_response()
}

/// The printers for a cell's sticker and receipt (`print_printers`), for the cell tester's page.
async fn cell_printers(access: crate::access::Access, State(store): State<Store>) -> Response {
    (
        [(header::CONTENT_TYPE, "application/json")],
        print_printers(&store, access.space).await,
    )
        .into_response()
}

/// The space's label printers that print a page of their roll (a LabelWriter, the Star), with the
/// roll loaded (`labelwriter_page::roll_json`: its dots, the labels on it, its dpi), for
/// `cellprint.js`; `<` escaped, so it can stand inside `<script>`. Ours, UI only.
pub(crate) async fn print_printers(store: &Store, space: i64) -> String {
    let machines = store.machines(space).await.unwrap_or_default();
    let list: Vec<serde_json::Value> = machines
        .iter()
        .filter(|m| m.kind == maker_connect_protocol::MachineKind::Label)
        .filter_map(|m| {
            let profile = crate::profiles::find(m.profile.as_deref()?);
            if !crate::profiles::ppd_page_printer(profile) {
                return None;
            }
            let roll = crate::pages::labelwriter_page::roll_json(profile, m);
            Some(serde_json::json!({
                "id": m.id,
                "name": m.name,
                "receipt": m.profile.as_deref().is_some_and(|p| p.starts_with("star/")),
                "roll": serde_json::from_str::<serde_json::Value>(&roll).ok()?,
                // A receipt is drawn on the shortest of the Star's pages it fits (`star_page_of`).
                "pages": profile.and_then(|p| p.firmware.as_deref()).filter(|f| *f == "star-tsp143").map(|_| crate::profiles::star_page_lengths()),
            }))
        })
        .collect();
    serde_json::to_string(&list)
        .unwrap_or_else(|_| "[]".to_owned())
        .replace('<', "\\u003c")
}

/// megacnc's names of the timeframes (`chart-timeframe.js` `optionTags`, less its "(default, fast)"
/// and "(dense)" notes).
fn tf_label(tf: &str) -> &'static str {
    match tf {
        "1m" => "1 min",
        "30s" => "30 sec",
        "10s" => "10 sec",
        _ => "5 min",
    }
}

#[derive(serde::Deserialize)]
struct PageQuery {
    /// The graph's timeframe (`TIMEFRAMES`); 5m when none or another.
    tf: Option<String>,
}

/// megacnc's `formatDuration` (`static/megacellcnc/js/database.js:29-48`), seconds as
/// "2 hours, 3 minutes, 5 seconds".
fn format_duration(seconds: f64) -> String {
    let mut s = seconds;
    let days = (s / 86400.0).floor();
    s %= 86400.0;
    let hours = (s / 3600.0).floor();
    s %= 3600.0;
    let minutes = (s / 60.0).floor();
    s %= 60.0;
    // JS Math.round: half up.
    let s = (s + 0.5).floor();
    let mut parts = Vec::new();
    let plural = |n: f64, unit: &str| format!("{n} {unit}{}", if n > 1.0 { "s" } else { "" });
    if days > 0.0 {
        parts.push(plural(days, "day"));
    }
    if hours > 0.0 {
        parts.push(plural(hours, "hour"));
    }
    if minutes > 0.0 {
        parts.push(plural(minutes, "minute"));
    }
    if s > 0.0 || parts.is_empty() {
        parts.push(format!("{s} second{}", if s != 1.0 { "s" } else { "" }));
    }
    parts.join(", ")
}

/// The totals megacnc keeps of a test (crate::store::measurements::Totals), with the labels of its
/// cell details (`database.js:388-404`); "not recorded" on a measurement from before they were kept.
fn totals_card(m: &Measurement) -> String {
    let t = &m.totals;
    let num = |v: Option<f64>, unit: &str| v.map(|v| format!("{v}{unit}"));
    let int = |v: Option<i32>| v.map(|v| format!("{v} °C"));
    let rows = [
        ("Capacity", num(t.capacity, " mAh")),
        ("ESR", num(t.esr, " Ohms")),
        ("Cycles", t.cycles_count.map(|c| c.to_string())),
        ("Temp Before Test", int(t.temp_before_test)),
        ("Avg Temp Charging", int(t.avg_temp_charging)),
        ("Avg Temp Discharging", int(t.avg_temp_discharging)),
        ("Max Temp Charging", int(t.max_temp_charging)),
        ("Max Temp Discharging", int(t.max_temp_discharging)),
        ("Test Length", t.test_duration.map(format_duration)),
        ("Charge Duration", t.charge_duration.map(format_duration)),
        (
            "Discharge Duration",
            t.discharge_duration.map(format_duration),
        ),
    ];
    let body: String = rows
        .iter()
        .map(|(k, v)| {
            format!(
                "<tr><td>{}</td><td>{}</td></tr>",
                escape(k),
                escape(v.as_deref().unwrap_or("not recorded"))
            )
        })
        .collect();
    let note = if m.ended.is_some() {
        "As megacnc keeps a cell: the last reading's values; the temperatures when the cell was taken out."
    } else {
        "As megacnc keeps a cell: the last reading's values; the temperatures follow when the cell is taken out."
    };
    format!(
        "<div class=\"card\"><h3>Test totals</h3><table class=\"rp-phases\">{body}</table><p class=\"hint\">{note}</p></div>"
    )
}

async fn page(
    access: crate::access::Access,
    State(store): State<Store>,
    Path(id): Path<i64>,
    axum::extract::Query(q): axum::extract::Query<PageQuery>,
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
    let printers = print_printers(&store, access.space).await;
    let tf = TIMEFRAMES
        .iter()
        .find(|(name, _)| Some(*name) == q.tf.as_deref())
        .map_or("5m", |(name, _)| name);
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
.rp-tf {{ display: flex; gap: var(--s-2); align-items: center; font-size: var(--fs-2); margin: 0 0 var(--s-2); }}
.rp-print-only {{ display: none; }}
@media print {{
  .skip, .top, .side, .bottom, .toast, .crumbs, .rp-head .btns, .rp-tf, .rp-cellcard, .rp-read {{ display: none !important; }}
  .rp-print-only {{ display: block; }}
  body {{ background: #fff; }}
  main {{ margin: 0; padding: 0; max-width: none; }}
  .rp-cols {{ grid-template-columns: minmax(0, 1fr); }}
  .stats {{ grid-template-columns: repeat(5, minmax(0, 1fr)); }}
  .card, .stat {{ break-inside: avoid; }}
  .report .stat b {{ font-size: var(--fs-4); }}
}}
</style>
</head>
<body>
{header}
<main id="main" tabindex="-1" class="report">
  <p class="crumbs"><a href="../machines">Machines</a> › <a href="../machines/{device}">{machine}</a> › Measurement {id}</p>
  <div class="rp-head">
    <div><h1>{title_text} <span class="st {status_class}">{status}</span></h1>
    <p>Measurement {id} · {machine}, slot {slot} · <time data-t="{started}"></time>{ended}</p></div>
    <div class="btns"><button class="btn" type="button" data-sticker>Sticker</button><button class="btn" type="button" data-receipt>Receipt</button><button class="btn" type="button" data-print>Print</button><a class="btn primary" href="{id}/bdf" download>Download .bdf.csv</a><a class="btn" href="{id}/metadata" download>Metadata .json</a></div>
  </div>
  <div class="stats">{stats}</div>
  <div class="rp-cols">
    <div class="card rp-chart">
      <form class="rp-tf" method="get"><label for="tf">Each point is the mean over</label><select id="tf" name="tf" data-tf>{tf_options}</select></form>
      <p class="rp-print-only hint">Each point is the mean over {tf_label}.</p>
      <p class="rp-read" data-read aria-live="off"></p>
      <svg data-chart role="img" aria-label="Voltage, current and temperature over the measurement on one chart, with its phases"></svg>
      <p class="hint rp-key">Shaded:<i style="background: var(--st-info); opacity: .35"></i>charging<i style="background: var(--st-warn); opacity: .35"></i>discharging. The charger's readings (each 5 s) as megacnc keeps and charts them: the mean per period, voltage on the left axis, current (mA) and temperature on the right.</p>
    </div>
    <div>
      {totals}
      <div class="card"><h3>Phases</h3><table class="rp-phases" data-phases></table></div>
      {profile}
      <div class="card rp-cellcard"><h3><label for="cell">Cell</label></h3>
        <form class="rp-cell" data-cell><input id="cell" name="cell" maxlength="40" value="{cell}" placeholder="e.g. the sticker's ID"><button class="btn">Save</button></form>
        <span class="status" data-cell-state role="status"></span>
        <p class="hint">Names the file (BDF's CellName) and its metadata.</p>
      </div>
    </div>
  </div>
</main>
<script type="application/json" id="data">{data}</script>
<script type="application/json" id="history">{history}</script>
<script type="application/json" id="printers">{printers}</script>
<script>
{CELLPRINT}
{{
  const cp = CellPrint("../", JSON.parse(document.getElementById("printers").textContent));
  for (const kind of ["sticker", "receipt"]) document.querySelector(`[data-${{kind}}]`).addEventListener("click", () => cp.open(kind, [{id}]).catch((error) => alert(error.message)));
}}
</script>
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
        totals = totals_card(&m),
        data = columns(&readings),
        history = serde_json::to_string(&history(&readings, tf))
            .unwrap_or_default()
            .replace('<', "\\u003c"),
        tf_options = TIMEFRAMES
            .iter()
            .map(|(name, _)| format!(
                "<option value=\"{name}\"{}>{}</option>",
                if *name == tf { " selected" } else { "" },
                tf_label(name)
            ))
            .collect::<String>(),
        tf_label = tf_label(tf),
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

/// The report's graph: voltage, current and temperature on one chart with three axes (megacnc's
/// `get_history` and `device-slots.js:295-401`), the charging and discharging phases shaded behind
/// them (ours), and the values under the pointer.
/// A cell's sticker and receipt (`cellprint.js`), on this page and the cell tester's.
pub(crate) const CELLPRINT: &str = include_str!("../cellprint.js");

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
  document.querySelector("[data-tf]").addEventListener("change", (e) => e.target.form.submit());
  document.querySelector("[data-print]").addEventListener("click", () => window.print());
  // megacnc's get_history (ported in Rust): the mean per period, one chart, three axes as its
  // device-slots.js: voltage left (not from zero), current and temperature right (from zero).
  const H = JSON.parse(document.getElementById("history").textContent), m = H.t.length;
  if (m < 2) { svg.outerHTML = '<p class="muted">Not enough readings for a graph yet.</p>'; return; }
  const AXES = [["Voltage (V)", "V", H.volts, 2, "--accent-text", false], ["Current", "mA", H.current, 0, "--st-info", true], ["Temp (°C)", "°C", H.temp, 0, "--st-bad", true]];
  const nice = (lo, hi, zero) => {
    if (zero) { lo = Math.min(0, lo); hi = Math.max(0, hi); }
    if (hi === lo) { lo -= 1; hi += 1; }
    const raw = (hi - lo) / 5, p = 10 ** Math.floor(Math.log10(raw)), step = [1, 2, 2.5, 5, 10].map((k) => k * p).find((s) => s >= raw);
    const a = Math.floor(lo / step) * step, b = Math.ceil(hi / step) * step, ticks = [];
    for (let v = a; v <= b + step / 2; v += step) ticks.push(+v.toFixed(6));
    return { a, b, ticks };
  };
  const t0 = H.t[0], t1 = H.t[m - 1];
  let W, x, geo;
  function draw() {
    W = svg.clientWidth || 600;
    const L = 46, R = 92, TOP = 26, CH = W < 500 ? 220 : 320, HT = TOP + CH + 24;
    svg.setAttribute("viewBox", `0 0 ${W} ${HT}`); svg.setAttribute("height", HT);
    x = (t) => L + (W - L - R) * (t - t0) / (t1 - t0);
    const clamp = (t) => x(Math.min(t1, Math.max(t0, t)));
    let g = "";
    // Phases behind everything (from the readings themselves).
    runs.forEach((r, k) => {
      const c = KC[kind(D.names[r.s])]; if (!c) return;
      const xa = clamp(D.t[r.a]), xb = clamp(runs[k + 1] ? D.t[runs[k + 1].a] : D.t[r.b]);
      g += `<rect x="${xa}" y="${TOP}" width="${Math.max(1, xb - xa)}" height="${CH}" fill="${css(c)}" fill-opacity=".12"/>`;
    });
    const span = t1 - t0, step = span > 4 * 3600 ? 3600 : span > 2 * 3600 ? 1800 : span > 1800 ? 600 : 60;
    for (let s = 0; s <= span; s += step) {
      const xx = x(t0 + s);
      g += `<line x1="${xx}" x2="${xx}" y1="${TOP}" y2="${TOP + CH}" stroke="${css("--line")}"/>`;
      g += `<text x="${xx}" y="${HT - 4}" text-anchor="middle">${s % 3600 ? `${s / 3600 | 0}:${String(s % 3600 / 60).padStart(2, "0")}` : `${s / 3600} h`}</text>`;
    }
    geo = AXES.map(([name, unit, vals, p, col, zero], k) => {
      const sc = nice(Math.min(...vals), Math.max(...vals), zero);
      const y = (v) => TOP + CH * (1 - (v - sc.a) / (sc.b - sc.a));
      // Axis 0 left with the grid; 1 and 2 right, side by side, no grid (as megacnc's).
      const ax = k === 0 ? L - 6 : W - R + 6 + (k - 1) * 44, anchor = k === 0 ? "end" : "start";
      for (const v of sc.ticks) {
        if (k === 0) g += `<line x1="${L}" x2="${W - R}" y1="${y(v)}" y2="${y(v)}" stroke="${css("--line")}"/>`;
        g += `<text x="${ax}" y="${y(v) + 4}" text-anchor="${anchor}" style="fill:${css(col)}">${v}</text>`;
      }
      g += `<text class="ttl" x="${ax}" y="${TOP - 10}" text-anchor="${anchor}" style="fill:${css(col)}">${unit}</text>`;
      let d = "";
      for (let i = 0; i < m; i++) d += `${i ? "L" : "M"}${x(H.t[i]).toFixed(1)},${y(vals[i]).toFixed(1)}`;
      g += `<path d="${d}" fill="none" stroke="${css(col)}" stroke-width="1.5" stroke-linejoin="round"/>`;
      return { y, vals, p, unit, col, name };
    });
    g += `<line data-x y1="${TOP}" y2="${TOP + CH}" stroke="${css("--ink")}" stroke-opacity=".5" visibility="hidden"/>`;
    g += geo.map((b, k) => `<circle data-dot="${k}" r="3.5" fill="${css(b.col)}" visibility="hidden"/>`).join("");
    svg.innerHTML = g;
    show(m - 1, false);
  }
  function show(i, on) {
    read.innerHTML = `<span><b>${fmtT(H.t[i], true)}</b> · ${dur(H.t[i] - t0)}</span>` +
      geo.map((b) => `<span><i class="k" style="background:${css(b.col)}"></i>${b.name}: ${b.vals[i].toFixed(b.p)} ${b.unit}</span>`).join("");
    const line = svg.querySelector("[data-x]"), xx = x(H.t[i]);
    line.setAttribute("x1", xx); line.setAttribute("x2", xx); line.setAttribute("visibility", on ? "visible" : "hidden");
    geo.forEach((b, k) => { const c = svg.querySelector(`[data-dot="${k}"]`); c.setAttribute("cx", xx); c.setAttribute("cy", b.y(b.vals[i])); c.setAttribute("visibility", on ? "visible" : "hidden"); });
  }
  svg.addEventListener("pointermove", (e) => {
    const r = svg.getBoundingClientRect(), t = t0 + (t1 - t0) * (((e.clientX - r.left) * W / r.width - 46) / (W - 46 - 92));
    let lo = 0, hi = m - 1;
    while (hi - lo > 1) { const k = (lo + hi) >> 1; if (H.t[k] < t) lo = k; else hi = k; }
    show(Math.abs(H.t[lo] - t) < Math.abs(H.t[hi] - t) ? lo : hi, true);
  });
  svg.addEventListener("pointerleave", () => show(m - 1, false));
  draw();
  // The printed page is narrower or wider than the screen: draw for it, and back after.
  addEventListener("beforeprint", draw); addEventListener("afterprint", draw);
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
    fn a_print_has_the_start_and_stored_voltage_cycles_and_phases() {
        let m = Measurement {
            id: 3,
            device_id: "mc".into(),
            slot: 2,
            started: 0,
            ended: Some(900),
            cell: Some("0707".into()),
            profile: None,
            totals: Default::default(),
        };
        let at = |t: f64, state: &str, v: f64, cycles: i64| Reading {
            voltage: v,
            cycles,
            ..r(t, state, 0, 0.0, 0.0, 0.0)
        };
        let readings = [
            at(0.0, "Started Discharging", 3.77, 0),
            at(300.0, "Started Discharging", 3.10, 0),
            at(305.0, "Resting", 3.30, 1),
            at(310.0, "Started Store Charging", 3.60, 1),
            at(600.0, "Stored", 3.71, 2),
            at(900.0, "Stored", 3.72, 2),
        ];
        let p = print_data(&m, &readings, "MegaCell Charger".into());
        assert_eq!(p.start_v, Some(3.77));
        assert_eq!(p.stored_v, Some(3.72), "the last Stored reading");
        assert_eq!(p.cycles, Some(2));
        assert_eq!(p.duration, 900.0);
        let phases: Vec<_> = p
            .phases
            .iter()
            .map(|ph| (ph.state.as_str(), ph.seconds, ph.kind))
            .collect();
        assert_eq!(
            phases,
            [
                ("Started Discharging", 305.0, "dis"),
                ("Resting", 5.0, ""),
                ("Started Store Charging", 290.0, "chg"),
                ("Stored", 300.0, ""),
            ]
        );
        // Not stored yet: none, not the last voltage.
        let p = print_data(&m, &readings[..4], "MegaCell Charger".into());
        assert_eq!(p.stored_v, None);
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

    /// megacnc's `formatDuration` (`database.js:29-49`): the expected strings are what its own
    /// function gives under node (2026-12-06), "60 seconds" included.
    #[test]
    fn durations_as_megacnc_formats_them() {
        assert_eq!(format_duration(0.0), "0 seconds");
        assert_eq!(format_duration(1.0), "1 second");
        assert_eq!(format_duration(60.0), "1 minute");
        assert_eq!(format_duration(8399.6), "2 hours, 19 minutes, 60 seconds");
        assert_eq!(format_duration(8399.4), "2 hours, 19 minutes, 59 seconds");
        assert_eq!(
            format_duration(90061.0),
            "1 day, 1 hour, 1 minute, 1 second"
        );
    }

    #[test]
    fn the_totals_card_says_what_is_not_recorded() {
        let mut m = Measurement {
            id: 1,
            device_id: "mc".into(),
            slot: 1,
            started: 0,
            ended: None,
            cell: None,
            profile: None,
            totals: Default::default(),
        };
        assert!(totals_card(&m).contains("<td>Capacity</td><td>not recorded</td>"));
        m.totals.capacity = Some(960.28);
        m.totals.esr = Some(0.66);
        m.totals.max_temp_discharging = Some(7);
        m.totals.discharge_duration = Some(4119.0);
        let card = totals_card(&m);
        for row in [
            "<td>Capacity</td><td>960.28 mAh</td>",
            "<td>ESR</td><td>0.66 Ohms</td>",
            "<td>Max Temp Discharging</td><td>7 °C</td>",
            "<td>Discharge Duration</td><td>1 hour, 8 minutes, 39 seconds</td>",
        ] {
            assert!(card.contains(row), "{row} in {card}");
        }
    }

    /// megacnc's own `get_history` on the 0707 test, each timeframe and an unknown one
    /// (scripts/megacell-history-check.py writes its answers), against ours: identical.
    #[test]
    fn history_identical_to_megacnc() {
        let readings: Vec<Reading> = include_str!("../../tests/data/mcap-0707.jsonl")
            .lines()
            .map(|line| {
                let v: serde_json::Value = serde_json::from_str(line).unwrap();
                Reading {
                    t: v["t"].as_f64().unwrap(),
                    voltage: v["VlT"].as_f64().unwrap(),
                    current_ma: v["AmP"].as_i64().unwrap(),
                    discharge_mah: v["CaP"].as_f64().unwrap(),
                    charge_mah: v["CCa"].as_f64().unwrap(),
                    state: v["StS"].as_str().unwrap().to_owned(),
                    esr_ohm: v["esr"].as_f64().unwrap(),
                    temperature: v["TmP"].as_f64().unwrap(),
                    cycles: v["CoC"].as_i64().unwrap(),
                }
            })
            .collect();
        let theirs: serde_json::Value =
            serde_json::from_str(include_str!("../../tests/data/megacell-history.json")).unwrap();
        for (tf, expected) in theirs.as_object().unwrap() {
            let ours = serde_json::to_value(history(&readings, tf)).unwrap();
            for key in ["t", "volts", "current", "temp"] {
                let (a, b) = (
                    ours[key].as_array().unwrap(),
                    expected[key].as_array().unwrap(),
                );
                assert_eq!(a.len(), b.len(), "{tf} {key}");
                for (k, (x, y)) in a.iter().zip(b).enumerate() {
                    assert_eq!(x.as_f64(), y.as_f64(), "{tf} {key}[{k}]");
                }
            }
        }
        assert!(history(&[], "5m").t.is_empty());
    }
}
