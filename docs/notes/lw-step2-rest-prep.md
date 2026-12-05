# #232 step 2, the other models: facts from DYMO's files

Read-only prep for the models of step 2 after the 330 and the 400. Sources: `reference/dymo-connect-1.6.4.18`
(PPDs, `catalog/Papers.xml`) and `reference/dymo-cups-drivers-1.4.0` (`src/lw/raster2dymolw.cpp`,
`src/lw/CupsFilterLabelWriter.cpp`). Found by ref-scout, every line below checked again by `diff` and `grep`.

| PPD | `*ModelName` (line 42) | Nearest done PPD: what `diff` shows besides the name lines | Class (`raster2dymolw.cpp`) | Width | `Papers.xml` group | `PageSize` choices |
|---|---|---|---|---|---|---|
| `lw330t.ppd` | `DYMO LabelWriter 330 Turbo` | `lw330.ppd`: one extra line `*VariablePaperSize: False`; `*Product` reads `"(DYMO LabelWriter 330 Tubo)"` (DYMO's typo) | in neither list: the last `else` (`:111-123`), `CLabelWriterDriver` | 84 (no entry at `CupsFilterLabelWriter.cpp:66-75`) | none | 57 |
| `lw400t.ppd` | `DYMO LabelWriter 400 Turbo` | `lw400.ppd`: it lacks `*RequiresPageRegion All: True` | 400/450 list (`:92-98`), `CLabelWriterDriver400` | 84 | `Papers.xml:1099-1120` (the 400's), 13 `ExcludedPapers` (`:1107-1119`) | 61 |
| `lw450t.ppd` | `DYMO LabelWriter 450 Turbo` | `lw450.ppd`: nothing | 400/450 list, `CLabelWriterDriver400` | 84 | `Papers.xml:1142-1166` (the 450's), 10 `ExcludedPapers` (`:1156-1165`) | 61 |
| `lw450dl.ppd` | `DYMO LabelWriter 450 DUO Label` | `lw450.ppd`: only the comment `Copyright (C) 2008` for 2009 | 400/450 list, `CLabelWriterDriver400` | 84 | `Papers.xml:1142-1166` (the 450's) | 61 |
| `lwduol.ppd` | `DYMO LabelWriter DUO Label` | `lw400.ppd`: it lacks `*RequiresPageRegion All: True` | 400/450 list, `CLabelWriterDriver400` | 84 | `Papers.xml:1099-1120` (the 400's) | 61 |

## What this means for the build (recipe: `docs/design/labelwriter-models.md`)

- **450 Turbo and 450 DUO Label:** their PPD is the 450's in every option and page. Today they are driven with
  `lw450.ppd` (#232). A PPD of their own changes only `*ModelName`, which picks the same class.
- **400 Turbo and DUO Label:** the 400's pages and the 400's group. The one difference, `*RequiresPageRegion`:
  not checked whether the port or the generator reads that keyword.
- **330 Turbo:** the 330's pages, no group. `*VariablePaperSize: False`: not checked whether the port reads it.
- Not in this note: the USB product ids and IEEE-1284 device IDs (no units here).
