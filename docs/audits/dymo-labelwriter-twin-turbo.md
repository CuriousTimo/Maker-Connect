# DYMO LabelWriter Twin Turbo and 450 Twin Turbo: our port against DYMO's CUPS driver

**The one reference:** DYMO's own CUPS driver 1.4.0 (`dymo-cups-drivers-1.4.0`, sha256
`c60797e7e986ca329f46e9a6ab1cb6382383952b15685ed69fd91f3c7ed64f71`, GPL-2 "or any later version",
Copyright (C) Sanford L.P., taken as GPL-3 so it combines with our AGPL-3.0), in
`reference/dymo-cups-drivers-1.4.0`: the filter `raster2dymolw`, class `CLabelWriterDriverTwinTurbo`, with the PPDs
of DYMO Connect 1.6.4.18 (`reference/dymo-connect-1.6.4.18/ppd/lwtt.ppd` and `lw450tt.ppd`; the pairing the 450,
the 320 and the 400 have, `docs/design/labelwriter-models.md`). Its runtime is CUPS **v2.4.20, commit `ef80eea`**
(`reference/cups-2.4.20`). Ours: `crates/engine/src/ports/dymo_cups/`, the 450's port
([dymo-labelwriter-450.md](dymo-labelwriter-450.md): its sections 1, 2, 4 and 5 are this port's too; its function
and test tables include the Twin Turbo class and its tests). What the Twin Turbo adds is only below (#217).

## Result

- **The real filter against the port, on the same pages: identical** in **20 of 20** cases on each PPD (stdout
  bytes, the stderr lines, the exit status; the no-printer case without the stderr lines and the repeated status
  requests, as the 450's), every `InputSlot` choice among them; and in **61 of 61** `PageSize` choices of each PPD
  for the page header (CUPS's own `cupsRasterInterpretPPD` on the real PPD against the port's).
- Both PPDs take **`CLabelWriterDriverTwinTurbo`** with `CDriverInitializerLabelWriterTwinTurboWithLM`: in the real
  filter by the PPD's `*ModelName`, in the port by the same dispatch (`raster2dymolw.rs`).
- **Driver side only.** No agent device, no hub profile (owner, 2026-12-06: a model becomes selectable through
  #220, one LabelWriter kind with the model read from the printer).
- **Not tried on a printer.** Nothing was read from a Twin Turbo.

Run: `python3 -I scripts/dymo-labelwriter-twin-turbo-check.py check` (`ppd_lwtt.rs` and `ppd_lw450tt.rs` are what the
PPDs give; the driver's source and the PPDs hold what the port relies on, below), and `... proof` (needs `cargo build
-p maker-connect-engine --example dymo_cups_proof`; builds the real filter and the helper on libcups, as the 450's).
The script runs the 450's code (`scripts/dymo-labelwriter-450-check.py`) once per PPD;
`cargo test -p maker-connect-engine dymo_cups`.

## 1. The class and the roll

| What | Reference | Ours | Result |
|---|---|---|---|
| The model names | `lwtt.ppd:42` `*ModelName: "DYMO LabelWriter Twin Turbo"`, `lw450tt.ppd:42` `*ModelName: "DYMO LabelWriter 450 Twin Turbo"` | `ppd_lwtt.rs`, `ppd_lw450tt.rs` `MODEL_NAME` (generated, checked) | **identical** |
| The dispatch | `raster2dymolw.cpp:78-79` `!strcasecmp(ppd->modelname, "DYMO LabelWriter Twin Turbo") \|\| !strcasecmp(ppd->modelname, "DYMO LabelWriter 450 Twin Turbo")`, `:83` `CCupsFilter<CLabelWriterDriverTwinTurbo, CDriverInitializerLabelWriterTwinTurboWithLM, CLabelWriterLanguageMonitor> Filter;` | `raster2dymolw.rs`: `CupsFilter::new(io, Class::DriverTwinTurbo)`; `cups_filter.rs` takes the Twin Turbo initializers for that class | **identical** (checked in the source by the script; proof) |
| The class | `LabelWriterDriver.h:159` `class CLabelWriterDriverTwinTurbo: public CLabelWriterDriver400`; of the virtuals only `~CLabelWriterDriverTwinTurbo` and `StartDoc` (:170, :172) | `Class::DriverTwinTurbo`: `EndDoc` and `EndPage` the 400's | **identical** (checked in the source; test `driver_test_twin_turbo_roll`) |
| The constructor | `LabelWriterDriver.cpp:623` `CLabelWriterDriver400(Environment), Roll_(rtAuto)` | `LabelWriterDriver::new_twin_turbo` | **identical** |
| `StartDoc` | `LabelWriterDriver.cpp:634-635` `CLabelWriterDriver400::StartDoc();` `SendRollSelect(Roll_);` | `start_doc`: the base's, then `send_roll_select` | **identical** (test; proof) |
| `GetRoll`, `SetRoll`, `SendRollSelect` | `LabelWriterDriver.cpp:638-648`, `:665-671` | `get_roll`, `set_roll`, `send_roll_select` | **identical** |
| The roll command | `LabelWriterDriver.cpp:653-659` `{ESC, 'q', '0'}`, `rtLeft` `'1'`, `rtRight` `'2'` | `get_roll_select_command` | **identical** (proof: `ESC q 0/1/2` in the bytes) |
| The roll option | `CupsFilterLabelWriter.cpp:103-114` `ppdFindMarkedChoice(ppd, "InputSlot")`; `"Left"` gives `rtLeft`, `"Right"` gives `rtRight`, any other `rtAuto`; none marked: `WARNING: unable to get InputSlot choice` | `process_ppd_options_twin_turbo` | **identical** (test `filter_test_roll`; proof: Auto, Left, Right, `left`, a value that is no choice) |
| The roll to the monitor | `CupsFilterLabelWriter.cpp:141-142` `CDriverInitializerLabelWriterTwinTurbo::ProcessPPDOptions(...)`, `LM.SetRoll(Driver.GetRoll());` | `process_ppd_options_twin_turbo_with_lm` | **identical** (proof: the monitor's `SynchronizeRoll` writes `ESC q` before the driver's) |
| The page options | `CupsFilterLabelWriter.cpp:146-149`: the base's only, no `LM.SetPaperType` | `process_page_options_twin_turbo_with_lm` | **identical** (proof: continuous cases) |
| The PPD's option | `lwtt.ppd:627-632` / `lw450tt.ppd:633-638`: `*OpenUI *InputSlot/Media Source: PickOne`, `*OrderDependency: 10 AnySetup *InputSlot`, `*DefaultInputSlot: Auto`, `*InputSlot Auto/Auto: "<</cupsMediaPosition 0>>setpagedevice"`, `Left/Left Roll` `1`, `Right/Right Roll` `2` | `ppd_lwtt.rs`, `ppd_lw450tt.rs` `OPTIONS` (generated, checked); the default is the PPD's, none of ours | **identical** |
| `cupsMediaPosition` in the header | `raster-interpret.c:1523-1534` sets `h->MediaPosition`; the filter does not read it | the port's interpreter ignores it (no field) | **identical** (headers 61 of 61; the filter's output) |
| The page size code with `InputSlot` | `ppd-emit.c:1177-1187` `ppd_handle_media`: no `ManualFeed`, no `*RequiresPageRegion`, a `*cupsFilter` (`lwtt.ppd:31`, `lw450tt.ppd:31`): `ppdMarkOption(ppd, "PageSize", size->name)` | `emit_codes_any`: the `PageSize` code | **identical** (checked in the PPDs by the script; headers) |
| `AP_D_InputSlot` | `ppd-mark.c:800-815` clears the marked `InputSlot` | `mark_option_quick` | **identical** (test `the_twin_turbo_ppds`; not in the proof) |

## 2. The real filter against the port, on the same pages

As the 450's section 3, once with `lwtt.ppd` (`DEVICE_URI` `usb://DYMO/LabelWriter%20Twin%20Turbo`) and once with
`lw450tt.ppd` (`usb://DYMO/LabelWriter%20450%20Twin%20Turbo`); the cases are in
`scripts/dymo-labelwriter-twin-turbo-check.py` (`lw.CASES`). The status on the back channel is TOF (`02`) unless
named. Bytes are those of `lwtt.ppd` / `lw450tt.ppd`.

| Case | Options (`argv[5]`) | Result |
|---|---|---|
| default size (`w167h288`), defaults (`InputSlot` `Auto`) | none | **identical** (40,173 / 40,173 bytes) |
| default size, `DEVICE_URI` not `usb://` | none | **identical** (40,169 / 40,169) |
| 1 in x 1 in (`w72h72`) | none | **identical** (6,634 / 6,634) |
| jewelry (`w154h64`), NLL | `DymoHalftoning=NLL` | **identical** (10,325 / 10,325) |
| shipping, Default (1 bit) | `DymoHalftoning=Default` | **identical** (27,685 / 27,685) |
| address (`w79h252`), Dark and Graphics | `DymoPrintDensity=Dark DymoPrintQuality=Graphics` | **identical** (17,970 / 32,370; on `lw450tt.ppd` the page is named by the job and Graphics is 300x600) |
| `w72h154`, light density, the highest resolution | `DymoPrintDensity=Light Resolution=300dpi` / `Resolution=300x600dpi` | **identical** (11,552 / 11,552) |
| continuous, wide (`w154h792`) | none | **identical** (82,469 / 82,469) |
| `w54h144`, `DEVICE_URI` not set | `DymoPrintDensity=Medium` | **identical** (8,413 / 8,413) |
| `w72h72`, no printer: the back channel never answers | none | **identical** in the label's bytes and the exit status (6,646 / 6,646); **not compared**: the stderr lines and the number of `ESC A` requests (as the 450's section 3) |
| noise picture, ErrorDiffusion (`w79h252`) | none | **identical** (41,199 / 41,199) |
| noise picture, NLL (`w72h154`) | `DymoHalftoning=NLL` | **identical** (22,903 / 22,903) |
| roll Auto | `InputSlot=Auto` | **identical** (40,173 / 40,173; `ESC q 0`) |
| roll Left | `InputSlot=Left` | **identical** (40,173 / 40,173; `ESC q 1`) |
| roll Right | `InputSlot=Right` | **identical** (40,173 / 40,173; `ESC q 2`) |
| roll in lower case (`w79h252`) | `InputSlot=left` | **identical** (17,970 / 17,970) |
| a value that is no choice of the PPD (`w79h252`) | `InputSlot=Middle` | **identical** (17,970 / 17,970; not marked, the default `Auto` stays) |
| roll Right, `DEVICE_URI` not `usb://` (`w72h72`) | `InputSlot=Right` | **identical** (6,630 / 6,630) |
| roll Left, continuous, NLL (`w154h792`) | `InputSlot=Left DymoHalftoning=NLL` | **identical** (84,356 / 84,356) |
| roll Right, Dark and Graphics (`w79h252`) | `InputSlot=Right DymoPrintDensity=Dark DymoPrintQuality=Graphics` | **identical** (17,970 / 32,370) |

The page header of **every one of the 61 `PageSize` choices** of each PPD: CUPS's against the port's: **61 of 61
identical** on both.

## 3. Not covered

- **A real printer.** No Twin Turbo was connected: its IEEE-1284 device ID, its status bytes (one per roll), the USB
  interface, the labels' real position.
- **A roll change on the back channel against the real filter.** A case with `ROLL_CHANGED_BIT` (`0a`) in every status
  byte did not end in 300 s in the real filter, so it is not in the proof; why is **not checked** (the monitor's tests
  of that bit, `LabelWriterLanguageMonitor.cpp:130`, `:152-155`, are a guess at the cause). Only the port's mock test
  `lm_test_roll_changed_bit` covers that path.
- The filter without the back channel (`raster2dymolw.cpp:86-90`, `CDriverInitializerLabelWriterTwinTurbo` with
  `CDummyLanguageMonitor`): `IsBackchannelSupported()` is always true (:44-53). The initializer itself is ported and
  tested (`filter_test_roll`).
- An agent device and a hub profile for the Twin Turbos (#220).
- Everything the 450's section 6 lists.
