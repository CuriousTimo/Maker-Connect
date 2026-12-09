-- A room camera is a device with device.view grants like any device (OQ-17 (b), owner 2026-12-09): a
-- grant's target is a machine, a machine group or a camera. Admins and owners see every camera by their
-- role (the Manage preset); below them, a room camera is seen with a device.view grant. The default grants
-- are made from today's per-camera minimum role (cameras.view_role): each member whose role in the space
-- reaches it gets device.view (1) on it; then the setting goes. A camera on a machine stays seen by whoever
-- may see the machine.

ALTER TABLE action_grants ADD COLUMN camera_id bigint REFERENCES cameras (id) ON DELETE CASCADE;
ALTER TABLE action_grants DROP CONSTRAINT action_grants_check;
ALTER TABLE action_grants ADD CONSTRAINT action_grants_one_target
    CHECK (num_nonnulls(machine_id, group_id, camera_id) = 1);
CREATE UNIQUE INDEX action_grants_camera ON action_grants (camera_id, user_id) WHERE camera_id IS NOT NULL;

INSERT INTO action_grants (space_id, user_id, camera_id, actions, granted_at)
    WITH people AS (
        SELECT space_id, user_id, max(r) AS r FROM (
            SELECT space_id, user_id, role_rank(role) AS r FROM memberships
            UNION ALL
            SELECT sp.id, o.user_id, role_rank(o.role) FROM org_memberships o
                JOIN spaces sp ON sp.organisation_id = o.organisation_id
        ) x WHERE r IS NOT NULL GROUP BY space_id, user_id
    )
    SELECT c.space_id, p.user_id, c.id, 1, now()
    FROM cameras c JOIN people p ON p.space_id = c.space_id
    WHERE c.machine_id IS NULL AND p.r < 2 AND p.r >= role_rank(c.view_role);

ALTER TABLE cameras DROP COLUMN view_role;
