-- A file that overwrites a file of its name on a printer's stick: one that came in through the
-- OctoPrint upload, as OctoPrint (`server/api/files.py:701`, `allow_overwrite=True`) and
-- PrusaLink's OctoPrint upload (`web/files_legacy.py:193-196`) overwrite. Any other file asks
-- first, as Prusa Connect does (`httpapi/devicefiles.go:138`, FILE_NAME_TAKEN; owner,
-- 2026-11-30).
ALTER TABLE files ADD COLUMN overwrites boolean NOT NULL DEFAULT false;
