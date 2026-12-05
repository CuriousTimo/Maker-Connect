-- Dry box slots (ours, owner 2026-12-05: "droogbox blijven ondersteunen"; not in Connect Local): a
-- location may be a dry box with a number of slots and a model from filaments/dryboxes.json; a spool in
-- it may sit in one slot. Moving a spool to another location clears its slot (materials/spools.rs).
ALTER TABLE material_location ADD COLUMN slots integer CHECK (slots BETWEEN 1 AND 64);
ALTER TABLE material_location ADD COLUMN model text;
ALTER TABLE material_spool ADD COLUMN slot integer CHECK (slot >= 1);
