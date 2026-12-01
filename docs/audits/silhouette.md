# Audit: Silhouette cutting plotters (`mc-silhouette`, USB)

Reference: inkscape-silhouette (`d3c97e4`, 2026-11-26, fablabnbg/inkscape-silhouette, GPL-2.0, "Distribute under GPLv2 or
ask"), `reference/inkscape-silhouette`: `silhouette/Graphtec.py`, `silhouette/Transport.py` (`USBTransport`), and the
device half of `sendto_silhouette.py` (`effect()` :1203-1320, `require_media_loaded` :457-486).
Ours: `crates/silhouette` (`mc-silhouette`, GPL-2.0-only, a separate program; `lib.rs` the port, `main.rs` the job).
Checker: `scripts/silhouette-audit-check.py` (their own `SilhouetteCameo` with `dry_run`, `cmdfile` and `inc_queries`,
called as `effect()` calls it, `scripts/silhouette/isil_job.py`; `mc-silhouette --dry-run --inc-queries --cmdfile` on the
same job; the bytes compared).

| Item | Reference | Ours | Result |
|---|---|---|---|
| Status query and media check before the job | `status` (911-925), `require_media_loaded` | `SilhouetteCameo::status`, `main.rs` | identical (140/140, part of every example) |
| Firmware query, init, mat, boundary | `get_version` (1028), `initialize` (966-1026), `set_cutting_mat` (1036-1069), `set_boundary` | the same names | identical (140/140) |
| Setup per model line (Cameo 4 line, Cameo 3, older; pen, AutoBlade depth, tool holder 2, sharpen corners, pressure and speed limits, `max_pressure`, media 300, no mat, Portrait mat) | `setup` (1071-1313), `SilhouetteCameoTool` (381-417), `MEDIA`, `CAMEO_MATS`, `DEVICE` | `setup`, `SilhouetteCameoTool`, the same tables | identical (10 models x 14 examples) |
| Paths to commands: offsets, clipping (on and off), one-point paths, half-way rounding (`round` half to even) | `plot_cmds` (1410-1481), `clip_point`, `_mm_2_SU` | `plot_cmds`, `clip_point`, `mm_2_su` | identical |
| `plot`: margins, left alignment, bbox only, autocrop, end position start/below, skip init/reset, empty page | `plot` (1484-1670) | `plot` | identical |
| Long jobs: 1024-byte chunks cut at the last ETX, a status query after each | `safe_write` (835-854), `wait_for_ready` (943-964) | `safe_write`, `wait_for_ready` | identical (10 jobs of ~21 kB) |

Run 2026-12-01: 140 of 140 identical (10 models: Portrait 4, 3, 2, Portrait, Cameo, Cameo 3, Cameo 4, Cameo 5 Alpha,
Craft Robo CC300-20, the dummy device; 14 examples each). The checker catches a change: rounding half away from zero
gives 120/140, chunks of 1000 bytes 130/140.

Where ours differs:
- USB through `nusb`, not pyusb/libusb1. An IN transfer asks for the endpoint's packet size rounded up from 64 (nusb
  requires a multiple), at most 64 bytes are returned. Linux: `detach_and_claim_interface(0)`, then
  `set_configuration` and `set_alt_setting(0)` with errors ignored (their order: detach, `set_configuration`,
  `set_interface_altsetting`; nusb claims before). macOS: `claim_interface(0)` as theirs. Windows: needs WinUSB
  (Zadig), as theirs.
- Errors are returned as text and the program ends with `{"error": ...}`; theirs raise. A Linux permission error
  ends the program without their udev hint.
- The job comes as JSON on stdin (ours); progress and the end state go to stdout as JSON lines.
- `wait_for_ready`'s `state == 'None'` check is left out: in Python it compares bytes with a str and never holds.
- Their `wait_done` loop (:1296-1320) is ported as `--wait-done`, without their macOS sleep inhibitor
  (`caffeinate`, :181-205), which also keeps that loop going there; the checker runs without it (the mock
  answers `ready`, so the loop does not run).
- Progress: their `writeProgress` text is not ported; `{"progress": [done, total]}` is sent where they call
  it (in a job: "1 of 1" after the cut is sent, :1286, and in the `wait_done` loop).

The Inkscape extension (`crates/silhouette/inkscape`, a copy of `sendto_silhouette.py`): for each of their
`examples/*.svg` and two models, their extension and ours plus `mc-silhouette` (`--dry-run --inc-queries
--cmdfile`) send the same bytes, `scripts/silhouette-extension-check.py`. **Result: identical** (20 of 20).

Not covered: Bluetooth and BLE, registration marks (`regmark`, `TB123`/`TB124`/`TB23`), Curio, `multi`, the USB
transport against a real cutter (not tried; the owner's Portrait 4 is step 7 of #297), reads of answers on a real
cutter (the checker only has their mock answers: `0` for status, `None ` for the firmware).
