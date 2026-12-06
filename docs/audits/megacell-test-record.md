# Audit: MegaCell test record and report (hub, #295)

Reference: megacnc (`1d4ea31e64b8e9b333847005759d495d3c03efa1`, alex3dbros/megacnc), `reference/megacnc`, with pandas 2.2.2
(`requirements.txt:12` `pandas>=2.2.2`).
Ours: `crates/hub/src/store/measurements.rs` (`record_measurements`), `crates/hub/src/pages/measurement_page.rs`
(`history`, `format_duration`, `totals_card`), migration `20261206000000_measurement_totals.sql`.
Checker: `scripts/megacell-history-check.py` (cuts `get_history`'s body, `megacellcnc_views.py:1258-1316`, from the file as it
stands, runs it on the 0707 test in three time zones, writes `crates/hub/tests/data/megacell-history.json`).

| Item | Reference | Ours | Result |
|---|---|---|---|
| A test starts | `tasks.py:25-26` `if (slot.current > 50 or slot.current < -50) and not slot.saved:` | `record_measurements`, `TAKEN_UP_MA` | pg test `a_slot_is_measured_while_it_works` |
| A point per poll in `record_states` | `tasks.py:52-70` | `RECORD_STATES` | pg test `a_slot_is_measured_while_it_works` |
| A test ends | `tasks.py:141-144` `if slot.saved and cell["StS"] == "Not Inserted":` | `record_measurements` | pg test `a_slot_is_measured_while_it_works` |
| Totals at the start | `add_new_cell` (`functions.py:206-246`): capacity, esr, test_duration, cycles_count, temp_before_test from the slot; charge/discharge durations and the four temperatures 0 | INSERT in `record_measurements` | pg test `the_totals_as_megacnc_keeps_them` |
| Totals every poll | `update_cell_data` (`tasks.py:28-50`): capacity, esr, charge_duration (LVC Charging, Started Charging), discharge_duration (`tasks.py:37-41`), cycles_count, test_duration | UPDATE in `record_measurements`, one statement (old `charge_duration` on the right) | pg test `the_totals_as_megacnc_keeps_them` |
| Totals at the end | `cell_test_complete` (`tasks.py:73-97`): `Avg`/`Max('temperature')` over 'Started Charging' / 'Started Discharging', `or 0`, into an `IntegerField` (`int()`) | UPDATE at Not Inserted, `trunc(coalesce(...))` | pg test `the_totals_as_megacnc_keeps_them` |
| Graph data, timeframes 5m, 1m, 30s, 10s and an unknown one, 2387 readings | `get_history` (`megacellcnc_views.py:1258-1316`) | `history` | **identical** (5/5 timeframes, every bucket's time, V, mA, °C); the reference the same in UTC, Europe/Amsterdam, Asia/Kathmandu |
| Durations as text | `formatDuration` (`static/megacellcnc/js/database.js:29-49`) | `format_duration` | unit test `durations_as_megacnc_formats_them`, expected strings from the reference's function run under node |

Run 2026-12-06: `history_identical_to_megacnc` passes on the checker's output.

Where ours differs:
- Kept with the measurement, not a cell (megacnc's `Cells`): there is no cell DB yet (#295 "Not in this step").
- Not kept from `update_cell_data`/`add_new_cell`: `voltage`, `min_voltage`, `max_voltage`, `store_voltage`, `testing_current`
  (`device.discharge_current`, megacnc's own setting), `discharge_mode`, `status`, `available`, `esr_ac`, UUID, project.
  The readings carry voltage and state.
- Measurements from before this migration have no totals: the report says "not recorded".
- The chart: one chart, voltage on the left axis, current and temperature on the right, current and temperature from zero
  (`device-slots.js:369-390`); its look, the shaded phases and the print layout are ours (UI only).

Not covered:
- `rt_10s` (megacnc's realtime chart, last 30 min): the report has no realtime chart.
- The temperature fill (`ffill().bfill().fillna(0)`) and the last `dropna()`: a reading always has V, mA and °C, so they never act.
- A test on a real slot after this change: not run (no device touched).
