-- A measurement's totals (#295), megacnc 1d4ea31's `Cells` fields (`models.py:43-75`, the types as
-- there) as megacnc sets them: at the take-up (`add_new_cell`, `functions.py:206-246`), on every
-- poll while the cell is in (`update_cell_data`, `tasks.py:22-50`) and when the slot is emptied
-- (`cell_test_complete`, `tasks.py:73-97`). Durations are the charger's `AcL` (seconds on MCCReg
-- V1.0.2, measured 2026-11-29, journal megacell:0017). None on a measurement from before.
ALTER TABLE measurement
    ADD COLUMN capacity double precision,
    ADD COLUMN esr double precision,
    ADD COLUMN test_duration double precision,
    ADD COLUMN charge_duration double precision,
    ADD COLUMN discharge_duration double precision,
    ADD COLUMN cycles_count integer,
    ADD COLUMN temp_before_test integer,
    ADD COLUMN avg_temp_charging integer,
    ADD COLUMN avg_temp_discharging integer,
    ADD COLUMN max_temp_charging integer,
    ADD COLUMN max_temp_discharging integer;
