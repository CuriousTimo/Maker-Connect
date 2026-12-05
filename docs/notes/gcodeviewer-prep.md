# gcodeviewer-prep.md — Read-only Reference Brief for Issue #111

**Approved Reference Tree & Commit:** `reference/OctoPrint-1.11.8` (commit from the OctoPrint-1.11.8 tag)

---

## 1. File List of the Plugin (path, size, licence header, browser vs Python)

| File | Size | Licence Header | Type |
|------|------|----------------|------|
| `reference/OctoPrint-1.11.8/src/octoprint/plugins/gcodeviewer/__init__.py` | 4,177 B | Line 1: `__license__ = "GNU Affero General Public License http://www.gnu.org/licenses/agpl.html"`<br>Line 2: `__copyright__ = "Copyright (C) 2020 The OctoPrint Project - Released under terms of the AGPLv3 License"` | Python (backend) |
| `reference/OctoPrint-1.11.8/src/octoprint/plugins/gcodeviewer/templates/gcodeviewer_tab.jinja2` | 8,684 B | Not found (Jinja2 template) | Browser (template) |
| `reference/OctoPrint-1.11.8/src/octoprint/plugins/gcodeviewer/templates/gcodeviewer_settings.jinja2` | 3,795 B | Not found | Browser (template) |
| `reference/OctoPrint-1.11.8/src/octoprint/plugins/gcodeviewer/templates/gcodeviewer_initscript.jinja2` | 143 B | Not found | Browser (template, injects worker URL) |
| `reference/OctoPrint-1.11.8/src/octoprint/plugins/gcodeviewer/static/css/gcodeviewer.css` | 630 B | Not found | Browser (CSS) |
| `reference/OctoPrint-1.11.8/src/octoprint/plugins/gcodeviewer/static/less/gcodeviewer.less` | 794 B | Not found | Browser (LESS source) |
| `reference/OctoPrint-1.11.8/src/octoprint/plugins/gcodeviewer/static/js/gcodeviewer.js` | 40,376 B | Not found | Browser (JS view-model) |
| `reference/OctoPrint-1.11.8/src/octoprint/plugins/gcodeviewer/static/js/viewer/ui.js` | 6,530 B | Not found | Browser (JS UI coordinator) |
| `reference/OctoPrint-1.11.8/src/octoprint/plugins/gcodeviewer/static/js/viewer/renderer.js` | 47,980 B | Not found | Browser (JS canvas renderer) |
| `reference/OctoPrint-1.11.8/src/octoprint/plugins/gcodeviewer/static/js/viewer/worker.js` | 29,221 B | Not found | Browser (Web Worker, parsing + analysis) |
| `reference/OctoPrint-1.11.8/src/octoprint/plugins/gcodeviewer/static/js/viewer/reader.js` | 10,210 B | Not found | Browser (JS model processor) |
| `reference/OctoPrint-1.11.8/src/octoprint/plugins/gcodeviewer/static/js/lib/pako.js` | 273,987 B | Line 1: `/*! pako 2.0.4 https://github.com/nodeca/pako @license (MIT AND Zlib) */` | Browser (third-party, zlib/deflate) |

---

## 2. Every Piece of Data the Browser Code Asks of the Server

### A. URLs Fetched
| Source | URL Pattern | Purpose | Reference |
|--------|-------------|---------|-----------|
| `gcodeviewer.js:524` | `OctoPrint.files.downloadPath("local", path)` → resolves to `/downloads/files/local/<path>` | Download G-code file for parsing | `reference/OctoPrint-1.11.8/src/octoprint/static/js/app/client/files.js:21-26` |
| `worker.js:440-446` | `baseUrl + "/plugin/gcodeviewer/skipuntilcheck/local/" + path` | Check if `skipUntilThis` string exists in file | `reference/OctoPrint-1.11.8/src/octoprint/plugins/gcodeviewer/__init__.py:82-103` |

### B. OctoPrint JS Client Calls
- `OctoPrint.files.downloadPath("local", path)` — constructs the download URL (see `files.js:160-165`)
- `OctoPrint.coreui.browser.mobile` — boolean, mobile detection
- `OctoPrint.coreui.browserTabVisible` — boolean, tab visibility
- `OctoPrint.coreui.browser.chrome` — boolean, Chrome detection
- `OctoPrintClient.escapePath(filename)` — URL-escapes path segments

### C. View-Model Observables Subscribed To (via `DataUpdater`)
The view-model receives two push callbacks via `DataUpdater` (see `dataupdater.js:322-331`):
- **`fromHistoryData(data)`** — called on initial load / history replay; `data` = full state snapshot
- **`fromCurrentData(data)`** — called on each live update; `data` = incremental state

Both pass the same JSON structure (from `StateMonitor.get_current_data()`, `standard.py:2133-2140`):

```json
{
  "state": {
    "text": "Printing",
    "flags": {
      "printing": true,
      "paused": false,
      "operational": true,
      "ready": false,
      "error": false,
      "closedOrError": false,
      "loading": false
    },
    "error": null
  },
  "job": {
    "file": {
      "path": "local/path.gcode",
      "origin": "local",
      "date": 1234567890,
      "size": 123456,
      "display": "path.gcode"
    },
    "estimatedPrintTime": 3600,
    "filament": { "tool0": { "length": 12345, "volume": 0 } }
  },
  "progress": {
    "completion": 45.7,
    "filepos": 56432,
    "printTime": 1800,
    "printTimeLeft": 2100,
    "printTimeLeftOrigin": "estimate"
  },
  "currentZ": 2.3,
  "offsets": {},
  "resends": 0
}
```

**Fields the viewer reads** (verbatim from `gcodeviewer.js`):
- `data.state.flags.printing` / `data.state.flags.paused` (line 603-604)
- `data.job.file.path` / `.date` / `.size` / `.origin` (lines 608-610, 624-634)
- `data.progress.completion` (line 619)
- `data.job.file.origin !== "sdcard"` (line 625)

### D. Settings Read from `settingsViewModel`
All under `settings.settings.plugins.gcodeviewer.*`:
| Setting | Default (from `__init__.py:54-61`) | Used In |
|---------|-----------------------------------|---------|
| `mobileSizeThreshold` | `2 * 1024 * 1024` (2 MB) | `gcodeviewer.js:360, 640` |
| `sizeThreshold` | `20 * 1024 * 1024` (20 MB) | `gcodeviewer.js:357, 637` |
| `skipUntilThis` | `None` | `gcodeviewer.js:527, 103` |
| `alwaysCompress` | `False` | `gcodeviewer.js:126, 143` |
| `compressionSizeThreshold` | `200 * 1024 * 1024` (200 MB) | `gcodeviewer.js:128, 144` |

### E. Printer Profile Data (via `settings.printerProfiles.currentProfileData()`)
- `volume.formFactor`, `volume.width`, `volume.depth`, `volume.origin` → bed dimensions (circular/rectangular, centered)
- `extruder.count`, `extruder.sharedNozzle`, `extruder.offsets` → tool offsets
- `axes.x.inverted`, `axes.y.inverted` → axis inversion
- `feature_g90InfluencesExtruder` → G90/G91 affects E-axis

---

## 3. How It Learns a Running Print's Place in the File

**Exact mechanism (verbatim quotes):**

1. **Progress percentage from server** (`reference/OctoPrint-1.11.8/src/octoprint/plugins/gcodeviewer/static/js/gcodeviewer.js:619`):
   ```javascript
   self._renderPercentage(data.progress.completion);
   ```
   Called when `self.tabActive && self.currentlyPrinting && self.renderer_syncProgress() && !self.waitForApproval()`.

2. **`_renderPercentage` converts % → layer + command index** (`reference/OctoPrint-1.11.8/src/octoprint/plugins/gcodeviewer/static/js/gcodeviewer.js:569-582`):
   ```javascript
   self._renderPercentage = function (percentage) {
       var cmdIndex = GCODE.gCodeReader.getCmdIndexForPercentage(percentage);
       if (!cmdIndex) return;
       GCODE.renderer.render(cmdIndex.layer, 0, cmdIndex.cmd);
       GCODE.ui.updateLayerInfo(cmdIndex.layer);
       if (self.layerSlider !== undefined) {
           self.layerSlider.slider("setValue", cmdIndex.layer);
       }
       if (self.layerCommandSlider !== undefined) {
           self.layerCommandSlider.slider("setValue", [0, cmdIndex.cmd]);
       }
   };
   ```

3. **`getCmdIndexForPercentage` does binary search on layer + command percentages** (`reference/OctoPrint-1.11.8/src/octoprint/plugins/gcodeviewer/static/js/viewer/reader.js:80-138`):
   - `layerPercentageLookup[layer] = [start%, end%]` built in `rebuildLayerPercentageLookup` (line 160-186)
   - Each command has `percentage` (byte offset / total file size × 100) assigned during parsing (`worker.js:375, 746`)
   - Binary search on layers, then on commands within layer

**On PrintDone event** (`reference/OctoPrint-1.11.8/src/octoprint/plugins/gcodeviewer/static/js/gcodeviewer.js:663-667`):
```javascript
self.onEventPrintDone = function () {
    if (self.renderer_syncProgress() && !self.waitForApproval()) {
        self._renderPercentage(100.0);
    }
};
```

---

## 4. Python Side: Plugin Settings, Assets, Templates, API/Hooks

| Item | Detail | Reference |
|------|--------|-----------|
| **Settings defaults** | `mobileSizeThreshold: 2MB`, `sizeThreshold: 20MB`, `skipUntilThis: null`, `alwaysCompress: false`, `compressionSizeThreshold: 200MB` | `__init__.py:54-61` |
| **Settings migration** | Migrates from old `gcodeViewer` key to `plugins.gcodeviewer` | `__init__.py:66-79` |
| **Assets (JS/CSS/LESS)** | 5 JS files (incl. `pako.js`), 1 LESS, 1 CSS | `__init__.py:21-34` |
| **Template configs** | 1 tab (`gcodeviewer_tab.jinja2`, hidden unless `GCODE_VIEWER` + `FILES_DOWNLOAD` perms), 1 settings (`gcodeviewer_settings.jinja2`), 1 generic init script (`gcodeviewer_initscript.jinja2` injects `GCODE_WORKER` URL) | `__init__.py:36-52` |
| **Blueprint route** | `GET /plugin/gcodeviewer/skipuntilcheck/<origin>/<path:filename>` — returns `{ "present": bool }` | `__init__.py:81-103` |
| **Permissions required** | `GCODE_VIEWER` + `FILES_DOWNLOAD` (both 403 if missing) | `__init__.py:85-86` |
| **Hooks** | None registered (commented out at line 118-120) | `__init__.py:118-120` |

---

## 5. Third-Party Libraries Bundled / Depended On

| Library | Version | Licence | Location | Purpose |
|---------|---------|---------|----------|---------|
| **pako** | 2.0.4 | MIT AND Zlib | `static/js/lib/pako.js:1` | zlib/deflate compression for in-memory model compression (used by worker & reader) |
| **jQuery / jQuery UI** | (OctoPrint core) | MIT | Not bundled, assumed from core | Sliders, DOM, AJAX — **not checked** |
| **Knockout.js** | (OctoPrint core) | MIT | Not bundled, assumed from core | View-model bindings (`ko.observable`, `ko.pureComputed`) — **not checked** |
| **lodash / underscore** | (OctoPrint core) | MIT | Not bundled, assumed from core | `_.each`, `_.extend`, `_.forOwn`, `_.startsWith` — **not checked** |
| **Modernizr** | (OctoPrint core) | MIT | Not bundled, assumed from core | Feature detection (`Modernizr.webgl`) — **not checked** |
| **pusher (color)** | (OctoPrint core) | Not found | Not bundled, assumed from core | Color shading/alpha in renderer (`pusher.color(...).shade(...).alpha(...).html()`) — **not checked** |

---

## 6. Which OctoPrint Surfaces the Hub Already Serves (grep in `crates/`)

| OctoPrint Surface | Hub Equivalent | Location (file:line) | Status |
|-------------------|----------------|----------------------|--------|
| `GET /downloads/files/local/<filename>` | `/octoprint/{machine}/downloads/files/local/{*filename}` | `crates/hub/src/octoprint_upload.rs:62`, `crates/hub/src/access.rs:194` | **Implemented** |
| `GET /plugin/gcodeviewer/skipuntilcheck/local/<path>` | **Not found** | — | **Not found** |
| `GET /api/job` (returns `job.file.path`, `job.file.date`, `job.file.size`, `progress.completion`, `state.flags.printing/paused`) | Partial — hub has job state via `farm.rs:772-786` but no `/api/job` equivalent for the browser | `crates/hub/src/farm.rs:772-786`, `crates/hub/src/link.rs:135-143` | **Partial** — hub serves job file metadata to agent, but not the full OctoPrint `/api/job` JSON to browser |
| `GET /api/files` (file list with `path`, `date`, `size`, `origin`) | `GET /files` + `/files/{id}/download` | `crates/hub/src/files.rs:31`, `crates/hub/src/files.rs:699` | **Different API shape** |
| Printer profile (bed volume, extruder offsets, axes inversion) | Not exposed to browser | — | **Not found** |
| `settings.settings.plugins.gcodeviewer.*` | Not present | — | **Not found** |
| `OctoPrint.files.downloadPath("local", path)` | Not exposed as JS helper | — | **Not found** |
| `DataUpdater` push (`fromHistoryData` / `fromCurrentData` with `state`, `job`, `progress`) | Not implemented | — | **Not found** |

---

## Summary Counts
- **Files in plugin:** 12 (1 Python, 3 templates, 2 CSS/LESS, 6 JS including pako)
- **Browser code files:** 11 (all except `__init__.py`)
- **Data server endpoints used:** 2 (`/downloads/files/local/...`, `/plugin/gcodeviewer/skipuntilcheck/...`)
- **Settings keys:** 5
- **View-model observables subscribed:** 2 push callbacks (`fromHistoryData`, `fromCurrentData`) + settings + printer profile
- **Hub coverage:** 1 of 2 endpoints implemented; job state push not implemented; settings not exposed; printer profile not exposed

---

## "Not Found" List (Reference Does Not Specify / Hub Does Not Have)
- WebSocket / SSE protocol for live progress — OctoPrint uses `DataUpdater` over SockJS (not in gcodeviewer source, in `dataupdater.js`)
- Exact `X-Original-Content-Length` header on download response (worker uses it at `worker.js:331`) — not documented in reference
- `pusher` color library source / licence — assumed from OctoPrint core, not in gcodeviewer tree
- Hub `/api/job` equivalent returning `job.file.{path,date,size,origin}` + `progress.completion` + `state.flags.{printing,paused}`
- Hub `settings.settings.plugins.gcodeviewer.*` exposed to browser
- Hub printer profile (bed, extruder, axes) exposed to browser
- Hub `skipuntilcheck` endpoint
