# G-code viewer (#111, design #112, build #113): prep

Read-only prep, 2026-12-06. Reference: OctoPrint 1.11.8, `reference/OctoPrint-1.11.8` (plugin
`src/octoprint/plugins/gcodeviewer`, below `GV/`). Builds on the earlier file inventory in
`docs/notes/gcodeviewer-prep.md` (two corrections to it in section 1.4). Quotes are verbatim; paths
relative to the repo. Nothing here is decided; section 5 is for the owner.

## 1. What OctoPrint's viewer is, and how it is fed

### 1.1 Files and licence

| File | What | Licence evidence |
|---|---|---|
| `GV/__init__.py` | assets, templates, settings, one route | `:115` `__plugin_license__ = "AGPLv3"`; `:1-2` `"Copyright (C) 2020 The OctoPrint Project - Released under terms of the AGPLv3 License"` |
| `GV/static/js/gcodeviewer.js` (1002 lines) | the Knockout view model: OctoPrint glue | no header; plugin licence |
| `GV/static/js/viewer/ui.js`, `reader.js`, `renderer.js`, `worker.js` | the viewer itself (UI glue, model, canvas, Web Worker parser) | header `* User: hudbrog (hudbrog@gmail.com)` (`ui.js:2`, `worker.js:2`, `renderer.js:2`); no licence line |
| `GV/static/js/lib/pako.js` | deflate for the in-memory model | `:1` `/*! pako 2.0.4 https://github.com/nodeca/pako @license (MIT AND Zlib) */` |
| `GV/templates/gcodeviewer_tab.jinja2`, `_settings`, `_initscript` | the tab's HTML, settings, the worker URL | plugin licence |
| `GV/static/css/gcodeviewer.css`, `less/gcodeviewer.less` | style | plugin licence |

Origin: `docs/bundledplugins/gcodeviewer.rst:8` "The GCode Viewer plugin provides a GCode viewer based on
`Alex Ustyantsev's work <https://github.com/hudbrog/gCodeViewer>`_." The upstream hudbrog repo's own
licence is **not checked** (not in `reference/`); OctoPrint ships it under AGPLv3 (setup.py:402
`license="GNU Affero General Public License v3"`), which fits ours.

Libraries the viewer core needs from OctoPrint's page (not in the plugin):
- jQuery: `renderer.js:446` `var jqueryCanvas = $(renderOptions["container"]);`, `:1322` `$.inArray(`
- lodash: `reader.js:241` `_.forOwn(options, function (value, key) {`
- pusher.color: `renderer.js:952` `rv = colorLine[tool] = pusher`
- Modernizr: `ui.js:115` `if (!Modernizr.webgl && GCODE.renderer3d) {`
- `gcodeviewer.js` additionally: Knockout (`ko.observable`, `:13`), bootstrap-slider (`.slider("setValue"`, `:577`),
  OctoPrint's view-model registry (`:997` `OCTOPRINT_VIEWMODELS.push({`).

`THIRDPARTYLICENSES.md`: `:21` jQuery MIT, `:28` Knockout MIT, `:30` lodash MIT, `:33` Modernizr MIT,
`:37` pusher.color.js MIT, `:35` Pako MIT, `:10` Bootstrap Slider Apache 2.0. The hub ships none of
these today (grep `jquery|knockout|lodash` in `crates/hub/src`: no hit).

### 1.2 The file

1. The view model builds the URL: `gcodeviewer.js:524` `url: OctoPrint.files.downloadPath("local", path),`
2. which is `static/js/app/client/files.js:9` `var downloadUrl = "downloads/files";` +
   `:25-26` `return downloadForLocation(location) + "/" + OctoPrintClient.escapePath(filename);`,
   served by `server/__init__.py:2108-2109` `r"/downloads/files/local/(.*)",` / `util.tornado.LargeResponseHandler,`.
3. `reader.js:220-223` posts it to the worker: `cmd: "downloadAndParseGCode",` … `url: reader.url,`
4. The worker streams it: `worker.js:325` `const response = await fetch(fileURL);`
5. and needs one header for its per-line percentage: `worker.js:331`
   `var totalDownloadLength = response.headers.get("X-Original-Content-Length");`, set by
   `server/util/tornado.py:1422` `self.set_header("X-Original-Content-Length", str(self.get_content_size()))`.
6. Each line gets `(100 * currentDownloadLength) / totalDownloadLength` (`worker.js:375`), stored per
   command as `percentage: percentage,` (`worker.js:746`).
7. Text only: `worker.js:324` `const utf8Decoder = new TextDecoder("utf-8");`. No bgcode path.
8. The worker's own base URL: `worker.js:8-11` `var baseUrl = self.location.href.substring(` …
   `self.location.href.length - "/plugin/gcodeviewer/static/js/viewer/worker.js".length`; used only for
   `worker.js:441` `baseUrl + "/plugin/gcodeviewer/skipuntilcheck/local/" + path` when `skipUntil` is set
   (route `GV/__init__.py:81-82`). The worker URL itself comes from `GV/templates/gcodeviewer_initscript.jinja2:2`
   `var GCODE_WORKER = "{{ url_for('plugin.gcodeviewer.static', filename='js/viewer/worker.js') }}";`.
9. Size gate: defaults `GV/__init__.py` `"mobileSizeThreshold": 2 * 1024 * 1024,` / `"sizeThreshold": 20 * 1024 * 1024,`;
   above it the user must approve (`gcodeviewer.js:636-646`, `self.waitForApproval(true);`).

### 1.3 The progress / position

1. Socket: `static/js/app/dataupdater.js:589` `.onMessage("current", self._onCurrentData)` →
   `:330` `callViewModels(self.allViewModels, "fromCurrentData", [event.data]);`
2. `gcodeviewer.js:565-566` `self.fromCurrentData = function (data) {` / `self._processData(data);`
3. It reads only: `data.job.file.path/.date/.size/.origin` (`:608-610`, `:625` `data.job.file.origin !== "sdcard"`),
   `data.state.flags.printing || .paused` (`:602-604`), and `:619` `self._renderPercentage(data.progress.completion);`
4. `completion` is a byte fraction: `printer/standard.py:1147` `progress = self._comm.getPrintProgress()` →
   `util/comm.py:5812` `return self._pos / self._size` → `standard.py:1198` `completion=progress * 100 if progress is not None else None,`
   (a float; reaches the socket via `standard.py:141` `on_get_progress=self._updateProgressDataCallback,`
   and `:2137` `"progress": self._progress,`).
5. Percent → place: `gcodeviewer.js:570` `var cmdIndex = GCODE.gCodeReader.getCmdIndexForPercentage(percentage);`
   then `:573` `GCODE.renderer.render(cmdIndex.layer, 0, cmdIndex.cmd);` (binary search on per-command
   `percentage`, `reader.js:100-117`).
6. End: `gcodeviewer.js:663-666` `self.onEventPrintDone = function () {` … `self._renderPercentage(100.0);`
7. SD prints are not followed (`:625`). User switch: `GV/templates/gcodeviewer_tab.jinja2:37`
   `checked: renderer_syncProgress` "Sync with job progress".

So the viewer is fed **two things**: the file bytes (with `X-Original-Content-Length`), and the byte
position as a percent of the file size, as a float.

### 1.4 Corrections to `docs/notes/gcodeviewer-prep.md`

- Its "not found" list says `X-Original-Content-Length` is "not documented in reference": it is set at
  `server/util/tornado.py:1422` (above), and the hub already sends it (2.1).
- Its section 1 says the viewer JS has no licence header: true, but they carry the hudbrog author header
  (`ui.js:2`); the upstream licence is not checked.

## 2. Where it fits in our hub, and what feeds it

### 2.1 What the hub has

| Need | Hub today | Where |
|---|---|---|
| file bytes, by id | `GET /files/{id}/download`, streamed, `content-length`, no `X-Original-Content-Length` | `crates/hub/src/files.rs:31`, `:712-730` |
| file bytes, OctoPrint's URL shape | `GET /octoprint/{machine}/downloads/files/local/{*filename}` with `x-original-content-length` | `crates/hub/src/octoprint_upload.rs:62-63`, `:931` |
| bgcode → text G-code | libbgcode port `crate::bgcode::to_gcode`, used by `bytes_for_agent` | `crates/hub/src/bgcode/mod.rs:26`, `crates/hub/src/devices/printer_files.rs:914-930` |
| `/files/{id}/download` on a `.bgcode` | the raw binary (`"bgcode" … => "application/octet-stream"`) | `crates/hub/src/files.rs:744` |
| a job's file on the machine page | `job.file_id` (thumbnail) | `crates/hub/src/machine.js:1106` |
| live progress to the browser | SSE `../api/machines/stream`, `t.job` = `JobProgress {done, total}` | `crates/hub/src/machine.js:569`, `:1049-1059`; `crates/protocol/src/lib.rs:107-118` |
| Files detail panel | `files.js:275-290` (facts list) | `crates/hub/src/files.js` |

### 2.2 What `done/total` means per link (the viewer needs a byte fraction)

| Link | `done / total` | Where | Byte fraction? |
|---|---|---|---|
| OctoPrint port in the engine (agent Marlin) | `comm.get_file_position()` pos / `job.size` | `crates/engine/src/ports/octoprint/port.rs:567-569`, `:640-646` | yes, exact (like OctoPrint) |
| agent Marlin → hub over the SDK | whole percent: `marlin.rs:283` "progress: Optional[int]: the file's position in whole percent." | `crates/agent/src/marlin.rs:283` | yes, rounded down to 1 % |
| Prusa Connect printers (Buddy) at the hub | `progress` percent, total 100 | `crates/hub/src/devices/prusa_connect.rs:1061-1071` | **no in general**: Buddy `marlin_server.cpp:3626-3627` prefers `progress_data.percent_done` (the slicer's M73) and only falls back to `100.0f * queue.last_executed_sdpos / prefetch_metrics.stream_size_estimate` (`:3628-3629`) |
| PrusaLink (MK3) | `progress` int; the byte is kept locally only: `job.py:250` `self.data.printing_file_byte = current` | `reference/Prusa-Link/prusa/link/printer_adapter/job.py:246-250` | not sent to Connect (grep in the SDK and PrusaLink: no telemetry key for it) |
| GRBL laser | `p.acknowledged` / `p.total` | `crates/grbl/src/lib.rs:701-702` | lines, not bytes (not checked further; out of scope: the viewer is for FDM) |

Also: for a `.bgcode` the printer's position (if any) is in the binary file, while the viewer parses the
converted text; their byte fractions differ. **Not checked** how far.

### 2.3 Where on the pages

#112 names "the file's page and the machine page during a print (ui.md)". ui.md (`docs/design/ui.md:176-200`)
has the machine page tabs Now, Queue, Controls, Files, …, and no viewer yet. Natural fits:
- **Files**: in the file's detail panel (`files.js:275`), viewer of that file, no progress.
- **Machine page, Now tab**: beside the camera, the running job's file (`job.file_id`), synced to `t.job`.
OctoPrint itself has it as its own tab (`GV/__init__.py:39-41` `"type": "tab"`), shown only with
`GCODE_VIEWER` + `FILES_DOWNLOAD` permissions (`:43`). Placement is the owner's (UI, our side).

## 3. Design for #112, and steps for #113

Design (proposal):
1. **Take over as it is**: `viewer/ui.js`, `reader.js`, `renderer.js`, `worker.js`, `lib/pako.js`,
   `gcodeviewer.css`, unchanged, with their headers and a `LICENSE`/NOTICE line naming OctoPrint 1.11.8,
   AGPLv3, and hudbrog/gCodeViewer as origin. Their libraries (jQuery, lodash, pusher.color, Modernizr)
   taken from OctoPrint 1.11.8's own `static/js/lib` (not checked which files/versions; ask ref-scout).
2. **`gcodeviewer.js` is OctoPrint glue** (Knockout, `OCTOPRINT_VIEWMODELS`, `settingsViewModel`,
   `OctoPrint.coreui`): it cannot run as it is in the hub. Option A: ship Knockout + bootstrap-slider +
   a shim of the few `OctoPrint.*` and `settings` members it reads, and the tab template. Option B: port
   `gcodeviewer.js` to plain JS function by function (Port, don't paraphrase). Owner decides (5.1).
3. **Serve the worker at a path ending `/plugin/gcodeviewer/static/js/viewer/worker.js`**, so
   `worker.js:8-11` computes the right base without edits; set `GCODE_WORKER` to it.
4. **The file**: a hub URL that sends text G-code with `X-Original-Content-Length` = the bytes sent. For
   `.gcode`: the stored file. For `.bgcode`: `bytes_for_agent` output (the converted text), its length as
   the header. Either extend `/files/{id}/download` with the header, or a separate route; the OctoPrint
   route (`octoprint_upload.rs:62`) is per machine and per OctoPrint-instance file name, not per hub file id.
5. **The progress**: from SSE `t.job`, pass `100 * done / total` as `data.progress.completion` into
   `_processData`'s shape (`job.file.{path,date,size,origin}`, `state.flags.{printing,paused}`), only
   where the link's `done/total` is a byte fraction (2.2); elsewhere show the file without sync (or the
   owner chooses otherwise, 5.3).
6. **`skipuntilcheck`**: only needed when `skipUntilThis` is set; default `None` (`GV/__init__.py:58`).
   Leave out unless the owner wants the setting.

Build steps for #113 (each one commit, after the owner's ok on #112):
1. ref-scout: list the exact library files/versions OctoPrint 1.11.8 loads for the viewer; copy the
   viewer + libs into the hub's embedded static files unchanged, licence notice; regenerate `routes.txt`
   (memory: routes.txt after embedded change).
2. Hub route for the viewer's file (text, converted bgcode, `X-Original-Content-Length`), with a test
   comparing its headers to `tornado.py:1415-1422` (Cache-Control, Expires, X-Original-Content-Length).
3. The glue (option A or B), and the viewer in the Files detail panel; a size gate as `sizeThreshold`.
4. Machine page: the running job's file, synced from `t.job` where it is a byte fraction.
5. Audit `docs/audits/gcodeviewer.md`: viewer files byte-identical to the reference (hash check script),
   the glue's port table, the feed (header, completion) per link; "not covered" list.

## 4. The SDK extension part

`docs/design/prusa-sdk-extension.md:83`: `| maybe | the print's place in its file (the G-code viewer), if the SDK has nothing for it | to look at |`.
#112 carries the `sdk-extension` label for this row.

Searched (this note): the SDK (`Prusa-Connect-SDK-Printer-c0d7d233/prusa/connect/printer/`, "progress"
only in `download.py`, the transfer), PrusaLink (`printing_file_byte` exists, `job.py:250`,
`module_data_classes.py:84`, shown locally in `templates/link_info.html:84`, not in telemetry), Buddy
(`render.cpp:174` `JSON_FIELD_INT("progress", params.progress_percent)`; `media_position` is internal,
not in `render.cpp`), prusa-connect `inbound.go` (no byte/position key found by grep; **not checked** in full).

What the part would hold, if the owner wants sync on links that today send only whole or M73 percent:
- one new telemetry key: the byte position in the printed file (and, if needed, the file size), sent
  by the agent's Marlin/MK3 side from the value it already has (`get_file_position`, PrusaLink's
  `printing_file_byte`). Name: PrusaLink's own word is `printing_file_byte` (internal, not on the wire);
  the name is for the owner, by the rule "the SDK's naming" (`prusa-sdk-extension.md:97-99`).
- a row in "Every addition" with the search above; `scripts/sdk-extension-check.py` must pass.
- Buddy printers would not send it (they never send additions, `:102-104`): no exact sync there.

If the owner accepts whole-percent sync, the part is not needed: the row becomes "SDK has `progress`; no addition".

## 5. Open questions for the owner

1. `gcodeviewer.js` needs Knockout and OctoPrint's UI core. Ship those (A) or port it to plain JS (B)?
   #113 says "served as it is": that holds for `viewer/*` and `pako.js`, not for `gcodeviewer.js`.
2. Where: Files detail panel, machine page Now tab, its own machine tab (as OctoPrint), or several?
3. Sync on Buddy printers: their `progress` is the slicer's M73 when present, not the file position;
   the viewer would then point at the wrong command. Show without sync there, sync anyway, or nothing?
4. Whole-percent sync for agent Marlin/MK3 (what the wire carries now) enough, or the SDK extension key
   (section 4) for exact sync?
5. `.bgcode`: view the converted text (libbgcode port); sync against a printer's bgcode position is not
   comparable. Acceptable to view without sync for bgcode?
6. Settings `sizeThreshold`/`mobileSizeThreshold`/`skipUntilThis`: keep OctoPrint's defaults, expose them,
   or leave out?
7. Permission: OctoPrint gates on `GCODE_VIEWER` + `FILES_DOWNLOAD`; ours: whoever may download the file?
8. hudbrog/gCodeViewer's upstream licence is not checked; fine to rely on OctoPrint's AGPLv3 shipment?
