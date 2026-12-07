-- Damaging actions only by grant (#314; docs/design/decisions/20261118-damaging-actions-by-grant.md):
-- `device.gcode` 8, `device.firmware` 32 and `mc.laser.start` 256 leave the Operate and Manage presets
-- (crate::access::actions::DAMAGING, 296); they are given by name to one person on one device. No
-- carry-over (owner, journal:authz-313:0003): every grant loses them, every other action of it stays.
UPDATE action_grants SET actions = actions & ~296 WHERE actions & 296 <> 0;

-- 20261206000300_action_grants.sql's rule with Operate 199 (463 without 8 and 256); on a machine open to
-- members a grant counts too, for what it gives by name.
CREATE OR REPLACE FUNCTION rebuild_device_access(s bigint) RETURNS void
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
            SELECT machine_id, user_id, bit_or(a) AS a FROM (
                SELECT machine_id, user_id, actions AS a FROM action_grants
                    WHERE space_id = s AND machine_id IS NOT NULL
                      AND (expires_at IS NULL OR expires_at > now())
                UNION ALL
                SELECT m.machine_id, g.user_id, g.actions FROM action_grants g
                    JOIN machine_group_members m ON m.group_id = g.group_id
                    WHERE g.space_id = s AND (g.expires_at IS NULL OR g.expires_at > now())
            ) x GROUP BY machine_id, user_id
        )
        SELECT s, p.user_id, m.id,
               -- view 1; operate 199; and what the grants give.
               CASE
                   WHEN p.r = 0 THEN 1
                   WHEN m.induction_required = 0 THEN 199 | COALESCE(g.a, 0)
                   ELSE 1 | COALESCE(g.a, 0)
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

SELECT rebuild_device_access(id) FROM spaces;
