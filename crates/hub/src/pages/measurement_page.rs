//! A measurement's report (#296): what a cell tester's slot did, as kept in the database
//! (crate::store::measurements): the results, a graph of V and A over the whole test, every state
//! the charger went through, and the measurement as a Battery Data Format file. Ours, UI only; the
//! values as the charger sent them.

use crate::store::Store;
use crate::store::measurements::{Reading, bdf_csv};
use crate::{STYLE, escape, failed};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::get,
};

pub fn routes() -> Router<Store> {
    Router::new()
        .route("/api/machines/{id}/measurements", get(list))
        .route("/measurements/{id}", get(page))
        .route("/measurements/{id}/bdf", get(bdf))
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

/// The measurement as `.bdf.csv`, named as BDF's README has it:
/// `InstitutionCode__CellName__YYYYMMDD_XXX.csv`, ours `MakerConnect__<machine>-slot<n>__<date>_<id>`.
async fn bdf(
    access: crate::access::Access,
    State(store): State<Store>,
    Path(id): Path<i64>,
) -> Response {
    match store.measurement(access.space, id).await {
        Ok(Some((m, readings))) => {
            let date = jiff::Timestamp::from_second(m.started)
                .map(|t| t.strftime("%Y%m%d").to_string())
                .unwrap_or_default();
            let device: String = m
                .device_id
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .collect();
            let name = format!(
                "MakerConnect__{device}-slot{}__{date}_{:03}.bdf.csv",
                m.slot, m.id
            );
            (
                [
                    (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_owned()),
                    (
                        header::CONTENT_DISPOSITION,
                        format!("attachment; filename=\"{name}\""),
                    ),
                ],
                bdf_csv(&readings),
            )
                .into_response()
        }
        Ok(None) => (StatusCode::NOT_FOUND, "no such measurement").into_response(),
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

/// A line graph of one value over the test, on its own scale.
fn graph(
    readings: &[Reading],
    value: impl Fn(&Reading) -> f64,
    color: &str,
    label: &str,
) -> String {
    let (w, h, p) = (640.0, 140.0, 6.0);
    if readings.len() < 2 {
        return String::new();
    }
    let (t0, t1) = (readings[0].t, readings[readings.len() - 1].t);
    let vs: Vec<f64> = readings.iter().map(&value).collect();
    let lo = vs.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = vs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let span = if hi > lo { hi - lo } else { 1.0 };
    let points: Vec<String> = readings
        .iter()
        .zip(&vs)
        .map(|(r, v)| {
            format!(
                "{:.1},{:.1}",
                p + (w - 2.0 * p) * (r.t - t0) / (t1 - t0).max(1.0),
                p + (h - 2.0 * p) * (1.0 - (v - lo) / span)
            )
        })
        .collect();
    format!(
        r#"<figure class="g"><figcaption>{label} <span>{lo} – {hi}</span></figcaption><svg viewBox="0 0 {w} {h}" role="img" aria-label="{label} over the test"><polyline fill="none" stroke="{color}" stroke-width="1.5" points="{}"/></svg></figure>"#,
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
.report .g figcaption span {{ float: right; font-variant-numeric: tabular-nums; }}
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
  <p><a class="btn primary" href="{id}/bdf" download>Download as Battery Data Format (.bdf.csv)</a></p></div>
  <div class="card">{graphs}<p class="hint">Every reading the charger sent, as kept by the hub.</p></div>
  <div class="card"><h3>States</h3><ol>{states}</ol></div>
</main>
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
