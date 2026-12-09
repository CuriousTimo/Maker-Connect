-- What a tag shows (#316 step 2, ours): one machine of the space, chosen on Space → Displays; none:
-- the tag is left as it is. `shown` is the last picture's key sent (etag.rs `Card::key`), so a
-- picture goes again only when it changes (owner 2026-12-09, "a").
ALTER TABLE oepl_tag ADD COLUMN shows text, ADD COLUMN shown text;
