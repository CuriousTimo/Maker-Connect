//! Measurements (#296, `20261129000000_measurements.sql`): what a cell tester's slots did, kept for
//! good, written only while a measurement runs (owner, 2026-11-29), and exported as Battery Data
//! Format (battery-data-alliance/battery-data-format 354d2e5695, Apache-2.0).
//!
//! When a slot's measurement starts and ends is megacnc's (1d4ea31, the cell tester's own
//! software): a cell is taken up once its current passes 50 mA either way, "`if (slot.current > 50
//! or slot.current < -50) and not slot.saved:`" (`tasks.py:25`), and its test is complete when the
//! slot says it is empty, "`if slot.saved and cell["StS"] == "Not Inserted":`" (`tasks.py:141`).
//! Between the two, a reading is kept only while the slot's state is one of megacnc's
//! `record_states` (`tasks.py:52-57`, `if slot.state in record_states:`), so nothing is written once
//! the charger reports e.g. "Charged" or "Stored" while the cell stays in.

use super::pg::Bypass;
use super::{BoxError, Store};
use maker_connect_protocol::CellReading;

/// megacnc's 50 mA (`tasks.py:25`).
const TAKEN_UP_MA: i64 = 50;
/// megacnc's empty slot (`tasks.py:141`; `API_README.md:161`).
const NOT_INSERTED: &str = "Not Inserted";
/// megacnc's `record_states` (`tasks.py:52-55`), verbatim.
const RECORD_STATES: [&str; 15] = [
    "LVC Charging",
    "Started Charging",
    "Cooldown",
    "Started Discharging",
    "ESR Reading",
    "Resting",
    "Started Store Charging",
    "Started Store Discharging",
    "Dispose started",
    "mCap Started Charging",
    "mCap Started Discharging",
    "mCap Store Charging",
    "mCap Store Discharging",
    "Wait For ESR Test",
    "Cell rest 5 Min",
];

/// A measurement as a list or a report shows it.
#[derive(Debug, Clone, PartialEq, serde::Serialize, sqlx::FromRow)]
pub struct Measurement {
    pub id: i64,
    pub device_id: String,
    pub slot: i32,
    pub started: i64,
    pub ended: Option<i64>,
    /// The cell, as typed in (owner, 2026-11-29: an old sticker's ID may be the first).
    pub cell: Option<String>,
    /// The charger's profile for the slot (`get_chemistry`'s array as sent), as read at the mCap
    /// start before it; None when none was read.
    pub profile: Option<serde_json::Value>,
    /// megacnc's `Cells` totals (`20261206000000_measurement_totals.sql`); None on one from before.
    #[sqlx(flatten)]
    pub totals: Totals,
}

/// megacnc 1d4ea31 `Cells` (`models.py:43-75`): what `add_new_cell`, `update_cell_data` and
/// `cell_test_complete` keep of a test. `capacity` mAh (`CaP`), `esr` ohm, durations seconds (`AcL`).
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, sqlx::FromRow)]
pub struct Totals {
    pub capacity: Option<f64>,
    pub esr: Option<f64>,
    pub test_duration: Option<f64>,
    pub charge_duration: Option<f64>,
    pub discharge_duration: Option<f64>,
    pub cycles_count: Option<i32>,
    pub temp_before_test: Option<i32>,
    pub avg_temp_charging: Option<i32>,
    pub avg_temp_discharging: Option<i32>,
    pub max_temp_charging: Option<i32>,
    pub max_temp_discharging: Option<i32>,
}

/// `SELECT` of a [`Measurement`]'s columns, then `$rest`.
macro_rules! select_measurement {
    ($rest:literal) => {
        concat!(
            "SELECT id, device_id, slot, unix_seconds(started) AS started,
             unix_seconds(ended) AS ended, cell, profile, capacity, esr, test_duration,
             charge_duration, discharge_duration, cycles_count, temp_before_test,
             avg_temp_charging, avg_temp_discharging, max_temp_charging, max_temp_discharging
             FROM measurement ",
            $rest
        )
    };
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
                    // `cell_test_complete` (`tasks.py:73-97`): `Avg`/`Max('temperature')` over the
                    // readings in 'Started Charging' and in 'Started Discharging', `or 0`, into an
                    // `IntegerField` (`int()`, cut toward zero: `trunc`).
                    sqlx::query(
                        "UPDATE measurement SET ended = now(),
                           avg_temp_charging = trunc(coalesce((SELECT avg(temperature) FROM measurement_sample
                               WHERE measurement_id = $1 AND state = 'Started Charging'), 0))::integer,
                           avg_temp_discharging = trunc(coalesce((SELECT avg(temperature) FROM measurement_sample
                               WHERE measurement_id = $1 AND state = 'Started Discharging'), 0))::integer,
                           max_temp_charging = trunc(coalesce((SELECT max(temperature) FROM measurement_sample
                               WHERE measurement_id = $1 AND state = 'Started Charging'), 0))::integer,
                           max_temp_discharging = trunc(coalesce((SELECT max(temperature) FROM measurement_sample
                               WHERE measurement_id = $1 AND state = 'Started Discharging'), 0))::integer
                         WHERE id = $1",
                    )
                    .bind(id)
                    .execute(pool)
                    .await?;
                    continue;
                }
                Some(id) => id,
                None if cell.amp.abs() > TAKEN_UP_MA => {
                    // The slot's profile, as last read at an mCap start (`cell_profile`); the
                    // totals as `add_new_cell` starts them (`functions.py:219-231`).
                    sqlx::query_scalar(
                        "INSERT INTO measurement (space_id, device_id, slot, started, profile,
                             capacity, esr, test_duration, charge_duration, discharge_duration,
                             cycles_count, temp_before_test, avg_temp_charging,
                             avg_temp_discharging, max_temp_charging, max_temp_discharging)
                         VALUES ($1, $2, $3, now(),
                                 (SELECT profile FROM cell_profile WHERE device_id = $2 AND slot = $3),
                                 $4, $5, $6, 0, 0, $7, trunc($8::float8)::integer, 0, 0, 0, 0)
                         RETURNING id",
                    )
                    .bind(space)
                    .bind(machine)
                    .bind(slot)
                    .bind(cell.cap)
                    .bind(cell.esr)
                    .bind(cell.acl)
                    .bind(cell.coc as i32)
                    .bind(cell.tmp)
                    .fetch_one(pool)
                    .await?
                }
                None => continue,
            };
            // `update_cell_data` (`tasks.py:28-50`), on every poll while the cell is in, the
            // take-up's included; in one statement, so `charge_duration` on the right is the one
            // kept before this poll, as megacnc's `cell.charge_duration`. Not kept: `voltage`,
            // `min/max/store_voltage`, `testing_current`, `status` (the readings have them).
            sqlx::query(
                "UPDATE measurement SET capacity = $2, esr = $3,
                   charge_duration = CASE WHEN $4 IN ('LVC Charging', 'Started Charging')
                       THEN $5 ELSE charge_duration END,
                   discharge_duration = CASE WHEN $4 = 'Started Discharging'
                       THEN CASE WHEN charge_duration > 0 AND $5 > charge_duration
                           THEN $5 - charge_duration ELSE $5 END
                       ELSE discharge_duration END,
                   cycles_count = $6, test_duration = $5
                 WHERE id = $1",
            )
            .bind(id)
            .bind(cell.cap)
            .bind(cell.esr)
            .bind(&cell.sts)
            .bind(cell.acl)
            .bind(cell.coc as i32)
            .execute(pool)
            .await?;
            if !RECORD_STATES.contains(&cell.sts.as_str()) {
                continue;
            }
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

    /// The profiles a cell tester's agent read at an mCap start (`FINISHED`'s `profiles`, each
    /// `{"slot": n, "chemistry": [...]}`), each the slot's last; one without a slot from 1 to 16 or
    /// a chemistry array is left out.
    pub(crate) async fn record_cell_profiles(
        &self,
        space: i64,
        machine: &str,
        profiles: &[serde_json::Value],
    ) -> Result<(), BoxError> {
        let pool = self.pg().admin(Bypass::Writer);
        for p in profiles {
            let (Some(slot), Some(chemistry)) = (
                p["slot"].as_i64().filter(|s| (1..=16).contains(s)),
                p["chemistry"].as_array(),
            ) else {
                continue;
            };
            sqlx::query(
                "INSERT INTO cell_profile (space_id, device_id, slot, profile, read)
                 VALUES ($1, $2, $3, $4, now())
                 ON CONFLICT (device_id, slot) DO UPDATE
                 SET space_id = $1, profile = $4, read = now()",
            )
            .bind(space)
            .bind(machine)
            .bind(slot as i32)
            .bind(serde_json::Value::Array(chemistry.clone()))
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
        let rows: Vec<Measurement> = sqlx::query_as(select_measurement!(
            "WHERE device_id = $1 ORDER BY measurement.started DESC"
        ))
        .bind(machine)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(rows)
    }

    /// One measurement and its readings in time order; None when the space has no such one.
    pub async fn measurement(
        &self,
        space: i64,
        id: i64,
    ) -> Result<Option<(Measurement, Vec<Reading>)>, BoxError> {
        let mut tx = self.pg().space(space).await?;
        let head: Option<Measurement> = sqlx::query_as(select_measurement!("WHERE id = $1"))
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
        let Some(head) = head else {
            return Ok(None);
        };
        let readings: Vec<Reading> = sqlx::query_as(
            "SELECT extract(epoch FROM time)::float8 AS t, voltage, current_ma, discharge_mah,
                    charge_mah, state, esr_ohm, temperature, cycles
             FROM measurement_sample WHERE measurement_id = $1 ORDER BY time",
        )
        .bind(head.id)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Some((head, readings)))
    }

    /// The cell a measurement is of, as typed in; empty clears it. False when the space has no such
    /// measurement.
    pub async fn set_measurement_cell(
        &self,
        space: i64,
        id: i64,
        cell: &str,
    ) -> Result<bool, BoxError> {
        let cell = cell.trim();
        let mut tx = self.pg().space(space).await?;
        let done = sqlx::query("UPDATE measurement SET cell = $2 WHERE id = $1")
            .bind(id)
            .bind((!cell.is_empty()).then_some(cell))
            .execute(&mut *tx)
            .await?
            .rows_affected();
        tx.commit().await?;
        Ok(done == 1)
    }
}

/// A measurement as a Battery Data Format file (`.bdf.csv`: BDF README `:165` "supplemented with a
/// `.bdf` prefix", its examples `:205`, `:238`, and batterydf 0.2.0 `io.py:367`; proxy 2026-11-29,
/// journal megacell:0041): BDF's Preferred Labels as the header (README "You should use the
/// Preferred Label for your column headings"), a row per reading, every value as the charger sent it.
///
/// - `Test Time / s` from the first reading; `Unix Time / s` the reading's.
/// - `Current / A`: the charger's mA / 1000, its sign as BDF's ("positive current charges the test
///   object ... negative current discharges it"), as the charger's `AmP`.
/// - `Step Type`: the charger's state name as sent (BDF: "as reported by the cycler software").
/// - `Schedule Charging Capacity / Ah` and `Schedule Discharging Capacity / Ah`: `CCa` and `CaP`
///   / 1000, as sent. BDF: "since the most recent schedule-defined assignment event ... Changes
///   discontinuously only at schedule-defined assignments (typically a reset to zero; any value
///   may be assigned)"; the charger's start again at 0 with each action and hold through a rest
///   (measured 2026-11-29, journal megacell:0039; proxy, megacell:0041).
/// - `DC Internal Resistance / ohm`: the charger's `esr` as sent (the V1's is DC, owner 2026-11-29).
/// - `Surface Temperature / degC`: `TmP` (the cell's, owner 2026-11-29).
/// - `Cycle Count / 1`: `CoC`.
///
/// Times are what a `timestamptz` keeps (microseconds) and mAh / 1000 is printed as its shortest
/// exact decimal (`ah`), so no digits are added that were not sent.
pub fn bdf_csv(readings: &[Reading]) -> String {
    let mut out = String::from(
        "Test Time / s,Unix Time / s,Voltage / V,Current / A,Step Type,\
         Schedule Charging Capacity / Ah,Schedule Discharging Capacity / Ah,\
         DC Internal Resistance / ohm,Surface Temperature / degC,Cycle Count / 1\n",
    );
    let t0 = readings.first().map_or(0.0, |r| r.t);
    for r in readings {
        // A state name with a comma or a quote, quoted as CSV does (RFC 4180).
        let state = if r.state.contains([',', '"', '\n']) {
            format!("\"{}\"", r.state.replace('"', "\"\""))
        } else {
            r.state.clone()
        };
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{},{},{}\n",
            micros(r.t - t0),
            micros(r.t),
            r.voltage,
            ah(r.current_ma as f64),
            state,
            ah(r.charge_mah),
            ah(r.discharge_mah),
            r.esr_ohm,
            r.temperature,
            r.cycles,
        ));
    }
    out
}

/// The sidecar beside a `.bdf.csv`, as batterydf 0.2.0's own `bdf.save` writes it
/// (`<name>.bdf.metadata.json`, `metadata_parsers.py:621-630`; README `:161` "Additional metadata
/// (e.g., cell model, serial number, unique identifier) should be stored within a parallel
/// metadata file"): the cell's serial number, the charger's slot as its channel, the charger.
pub fn bdf_metadata(m: &Measurement) -> serde_json::Value {
    let mut meta = serde_json::json!({
        "battinfo_channel": { "channel": { "index": m.slot } },
        "battinfo_equipment": { "equipment": { "name": m.device_id } },
    });
    if let Some(cell) = &m.cell {
        meta["battinfo_cell"] = serde_json::json!({ "cell_instance": { "serial_number": cell } });
    }
    meta
}

/// mAh (or mA) as Ah (or A): the shortest decimal of value / 1000 that the charger's 2 decimals
/// give, without the float noise of the division (`531.15 / 1000.0` is `0.5311499999999999`).
fn ah(milli: f64) -> f64 {
    let a = milli / 1000.0;
    format!("{a:.9}").parse().unwrap_or(a)
}

/// Seconds to the microsecond: what a `timestamptz` keeps, without float noise.
fn micros(t: f64) -> f64 {
    (t * 1e6).round() / 1e6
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

    /// Every value as the charger sent it: the counters in BDF's Schedule columns, ESR 0 as 0.
    #[test]
    fn the_values_go_as_sent() {
        let rows = [
            reading(100.0, "Started Charging", 500, 0.0, 0.0, 0.0),
            reading(105.0, "Started Charging", 500, 0.0, 531.15, 0.0),
            reading(110.0, "Started Discharging", -900, 0.01, 0.0, 0.66),
            reading(115.123456, "Stored", 0, 960.28, 0.0, 0.66),
        ];
        let csv = bdf_csv(&rows);
        let lines: Vec<&str> = csv.lines().collect();
        assert_eq!(lines.len(), 5);
        assert_eq!(
            lines[0],
            "Test Time / s,Unix Time / s,Voltage / V,Current / A,Step Type,\
             Schedule Charging Capacity / Ah,Schedule Discharging Capacity / Ah,\
             DC Internal Resistance / ohm,Surface Temperature / degC,Cycle Count / 1"
        );
        assert_eq!(lines[1], "0,100,4,0.5,Started Charging,0,0,0,6.8,0");
        assert_eq!(lines[2], "5,105,4,0.5,Started Charging,0.53115,0,0,6.8,0");
        assert_eq!(
            lines[3],
            "10,110,4,-0.9,Started Discharging,0,0.00001,0.66,6.8,0"
        );
        assert_eq!(
            lines[4],
            "15.123456,115.123456,4,0,Stored,0,0.96028,0.66,6.8,0"
        );
    }

    #[test]
    fn the_metadata_is_batterydfs_sidecar() {
        let mut m = Measurement {
            id: 1,
            device_id: "mc".into(),
            slot: 2,
            started: 0,
            ended: None,
            cell: None,
            profile: None,
            totals: Totals::default(),
        };
        assert!(bdf_metadata(&m).get("battinfo_cell").is_none());
        m.cell = Some("0707".into());
        assert_eq!(
            bdf_metadata(&m),
            serde_json::json!({
                "battinfo_cell": { "cell_instance": { "serial_number": "0707" } },
                "battinfo_channel": { "channel": { "index": 2 } },
                "battinfo_equipment": { "equipment": { "name": "mc" } },
            })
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
        let dir = std::env::temp_dir().join(format!("mc-bdf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("MakerConnect__0707__20261129_001.bdf.csv");
        std::fs::write(&path, csv).unwrap();
        let meta = Measurement {
            id: 1,
            device_id: "mc".into(),
            slot: 1,
            started: 0,
            ended: None,
            cell: Some("0707".into()),
            profile: None,
            totals: Totals::default(),
        };
        std::fs::write(
            dir.join("MakerConnect__0707__20261129_001.bdf.metadata.json"),
            bdf_metadata(&meta).to_string(),
        )
        .unwrap();
        let out = std::process::Command::new(bdf)
            .arg("validate")
            .arg(&path)
            .output()
            .unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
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
        // The profile read at the mCap start (FINISHED's `profiles`): slot 2's goes with its
        // measurement; one without a slot from 1 to 16 is left out.
        let chem = serde_json::json!([2, "Li-Ion-1", 4240]);
        store
            .record_cell_profiles(
                1,
                "mc",
                &[
                    serde_json::json!({"slot": 2, "chemistry": chem}),
                    serde_json::json!({"slot": 17, "chemistry": chem}),
                ],
            )
            .await
            .unwrap();
        // Slot 2 starts charging, rests (0 mA): kept; Stored is not in megacnc's record_states.
        for (sts, amp) in [("Started Charging", 500), ("Resting", 0), ("Stored", 0)] {
            store
                .record_measurements(1, "mc", &[idle.clone(), cell(sts, amp)])
                .await
                .unwrap();
        }
        let list = store.measurements(1, "mc").await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].slot, list[0].ended), (2, None));
        assert_eq!(list[0].profile, Some(chem));
        let (_, readings) = store.measurement(1, list[0].id).await.unwrap().unwrap();
        let states: Vec<&str> = readings.iter().map(|r| r.state.as_str()).collect();
        assert_eq!(states, ["Started Charging", "Resting"]);
        // Taken out: it ends, and the empty slot is not written.
        store
            .record_measurements(1, "mc", &[idle.clone(), cell(NOT_INSERTED, 0)])
            .await
            .unwrap();
        let list = store.measurements(1, "mc").await.unwrap();
        assert!(list[0].ended.is_some());
        let (_, readings) = store.measurement(1, list[0].id).await.unwrap().unwrap();
        assert_eq!(readings.len(), 2);
        assert!(store.measurement(2, list[0].id).await.unwrap().is_none());
        // The cell, typed in; not in another space.
        assert!(
            store
                .set_measurement_cell(1, list[0].id, " 0707 ")
                .await
                .unwrap()
        );
        assert!(
            !store
                .set_measurement_cell(2, list[0].id, "x")
                .await
                .unwrap()
        );
        let (m, _) = store.measurement(1, list[0].id).await.unwrap().unwrap();
        assert_eq!(m.cell.as_deref(), Some("0707"));
    }

    /// The totals as megacnc keeps them: started by `add_new_cell`, followed by `update_cell_data`
    /// on every poll (a state outside `record_states` too), the temperatures of
    /// `cell_test_complete` when the slot is emptied.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn the_totals_as_megacnc_keeps_them(pool: sqlx::PgPool) {
        let store = Store::for_test(&pool).await;
        let cell = |sts: &str, amp: i64, cap: f64, esr: f64, acl: f64, tmp: f64| CellReading {
            cid: 0,
            vlt: 3.9,
            amp,
            cap,
            cca: 0.0,
            sts: sts.to_owned(),
            esr,
            acl,
            dic: 1,
            coc: 0,
            tmp,
            mav: 4.24,
            stv: 3.7,
            miv: 2.8,
            gid: 0,
        };
        let polls = [
            cell("Started Charging", 530, 0.0, 0.0, 10.0, -1.7),
            cell("Started Charging", 500, 0.0, 0.0, 8000.0, 7.9),
            cell("ESR Reading", -1000, 0.0, 0.66, 8100.0, 30.0),
            cell("Started Discharging", -800, 500.0, 0.66, 8200.0, -0.97),
            cell("Started Discharging", -800, 960.28, 0.66, 12000.0, -0.5),
            cell("Stored", 0, 960.28, 0.66, 12100.0, 50.0),
        ];
        let mut last = Totals::default();
        for (k, c) in polls.iter().enumerate() {
            store
                .record_measurements(1, "mc", std::slice::from_ref(c))
                .await
                .unwrap();
            let list = store.measurements(1, "mc").await.unwrap();
            last = list[0].totals.clone();
            if k == 0 {
                // add_new_cell, then update_cell_data on the same poll.
                assert_eq!(last.temp_before_test, Some(-1));
                assert_eq!(last.charge_duration, Some(10.0));
                assert_eq!(last.discharge_duration, Some(0.0));
                assert_eq!(last.avg_temp_charging, Some(0));
            }
        }
        // Stored is not in record_states, but update_cell_data still ran: test_duration 12100.
        assert_eq!(last.test_duration, Some(12100.0));
        assert_eq!(last.capacity, Some(960.28));
        assert_eq!(last.esr, Some(0.66));
        assert_eq!(last.charge_duration, Some(8000.0));
        // AcL 12000 > charge_duration 8000: 12000 - 8000.
        assert_eq!(last.discharge_duration, Some(4000.0));
        assert_eq!(last.cycles_count, Some(0));
        store
            .record_measurements(1, "mc", &[cell(NOT_INSERTED, 0, 0.0, 0.0, 0.0, 0.0)])
            .await
            .unwrap();
        let m = &store.measurements(1, "mc").await.unwrap()[0];
        assert!(m.ended.is_some());
        // Charging: mean(-1.7, 7.9) = 3.1 -> 3, max 7.9 -> 7; discharging: mean -0.735 -> 0
        // (int() cuts toward zero), max -0.5 -> 0. ESR Reading's 30 and Stored's 50 left out.
        assert_eq!(m.totals.avg_temp_charging, Some(3));
        assert_eq!(m.totals.max_temp_charging, Some(7));
        assert_eq!(m.totals.avg_temp_discharging, Some(0));
        assert_eq!(m.totals.max_temp_discharging, Some(0));
        // The emptied slot's poll does not touch the rest.
        assert_eq!(m.totals.capacity, Some(960.28));
    }
}
