# G-code viewer (#111, design #112, build #113): 2.0.2 reference

Read-only prep, 2026-12-12. Reference: OctoPrint 2.0.2, `reference/OctoPrint-2.0.2` @ `38fd87601464ec921eacab28315b2d7944f13f07` (plugin `src/octoprint/plugins/gcodeviewer`, below `GV/`). Quotes are verbatim; paths relative to the repo. Nothing here is decided.

---

## 1. File list of the 2.0.2 plugin (path, line count, licence line)

| File | Lines | Licence evidence |
|---|---:|---|
| `GV/__init__.py` | 122 | `:1` `__license__ = "GNU Affero General Public License http://www.gnu.org/licenses/agpl.html"`; `:2` `__copyright__ = "Copyright (C) 2020 The OctoPrint Project - Released under terms of the AGPLv3 License"`; `:116` `__plugin_license__ = "AGPLv3"` |
| `GV/static/js/gcodeviewer.js` | 1055 | no header; plugin licence |
| `GV/static/js/viewer/ui.js` | 213 | `:1-5` `User: hudbrog (hudbrog@gmail.com)`; no licence line |
| `GV/static/js/viewer/reader.js` | 308 | `:1-5` `User: hudbrog (hudbrog@gmail.com)`; no licence line |
| `GV/static/js/viewer/renderer.js` | 1440 | `:1-6` `User: hudbrog (hudbrog@gmail.com)`; no licence line |
| `GV/static/js/viewer/worker.js` | 949 | `:1-5` `User: hudbrog (hudbrog@gmail.com)`; no licence line |
| `GV/static/js/lib/pako.js` | 3700+ | `:1` `/*! pako 2.0.4 https://github.com/nodeca/pako @license (MIT AND Zlib) */` |
| `GV/templates/gcodeviewer_tab.jinja2` | 186 | plugin licence |
| `GV/templates/gcodeviewer_settings.jinja2` | 74 | plugin licence |
| `GV/templates/gcodeviewer_initscript.jinja2` | 4 | plugin licence |
| `GV/static/css/gcodeviewer.css` | 1 | plugin licence |
| `GV/static/less/gcodeviewer.less` | (not counted) | plugin licence |

Origin: `docs/bundledplugins/gcodeviewer.rst:8` "The GCode Viewer plugin provides a GCode viewer based on `Alex Ustyantsev's work <https://github.com/hudbrog/gCodeViewer>`_." Upstream hudbrog repo licence **not checked**; OctoPrint ships it under AGPLv3 (`setup.py:402` `license="GNU Affero General Public License v3"`), which fits ours.

**pako version:** 2.0.4 (exact same as 1.11.8, only whitespace changes in minified file).

---

## 2. Per changed file: what changed in substance (≤3 lines each)

| File | Changes vs 1.11.8 |
|---|---|
| `__init__.py` | `check_skip_until_presence`: explicit `origin` validation (`if origin not in self._file_manager.registered_storages: flask.abort(404)` and `if not self._file_manager.capabilities(origin).path_on_disk: flask.abort(404)`); Python compat raised to `>=3.9,<4`; settings migration now also handles `skipUntilThis` (but default stays `None`); two new settings `alwaysCompress` (default `False`) and `compressionSizeThreshold` (default `200 * 1024 * 1024`). |
| `gcodeviewer.js` | **Major**: `loadFile` signature changed from `(path, date, size, force)` to `(storage, path, date, size, force)` with backwards-compat shim; uses `OctoPrint.files.get(storage, path).done(...)` to obtain `data.refs.download` instead of hardcoding `OctoPrint.files.downloadPath("local", path)`; `selectedFile` now has `storage` observable; progress calculation changed from `data.progress.completion` (percent) to `(data.progress.filepos * 100.0) / self.loadedFileSize` (byte fraction); SD card origin check removed; `_onFileLoadingError` added; `self.cachedStorage` tracked. |
| `reader.js` | Worker message now includes `storage: reader.storage` (line 224). |
| `renderer.js` | Removed `// TODO: remove in 1.7.0` comment (line 83 in 1.11.8). |
| `worker.js` | **Major**: `storage` variable added (no longer hardcoded "local"); skipUntil check URL uses `${storage}` (`baseUrl + "/plugin/gcodeviewer/skipuntilcheck/${storage}/${path}"`); `purgeLayers()` function removed; layer counting logic inverted (`if (layerExtrude) layerCnt++` vs `if (!layerExtrude)`); M218 tool offset parsing added (lines 696-726); `storage = message.storage` in `parseGCode`. |
| `gcodeviewer_tab.jinja2` | Advanced options: `renderer_chromeArcFix` checkbox now has `data-bind="visible: OctoPrint.coreui.browser.chrome"`; compression advice block guards with `ifnot: ((settings.settings.plugins.gcodeviewer.alwaysCompress()) || ...)`. |
| `gcodeviewer_settings.jinja2` | Two new fields: `alwaysCompress` checkbox and `compressionSizeThreshold` input (disabled when `alwaysCompress` true). |
| `gcodeviewer_initscript.jinja2` | Unchanged. |
| `gcodeviewer.css` / `gcodeviewer.less` | Unchanged. |

---

## 3. The feed in 2.0.2 — re-checked item by item against old note §1.2/1.3

| Item | 1.11.8 behavior | 2.0.2 behavior | Status |
|---|---|---|---|
| **File URL built** | `gcodeviewer.js:524` `OctoPrint.files.downloadPath("local", path)` → `static/js/app/client/files.js:9` `downloadUrl = "downloads/files"` + `:25-26` `return downloadForLocation(location) + "/" + escapePath(filename)` | `gcodeviewer.js:540-552` `OctoPrint.files.get(storage, path).done(data => { url: data.refs.download, ... })` | **changed**: uses `OctoPrint.files.get` (API `/api/files/{location}/{path}`) and reads `refs.download` from response; supports any storage, not only `local`. |
| **Download route** | `server/__init__.py:2108-2109` `r"/downloads/files/local/(.*)"` / `util.tornado.LargeResponseHandler` | `src/octoprint/server/util/tornado.py:1535-1608` `StorageFileDownloadHandler` at `/downloads/files/{storage}/{path}` (registered in `server/__init__.py`); `LargeResponseHandler` still used for static assets. | **changed**: route is now per-storage (`/downloads/files/{storage}/{path}`), handler `StorageFileDownloadHandler`. |
| **X-Original-Content-Length** | `server/util/tornado.py:1422` `self.set_header("X-Original-Content-Length", str(self.get_content_size()))` in `LargeResponseHandler.set_extra_headers` | `tornado.py:1489` in `LargeResponseHandler.set_extra_headers` **and** `tornado.py:1571-1572` in `StorageFileDownloadHandler.get`: `self.set_header("X-Original-Content-Length", str(size))` | **same**: header still set; now also in `StorageFileDownloadHandler`. |
| **Worker reads file** | `worker.js:324` `const utf8Decoder = new TextDecoder("utf-8");` text only; no bgcode path | **same** — `worker.js:310` identical. |
| **Worker base URL** | `worker.js:8-11` `baseUrl = self.location.href.substring(0, self.location.href.length - "/plugin/gcodeviewer/static/js/viewer/worker.js".length)` | **same** — `worker.js:8-11` identical. |
| **SkipUntil check URL** | `worker.js:441` `baseUrl + "/plugin/gcodeviewer/skipuntilcheck/local/" + path` | `worker.js:427` `` `${baseUrl}/plugin/gcodeviewer/skipuntilcheck/${storage}/${path}` `` | **changed**: uses dynamic `storage`. |
| **Size thresholds** | `GV/__init__.py:56-57` `"mobileSizeThreshold": 2 * 1024 * 1024,` / `"sizeThreshold": 20 * 1024 * 1024,` | **same** defaults, plus two new: `"alwaysCompress": False,` / `"compressionSizeThreshold": 200 * 1024 * 1024,` |
| **Progress: socket** | `static/js/app/dataupdater.js:589` `.onMessage("current", self._onCurrentData)` → `:330` `callViewModels(..., "fromCurrentData", [event.data])` | **same** — `dataupdater.js:328-331` identical. |
| **Progress: fields read** | `gcodeviewer.js:608-610` `data.job.file.path/.date/.size/.origin`, `:602-604` `data.state.flags.printing/paused`, `:619` `data.progress.completion` | **same** fields read, but `completion` no longer used for render; instead `filepos` and `size` used: `gcodeviewer.js:664-666` `(data.progress.filepos * 100.0) / self.loadedFileSize` | **changed**: calculation uses `filepos` (bytes) / `loadedFileSize` (bytes) instead of `completion` (percent). |
| **Progress: completion source** | `printer/standard.py:1147` `progress = self._comm.getPrintProgress()` → `util/comm.py:5812` `return self._pos / self._size` → `standard.py:1198` `completion=progress * 100` | `printer/standard.py:1791` `filepos = job_progress.pos` (from `PrintingFileInformation.getFilepos()` → `_pos`) and `job_progress.size` (from `getFilesize()` → `_size`); `_update_progress_data_callback` sends `completion` **and** `filepos` (see `standard.py:1847`) | **changed**: `filepos` (bytes) and `size` (bytes) now sent alongside `completion` (percent); `getPrintProgress` still returns `_pos/_size` (float) in `serial_comm.py:5966`. |
| **Percent → place** | `gcodeviewer.js:570` `getCmdIndexForPercentage(percentage)` → binary search on per-command `percentage` (`reader.js:100-117`) | **same** — `gcodeviewer.js:607` identical. |
| **PrintDone event** | `gcodeviewer.js:663-666` `self._renderPercentage(100.0)` | **same** — `gcodeviewer.js:713-716` identical. |
| **SD prints** | `gcodeviewer.js:625` `data.job.file.origin !== "sdcard"` blocks sync | **removed** — 2.0.2 does not check for `sdcard` origin. |

---

## 4. Libraries the viewer core and `gcodeviewer.js` need from OctoPrint's page in 2.0.2

All under `src/octoprint/static/js/lib/` (exact file + version + licence from `THIRDPARTYLICENSES.md`):

| Library | File in 2.0.2 | Version | Licence (THIRDPARTYLICENSES.md) |
|---|---|---|---|
| jQuery | `jquery/jquery.js` | 3.5.1 (`/*! jQuery JavaScript Library v3.5.1 */`) | MIT (`:20`) |
| lodash | `lodash.js` | (no version banner; full build 475 KB) | MIT (`:29`) |
| pusher.color | `pusher.color.min.js` | (50 KB minified) | MIT (`:36`) |
| Modernizr | `modernizr.custom.js` | (3.7 KB) | MIT (`:32`) |
| Knockout | `knockout.js` | (68 KB) | MIT (`:27`) |
| knockout.mapping | `knockout.mapping-latest.js` | (9.5 KB) | MIT (implied, not listed separately) |
| bootstrap | `bootstrap/bootstrap.js` | 2.3.2 (`bootstrap-transition.js v2.3.2`) | Apache 2.0 (`:6`) |
| bootstrap-slider | `bootstrap-slider.js` (in `bootstrap/`) | (16 KB) | Apache 2.0 (`:9`) |
| bootstrap-slider-knockout-binding | `bootstrap-slider-knockout-binding.js` | (1.6 KB) | MIT (`:8`) |

**Viewer core (`ui.js`, `reader.js`, `renderer.js`, `worker.js`) direct dependencies:**
- jQuery: `renderer.js:445` `var jqueryCanvas = $(renderOptions["container"]);` and `:1322` `$.inArray(`
- lodash: `reader.js:242` `_.forOwn(options, function (value, key) {`
- pusher.color: `renderer.js:951` `rv = colorLine[tool] = pusher.color(...)`
- Modernizr: `ui.js:115` `if (!Modernizr.webgl && GCODE.renderer3d) {`
- pako: `worker.js:58` `importScripts("../lib/pako.js");` (bundled in plugin)

**`gcodeviewer.js` additional dependencies:**
- Knockout: `ko.observable` (line 13), `ko.pureComputed` (16), `ko.observableArray` (not used directly), `OCTOPRINT_VIEWMODELS.push` (line 1049)
- bootstrap-slider: `.slider("setValue", ...)` (line 577, 614, 617, 723, 882, 962, 982, 987)
- `OctoPrint.coreui.browser.chrome` (line 67, 440)
- `OctoPrint.coreui.browserTabVisible` (line 658)
- `OctoPrint.coreui.browser.mobile` (line 687)
- `OctoPrint.files.get` (line 540)
- `settingsViewModel` via `parameters[1]` → `self.settings.settings.plugins.gcodeviewer.*` (lines 58-59, 127-129, 358-366, 550-551, 685-689)
- `accessViewModel` via `parameters[2]` → `self.access.permissions.GCODE_VIEWER`, `FILES_DOWNLOAD` (line 43 of `__init__.py` template binding)

---

## 5. `gcodeviewer.js` Knockout / `OCTOPRINT_VIEWMODELS` / `settingsViewModel` / `OctoPrint.coreui` dependencies

| Dependency | File:line | What is read/used |
|---|---|---|
| `ko.observable` | `gcodeviewer.js:13` | 20+ observables for UI state |
| `ko.pureComputed` | `:16` | `ui_progress_text` |
| `OCTOPRINT_VIEWMODELS.push` | `:1049-1053` | Registration: `construct: GcodeViewModel`, `dependencies: ["loginStateViewModel", "settingsViewModel", "accessViewModel"]`, `elements: ["#gcode", "#gcode_link", "#settings_plugin_gcodeviewer"]` |
| `settingsViewModel` → `self.settings` | `:5-7` `parameters[1]` | `settings.settings.plugins.gcodeviewer.sizeThreshold` (`:359`), `mobileSizeThreshold` (`:362`), `compressionSizeThreshold` (`:364`), `alwaysCompress` (`:127, :405, :685`), `skipUntilThis` (`:550, :685`) |
| `accessViewModel` → `self.access` | `:7` `parameters[2]` | `access.permissions.GCODE_VIEWER`, `FILES_DOWNLOAD` (template `data_bind` in `__init__.py:43`) |
| `OctoPrint.coreui.browser.chrome` | `:67, :440` | `renderer_chromeArcFix` default |
| `OctoPrint.coreui.browserTabVisible` | `:658` | Tab visibility guard |
| `OctoPrint.coreui.browser.mobile` | `:687` | Mobile size threshold check |
| `OctoPrint.files.get` | `:540` | File metadata + `refs.download` URL |
| `gettext` | multiple | i18n |
| `saveToLocalStorage` / `loadFromLocalStorage` | `:992, :1012` | Persisted options |

---

## 6. Settings defaults in `__init__.py` and permissions

**Defaults (`GV/__init__.py:54-61`):**
```python
def get_settings_defaults(self):
    return {
        "mobileSizeThreshold": 2 * 1024 * 1024,      # 2 MB
        "sizeThreshold": 20 * 1024 * 1024,            # 20 MB
        "skipUntilThis": None,
        "alwaysCompress": False,
        "compressionSizeThreshold": 200 * 1024 * 1024, # 200 MB
    }
```

**Permissions required (template binding `GV/__init__.py:43`):**
- `GCODE_VIEWER`
- `FILES_DOWNLOAD`

**Route permission (`GV/__init__.py:85-86`):**
```python
@Permissions.GCODE_VIEWER.require(403)
@Permissions.FILES_DOWNLOAD.require(403)
def check_skip_until_presence(self, origin, filename):
```

---

## Summary

- **Approved Reference Tree & Commit:** `reference/OctoPrint-2.0.2` @ `38fd87601464ec921eacab28315b2d7944f13f07`
- **Fact count:** 6 sections × multiple items = ~50 verifiable facts
- **Key deltas vs 1.11.8:** (1) `loadFile` now storage-aware, uses `OctoPrint.files.get` + `refs.download`; (2) progress rendering uses `filepos/size` byte fraction instead of `completion` percent; (3) worker + skipUntil use dynamic `storage`; (4) M218 tool offset parsing added; (5) two new compression settings; (6) SD-card origin check removed; (7) Python 3.9+ only.

The hub must serve the worker at a path ending `/plugin/gcodeviewer/static/js/viewer/worker.js` so the base URL computation works unchanged, and must provide a file download endpoint that streams text G-code with `X-Original-Content-Length` = bytes sent (for `.gcode` direct, for `.bgcode` the libbgcode-converted text length).