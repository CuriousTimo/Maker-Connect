-- An OpenEPaperLink radio (`oepl.radio`, part 15) is no machine but a display (owner, 2026-12-08,
-- #316): the one registered as "other" before becomes `MachineKind::Display`.
UPDATE machines SET kind = '"display"'
WHERE kind = '"other"' AND details IS NOT NULL AND details::jsonb ->> 'printer_type' = 'oepl.radio';
