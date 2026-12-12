# G-code viewer (#111; design #112, build #113)

**Owner 2026-12-12:** "ja, begin met #112"; "B, beide, exact"; design approved "ja, akkoord, bouw #113". Reference: OctoPrint 2.0.2 (`38fd876`), the
bundled plugin `gcodeviewer` (AGPLv3, `__init__.py:115`); facts with quotes in `docs/notes/gcode-viewer-2.0.2.md`.

## What it is fed

1. **The file**, as the worker fetches it (`worker.js`, `fetch(fileURL)`): text G-code, with
   `X-Original-Content-Length` (OctoPrint's `StorageFileDownloadHandler`; the worker's per-line percentage).
   A `.bgcode` is sent as the text our libbgcode port makes of it (`crate::bgcode::to_gcode`), the header
   its length.
2. **The print's place**: `(data.progress.filepos * 100.0) / self.loadedFileSize` (`gcodeviewer.js:665`),
   only while `self.loadedFileSize === data.job.file.size` (`:655`).

## Choices (owner)

- **B: the glue ported.** `viewer/ui.js`, `reader.js`, `renderer.js`, `worker.js`, `lib/pako.js` and the
  CSS are taken over unchanged. `gcodeviewer.js` (Knockout, `OCTOPRINT_VIEWMODELS`, `settingsViewModel`,
  `OctoPrint.coreui`, `OctoPrint.files.get`) is ported function by function to plain JS, each function
  naming its source line. The viewer's own libraries (jQuery, lodash, pusher.color, Modernizr) come from
  OctoPrint 2.0.2's `static/js/lib`, unchanged; Knockout and bootstrap-slider are not needed after the port.
- **Both places:** the file's detail panel on Files (no progress), and the machine page's Now tab during a
  print (the running job's file, following it).
- **Exact:** following is by the byte, `printing_file_byte` (SDK extension part 9, approved), from the
  Marlin and MK3 agents. A Buddy printer shows its file without following it (its `progress` is the
  slicer's `M73`). A print from the printer's own SD card: the file is not the hub's, so no viewer.

## Ours (UI only)

- Who sees it: whoever may download the file (OctoPrint's `GCODE_VIEWER` + `FILES_DOWNLOAD`: we have no
  separate grant).
- Size gate: OctoPrint's defaults kept, `sizeThreshold` 20 MB, `mobileSizeThreshold` 2 MB, approve to load
  above them. `skipUntilThis`, `alwaysCompress`, `compressionSizeThreshold` at OctoPrint's defaults
  (`None`, `False`, 200 MB), no settings page.

## Steps for #113 (one commit each)

1. The viewer's files and libraries into the hub, byte-identical, licence notice; `routes.txt` regenerated.
   The worker served at a path ending `/plugin/gcodeviewer/static/js/viewer/worker.js` (its base URL
   computation, unchanged).
2. Hub route for the viewer's file: text G-code (bgcode converted), `X-Original-Content-Length`; a test
   against OctoPrint's headers.
3. `gcodeviewer.js` ported (plain JS), the viewer in the Files detail panel.
4. `printing_file_byte`: the agent's Marlin (`port.rs` job position) sends it (the MK3's PrusaLink port
   keeps it at `prusalink/job.rs:416`, but that port does not run on the agent yet: wired when it does), the hub keeps it in the telemetry; the machine page's Now tab shows the running file, following it.
5. Audit `docs/audits/gcodeviewer.md`: the files' hashes against the reference, the port table of
   `gcodeviewer.js`, the feed per link; "not covered".
