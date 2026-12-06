-- Each person's effective device actions per machine, materialised (docs/design/authz.md, "The materialised
-- table"): rebuilt in the same transaction as any grant, group, membership, role or machine change, which
-- also bumps the space's authz_epoch. The bits are crate::access::actions (a test compares them).
--
-- Today's rule, as crate::access's Legacy::may had it: a guest views; a member or more operates a machine
-- without induction; with induction, what their live grants give (on the machine or a group it is in, the
-- highest), else view; admins and owners also manage every machine.

CREATE TABLE device_access (
    space_id bigint NOT NULL,
    user_id bigint NOT NULL,
    machine_id text NOT NULL,
    actions bigint NOT NULL,
    PRIMARY KEY (space_id, user_id, machine_id),
    FOREIGN KEY (machine_id, space_id) REFERENCES machines (id, space_id) ON DELETE CASCADE ON UPDATE CASCADE
);
CREATE INDEX device_access_by_machine ON device_access (space_id, machine_id);

CREATE TABLE authz_epoch (
    space_id bigint PRIMARY KEY REFERENCES spaces (id) ON DELETE CASCADE,
    epoch bigint NOT NULL,
    rebuilt_at timestamptz NOT NULL
);

GRANT SELECT ON device_access, authz_epoch TO maker_connect_app;
ALTER TABLE device_access ENABLE ROW LEVEL SECURITY;
CREATE POLICY in_space ON device_access USING (space_id = app_space());
ALTER TABLE authz_epoch ENABLE ROW LEVEL SECURITY;
CREATE POLICY in_space ON authz_epoch USING (space_id = app_space());

CREATE FUNCTION role_rank(role text) RETURNS int LANGUAGE sql IMMUTABLE
    AS $$ SELECT CASE role WHEN 'guest' THEN 0 WHEN 'member' THEN 1 WHEN 'admin' THEN 2 WHEN 'owner' THEN 3 END $$;
CREATE FUNCTION level_rank(level text) RETURNS int LANGUAGE sql IMMUTABLE
    AS $$ SELECT CASE level WHEN 'view' THEN 0 WHEN 'use' THEN 1 WHEN 'operate' THEN 2 WHEN 'manage' THEN 3 END $$;

-- Rebuilds one space's rows and bumps its epoch. Runs as the tables' owner (the triggers below call it
-- from the app role's space transaction; an organisation role reaches every space of the organisation).
CREATE FUNCTION rebuild_device_access(s bigint) RETURNS void
    LANGUAGE plpgsql VOLATILE SECURITY DEFINER SET search_path = pg_catalog, public
    AS $$
    BEGIN
        IF s IS NULL OR NOT EXISTS (SELECT 1 FROM spaces WHERE id = s) THEN
            RETURN;
        END IF;
        -- One rebuild of a space at a time.
        PERFORM pg_advisory_xact_lock(1296319553, s::int);
        DELETE FROM device_access WHERE space_id = s;
        INSERT INTO device_access (space_id, user_id, machine_id, actions)
        WITH people AS (
            SELECT user_id, max(r) AS r FROM (
                SELECT user_id, role_rank(role) AS r FROM memberships WHERE space_id = s
                UNION ALL
                SELECT o.user_id, role_rank(o.role) FROM org_memberships o
                    JOIN spaces sp ON sp.organisation_id = o.organisation_id WHERE sp.id = s
            ) x WHERE r IS NOT NULL GROUP BY user_id
        ), given AS (
            SELECT machine_id, user_id, max(l) AS l FROM (
                SELECT machine_id, user_id, level_rank(level) AS l FROM machine_grants
                    WHERE space_id = s AND (expires_at IS NULL OR expires_at > now())
                UNION ALL
                SELECT m.machine_id, g.user_id, level_rank(g.level) FROM group_grants g
                    JOIN machine_group_members m ON m.group_id = g.group_id
                    WHERE g.space_id = s AND (g.expires_at IS NULL OR g.expires_at > now())
            ) x GROUP BY machine_id, user_id
        )
        SELECT s, p.user_id, m.id,
               -- view 1; use 1|64|128 = 193; operate (with G-code and Start burn, as today) 463.
               CASE
                   WHEN p.r = 0 THEN 1
                   WHEN m.induction_required = 0 THEN 463
                   WHEN g.l IS NULL OR g.l = 0 THEN 1
                   WHEN g.l = 1 THEN 193
                   ELSE 463
               END
               -- device.manage 16: admins and owners.
               | CASE WHEN p.r >= 2 THEN 16 ELSE 0 END
        FROM people p
        CROSS JOIN machines m
        LEFT JOIN given g ON g.machine_id = m.id AND g.user_id = p.user_id
        WHERE m.space_id = s;
        INSERT INTO authz_epoch (space_id, epoch, rebuilt_at) VALUES (s, 1, now())
            ON CONFLICT (space_id) DO UPDATE SET epoch = authz_epoch.epoch + 1, rebuilt_at = now();
    END
    $$;
REVOKE ALL ON FUNCTION rebuild_device_access(bigint) FROM PUBLIC;

-- The triggers: the space (or spaces) of the changed row, before and after.
CREATE FUNCTION device_access_changed() RETURNS trigger
    LANGUAGE plpgsql VOLATILE SECURITY DEFINER SET search_path = pg_catalog, public
    AS $$
    DECLARE
        sp bigint;
    BEGIN
        IF TG_TABLE_NAME = 'org_memberships' THEN
            FOR sp IN SELECT id FROM spaces
                WHERE organisation_id IN (
                    CASE WHEN TG_OP <> 'INSERT' THEN OLD.organisation_id END,
                    CASE WHEN TG_OP <> 'DELETE' THEN NEW.organisation_id END)
                ORDER BY id
            LOOP
                PERFORM rebuild_device_access(sp);
            END LOOP;
        ELSE
            IF TG_OP <> 'INSERT' THEN
                PERFORM rebuild_device_access(OLD.space_id);
            END IF;
            IF TG_OP <> 'DELETE' AND (TG_OP = 'INSERT' OR NEW.space_id IS DISTINCT FROM OLD.space_id) THEN
                PERFORM rebuild_device_access(NEW.space_id);
            END IF;
        END IF;
        RETURN NULL;
    END
    $$;
REVOKE ALL ON FUNCTION device_access_changed() FROM PUBLIC;

CREATE TRIGGER device_access_changed AFTER INSERT OR UPDATE OR DELETE ON memberships
    FOR EACH ROW EXECUTE FUNCTION device_access_changed();
CREATE TRIGGER device_access_changed AFTER INSERT OR UPDATE OR DELETE ON org_memberships
    FOR EACH ROW EXECUTE FUNCTION device_access_changed();
CREATE TRIGGER device_access_changed AFTER INSERT OR UPDATE OR DELETE ON machine_grants
    FOR EACH ROW EXECUTE FUNCTION device_access_changed();
CREATE TRIGGER device_access_changed AFTER INSERT OR UPDATE OR DELETE ON group_grants
    FOR EACH ROW EXECUTE FUNCTION device_access_changed();
CREATE TRIGGER device_access_changed AFTER INSERT OR UPDATE OR DELETE ON machine_group_members
    FOR EACH ROW EXECUTE FUNCTION device_access_changed();
-- A machine added, removed, moved, or its induction changed; not its telemetry.
CREATE TRIGGER device_access_changed AFTER INSERT OR DELETE ON machines
    FOR EACH ROW EXECUTE FUNCTION device_access_changed();
CREATE TRIGGER device_access_moved AFTER UPDATE OF space_id, induction_required ON machines
    FOR EACH ROW
    WHEN (OLD.space_id IS DISTINCT FROM NEW.space_id OR OLD.induction_required IS DISTINCT FROM NEW.induction_required)
    EXECUTE FUNCTION device_access_changed();

-- A grant's expiry (authz.md: "an expired grant counts as absent"): before a request reads the person's
-- rows, a space with a grant expired since its last rebuild is rebuilt, so an expired right is gone at the
-- next request, as when the rights were read per request.
CREATE FUNCTION device_access_fresh() RETURNS void
    LANGUAGE plpgsql VOLATILE SECURITY DEFINER SET search_path = pg_catalog, public
    AS $$
    DECLARE
        s bigint := app_space();
        since timestamptz;
    BEGIN
        SELECT rebuilt_at INTO since FROM authz_epoch WHERE space_id = s;
        IF since IS NULL OR EXISTS (
            SELECT 1 FROM machine_grants WHERE space_id = s AND expires_at > since AND expires_at <= now()
            UNION ALL
            SELECT 1 FROM group_grants WHERE space_id = s AND expires_at > since AND expires_at <= now()
        ) THEN
            PERFORM rebuild_device_access(s);
        END IF;
    END
    $$;
REVOKE ALL ON FUNCTION device_access_fresh() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION device_access_fresh() TO maker_connect_app;

-- Today's rows.
SELECT rebuild_device_access(id) FROM spaces;
