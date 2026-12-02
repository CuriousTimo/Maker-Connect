-- The OpenPrintTag database as the hub's catalogue (#278, docs/design/materials.md "Catalogue import",
-- "Tables and where things live"). One catalogue per hub (Q4): no space_id; row-level security that lets every space read every row (the test: every app table has it). The
-- app role reads; the import replaces every row through the admin pool (database.md allowlist #7).
-- No foreign keys: a spool or favourite keeps a catalogue uuid as plain data, so the swap can delete
-- and insert in one transaction. `body` is the row's fields as the API answers them (behaviour §1.3);
-- a uuid is text, as the YAML spells it.

CREATE TABLE catalogue_brand (uuid text NOT NULL, slug text NOT NULL, name text NOT NULL);
CREATE INDEX catalogue_brand_by_slug ON catalogue_brand (slug);

CREATE TABLE catalogue_material (uuid text NOT NULL, slug text NOT NULL, body json NOT NULL);
CREATE INDEX catalogue_material_by_uuid ON catalogue_material (uuid);

-- `uuid` null: a package with neither uuid nor a derivable one, whose id Connect Local makes from its
-- slug by a rule not known from outside (behaviour §1.4: not checked).
CREATE TABLE catalogue_package (uuid text, material_slug text NOT NULL, body json NOT NULL);
CREATE INDEX catalogue_package_by_material ON catalogue_package (material_slug);

CREATE TABLE catalogue_container (uuid text NOT NULL, slug text NOT NULL, body json NOT NULL);
CREATE INDEX catalogue_container_by_slug ON catalogue_container (slug);

-- The import's state as `GET …/catalogue` answers it (behaviour §1.5), kept over a restart. `meta`
-- null: no catalogue loaded.
CREATE TABLE catalogue_state (
    only_row boolean PRIMARY KEY DEFAULT true CHECK (only_row),
    phase text NOT NULL DEFAULT 'idle',
    reason text,
    started timestamptz,
    finished timestamptz,
    unchanged boolean NOT NULL DEFAULT false,
    meta json
);
INSERT INTO catalogue_state DEFAULT VALUES;

GRANT SELECT ON catalogue_brand, catalogue_material, catalogue_package, catalogue_container,
    catalogue_state TO maker_connect_app;
ALTER TABLE catalogue_brand ENABLE ROW LEVEL SECURITY;
CREATE POLICY every_space ON catalogue_brand FOR SELECT USING (true);
ALTER TABLE catalogue_material ENABLE ROW LEVEL SECURITY;
CREATE POLICY every_space ON catalogue_material FOR SELECT USING (true);
ALTER TABLE catalogue_package ENABLE ROW LEVEL SECURITY;
CREATE POLICY every_space ON catalogue_package FOR SELECT USING (true);
ALTER TABLE catalogue_container ENABLE ROW LEVEL SECURITY;
CREATE POLICY every_space ON catalogue_container FOR SELECT USING (true);
ALTER TABLE catalogue_state ENABLE ROW LEVEL SECURITY;
CREATE POLICY every_space ON catalogue_state FOR SELECT USING (true);
