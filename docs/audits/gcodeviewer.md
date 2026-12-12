# G-code viewer (#112, #113)

**Reference:** OctoPrint 2.0.2 at `38fd876` (`reference/OctoPrint-2.0.2`, AGPL-3.0): the plugin
`plugins/gcodeviewer` (`static/js/viewer/*.js`, `static/js/lib/pako.js`, `static/css/gcodeviewer.css`,
`static/js/gcodeviewer.js`) and the libraries OctoPrint loads before it (`static/js/lib`).

**Ours:** `crates/hub/src/gcodeviewer/` (the files), `viewer.js` (the port of `gcodeviewer.js`),
`crates/hub/src/gcodeviewer.rs` (the page and the paths), `files.rs` `viewer_gcode` (the file).

**Checked by:** `scripts/gcodeviewer-check.py` (in `scripts/check.sh`): the files' SHA-256 against the
reference, and every function of `gcodeviewer.js` either cited in `viewer.js` or in its not-ported list.
Hub tests: `gcodeviewer::tests::the_viewer_is_served_at_octoprints_paths`,
`gcodeviewer::tests::a_files_viewer_has_its_bed`, `files::tests::the_viewer_gets_text_gcode_with_octoprints_headers`,
`devices::prusa_connect::tests::an_agents_printing_file_byte_is_taken_in`, agent
`marlin::tests::prusalinks_telemetry_keys`.

## The files

**Result: identical**, 11 of 11 byte for byte: `viewer/ui.js`, `viewer/reader.js`, `viewer/renderer.js`,
`viewer/worker.js`, `lib/pako.js`, `gcodeviewer.css`, `jquery.min.js`, `modernizr.custom.js`,
`lodash.min.js`, `pusher.color.min.js`, `loglevel.min.js`. Served at OctoPrint's own paths
(`/plugin/gcodeviewer/static/…`, `/static/js/lib/…`), so the worker's base URL comes out as in OctoPrint.

## The port of `gcodeviewer.js`

**Result:** 34 functions ported, each citing its source lines in `viewer.js`. Not ported (9), each
replaced in our page:

| Function | Why |
|---|---|
| `_retrieveToolOffsets` | OctoPrint's printer profile; no offsets given (one nozzle) |
| `_retrieveAxesConfiguration` | OctoPrint's printer profile; axes not inverted |
| `_configureLayerSlider`, `_configureLayerCommandSlider` | bootstrap-slider; range inputs |
| `onMouseOver`, `onMouseOut` | Knockout bindings; listeners on the canvas |
| `onDataUpdaterReconnect` | OctoPrint's socket; the machine page posts the state on each update |
| `onBeforeBinding` | Knockout; `initialize()` runs at load |
| `onTabChange` | OctoPrint's tabs; the viewer is its own page in a frame |

The bed comes from the profile the file was sliced for (Files) instead of OctoPrint's printer profile
(`_retrieveBedDimensions`); the settings tab is not there, OctoPrint's defaults are kept.

## The feed

| Link | OctoPrint | Ours | Result |
|---|---|---|---|
| The file | `StorageFileDownloadHandler`, `X-Original-Content-Length` | `/files/{id}/gcode`, `.bgcode` converted to text first | headers identical (hub test) |
| The print's place | `filepos`: `printer/standard.py:1392` `fileposition = job_progress.pos` | `printing_file_byte` (SDK extension part 9), from the same `job_progress.pos` of the agent's OctoPrint serial port | same value; posted as `{printing, filepos}` to `_processData` |
| Print done | `onEventPrintDone` | the job leaves and the print is on the bed: `{done: true}` | same call |

Tried 2026-12-12 on a local hub: Files, Layers on the MK3S and MINI Benchy (240 layers); Now on a virtual
MK3S printing the MK3S Benchy, the viewer from layer 8 to 12 in 15 s, no errors.

## Not covered

- The MK3: its PrusaLink port keeps the byte (`prusalink/job.rs:416`) but does not run on the agent yet.
- A Buddy printer: no byte on its wire; the viewer shows its file without following it.
- A print from the printer's own SD card or USB stick: not the hub's file, no viewer.
- `.bgcode` on a virtual machine: played by time, no byte.
- Not tried on a real Marlin printer through the agent.
