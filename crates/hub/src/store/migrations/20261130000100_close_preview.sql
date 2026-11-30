-- A printer whose print preview the hub is to close (M604, audit D6) once it reports IDLE or
-- READY: set when a download only to the stick finishes, kept across a restart of the hub.
ALTER TABLE machines ADD COLUMN close_preview boolean NOT NULL DEFAULT false;
