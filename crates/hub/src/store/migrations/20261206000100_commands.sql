-- Durable command records (#17; docs/archive/plans/hub-core-v2.md §2.5, design database.md "commands"):
-- every command to a machine is a row before it is sent, kept forever (decisions/20261118-retention-defaults.md).
-- A hub that starts settles every open row `unknown` and sends nothing of it again (design processes.md,
-- "Command sweep"); a result that comes after `unknown` is kept as `late_*`, shown, never acted on (flows.md §2).
-- Today's subset of the design's columns, on today's ids: `id` is the command's 32-bit id on the wire;
-- `state` today's names (queued, sent, accepted, finished, rejected) and `unknown`. No FK to machines: a
-- record outlives its machine, like a job.
CREATE TABLE commands (
    id bigint PRIMARY KEY,
    space_id bigint NOT NULL REFERENCES spaces (id),
    machine_id text NOT NULL,
    label text NOT NULL,
    body text NOT NULL,
    json boolean NOT NULL,
    background boolean NOT NULL,
    requested_by text,
    state text NOT NULL,
    reason text,
    output text[] NOT NULL DEFAULT '{}',
    requested_at timestamptz NOT NULL DEFAULT now(),
    changed_at timestamptz NOT NULL,
    settled_at timestamptz,
    late_state text,
    late_reason text,
    late_at timestamptz
);
CREATE INDEX commands_open ON commands (machine_id) WHERE settled_at IS NULL;
CREATE INDEX commands_by_machine ON commands (space_id, machine_id, id DESC);

GRANT SELECT, INSERT, UPDATE ON commands TO maker_connect_app;
ALTER TABLE commands ENABLE ROW LEVEL SECURITY;
CREATE POLICY in_space ON commands USING (space_id = app_space());
