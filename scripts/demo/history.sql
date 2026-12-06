-- Demo history, relative to now(): 7 days of jobs and temperatures for each FDM printer.
-- Run as postgres on maker_connect after each restore (maker-connect-demo-reset).
\set ON_ERROR_STOP 1
BEGIN;
DELETE FROM jobs WHERE space_id = 1;
DELETE FROM sample WHERE space_id = 1 AND time < now() - interval '2 minutes';

-- Jobs: 3 a day for 7 days per printer, mostly finished, a few failed or stopped.
WITH p AS (
  SELECT m.id AS machine_id, f.id AS file_id, f.name AS file_name, row_number() OVER (ORDER BY m.name) AS n
  FROM machines m
  JOIN LATERAL (
    SELECT id, name FROM files
    WHERE name LIKE CASE m.profile WHEN 'prusa/mini' THEN '%MINIIS%' WHEN 'creality/ender-3' THEN '%ENDER3%' ELSE '%MK3S%' END
    ORDER BY name LIMIT 1) f ON true
  WHERE m.space_id = 1 AND m.profile IN ('prusa/mk3s', 'prusa/mk4', 'prusa/mini', 'prusa/coreone', 'creality/ender-3')
), j AS (
  SELECT p.*, d, k,
         date_trunc('day', now()) - make_interval(days => d) + make_interval(hours => 8 + k * 4 + (p.n::int % 3)) AS start_at,
         70 + ((d * 7 + k * 13 + p.n::int * 5) % 50) AS minutes,
         (d * 31 + k * 17 + p.n::int * 11) % 20 AS roll
  FROM p, generate_series(1, 7) d, generate_series(0, 2) k
)
INSERT INTO jobs (space_id, machine_id, file_id, file_name, state, created_at, started_at, ended_at, reason, used, by_name)
SELECT 1, machine_id, file_id, file_name,
       CASE WHEN roll = 0 THEN 'failed' WHEN roll = 1 THEN 'stopped' ELSE 'finished' END,
       start_at - interval '3 minutes', start_at,
       start_at + make_interval(mins => CASE WHEN roll < 2 THEN minutes / 3 ELSE minutes END),
       CASE WHEN roll = 0 THEN 'Filament runout' WHEN roll = 1 THEN 'Stopped by Demo Visitor' END,
       CASE WHEN roll < 2 THEN 4.0 ELSE 12.5 END,
       (ARRAY['Demo Admin', 'Demo Visitor', 'Sam', 'Alex', 'Jordan'])[1 + (d + k) % 5]
FROM j;

-- Every old print was taken off its bed and confirmed, so no machine asks for it.
UPDATE jobs SET taken_at = ended_at + interval '20 minutes',
                confirmed_at = CASE WHEN state = 'finished' THEN ended_at + interval '20 minutes' END,
                confirmed_good = CASE WHEN state = 'finished' THEN 1 END,
                confirmed_by = CASE WHEN state = 'finished' THEN by_name END
WHERE space_id = 1;

-- The demo visitor may operate every machine (a laser too) but the Core One, which shows asking.
-- 463: the operate preset (crate::access::actions::level_actions).
DELETE FROM action_grants WHERE space_id = 1 AND machine_id IS NOT NULL;
INSERT INTO action_grants (space_id, machine_id, user_id, actions, granted_by, granted_at)
SELECT 1, m.id, u.id, 463, 1, now() - interval '30 days'
FROM machines m, users u WHERE m.space_id = 1 AND u.name = 'demo' AND m.name <> 'Core One';

-- Label printers are for everyone: no permission needed.
UPDATE machines SET induction_required = 0 WHERE space_id = 1 AND profile LIKE 'dymo/%';

UPDATE spaces SET name = 'Acme' WHERE id = 1;
UPDATE organisations SET name = 'Acme' WHERE id = 1;

-- Temperatures and fans every minute while a job ran.
INSERT INTO sample (time, space_id, device_id, metric, value)
SELECT t, 1, jb.machine_id, mt.id,
       CASE mt.id WHEN 1 THEN 215 + 2 * sin(extract(epoch FROM t) / 90) WHEN 2 THEN 215
                  WHEN 3 THEN 60 + 0.5 * sin(extract(epoch FROM t) / 300) WHEN 4 THEN 60
                  WHEN 5 THEN 5200 + 200 * sin(extract(epoch FROM t) / 60) ELSE 7400 END
FROM jobs jb, generate_series(jb.started_at, jb.ended_at, interval '1 minute') t, metric mt
WHERE jb.space_id = 1;
-- Room temperature in between, every 10 minutes.
INSERT INTO sample (time, space_id, device_id, metric, value)
SELECT t, 1, m.id, mt.id, CASE WHEN mt.id IN (1, 3) THEN 21 + random() ELSE 0 END
FROM machines m, generate_series(now() - interval '7 days', now() - interval '3 minutes', interval '10 minutes') t, metric mt
WHERE m.space_id = 1 AND m.profile IN ('prusa/mk3s', 'prusa/mk4', 'prusa/mini', 'prusa/coreone', 'creality/ender-3')
  AND NOT EXISTS (SELECT 1 FROM jobs jb WHERE jb.machine_id = m.id AND t BETWEEN jb.started_at AND jb.ended_at);
-- A queue of work waiting on the Classroom MINI; the demo visitor's own may be moved or taken out.
DELETE FROM machine_queue WHERE space_id = 1;
INSERT INTO machine_queue (space_id, machine_id, file_id, file_name, by_name, pos, added_at, by_user)
SELECT 1, m.id, f.id, f.name, q.by_name, q.pos, now() - make_interval(mins => q.ago),
       CASE WHEN q.by_name = 'Demo Visitor' THEN (SELECT id FROM users WHERE name = 'demo') END
FROM machines m,
     (VALUES (1, 'Sam', 95), (2, 'Alex', 60), (3, 'Demo Visitor', 25), (4, 'Jordan', 10)) q(pos, by_name, ago),
     LATERAL (SELECT id, name FROM files WHERE name LIKE '%MINIIS%' ORDER BY name LIMIT 1) f
WHERE m.space_id = 1 AND m.name = 'Classroom MINI';

-- Cameras that show a still (an agent's USB camera, as the hub keeps it): three on a machine, one of the room.
DELETE FROM cameras WHERE space_id = 1;
INSERT INTO cameras (space_id, name, source, url, machine_id, view_role, created_at, fingerprint, token, snapshot_at)
SELECT 1, c.name, 'agent', '', m.id, 'member', now() - interval '30 days', 'demo-' || c.file, md5(random()::text), now()
FROM (VALUES ('Classroom MINI camera (sample picture)', 'Classroom MINI', 'classroom-mini'),
             ('Workshop MK3S camera (sample picture)', 'Workshop MK3S', 'workshop-mk3s'),
             ('Laser Bay camera (sample picture)', 'Laser Bay', 'laser-bay'),
             ('Workshop room (sample picture)', NULL, 'workshop-room')) c(name, machine, file)
LEFT JOIN machines m ON m.space_id = 1 AND m.name = c.machine;
INSERT INTO camera_snapshots (camera_id, space_id, jpeg)
SELECT id, 1, pg_read_binary_file('/var/lib/maker-connect-demo/cams/' || substr(fingerprint, 6) || '.jpg')
FROM cameras WHERE space_id = 1;
-- The filament colours are demo samples: names and hex values approximate, not the makers' own.
UPDATE filament SET comment = 'Demo sample: colour approximate, not the maker''s own value.'
WHERE space_id = 1 AND (name LIKE 'Prusament %' OR name LIKE 'Devil Design %');
COMMIT;
CALL refresh_continuous_aggregate('sample_1m', now() - interval '8 days', now() - interval '1 minute');
CALL refresh_continuous_aggregate('sample_1h', now() - interval '8 days', now() - interval '1 hour');
SELECT state, count(*) FROM jobs GROUP BY 1 ORDER BY 1;
