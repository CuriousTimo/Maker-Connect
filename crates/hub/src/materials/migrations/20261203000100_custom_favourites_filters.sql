-- Materials step 2 (#275, docs/design/materials.md): a person's custom materials, favourites and saved
-- list filters (behaviour §3, §8: "the caller's"). Per space and per person (Q4); row-level security on
-- app_space(). A catalogue uuid is plain data here, as in the catalogue's own tables.

CREATE TABLE material_custom (
    space_id bigint NOT NULL REFERENCES spaces (id),
    uuid text NOT NULL,
    user_id bigint NOT NULL,
    -- The record as the API answers it (behaviour §3.1): uuid, times and the fields sent.
    body jsonb NOT NULL,
    PRIMARY KEY (space_id, uuid)
);

CREATE TABLE material_favourite (
    space_id bigint NOT NULL REFERENCES spaces (id),
    user_id bigint NOT NULL,
    uuid text NOT NULL,
    PRIMARY KEY (space_id, user_id, uuid)
);

CREATE TABLE material_list_filter (
    space_id bigint NOT NULL REFERENCES spaces (id),
    user_id bigint NOT NULL,
    filters jsonb NOT NULL,
    PRIMARY KEY (space_id, user_id)
);

GRANT SELECT, INSERT, UPDATE, DELETE ON material_custom, material_favourite, material_list_filter
    TO maker_connect_app;
ALTER TABLE material_custom ENABLE ROW LEVEL SECURITY;
CREATE POLICY in_space ON material_custom USING (space_id = app_space());
ALTER TABLE material_favourite ENABLE ROW LEVEL SECURITY;
CREATE POLICY in_space ON material_favourite USING (space_id = app_space());
ALTER TABLE material_list_filter ENABLE ROW LEVEL SECURITY;
CREATE POLICY in_space ON material_list_filter USING (space_id = app_space());
