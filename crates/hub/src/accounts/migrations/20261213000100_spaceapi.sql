-- SpaceAPI (#335, docs/design/spaceapi.md): a space's status published as SpaceAPI v15 JSON.
-- `spaceapi` holds what the space fills in (logo, url, contact, location); NULL: not published.
-- `open` and `open_changed` are the Open / Closed switch: NULL `open` is "not set yet".
ALTER TABLE spaces ADD COLUMN spaceapi jsonb;
ALTER TABLE spaces ADD COLUMN open boolean;
ALTER TABLE spaces ADD COLUMN open_changed timestamptz;
