-- A cell tester's profile per slot (#295, owner 2026-12-04 "ja, a)"): the charger's `get_chemistry`
-- array (megacnc 1d4ea31 `api.py:89-95`, `megacellcnc_views.py:960-970`) as the agent read it at an
-- mCap start (`FINISHED`'s `profiles`), the last one per slot, kept across a restart of the hub. The
-- measurement that starts on that slot takes it (`measurement.profile`).
CREATE TABLE cell_profile (
    space_id bigint NOT NULL,
    device_id text NOT NULL,
    slot integer NOT NULL,
    profile jsonb NOT NULL,
    read timestamptz NOT NULL,
    PRIMARY KEY (device_id, slot)
);
ALTER TABLE cell_profile ENABLE ROW LEVEL SECURITY;
CREATE POLICY in_space ON cell_profile USING (space_id = app_space());

ALTER TABLE measurement ADD COLUMN profile jsonb;
