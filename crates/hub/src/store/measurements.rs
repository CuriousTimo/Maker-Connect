//! Measurements (#296, `20261129000000_measurements.sql`): what a cell tester's slots did, kept for
//! good, written only while a measurement runs (owner, 2026-11-29), and exported as Battery Data
//! Format (battery-data-alliance/battery-data-format 354d2e5695, Apache-2.0).
//!
//! When a slot's measurement starts and ends is megacnc's (1d4ea31, the cell tester's own
//! software): a cell is taken up once its current passes 50 mA either way, "`if (slot.current > 50
//! or slot.current < -50) and not slot.saved:`" (`tasks.py:25`), and its test is complete when the
//! slot says it is empty, "`if slot.saved and cell["StS"] == "Not Inserted":`" (`tasks.py:141`).
//! Between the two, every reading is kept; megacnc keeps only its `record_states` (`tasks.py:52-55`),
//! we keep the rest too, so the report shows the rests and the end state.

use super::pg::Bypass;
use super::{BoxError, Store};
use maker_connect_protocol::CellReading;

/// megacnc's 50 mA (`tasks.py:25`).
const TAKEN_UP_MA: i64 = 50;
/// megacnc's empty slot (`tasks.py:141`; `API_README.md:161`).
const NOT_INSERTED: &str = "Not Inserted";

/// A measurement as a list or a report shows it.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Measurement {
    pub id: i64,
    pub device_id: String,
    pub slot: i32,
    pub started: i64,
    pub ended: Option<i64>,
}

/// One reading of a measurement, the values as the charger sent them.
#[derive(Debug, Clone, PartialEq, serde::Serialize, sqlx::FromRow)]
pub struct Reading {
    /// Unix seconds, with the fraction.
    pub t: f64,
    pub voltage: f64,
    pub current_ma: i64,
    pub discharge_mah: f64,
    pub charge_mah: f64,
    pub state: String,
    pub esr_ohm: f64,
    pub temperature: f64,
    pub cycles: i64,
}

impl Store {
    /// A cell tester's report: each slot's reading into its running measurement; a slot that starts
    /// working begins one, an emptied slot ends its own.
    pub(crate) async fn record_measurements(
        &self,
        space: i64,
        machine: &str,
        cells: &[CellReading],
    ) -> Result<(), BoxError> {
        let pool = self.pg().admin(Bypass::Writer);
        for (k, cell) in cells.iter().enumerate() {
            let slot = k as i32 + 1;
            let running: Option<i64> = sqlx::query_scalar(
                "SELECT id FROM measurement WHERE device_id = $1 AND slot = $2 AND ended IS NULL",
            )
            .bind(machine)
            .bind(slot)
            .fetch_optional(pool)
            .await?;
            let id = match running {
                Some(id) if cell.sts == NOT_INSERTED => {
                    sqlx::query("UPDATE measurement SET ended = now() WHERE id = $1")
                        .bind(id)
                        .execute(pool)
                        .await?;
                    continue;
                }
                Some(id) => id,
                None if cell.amp.abs() > TAKEN_UP_MA => {
                    sqlx::query_scalar(
                        "INSERT INTO measurement (space_id, device_id, slot, started)
                         VALUES ($1, $2, $3, now()) RETURNING id",
                    )
                    .bind(space)
                    .bind(machine)
                    .bind(slot)
                    .fetch_one(pool)
                    .await?
                }
                None => continue,
            };
            sqlx::query(
                "INSERT INTO measurement_sample (measurement_id, space_id, time, voltage, current_ma,
                     discharge_mah, charge_mah, state, esr_ohm, temperature, cycles)
                 VALUES ($1, $2, now(), $3, $4, $5, $6, $7, $8, $9, $10)",
            )
            .bind(id)
            .bind(space)
            .bind(cell.vlt)
            .bind(cell.amp)
            .bind(cell.cap)
            .bind(cell.cca)
            .bind(&cell.sts)
            .bind(cell.esr)
            .bind(cell.tmp)
            .bind(cell.coc)
            .execute(pool)
            .await?;
        }
        Ok(())
    }

    /// A machine's measurements, newest first.
    pub async fn measurements(
        &self,
        space: i64,
        machine: &str,
    ) -> Result<Vec<Measurement>, BoxError> {
        let mut tx = self.pg().space(space).await?;
        let rows: Vec<(i64, String, i32, i64, Option<i64>)> = sqlx::query_as(
            "SELECT id, device_id, slot, unix_seconds(started), unix_seconds(ended)
             FROM measurement WHERE device_id = $1 ORDER BY started DESC",
        )
        .bind(machine)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(rows
            .into_iter()
            .map(|(id, device_id, slot, started, ended)| Measurement {
                id,
                device_id,
                slot,
                started,
                ended,
            })
            .collect())
    }

    /// One measurement and its readings in time order; None when the space has no such one.
    pub async fn measurement(
        &self,
        space: i64,
        id: i64,
    ) -> Result<Option<(Measurement, Vec<Reading>)>, BoxError> {
        let mut tx = self.pg().space(space).await?;
        let head: Option<(i64, String, i32, i64, Option<i64>)> = sqlx::query_as(
            "SELECT id, device_id, slot, unix_seconds(started), unix_seconds(ended)
             FROM measurement WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((id, device_id, slot, started, ended)) = head else {
            return Ok(None);
        };
        let readings: Vec<Reading> = sqlx::query_as(
            "SELECT extract(epoch FROM time)::float8 AS t, voltage, current_ma, discharge_mah,
                    charge_mah, state, esr_ohm, temperature, cycles
             FROM measurement_sample WHERE measurement_id = $1 ORDER BY time",
        )
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Some((
            Measurement {
                id,
                device_id,
                slot,
                started,
                ended,
            },
            readings,
        )))
    }
}

/// A measurement as a Battery Data Format file (`.bdf.csv`): BDF's Preferred Labels as the header
/// (README "You should use the Preferred Label for your column headings"), a row per reading.
///
/// - `Test Time / s` from the first reading; `Unix Time / s` the reading's.
/// - `Current / A`: the charger's mA / 1000, its sign as BDF's ("positive current charges the test
///   object ... negative current discharges it"), as the charger's `AmP`.
/// - `Step Type`: the charger's state name as sent (BDF: "as reported by the cycler software").
/// - `Charging Capacity / Ah` and `Discharging Capacity / Ah`: BDF's "Accumulates from the start of
///   the test and never resets", while the charger's `CCa` and `CaP` start again at 0 with each
///   action (measured 2026-11-29, journal megacell:0037): each step's last value is added to what
///   went before when the next step starts again from lower.
/// - Capacities in Ah to 5 decimals: the charger's mAh to 2 (no float noise).
/// - `DC Internal Resistance / ohm`: the charger's `esr` (the V1's is DC, owner 2026-11-29), empty
///   while it is 0 (not measured yet).
/// - `Surface Temperature / degC`: `TmP` (the cell's, owner 2026-11-29).
/// - `Cycle Count / 1`: `CoC`.
pub fn bdf_csv(readings: &[Reading]) -> String {
    let mut out = String::from(
        "Test Time / s,Unix Time / s,Voltage / V,Current / A,Step Type,Charging Capacity / Ah,\
         Discharging Capacity / Ah,DC Internal Resistance / ohm,Surface Temperature / degC,\
         Cycle Count / 1\n",
    );
    let t0 = readings.first().map_or(0.0, |r| r.t);
    let (mut charged, mut discharged) = (Total::default(), Total::default());
    for r in readings {
        let esr = if r.esr_ohm > 0.0 {
            r.esr_ohm.to_string()
        } else {
            String::new()
        };
        // A state name with a comma or a quote, quoted as CSV does (RFC 4180).
        let state = if r.state.contains([',', '"', '\n']) {
            format!("\"{}\"", r.state.replace('"', "\"\""))
        } else {
            r.state.clone()
        };
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{},{},{}\n",
            round(r.t - t0),
            round(r.t),
            r.voltage,
            r.current_ma as f64 / 1000.0,
            state,
            (charged.add(r.charge_mah) * 100.0).round() / 100_000.0,
            (discharged.add(r.discharge_mah) * 100.0).round() / 100_000.0,
            esr,
            r.temperature,
            r.cycles,
        ));
    }
    out
}

/// A counter that starts again from 0, as one that never does.
#[derive(Default)]
struct Total {
    before: f64,
    last: f64,
}

impl Total {
    fn add(&mut self, value: f64) -> f64 {
        if value < self.last {
            self.before += self.last;
        }
        self.last = value;
        self.before + value
    }
}

/// Seconds to the millisecond: what a `timestamptz` keeps, without float noise.
fn round(t: f64) -> f64 {
    (t * 1000.0).round() / 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(t: f64, state: &str, ma: i64, cap: f64, cca: f64, esr: f64) -> Reading {
        Reading {
            t,
            voltage: 4.0,
            current_ma: ma,
            discharge_mah: cap,
            charge_mah: cca,
            state: state.to_owned(),
            esr_ohm: esr,
            temperature: 6.8,
            cycles: 0,
        }
    }

    /// The charger's counters start again at each action; BDF's never do.
    #[test]
    fn the_capacities_accumulate_over_the_test() {
        let rows = [
            reading(100.0, "Started Charging", 500, 0.0, 0.0, 0.0),
            reading(105.0, "Started Charging", 500, 0.0, 531.15, 0.0),
            reading(110.0, "Started Discharging", -900, 0.01, 0.0, 0.66),
            reading(115.0, "Stored", 0, 960.28, 0.0, 0.66),
            reading(120.0, "Started Charging", 824, 0.0, 0.97, 0.66),
        ];
        let csv = bdf_csv(&rows);
        let lines: Vec<&str> = csv.lines().collect();
        assert_eq!(lines.len(), 6);
        assert!(lines[0].starts_with("Test Time / s,Unix Time / s,Voltage / V,Current / A,"));
        assert_eq!(
            lines[1], "0,100,4,0.5,Started Charging,0,0,,6.8,0",
            "no ESR yet: empty"
        );
        assert_eq!(
            lines[3],
            "10,110,4,-0.9,Started Discharging,0.53115,0.00001,0.66,6.8,0"
        );
        assert_eq!(lines[4], "15,115,4,0,Stored,0.53115,0.96028,0.66,6.8,0");
        assert_eq!(
            lines[5],
            "20,120,4,0.824,Started Charging,0.53212,0.96028,0.66,6.8,0"
        );
    }

    #[test]
    fn a_state_with_a_comma_is_quoted() {
        let csv = bdf_csv(&[reading(0.0, "a, \"b\"", 0, 0.0, 0.0, 0.0)]);
        assert!(csv.lines().nth(1).unwrap().contains(",\"a, \"\"b\"\"\","));
    }

    /// Today's mCap on slot 1 (cell 0707, /tmp/mcc/slot1-mcap.log, one reading per 5 s) as BDF,
    /// against the standard's own validator: `BDF_VALIDATE` names `bdf` of `pip install batterydf`.
    /// Without it the run is skipped, as the other reference runs.
    #[test]
    fn a_measurement_passes_bdfs_own_validator() {
        let Ok(bdf) = std::env::var("BDF_VALIDATE") else {
            eprintln!("BDF_VALIDATE not set: the validator run is skipped");
            return;
        };
        let rows: Vec<Reading> = include_str!("../../tests/data/mcap-0707.jsonl")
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
        let csv = bdf_csv(&rows);
        // The discharge ended at 960.28 mAh (journal megacell:0033).
        assert!(csv.contains(",0.96028,"));
        let path = std::env::temp_dir().join(format!("mc-{}.bdf.csv", std::process::id()));
        std::fs::write(&path, csv).unwrap();
        let out = std::process::Command::new(bdf)
            .arg("validate")
            .arg(&path)
            .output()
            .unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(
            out.status.success(),
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// A slot's measurement starts past 50 mA, keeps every reading, ends when the slot is emptied;
    /// another space does not see it.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_slot_is_measured_while_it_works(pool: sqlx::PgPool) {
        let store = Store::for_test(&pool).await;
        let cell = |sts: &str, amp: i64| CellReading {
            cid: 0,
            vlt: 3.9,
            amp,
            cap: 0.0,
            cca: 0.0,
            sts: sts.to_owned(),
            esr: 0.0,
            acl: 0.0,
            dic: 1,
            coc: 0,
            tmp: 5.0,
            mav: 4.24,
            stv: 3.7,
            miv: 2.8,
            gid: 0,
        };
        let idle = cell("Regular Cell", 0);
        // Resting in the slot: nothing written.
        store
            .record_measurements(1, "mc", &[idle.clone(), idle.clone()])
            .await
            .unwrap();
        assert!(store.measurements(1, "mc").await.unwrap().is_empty());
        // Slot 2 starts charging; then rests (0 mA): still the same measurement.
        for (sts, amp) in [("Started Charging", 500), ("Resting", 0), ("Stored", 0)] {
            store
                .record_measurements(1, "mc", &[idle.clone(), cell(sts, amp)])
                .await
                .unwrap();
        }
        let list = store.measurements(1, "mc").await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].slot, list[0].ended), (2, None));
        let (_, readings) = store.measurement(1, list[0].id).await.unwrap().unwrap();
        let states: Vec<&str> = readings.iter().map(|r| r.state.as_str()).collect();
        assert_eq!(states, ["Started Charging", "Resting", "Stored"]);
        // Taken out: it ends, and the empty slot is not written.
        store
            .record_measurements(1, "mc", &[idle.clone(), cell(NOT_INSERTED, 0)])
            .await
            .unwrap();
        let list = store.measurements(1, "mc").await.unwrap();
        assert!(list[0].ended.is_some());
        let (_, readings) = store.measurement(1, list[0].id).await.unwrap().unwrap();
        assert_eq!(readings.len(), 3);
        assert!(store.measurement(2, list[0].id).await.unwrap().is_none());
    }
}
