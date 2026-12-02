-- Spoolman leaves Maker Connect (#275, docs/design/materials.md, step 0): its tables go, with what
-- they held. Materials comes back on OpenPrintTag in its own tables. The tape and label types stay
-- in the machine profiles, not here. `locations` and `movements` go too: they were the stock page's.
ALTER TABLE jobs DROP CONSTRAINT jobs_spool;
ALTER TABLE jobs DROP COLUMN spool_id, DROP COLUMN used;
DROP TABLE tag, spool, filament, vendor, setting, movements, locations;
