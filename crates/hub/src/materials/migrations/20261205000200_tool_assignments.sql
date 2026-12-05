-- Printer tools (#284, behaviour §6, §7.2; design "A printer's tools into Materials"): what a person or
-- the printer put on each tool. A printer's report is read from its last INFO (the hub's machine
-- details), not stored here. A removed printer drops its rows (§6.9).
CREATE TABLE material_tool (
    space_id bigint NOT NULL REFERENCES spaces (id),
    device_id text NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    tool_id text NOT NULL,
    by text NOT NULL CHECK (by IN ('person', 'printer')),
    material_uuid text NOT NULL,
    spool_id bigint REFERENCES material_spool (id) ON DELETE SET NULL,
    abbreviation text NOT NULL,
    type text NOT NULL,
    updated_at text NOT NULL,
    PRIMARY KEY (device_id, tool_id)
);
GRANT SELECT, INSERT, UPDATE, DELETE ON material_tool TO maker_connect_app;
ALTER TABLE material_tool ENABLE ROW LEVEL SECURITY;
CREATE POLICY in_space ON material_tool USING (space_id = app_space());
