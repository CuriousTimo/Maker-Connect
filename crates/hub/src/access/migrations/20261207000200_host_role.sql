-- The host role (#315; docs/design/decisions/20261119-host-role-and-area-rights.md): a space role between
-- member and admin. Its device presets are a member's (authz.md's role table: "as member"), so it ranks
-- with member in rebuild_device_access (no device.manage, 16). No row holds 'host' yet: every row stays.
CREATE OR REPLACE FUNCTION role_rank(role text) RETURNS int LANGUAGE sql IMMUTABLE
    AS $$ SELECT CASE role WHEN 'guest' THEN 0 WHEN 'member' THEN 1 WHEN 'host' THEN 1 WHEN 'admin' THEN 2 WHEN 'owner' THEN 3 END $$;

-- The space's own word for the role (free text; empty or null reads "host").
ALTER TABLE spaces ADD COLUMN host_label text;
