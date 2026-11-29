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
    }
}

/// A line graph of one value over the test, on its own scale: five labelled grid lines, the hours
/// along the bottom, a dashed line where the charger's state changes.
fn graph(
    readings: &[Reading],
    value: impl Fn(&Reading) -> f64,
    color: &str,
    label: &str,
) -> String {
    let (w, h, left, right, top, bottom) = (640.0, 150.0, 44.0, 8.0, 6.0, 18.0);
    if readings.len() < 2 {
        return String::new();
    }
    let (t0, t1) = (readings[0].t, readings[readings.len() - 1].t);
    let vs: Vec<f64> = readings.iter().map(&value).collect();
    let lo = vs.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = vs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let span = if hi > lo { hi - lo } else { 1.0 };
    let x = |t: f64| left + (w - left - right) * (t - t0) / (t1 - t0).max(1.0);
    let y = |v: f64| top + (h - top - bottom) * (1.0 - (v - lo) / span);
    let mut svg = String::new();
    for q in 0..=4 {
        let v = lo + span * f64::from(q) / 4.0;
        svg += &format!(
            r#"<line x1="{left}" x2="{}" y1="{y:.1}" y2="{y:.1}" stroke="var(--line)"/><text x="{}" y="{:.1}" text-anchor="end">{}</text>"#,
            w - right,
            left - 4.0,
            y(v) + 3.5,
            (v * 100.0).round() / 100.0,
            y = y(v),
        );
    }
    let hours = ((t1 - t0) / 3600.0).floor() as i64;
    let every = (hours / 8 + 1).max(1);
    for k in (0..=hours).step_by(every as usize) {
        svg += &format!(
            r#"<text x="{:.1}" y="{}" text-anchor="middle">{k} h</text>"#,
            x(t0 + k as f64 * 3600.0),
            h - 4.0
        );
    }
    for pair in readings.windows(2) {
        if pair[0].state != pair[1].state {
            svg += &format!(
                r#"<line x1="{x:.1}" x2="{x:.1}" y1="{top}" y2="{}" stroke="var(--muted)" stroke-dasharray="2 3" opacity=".5"><title>{}</title></line>"#,
                h - bottom,
                escape(&pair[1].state),
                x = x(pair[1].t),
            );
        }
    }
    let points: Vec<String> = readings
        .iter()
        .zip(&vs)
        .map(|(r, v)| format!("{:.1},{:.1}", x(r.t), y(*v)))
        .collect();
    format!(
        r#"<figure class="g"><figcaption>{label}</figcaption><svg viewBox="0 0 {w} {h}" role="img" aria-label="{label} over the test, {lo} to {hi}">{svg}<polyline fill="none" stroke="{color}" stroke-width="1.5" stroke-linejoin="round" points="{}"/></svg></figure>"#,
        points.join(" ")
    )
}

fn clock(t: f64) -> String {
    jiff::Timestamp::from_second(t as i64)
        .map(|t| {
            t.to_zoned(jiff::tz::TimeZone::system())
                .strftime("%Y-%m-%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_default()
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
    let s = summary(&readings);
    let row = |k: &str, v: String| format!("<dt>{}</dt><dd>{}</dd>", escape(k), escape(&v));
    let mut facts = String::new();
    facts += &format!(
        r#"<dt><label for="cell">Cell</label></dt><dd><form data-cell><input id="cell" name="cell" maxlength="40" value="{}" placeholder="e.g. the sticker's ID"> <button class="btn">Save</button> <span data-cell-state role="status"></span></form></dd>"#,
        escape(m.cell.as_deref().unwrap_or(""))
    );
    facts += &row("Slot", m.slot.to_string());
    facts += &row("Started", clock(m.started as f64));
    facts += &row(
        "Ended",
        m.ended.map_or("running".to_owned(), |t| clock(t as f64)),
    );
    if let Some((mah, ma)) = s.discharged {
        facts += &row(
            "Discharge capacity",
            format!("{mah:.0} mAh at {} mA", ma.abs()),
        );
    }
    if let Some(mah) = s.charged {
        facts += &row("Charge capacity", format!("{mah:.0} mAh"));
    }
    if let Some(esr) = s.esr {
        facts += &row("ESR (DC)", format!("{:.0} mΩ", esr * 1000.0));
    }
    facts += &row("Readings", readings.len().to_string());
    let states: String = s
        .states
        .iter()
        .map(|(t, st)| {
            format!(
                "<li><time>{}</time> {}</li>",
                escape(&clock(*t)),
                escape(st)
            )
        })
        .collect();
    let graphs = graph(
        &readings,
        |r| r.voltage,
        "var(--accent, #2f6fde)",
        "Voltage / V",
    ) + &graph(
        &readings,
        |r| r.current_ma as f64 / 1000.0,
        "#d98b00",
        "Current / A",
    ) + &graph(
        &readings,
        |r| r.temperature,
        "var(--muted)",
        "Temperature / °C",
    );
    Html(format!(
        r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Measurement {id} · Maker Connect</title>
<link rel="icon" href="../logo.svg" type="image/svg+xml">
<style>
{STYLE}
.report dl {{ display: grid; grid-template-columns: auto 1fr; gap: 6px 16px; }}
.report dt {{ color: var(--muted); }}
.report dd {{ margin: 0; font-variant-numeric: tabular-nums; }}
.report svg {{ width: 100%; height: auto; display: block; }}
.report .g {{ margin: 12px 0 0; }}
.report .g figcaption {{ font-size: .8rem; color: var(--muted); }}
.report .g text {{ font-size: 10px; fill: var(--muted); font-variant-numeric: tabular-nums; }}
.report ol {{ font-variant-numeric: tabular-nums; }}
.report time {{ color: var(--muted); margin-right: 8px; }}
</style>
</head>
<body>
{header}
<main id="main" tabindex="-1" class="report">
  <p class="crumbs"><a href="../machines">Machines</a> › <a href="../machines/{device}">{device}</a> › Measurement {id}</p>
  <h2>Measurement {id}</h2>
  <div class="card"><dl>{facts}</dl>
  <p><a class="btn primary" href="{id}/bdf" download>Battery Data Format (.bdf.csv)</a> <a class="btn" href="{id}/metadata" download>Its metadata (.bdf.metadata.json)</a></p></div>
  <div class="card">{graphs}<p class="hint">Every reading the charger sent, as kept by the hub.</p></div>
  <div class="card"><h3>States</h3><ol>{states}</ol></div>
</main>
<script>
document.querySelector("[data-cell]").addEventListener("submit", async (e) => {{
  e.preventDefault();
  const said = document.querySelector("[data-cell-state]");
  const r = await fetch("{id}/cell", {{ method: "POST", body: new URLSearchParams(new FormData(e.target)), headers: {{ "x-requested-with": "fetch" }} }});
  said.textContent = r.ok ? "Saved" : await r.text();
}});
</script>
</body>
</html>
"##,
        header = crate::header(&space, "../", "machines"),
        device = escape(&m.device_id),
    ))
    .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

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
