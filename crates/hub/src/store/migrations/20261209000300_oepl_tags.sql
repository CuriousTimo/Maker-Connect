-- An OpenEPaperLink radio's tags (part 15, step 2; owner 2026-12-08: "tags register themselves"): each
-- tag as its last check-in told it (`struct AvailDataReq`, OpenEPaperLink `oepl-proto.h:74-85`), by
-- its mac as `mac2hex` prints it (`tag_db.cpp:120-123`), under the radio that heard it last.
CREATE TABLE oepl_tag (
    space_id bigint NOT NULL REFERENCES spaces (id),
    mac text NOT NULL,
    machine_id text NOT NULL,
    hw_type smallint NOT NULL,
    battery_mv integer NOT NULL,
    rssi smallint NOT NULL,
    lqi smallint NOT NULL,
    temperature smallint NOT NULL,
    wakeup_reason smallint NOT NULL,
    capabilities smallint NOT NULL,
    sw_version integer NOT NULL,
    channel smallint NOT NULL,
    last_seen timestamptz NOT NULL,
    PRIMARY KEY (space_id, mac),
    FOREIGN KEY (machine_id, space_id) REFERENCES machines (id, space_id) ON DELETE CASCADE
);
GRANT SELECT, INSERT, UPDATE, DELETE ON oepl_tag TO maker_connect_app;
ALTER TABLE oepl_tag ENABLE ROW LEVEL SECURITY;
CREATE POLICY in_space ON oepl_tag USING (space_id = app_space());
