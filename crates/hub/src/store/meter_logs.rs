//! A ZOYI meter's DMM log (part 16, step 4; owner 2026-12-11, "trend en loggen meteen erbij"):
//! zoyi_gui's "Log to CSV" (`dmmpanel.cpp:423-445`, `:494-524`, `cfb0c0d`, MIT), kept at the hub
//! between a Start and a Stop on the meter's page (`20261211000000_meter_logs.sql`). A reading is
//! kept once per new sequence, its function's label, its value as zoyi_gui writes it ('OL' on
//! overload, `QString::number(v, 'g', 10)`, empty when not a number) and its unit.

use super::pg::Bypass;
use super::{BoxError, Store};

/// zoyi_gui's function labels and units, in `dmm::Function` order (`dmmpanel.cpp:31-37`).
pub const FUNCTIONS: [(&str, &str); 13] = [
    ("V DC", "V"),
    ("V AC", "V"),
    ("Ohm", "Ohm"),
    ("Cont", "Ohm"),
    ("Diode", "V"),
    ("Cap", "F"),
    ("A DC", "A"),
    ("A AC", "A"),
    ("mV DC", "V"),
    ("mV AC", "V"),
    ("mA DC", "A"),
    ("mA AC", "A"),
    ("Temp", "C"),
];

/// One reading of `SYST:DMM:RES?` as zoyi_gui logs it (`dmmpanel.cpp:344-445`): its sequence, and
/// the row `function,value,unit`. None for an answer zoyi_gui does not take (under ten fields, or
/// a function that is not a number).
pub fn log_row(result: &str, temperature_unit: Option<&str>) -> Option<(String, [String; 3])> {
    let p: Vec<&str> = result.split(',').collect();
    if p.len() < 10 {
        return None;
    }
    let function: i64 = p[0].trim().parse().ok()?;
    let known = usize::try_from(function)
        .ok()
        .and_then(|f| FUNCTIONS.get(f));
    let label = known.map_or("?", |f| f.0);
    // `unitFor` (`:310-317`): the temperature's from the unit chosen.
    let unit = match (function, known) {
        (12, _) if temperature_unit == Some("F") => "deg F",
        (12, _) => "deg C",
        (_, Some(f)) => f.1,
        (_, None) => "",
    };
    let health: i64 = p[2].trim().parse().unwrap_or(0);
    let value = if health == 6 {
        "OL".to_owned()
    } else {
        match p[1].trim().parse::<f64>() {
            Ok(v) if v.is_finite() => g10(v),
            _ => String::new(),
        }
    };
    Some((
        p[9].trim().to_owned(),
        [label.to_owned(), value, unit.to_owned()],
    ))
}

/// Qt's `QString::number(v, 'g', 10)`: ten significant digits, the shorter of fixed and
/// exponent, trailing zeros taken off (C's `%.10g`).
fn g10(v: f64) -> String {
    if v == 0.0 {
        return "0".to_owned();
    }
    let exp = v.abs().log10().floor() as i32;
    let strip = |s: String| {
        if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.').to_owned()
        } else {
            s
        }
    };
    if !(-4..10).contains(&exp) {
        let s = format!("{:.9e}", v);
        let (m, e) = s.split_once('e').unwrap();
        let e: i32 = e.parse().unwrap();
        format!(
            "{}e{}{:02}",
            strip(m.to_owned()),
            if e < 0 { '-' } else { '+' },
            e.abs()
        )
    } else {
        strip(format!("{:.*}", (9 - exp).max(0) as usize, v))
    }
}

/// A log as the page lists it.
#[derive(Debug, Clone, PartialEq, serde::Serialize, sqlx::FromRow)]
pub struct MeterLog {
    pub id: i64,
    pub started: i64,
    pub ended: Option<i64>,
    pub readings: i64,
}

impl Store {
    /// Starts a log of the meter's readings; false when one runs already.
    pub async fn start_meter_log(&self, space: i64, machine: &str) -> Result<bool, BoxError> {
        let mut tx = self.pg().space(space).await?;
        let done = sqlx::query(
            "INSERT INTO meter_log (space_id, device_id, started) VALUES ($1, $2, now())
             ON CONFLICT (device_id) WHERE ended IS NULL DO NOTHING",
        )
        .bind(space)
        .bind(machine)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        tx.commit().await?;
        Ok(done == 1)
    }

    /// Stops the meter's running log; false when none runs.
    pub async fn stop_meter_log(&self, space: i64, machine: &str) -> Result<bool, BoxError> {
        let mut tx = self.pg().space(space).await?;
        let done = sqlx::query(
            "UPDATE meter_log SET ended = now() WHERE device_id = $1 AND ended IS NULL",
        )
        .bind(machine)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        tx.commit().await?;
        Ok(done == 1)
    }

    /// A meter's report: its reading into its running log, once per sequence.
    pub(crate) async fn record_meter_log(
        &self,
        space: i64,
        machine: &str,
        result: &str,
        temperature_unit: Option<&str>,
    ) -> Result<(), BoxError> {
        let Some((seq, [function, value, unit])) = log_row(result, temperature_unit) else {
            return Ok(());
        };
        let pool = self.pg().admin(Bypass::Writer);
        let log: Option<i64> = sqlx::query_scalar(
            "UPDATE meter_log SET last_seq = $3
             WHERE space_id = $1 AND device_id = $2 AND ended IS NULL
               AND last_seq IS DISTINCT FROM $3
             RETURNING id",
        )
        .bind(space)
        .bind(machine)
        .bind(&seq)
        .fetch_optional(pool)
        .await?;
        if let Some(log) = log {
            sqlx::query(
                "INSERT INTO meter_log_sample (log_id, space_id, time, function, value, unit)
                 VALUES ($1, $2, now(), $3, $4, $5)",
            )
            .bind(log)
            .bind(space)
            .bind(function)
            .bind(value)
            .bind(unit)
            .execute(pool)
            .await?;
        }
        Ok(())
    }

    /// A meter's logs, newest first.
    pub async fn meter_logs(&self, space: i64, machine: &str) -> Result<Vec<MeterLog>, BoxError> {
        let mut tx = self.pg().space(space).await?;
        let rows = sqlx::query_as(
            "SELECT id, unix_seconds(started) AS started, unix_seconds(ended) AS ended,
                    (SELECT count(*) FROM meter_log_sample s WHERE s.log_id = meter_log.id) AS readings
             FROM meter_log WHERE device_id = $1 ORDER BY started DESC",
        )
        .bind(machine)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(rows)
    }

    /// A log as zoyi_gui's CSV (`dmmpanel.cpp:523`, `:430-435`): `time,function,value,unit`, the
    /// time as `Qt::ISODateWithMs` in the database's time zone; None when the space has no such log.
    pub async fn meter_log_csv(
        &self,
        space: i64,
        id: i64,
    ) -> Result<Option<(String, String)>, BoxError> {
        let mut tx = self.pg().space(space).await?;
        let started: Option<String> = sqlx::query_scalar(
            "SELECT to_char(started, 'YYYYMMDD_HH24MISS') FROM meter_log WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(started) = started else {
            return Ok(None);
        };
        let rows: Vec<(String, String, String, String)> = sqlx::query_as(
            "SELECT to_char(time, 'YYYY-MM-DD\"T\"HH24:MI:SS.MS'), function, value, unit
             FROM meter_log_sample WHERE log_id = $1 ORDER BY time",
        )
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        let mut out = String::from("time,function,value,unit\n");
        for (t, f, v, u) in rows {
            out.push_str(&format!("{t},{f},{v},{u}\n"));
        }
        Ok(Some((started, out)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reading_as_zoyi_gui_logs_it() {
        assert_eq!(
            log_row("0,1.2345,0,,0,1,1,0,0,7,99", None),
            Some(("7".into(), ["V DC".into(), "1.2345".into(), "V".into()]))
        );
        assert_eq!(
            log_row("2,0,6,,0,1,1,0,0,8,99", None).unwrap().1,
            ["Ohm".to_owned(), "OL".into(), "Ohm".into()]
        );
        assert_eq!(
            log_row("12,21.5,0,,0,1,1,0,0,9,99", Some("F")).unwrap().1,
            ["Temp".to_owned(), "21.5".into(), "deg F".into()]
        );
        assert_eq!(log_row("0,nan,0,,0,1,1,0,0,9,99", None).unwrap().1[1], "");
        assert_eq!(log_row("NAN", None), None);
    }

    #[test]
    fn ten_significant_digits_as_qt() {
        assert_eq!(g10(1.2345), "1.2345");
        assert_eq!(g10(0.000123), "0.000123");
        assert_eq!(g10(0.0000123), "1.23e-05");
        assert_eq!(g10(1234567890.0), "1234567890");
        assert_eq!(g10(12345678901.0), "1.23456789e+10");
        assert_eq!(g10(-0.5), "-0.5");
        assert_eq!(g10(1.0 / 3.0), "0.3333333333");
    }

    /// A log keeps each new reading once while it runs, nothing before Start or after Stop; another
    /// space does not see it.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_log_keeps_each_new_reading_between_start_and_stop(pool: sqlx::PgPool) {
        let store = Store::for_test(&pool).await;
        let res = |seq: u32| format!("0,1.5,0,,0,1,1,0,0,{seq},99");
        store.record_meter_log(1, "m", &res(1), None).await.unwrap();
        assert!(store.start_meter_log(1, "m").await.unwrap());
        assert!(
            !store.start_meter_log(1, "m").await.unwrap(),
            "one at a time"
        );
        for seq in [2, 2, 3] {
            store
                .record_meter_log(1, "m", &res(seq), None)
                .await
                .unwrap();
        }
        assert!(store.stop_meter_log(1, "m").await.unwrap());
        store.record_meter_log(1, "m", &res(4), None).await.unwrap();
        let logs = store.meter_logs(1, "m").await.unwrap();
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].readings, 2);
        assert!(logs[0].ended.is_some());
        let (_, csv) = store.meter_log_csv(1, logs[0].id).await.unwrap().unwrap();
        let lines: Vec<&str> = csv.lines().collect();
        assert_eq!(lines[0], "time,function,value,unit");
        assert!(lines[1].ends_with(",V DC,1.5,V"), "{}", lines[1]);
        assert_eq!(lines.len(), 3);
        assert!(store.meter_logs(2, "m").await.unwrap().is_empty());
        assert_eq!(store.meter_log_csv(2, logs[0].id).await.unwrap(), None);
    }
}
