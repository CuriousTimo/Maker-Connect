-- Jobs need approval (owner, 2026-12-08, item 5; docs/notes/hub-extras.md): per machine group, a file
-- put on one of its printers by someone below Host waits in its queue until a Host, Admin or Owner
-- approves it.
ALTER TABLE machine_groups ADD COLUMN jobs_need_approval boolean NOT NULL DEFAULT false;
