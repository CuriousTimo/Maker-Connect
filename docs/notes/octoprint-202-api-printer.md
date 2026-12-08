# OctoPrint 2.0.2 API Printer/Job/Files Refusal Checks — Comparison vs 1.11.8

Reference trees:
- 1.11.8: `reference/OctoPrint-1.11.8/src/octoprint/server/api/{printer,job,files}.py` @ commit `1.11.8` tag
- 2.0.2: `reference/OctoPrint-2.0.2/src/octoprint/server/api/{printer,job,files}.py` @ commit `2.0.2` tag

---

## 1. `printerState` (GET `/printer`)

| Item | 1.11.8 file:line + quote | 2.0.2 file:line + quote | Same/Differs |
|------|--------------------------|-------------------------|--------------|
| "Printer is not operational" | `printer.py:22-23`<br>`if not printer.is_operational(): abort(409, description="Printer is not operational")` | `printer.py:26-27`<br>`if not printer.is_operational(): abort(409, description="Printer is not operational")` | **Same** |
| SD support disabled check (GET) | `printer.py:54-55`<br>`if "sd" not in excludes and settings().getBoolean(["feature", "sdSupport"]):`<br>uses `printer.is_sd_ready()` | `printer.py:63-64`<br>`if storage_key not in excludes and settings().getBoolean(["feature", "sdSupport"]):`<br>uses `printer.is_storage_mounted()`<br>Also: `storage_key` is `"storage"` for API ≥2.0.0, `"sd"` for older (lines 58-61) | **Differs** — key renamed `sd`→`storage` for API≥2.0.0; method `is_sd_ready()`→`is_storage_mounted()` |

---

## 2. `printerToolCommand` (POST `/printer/tool`)

| Item | 1.11.8 file:line + quote | 2.0.2 file:line + quote | Same/Differs |
|------|--------------------------|-------------------------|--------------|
| "Printer is not operational" | `printer.py:72-73`<br>`if not printer.is_operational(): abort(409, description="Printer is not operational")` | `printer.py:81-82`<br>`if not printer.is_operational(): abort(409, description="Printer is not operational")` | **Same** |
| "Printer is currently printing" (extrude) | `printer.py:134-136`<br>`if printer.is_printing(): abort(409, description="Printer is currently printing")` | `printer.py:143-145`<br>`if printer.is_printing(): abort(409, description="Printer is currently printing")` | **Same** |
| Validation: `tool` must match `tool\d+` | `printer.py:93-95`<br>`if not isinstance(tool, str) or re.match(validation_regex_specific, tool) is None: abort(400, description="tool is invalid")` | `printer.py:102-104`<br>`if not isinstance(tool, str) or re.match(validation_regex_specific, tool) is None: abort(400, description="tool is invalid")` | **Same** |
| Validation: `targets` keys `tool\d*`, values numeric | `printer.py:105-110` | `printer.py:114-119` | **Same** |
| Validation: `offsets` keys `tool\d+`, values numeric in [-50,50] | `printer.py:122-127` | `printer.py:131-136` | **Same** |
| Validation: `amount` numeric (extrude) | `printer.py:140-141` | `printer.py:149-150` | **Same** |
| Validation: `factor` numeric (flowrate) | `printer.py:145-147` | `printer.py:154-156` | **Same** |

---

## 3. `printerToolState` (GET `/printer/tool`)

| Item | 1.11.8 file:line + quote | 2.0.2 file:line + quote | Same/Differs |
|------|--------------------------|-------------------------|--------------|
| "Printer is not operational" | `printer.py:160-161`<br>`if not printer.is_operational(): abort(409, description="Printer is not operational")` | `printer.py:169-170`<br>`if not printer.is_operational(): abort(409, description="Printer is not operational")` | **Same** |

---

## 4. `printerBedCommand` (POST `/printer/bed`)

| Item | 1.11.8 file:line + quote | 2.0.2 file:line + quote | Same/Differs |
|------|--------------------------|-------------------------|--------------|
| "Printer is not operational" | `printer.py:173-174`<br>`if not printer.is_operational(): abort(409, description="Printer is not operational")` | `printer.py:182-183`<br>`if not printer.is_operational(): abort(409, description="Printer is not operational")` | **Same** |
| "Printer does not have a heated bed" | `printer.py:176-177`<br>`if not printerProfileManager.get_current_or_default()["heatedBed"]: abort(409, description="Printer does not have a heated bed")` | `printer.py:185-186`<br>`if not printerProfileManager.get_current_or_default()["heatedBed"]: abort(409, description="Printer does not have a heated bed")` | **Same** |
| Validation: `target` numeric | `printer.py:190-192` | `printer.py:199-201` | **Same** |
| Validation: `offset` numeric in [-50,50] | `printer.py:202-203` | `printer.py:211-212` | **Same** |

---

## 5. `printerBedState` (GET `/printer/bed`)

| Item | 1.11.8 file:line + quote | 2.0.2 file:line + quote | Same/Differs |
|------|--------------------------|-------------------------|--------------|
| "Printer is not operational" | `printer.py:215-216`<br>`if not printer.is_operational(): abort(409, description="Printer is not operational")` | `printer.py:224-225`<br>`if not printer.is_operational(): abort(409, description="Printer is not operational")` | **Same** |
| "Printer does not have a heated bed" | `printer.py:218-219`<br>`if not printerProfileManager.get_current_or_default()["heatedBed"]: abort(409, description="Printer does not have a heated bed")` | `printer.py:227-228`<br>`if not printerProfileManager.get_current_or_default()["heatedBed"]: abort(409, description="Printer does not have a heated bed")` | **Same** |

---

## 6. `printerChamberCommand` (POST `/printer/chamber`)

| Item | 1.11.8 file:line + quote | 2.0.2 file:line + quote | Same/Differs |
|------|--------------------------|-------------------------|--------------|
| "Printer is not operational" | `printer.py:235-236`<br>`if not printer.is_operational(): abort(409, description="Printer is not operational")` | `printer.py:244-245`<br>`if not printer.is_operational(): abort(409, description="Printer is not operational")` | **Same** |
| "Printer does not have a heated chamber" | `printer.py:238-239`<br>`if not printerProfileManager.get_current_or_default()["heatedChamber"]: abort(409, description="Printer does not have a heated chamber")` | `printer.py:247-248`<br>`if not printerProfileManager.get_current_or_default()["heatedChamber"]: abort(409, description="Printer does not have a heated chamber")` | **Same** |
| Validation: `target` numeric | `printer.py:253-254` | `printer.py:262-263` | **Same** |
| Validation: `offset` numeric in [-50,50] | `printer.py:264-265` | `printer.py:273-274` | **Same** |

---

## 7. `printerChamberState` (GET `/printer/chamber`)

| Item | 1.11.8 file:line + quote | 2.0.2 file:line + quote | Same/Differs |
|------|--------------------------|-------------------------|--------------|
| "Printer is not operational" | `printer.py:277-278`<br>`if not printer.is_operational(): abort(409, description="Printer is not operational")` | `printer.py:286-287`<br>`if not printer.is_operational(): abort(409, description="Printer is not operational")` | **Same** |
| "Printer does not have a heated chamber" | `printer.py:280-281`<br>`if not printerProfileManager.get_current_or_default()["heatedChamber"]: abort(409, description="Printer does not have a heated chamber")` | `printer.py:289-290`<br>`if not printerProfileManager.get_current_or_default()["heatedChamber"]: abort(409, description="Printer does not have a heated chamber")` | **Same** |

---

## 8. `printerPrintheadCommand` (POST `/printer/printhead`)

| Item | 1.11.8 file:line + quote | 2.0.2 file:line + quote | Same/Differs |
|------|--------------------------|-------------------------|--------------|
| "Printer is not operational or currently printing" (jog/home) | `printer.py:302-304`<br>`if not printer.is_operational() or (printer.is_printing() and command != "feedrate"): abort(409, description="Printer is not operational or currently printing")` | `printer.py:311-313`<br>`if not printer.is_operational() or (printer.is_printing() and command != "feedrate"): abort(409, description="Printer is not operational or currently printing")` | **Same** |
| Validation: jog axis values numeric | `printer.py:316-317` | `printer.py:325-326` | **Same** |
| Validation: home axes in `["x","y","z"]` | `printer.py:330-332` | `printer.py:339-341` | **Same** |
| Validation: `factor` numeric (feedrate) | `printer.py:339-341` | `printer.py:349-350` | **Same** |

---

## 9. `printerStorageCommand` / `printerSdCommand` (POST `/printer/storage`, `/printer/sd`)

| Item | 1.11.8 file:line + quote | 2.0.2 file:line + quote | Same/Differs |
|------|--------------------------|-------------------------|--------------|
| "SD support is disabled" (1.11.8) / "Printer storage support is disabled" (2.0.2) | `printer.py:357-358`<br>`if not settings().getBoolean(["feature", "sdSupport"]): abort(404, description="SD support is disabled")` | `printer.py:367-368`<br>`if not settings().getBoolean(["feature", "sdSupport"]): abort(404, description="Printer storage support is disabled")` | **Differs** — message text changed from `"SD support is disabled"` to `"Printer storage support is disabled"` |
| "Printer is not operational or currently busy" | `printer.py:360-361`<br>`if not printer.is_operational() or printer.is_printing() or printer.is_paused(): abort(409, description="Printer is not operational or currently busy")` | `printer.py:370-371`<br>`if not printer.is_operational() or printer.is_printing() or printer.is_paused(): abort(409, description="Printer is not operational or currently busy")` | **Same** |
| Valid commands | `{"init": [], "refresh": [], "release": []}` | `{"init": [], "refresh": [], "release": []}` | **Same** |
| Method calls | `printer.init_sd_card`, `printer.refresh_sd_files`, `printer.release_sd_card` | `printer.mount_storage`, `fileManager.list_storage_entries(["printer"], force_refresh=True)`, `printer.unmount_storage` | **Differs** — internal implementation changed |

---

## 10. `printerStorageState` / `printerSdState` (GET `/printer/storage`, `/printer/sd`)

| Item | 1.11.8 file:line + quote | 2.0.2 file:line + quote | Same/Differs |
|------|--------------------------|-------------------------|--------------|
| "SD support is disabled" / "Printer storage support is disabled" | `printer.py:384-385`<br>`if not settings().getBoolean(["feature", "sdSupport"]): abort(404, description="SD support is disabled")` | `printer.py:395-396`<br>`if not settings().getBoolean(["feature", "sdSupport"]): abort(404, description="Printer storage support is disabled")` | **Differs** — message text changed |
| Return value | `jsonify(ready=printer.is_sd_ready())` | `jsonify(ready=printer.is_storage_mounted())` | **Differs** — method changed |

---

## 11. `printerCommand` (POST `/printer/command`)

| Item | 1.11.8 file:line + quote | 2.0.2 file:line + quote | Same/Differs |
|------|--------------------------|-------------------------|--------------|
| "Printer is not operational" | `printer.py:397-398`<br>`if not printer.is_operational(): abort(409, description="Printer is not operational")` | `printer.py:410-411`<br>`if not printer.is_operational(): abort(409, description="Printer is not operational")` | **Same** |
| 400: `'command' and 'commands' are mutually exclusive` | `printer.py:402-403` | `printer.py:415-416` | **Same** |
| 400: `'command'/'commands' and 'script' are mutually exclusive` | `printer.py:404-405` | `printer.py:417-418` | **Same** |
| 400: `Need one of 'command', 'commands' or 'script'` | `printer.py:406-407` | `printer.py:419-420` | **Same** |
| `commands` not a list/tuple → 400 `"commands is invalid"` | `printer.py:419-420` | `printer.py:432-433` | **Same** |
| `command % parameters` (old-style formatting) | `printer.py:426-427`<br>`commandToSend = command % parameters` | `printer.py:439-443`<br>`if has_old_style_formatting(command): commandToSend = command % parameters else: commandToSend = command.format(**parameters)` | **Differs** — 2.0.2 adds `.format(**parameters)` fallback for new-style formatting |
| 404 `"Unknown script"` | `printer.py:440-441`<br>`except UnknownScript: abort(404, description="Unknown script")` | `printer.py:456-457`<br>`except UnknownScript: abort(404, description="Unknown script")` | **Same** |

---

## 12. `_get_temperature_data` (internal helper)

| Item | 1.11.8 file:line + quote | 2.0.2 file:line + quote | Same/Differs |
|------|--------------------------|-------------------------|--------------|
| "Printer is not operational" | `printer.py:455-456`<br>`if not printer.is_operational(): abort(409, description="Printer is not operational")` | `printer.py:471-472`<br>`if not printer.is_operational(): abort(409, description="Printer is not operational")` | **Same** |
| History limit default 300, capped at history length | `printer.py:463-467` | `printer.py:479-483` | **Same** |

---

## 13. `controlJob` (POST `/job`) — from `job.py`

| Item | 1.11.8 file:line + quote | 2.0.2 file:line + quote | Same/Differs |
|------|--------------------------|-------------------------|--------------|
| "Printer is not operational" | `job.py:16-17`<br>`if not printer.is_operational(): abort(409, description="Printer is not operational")` | `job.py:21-22`<br>`if not printer.is_operational(): abort(409, description="Printer is not operational")` | **Same** |
| `start`: "Printer already has an active print job, did you mean 'restart'?" | `job.py:33-37`<br>`if activePrintjob: abort(409, description="Printer already has an active print job, did you mean 'restart'?")` | `job.py:38-42`<br>`if activePrintjob: abort(409, description="Printer already has an active print job, did you mean 'restart'?")` | **Same** |
| `restart`: "Printer does not have an active print job or is not paused" | `job.py:40-44`<br>`if not printer.is_paused(): abort(409, description="Printer does not have an active print job or is not paused")` | `job.py:45-49`<br>`if not printer.is_paused(): abort(409, description="Printer does not have an active print job or is not paused")` | **Same** |
| `pause`: "Printer is neither printing nor paused, 'pause' command cannot be performed" | `job.py:47-50`<br>`if not activePrintjob: abort(409, description="Printer is neither printing nor paused, 'pause' command cannot be performed")` | `job.py:52-55`<br>`if not activePrintjob: abort(409, description="Printer is neither printing nor paused, 'pause' command cannot be performed")` | **Same** |
| `pause` action validation: `action` in `["toggle","pause","resume"]` else 400 "Unknown action" | `job.py:52-60` | `job.py:57-65` | **Same** |
| `cancel`: "Printer is neither printing nor paused, 'cancel' command cannot be performed" | `job.py:62-66`<br>`if not activePrintjob: abort(409, description="Printer is neither printing nor paused, 'cancel' command cannot be performed")` | `job.py:67-71`<br>`if not activePrintjob: abort(409, description="Printer is neither printing nor paused, 'cancel' command cannot be performed")` | **Same** |
| **NEW in 2.0.2**: `params` extracted from `data.get("params")` and passed to `start_print`, `toggle_pause_print`, etc. | **Not present** | `job.py:34`, `43`, `50`, `59`, `60`, `61`, `62`, `72` | **New** — adds `params` argument to all printer job control calls |

---

## 14. `gcodeFileCommand` — `select` command (POST `/files/<target>/<filename>`)

| Item | 1.11.8 file:line + quote | 2.0.2 file:line + quote | Same/Differs |
|------|--------------------------|-------------------------|--------------|
| 404 if file doesn't exist (`_verifyFileExists`) | `files.py:873-874`<br>`if not _verifyFileExists(target, filename): abort(404)` | `files.py:1047-1048`<br>`if not _verifyFileExists(storage, path): abort(404)` | **Same** |
| 415 "Cannot select file for printing, not a machinecode file" | `files.py:877-881`<br>`if not octoprint.filemanager.valid_file_type(filename, type="machinecode"): abort(415, description="Cannot select file for printing, not a machinecode file")` | `files.py:1051-1055`<br>`if not octoprint.filemanager.valid_file_type(path, type="machinecode"): abort(415, description="Cannot select file for printing, not a machinecode file")` | **Same** |
| 409 "Printer is already printing, cannot select a new file" | `files.py:883-887`<br>`if not printer.is_ready(): abort(409, description="Printer is already printing, cannot select a new file")` | `files.py:1057-1061`<br>`if not printer.is_ready(): abort(409, description="Printer is already printing, cannot select a new file")` | **Same** |
| `print` flag → 409 "Printer is not operational, cannot directly start printing" | `files.py:892-896`<br>`if not printer.is_operational(): abort(409, description="Printer is not operational, cannot directly start printing")` | `files.py:1065-1069`<br>`if not printer.is_operational(): abort(409, description="Printer is not operational, cannot directly start printing")` | **Same** |
| **NEW in 2.0.2**: `params = data.get("params", {})` passed to `create_job` | **Not present** | `files.py:1073`<br>`params = data.get("params", {})`<br>`job = fileManager.create_job(storage, path, owner=user, params=params)` | **New** |
| **NEW in 2.0.2**: `unselect` uses `printer.set_job(None)` instead of `printer.unselect_file()` | `files.py:925`<br>`printer.unselect_file()` | `files.py:1095`<br>`printer.set_job(None)` | **Differs** — internal API changed |
| **NEW in 2.0.2**: `slice` command checks `fileManager.capabilities(storage).path_on_disk` | **Not present** | `files.py:1099-1102`<br>`if not fileManager.capabilities(storage).path_on_disk: abort(400, description=f"Slicing is not supported on storage {storage}")` | **New** |

---

## 15. `deleteGcodeFile` (DELETE `/files/<target>/<filename>`)

| Item | 1.11.8 file:line + quote | 2.0.2 file:line + quote | Same/Differs |
|------|--------------------------|-------------------------|--------------|
| 404 if file/folder doesn't exist | `files.py:1317-1323` | `files.py:1601-1610` | **Same** |
| 404 if target not LOCAL/SDCARD | `files.py:1325-1326` | `files.py:1609-1610` (checks `registered_storages`) | **Differs** — 2.0.2 checks registered storages |
| 409 "Trying to delete a file that is currently in use" | `files.py:1329-1330` | `files.py:1616-1617` | **Same** |
| 409 "Trying to delete a folder that contains a file that is currently in use" | `files.py:1352-1355` | `files.py:1638-1642` | **Same** |
| **NEW in 2.0.2**: Checks `fileManager.capabilities(target).remove_file` / `.remove_folder` before delete | **Not present** | `files.py:1613-1614`, `1635-1636`<br>`if not fileManager.capabilities(target).remove_file: abort(400, description=f"Files on {target} cannot be deleted")` | **New** |
| Uses `printer.unselect_file()` vs `printer.set_job(None)` | `files.py:1339` | `files.py:1626`, `1651` | **Differs** — internal API changed |

---

## Summary of Changes Affecting Refusal Checks

| Category | Status |
|----------|--------|
| **Identical checks & messages** | `printerState` (operational), `printerToolCommand`, `printerToolState`, `printerBedCommand`, `printerBedState`, `printerChamberCommand`, `printerChamberState`, `printerPrintheadCommand`, `printerStorageCommand` (busy check), `printerCommand` (mutual exclusivity, script unknown), `_get_temperature_data`, `controlJob` (all 4 job commands), `gcodeFileCommand/select` (all 3 refusal checks), `deleteGcodeFile` (in-use checks) |
| **Message text changed** | `printerStorageState` & `printerStorageCommand` (GET/POST): "SD support is disabled" → "Printer storage support is disabled" |
| **Internal method changes (no message change)** | `printerStorageCommand`: `init_sd_card`→`mount_storage`, `refresh_sd_files`→`list_storage_entries`, `release_sd_card`→`unmount_storage`; `printerStorageState`: `is_sd_ready()`→`is_storage_mounted()`; `gcodeFileCommand/unselect`: `unselect_file()`→`set_job(None)`; `deleteGcodeFile`: `unselect_file()`→`set_job(None)` |
| **New checks in 2.0.2** | `printerCommand`: new-style `.format(**parameters)` formatting; `controlJob`: `params` passed through; `gcodeFileCommand/select`: `params` passed through; `gcodeFileCommand/slice`: capability check `path_on_disk`; `deleteGcodeFile`: capability checks `remove_file`/`remove_folder`; `printerState`: API version key `storage` vs `sd` |
| **Not found in 2.0.2** | None of the 1.11.8 refusal checks were removed — all have equivalents |

---

## Items Listed in `api_printer.rs` Header — Mapping to 2.0.2

| Header Item | 1.11.8 Location | 2.0.2 Location | Notes |
|-------------|-----------------|----------------|-------|
| 409 "Printer is not operational": `printerState` | `printer.py:23` | `printer.py:27` | Same |
| 409 "Printer is not operational": `printerToolCommand` | `printer.py:73` | `printer.py:82` | Same |
| 409 "Printer is not operational": `printerToolState` | `printer.py:161` | `printer.py:170` | Same |
| 409 "Printer is not operational": `printerBedCommand` | `printer.py:174` | `printer.py:183` | Same |
| 409 "Printer is not operational": `printerBedState` | `printer.py:216` | `printer.py:225` | Same |
| 409 "Printer is not operational": `printerChamberCommand` | `printer.py:236` | `printer.py:245` | Same |
| 409 "Printer is not operational": `printerChamberState` | `printer.py:278` | `printer.py:287` | Same |
| 409 "Printer is not operational": `printerCommand` | `printer.py:398` | `printer.py:411` | Same |
| 409 "Printer is not operational": `_get_temperature_data` | `printer.py:456` | `printer.py:472` | Same |
| 409 "Printer is currently printing": extrude | `printer.py:136` | `printer.py:145` | Same |
| 409 "Printer is not operational or currently printing": `printerPrintheadCommand` | `printer.py:304` | `printer.py:313` | Same |
| 404 "SD support is disabled" / 409 busy: `printerSdCommand` | `printer.py:358,361` | `printer.py:368,371` | **Message differs**: "SD support is disabled" → "Printer storage support is disabled" |
| 409 "Printer does not have a heated bed": bed command/state | `printer.py:177,219` | `printer.py:186,228` | Same |
| 409 "Printer does not have a heated chamber": chamber command/state | `printer.py:239,281` | `printer.py:248,290` | Same |
| `printerCommand` validation (3×400, command%, script 404) | `printer.py:403-441` | `printer.py:415-457` | **Differs**: adds `.format()` fallback |
| `controlJob` from `job.py` | `job.py:21,33-68` | `job.py:22,38-72` | **New**: `params` passed through |
| `gcodeFileCommand` select: 415 not machinecode, 409 already printing | `files.py:877-887` | `files.py:1051-1061` | **New**: `params` passed through |
| `gcodeFileCommand` sdcard select with print | `files.py:889-905` | `files.py:1063-1075` | **New**: `params`; uses `set_job` |
| `deleteGcodeFile` 404, 409 | `files.py:1315-1330` | `files.py:1600-1632` | **New**: capability checks; `set_job` |