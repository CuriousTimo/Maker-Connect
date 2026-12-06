# DYMO LabelWriter 330 Turbo, 400 Turbo, 450 Turbo, 450 DUO Label, DUO Label: their own PPD

**The one reference:** DYMO's own CUPS driver 1.4.0 (`dymo-cups-drivers-1.4.0`, sha256
`c60797e7e986ca329f46e9a6ab1cb6382383952b15685ed69fd91f3c7ed64f71`, GPL-2 "or any later version",
Copyright (C) Sanford L.P., taken as GPL-3 so it combines with our AGPL-3.0), in
`reference/dymo-cups-drivers-1.4.0`: the filter `raster2dymolw`, with DYMO Connect 1.6.4.18's PPDs
`reference/dymo-connect-1.6.4.18/ppd/lw330t.ppd`, `lw400t.ppd`, `lw450t.ppd`, `lw450dl.ppd`, `lwduol.ppd` (the
pairing the 450, 320, 330 and 400 have). Its runtime is CUPS **v2.4.20, commit `ef80eea`** (`reference/cups-2.4.20`).
The rolls: DYMO Connect 1.6.4.18's catalogue (`catalog/Papers.xml`). Ours: `crates/engine/src/ports/dymo_cups/`, the
same port as the 450's ([dymo-labelwriter-450.md](dymo-labelwriter-450.md): its sections 1, 2, 4 and 5 are this
port's too, unchanged). No driver code is new; what these PPDs add is only below.

## Result

| PPD | `*ModelName` | Follows (only its names differ) | Class | Cases | `PageSize` headers | Rolls |
|---|---|---|---|---|---|---|
| `lw330t.ppd` | `DYMO LabelWriter 330 Turbo` (:43) | `lw330.ppd` | `CLabelWriterDriver` (the last `else`, `raster2dymolw.cpp:111-123`) | **14 of 14 identical** | **57 of 57 identical** | the catalogue, no group (as the 330) |
| `lw400t.ppd` | `DYMO LabelWriter 400 Turbo` (:42) | `lw400.ppd` | `CLabelWriterDriver400` (`:93`) | **14 of 14 identical** | **61 of 61 identical** | the 400's group, less its 13 `ExcludedPapers` |
| `lw450t.ppd` | `DYMO LabelWriter 450 Turbo` (:42) | `lw450.ppd` | `CLabelWriterDriver400` (`:97`) | **14 of 14 identical** | **61 of 61 identical** | the 450's group |
| `lw450dl.ppd` | `DYMO LabelWriter 450 DUO Label` (:42) | `lw450.ppd` | `CLabelWriterDriver400` (`:98`) | **14 of 14 identical** | **61 of 61 identical** | the 450's group |
| `lwduol.ppd` | `DYMO LabelWriter DUO Label` (:42) | `lw400.ppd` | `CLabelWriterDriver400` (`:94`) | **14 of 14 identical** | **61 of 61 identical** | the 400's group, less its 13 `ExcludedPapers` |

- Cases: the real filter built here against the port, on the same pages (stdout bytes, the stderr lines, the exit
  status; the no-printer case without the stderr lines and the repeated status requests, as the 450's). Headers:
  CUPS's own `cupsRasterInterpretPPD` on the real PPD against the port's, every field.
- **Not tried on a printer.** Nothing was read from any of these five.
- **No agent device of their own** (owner, 2026-12-06: no new agent kind per model; a model becomes selectable through
  #220, one LabelWriter kind with the model read from the printer). The engine has each PPD (`PpdFile::lw330t()` and
  the others) and the hub a profile with its rolls; no wire type and no `[detect]`.

Run: `python3 -I scripts/dymo-labelwriter-own-ppds-check.py check` (each `ppd_<stem>.rs` is what its PPD gives; each PPD
differs from the one it follows only in the lines of section 1; the class and width; the `Papers.xml` group; the two
keywords of section 2), and `... proof` (needs `cargo build -p maker-connect-engine --example dymo_cups_proof`; builds
the real filter and the helper on libcups, as the 450's, and runs the 450's 14 cases per PPD, the `300x600dpi` case as
`300dpi` where the PPD has only that). Tests: `cargo test -p maker-connect-engine --features devices own_ppd`,
`cargo test -p maker-connect-hub the_own_ppd_labelwriters_take_their_rolls`.

## 1. What differs from the PPD each follows (`diff`, checked by the script)

| PPD | Lines that differ | Read by |
|---|---|---|
| all five | `*% $Id:`, `*%  End of "$Id:`, `*PCFileName`, `*Product`, `*ModelName`, `*NickName`, `*ShortNickName`, `*APPrinterIconPath` | only `*ModelName`, by `raster2dymolw.cpp:78-98` (the class); the rest by nothing in the filter or the port |
| `lw330t.ppd` | `*Product: "(DYMO LabelWriter 330 Tubo)"` (DYMO's spelling, kept), and one line more: `*VariablePaperSize: False` (:40) | nothing (section 2) |
| `lw400t.ppd`, `lwduol.ppd` | they lack `*RequiresPageRegion All: True` (`lw400.ppd:279`) | decides nothing for these PPDs (section 2) |
| `lw450dl.ppd` | `*% Copyright (C) 2008 Sanford L.P.` for 2009 | a comment; the generated file's notice takes it |

## 2. The two keywords: read or not

| Keyword | Reference | Ours | Result |
|---|---|---|---|
| `*VariablePaperSize` | in no file of CUPS 2.4.20's `cups/`, of DYMO's driver source, or of the port: custom sizes come from `*CustomPageSize` (`ppd.c:1148-1154` `if (!strcmp(keyword, "CustomPageSize"))` ... `ppd->variable_sizes = 1;`), which `lw330.ppd` has too | not read | **identical** (checked by the script: a search of the three trees) |
| `*RequiresPageRegion` | read only in `ppd_handle_media` (`ppd-emit.c:1170-1175`). Its first test, `(!manual_feed && !input_slot) ||` (:1178), marks `PageSize` before `rpr` is looked at; none of these PPDs has `ManualFeed` or `InputSlot` | `ppd.rs` `emit_codes_any`: "no `ManualFeed`/`InputSlot`, so `ppdMarkOption(ppd, "PageSize", size->name)`" | **identical** (checked by the script; the proof's headers, on `lw400.ppd` with the keyword and `lw400t.ppd` without) |

## 3. The printer and its device ID

| What | Reference | Ours | Result |
|---|---|---|---|
| The IEEE-1284 manufacturer and model the backend finds the printer by | DYMO's PPDs and driver carry no device ID; the `usb` backend takes it from the printer (`usb-libusb.c`, `make_device_uri`) | the proof uses `usb://DYMO/LabelWriter%20<model>`, the PPD's `*ModelName` without the make, as the 450's; no agent device uses it | **not checked on a unit** |

## 4. Not covered

- **A real printer** of any of the five: the device ID, the status bytes, the USB interface, the labels' position.
- Picking one of these models on the agent (#220).
- The Twin Turbos (#217) and the other widths (#216).
- Everything the 450's section 6 lists.
