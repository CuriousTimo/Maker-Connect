-- Hours per week per member on a machine group's machines (owner, 2026-12-08, item 6;
-- docs/notes/hub-extras.md, crate::quota); empty: no limit.
ALTER TABLE machine_groups ADD COLUMN hours_per_week double precision;
