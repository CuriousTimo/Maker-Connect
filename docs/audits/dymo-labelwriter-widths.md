# DYMO LabelWriter 300, 310, 315, SE450 and 4XL: our port against DYMO's CUPS driver

**The one reference:** DYMO's own CUPS driver 1.4.0 (`dymo-cups-drivers-1.4.0`, sha256
`c60797e7e986ca329f46e9a6ab1cb6382383952b15685ed69fd91f3c7ed64f71`, GPL-2 "or any later version",
Copyright (C) Sanford L.P., taken as GPL-3 so it combines with our AGPL-3.0), in
`reference/dymo-cups-drivers-1.4.0`: the filter `raster2dymolw`, with each model's PPD from DYMO Connect 1.6.4.18
(`reference/dymo-connect-1.6.4.18/ppd/lw300.ppd`, `lw310.ppd`, `lw315.ppd`, `se450.ppd`, `lw4xl.ppd`; the
pairing the 450 has with `lw450.ppd`, owner 2026-11-24). Its runtime is CUPS **v2.4.20, commit `ef80eea`**
(`reference/cups-2.4.20`). Ours: `crates/engine/src/ports/dymo_cups/`, the same port as the 450's
([dymo-labelwriter-450.md](dymo-labelwriter-450.md): its sections 1, 2, 4 and 5 are this port's too, unchanged).
What these five add is only below: their PPDs and their print width (#216).

## Result

- **The real filter against the port, on the same pages: identical** in every case (stdout bytes, the stderr
  lines, the exit status; the no-printer case without the stderr lines and the repeated status requests, as the
  450's): **300: 16 of 16, 310: 16 of 16, 315: 16 of 16, SE450: 17 of 17, 4XL: 15 of 15.** Each set includes
  a label as wide as the head or wider (below).
- **The page header** of every `PageSize` choice (CUPS's own `cupsRasterInterpretPPD` on the real PPD against
  the port's): **300: 28 of 28, 310: 28 of 28, 315: 28 of 28, SE450: 61 of 61, 4XL: 70 of 73.** The 3 of the 4XL
  differ in `cupsInteger[0]` only (section 3).
- **The width:** `head_dots` in each profile is the driver's `MaxPrintWidth` x 8, checked by the script against
  `CupsFilterLabelWriter.cpp:66-75`.
- **Not tried on a printer.** Nothing was read from any of these five.

Run: `python3 -I scripts/dymo-labelwriter-widths-check.py check` (each `ppd_<stem>.rs` is what its PPD gives; the
class, the width, and the profile's `head_dots` and `dpi`, from the driver's source and the PPD), and `... proof
[stem]` (needs `cargo build -p maker-connect-engine --example dymo_cups_proof`; builds the real filter and the
helper on libcups, as the 450's). The script runs the 450's code (`scripts/dymo-labelwriter-450-check.py`) once per
PPD; `cargo test -p maker-connect-engine --features devices dymo_cups geometry`.

## 1. Class, width, resolution

| PPD | `*ModelName` (`:42`) | Class (`raster2dymolw.cpp:78-123`) | Width (`CupsFilterLabelWriter.cpp`) | `head_dots` | `*DefaultResolution` | Result |
|---|---|---|---|---|---|---|
| `lw300.ppd` | `DYMO LabelWriter 300` | in no list: the last `else` (`:111-123`), `CLabelWriterDriver` | `:66-69` `Driver.SetMaxPrintWidth(58);` | 464 | `:329` `300dpi` | **identical** (proof) |
| `lw310.ppd` | `DYMO LabelWriter 310` | the same | `:66-69`, 58 | 464 | `:329` `300dpi` | **identical** (proof) |
| `lw315.ppd` | `DYMO LabelWriter 315` | the same | `:66-69`, 58 | 464 | `:329` `300dpi` | **identical** (proof) |
| `se450.ppd` | `DYMO LabelWriter SE450` | the same | `:74-75` `Driver.SetMaxPrintWidth(56);` | no profile (section 4) | `:461` `203dpi` (also `203x138dpi`, `:463`) | **identical** (proof) |
| `lw4xl.ppd` | `DYMO LabelWriter 4XL` | the 400/450 list (`:92-98`), `CLabelWriterDriver400` | `:71-72` `Driver.SetMaxPrintWidth(156);` | 1248 | `:509` `300dpi` | **identical** (proof) |

In the port: `raster2dymolw.rs` (the same dispatch) and `cups_filter_label_writer.rs:70-78` (the same widths); the
width truncates each line in `label_writer_driver.rs` `process_raster_line` (`LabelWriterDriver.cpp:286-289`). Not
changed by this step. The SE450's resolution is the one PPD here that `ProcessPPDOptions` matches (`203dpi`,
`203x138dpi`, `CupsFilterLabelWriter.cpp:26-37`): both are proof cases.

## 2. The cases: a label as wide as the head

The 450's cases on each model's own pages (the 300's PPD has no `w167h288`; it takes its default `w79h252`), plus:

| Model | Head | Case | Raster width (CUPS) | Result |
|---|---|---|---|---|
| 300, 310, 315 | 464 dots | widest page `w118h252.1` (30337 Audio Cassette): ErrorDiffusion, NLL, noise | 459 | **identical** (16 of 16 each) |
| 300, 310, 315 | | `w102h792` Continuous, Narrow | 393 | **identical** |
| SE450 | 448 dots | `w176h292` 30856 Badge Card Label: as wide as the head | 448 | **identical** |
| SE450 | | `w167h288.1` 30364 Name Badge Label, `w167h756` PC Postage EPS (noise): wider than the head, cut to 56 bytes | 450 | **identical** (the driver's `truncated` warning on both sides) |
| SE450 | | `Resolution=203dpi` and `203x138dpi` | | **identical** |
| 4XL | 1248 dots | `w308h7680` Banner, 4 in: as wide as the head | 1248 | **identical** (1,267,019 bytes) |
| 4XL | | `w296h452` 4 in x 6 in (default; also noise), `w252h77` (`cupsInteger0 44`), `w288h167` (`cupsInteger0 33`) | 1200, 972, 1121 | **identical** |

## 3. The 4XL's three continuous pages: `cupsInteger[0]`

`lw4xl.ppd:213-215` `w154h7680`, `w308h7680` and `w154h792` have no `/cupsInteger0` in their code. CUPS then leaves
its start value: `raster-interpret.c:181-188` `#ifdef __APPLE__ ... h->cupsInteger[0] = 0x80000000;`. The libcups
the proof runs against is macOS's, so its header has `int0=2147483648`; the port follows the build without
`__APPLE__` (`raster.rs`, `cups_raster_interpret_ppd`) and has 0.

| What | Reference | Ours | Result |
|---|---|---|---|
| The header field | macOS libcups: `cupsInteger[0]` = 0x80000000 | 0 (CUPS on Linux) | **differs** (3 of 73 headers) |
| What the driver does with it | `CupsFilterLabelWriter.cpp:94` `SetPageOffset(point_t(PageHeader.cupsInteger[0], 0))` (an `int`: negative); `LabelWriterDriver.cpp:279` `if (PageOffset_.x > 0)`: skipped | 0: skipped | **identical** (the proof's bytes and stderr on `w308h7680` and `w154h792`) |

## 4. Ours

- Engine: `PpdFile::lw300`, `lw310`, `lw315`, `se450`, `lw4xl` (`cups/ppd.rs`), their generated modules, and
  `geometry::lw300`, `lw310`, `lw315`, `lw4xl` (the catalogue's rolls on each PPD's pages). Tests:
  `the_width_models_ppds_name_their_model`, `geometry::width_models_tests`.
- Hub: profiles `dymo/labelwriter-300`, `-310`, `-315`, `-4xl` (`media_from_port`, `dpi`, `head_dots`; no `[detect]`
  and no drawing), and `media_dots` takes the profile's `head_dots` as the head (the 450's 672 without one). Test:
  `a_labelwriters_head_is_its_profiles`.
- Rolls: `Papers.xml` (comments taken out) lists the 300, 310 and 315 in no printer group (as the 320 and 330); the
  4XL in the 450's group `LabelWriter400` with `<ExcludedPapers />` (`:1196-1202`). A roll is kept when its page is a
  `PageSize` of the model's PPD with the same text.
- **The agent device** (#220): one LabelWriter kind, the model read from the printer (`backendGetMakeModel`,
  `crates/engine/src/ports/dymo_cups/models.rs`); wire type `dymo.labelwriter-<slug>`, the profile's `[detect]`.

## 5. Not covered

- **A real printer**, and the IEEE-1284 device ID of each (#220).
- **The SE450's rolls and profile:** `Papers.xml:1216-1221` gives the SE450 its own paper group `LabelWriterSE450`
  (`:824-909`: "- offset" and "- virtual" papers), which the generated catalogue (`dymo_connect_lw450.rs`, group
  `LabelWriter400`) does not carry. Open: how DYMO Connect uses that group's `Offset`.
- The 4XL's papers that are not a `PageSize` of `lw450.ppd` (`1744907 4 in x 6 in` and the others in
  `dymo_connect_lw450.rs` `NOT_COVERED`): the catalogue is generated against the 450's PPD.
- Custom page sizes (`*CustomPageSize`, all five PPDs): not ported (as the 450's).
- The status flow of a paper-out, a roll change or a failed read against the real filter.
