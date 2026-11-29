-- The cell a measurement is of (#296), typed in on the report (whether the charger sends a cell's
-- ID: not checked). BDF README
-- (354d2e5) `:153-155` names the file after it (`CellName`) and `:161` puts the "serial number,
-- unique identifier" in "a parallel metadata file". An old sticker's ID may be the first
-- (owner, 2026-11-29). None until typed in.
ALTER TABLE measurement ADD COLUMN cell text;
GRANT UPDATE (cell) ON measurement TO maker_connect_app;
