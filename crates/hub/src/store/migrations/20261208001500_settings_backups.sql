-- A Marlin printer's settings kept as a backup (#150): which `M503` commands are backups. What the
-- printer answered is the command's own `output` (commands.output), as it said it, not copied;
-- removing a backup removes only this mark, the command record stays (kept forever).
CREATE TABLE settings_backups (
    command_id bigint PRIMARY KEY,
    space_id bigint NOT NULL REFERENCES spaces (id),
    machine_id text NOT NULL,
    requested_by text NOT NULL,
    requested_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX settings_backups_by_machine ON settings_backups (space_id, machine_id);

GRANT SELECT, INSERT, DELETE ON settings_backups TO maker_connect_app;
ALTER TABLE settings_backups ENABLE ROW LEVEL SECURITY;
CREATE POLICY in_space ON settings_backups USING (space_id = app_space());
