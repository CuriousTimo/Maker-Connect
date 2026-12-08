-- A queued file that waits for a Host, Admin or Owner to approve it (machine_groups.jobs_need_approval;
-- docs/notes/hub-extras.md, item 5). Refused: it stays awaiting, with why as its problem.
ALTER TABLE machine_queue ADD COLUMN awaiting_approval boolean NOT NULL DEFAULT false;
