# Klipper audit prep (#9, #103, #104): what Moonraker sends, and what the hub does with it

Read-only prep for #103 (sections 1 and 2 of `docs/audits/klipper.md`). No code, audit or issue was changed.
Line numbers checked on 2026-12-06 with `awk 'NR==n'` against the files named; quotes copied from those lines.

## 1. Reference and commit

- Reference: Moonraker's `[simplyprint]` component, `reference/moonraker/moonraker/components/simplyprint.py`
  (1671 lines), clone of `https://github.com/Arksine/moonraker.git`.
- Commit: `b559b9a81161f958a43c2f527b6ad96f73310d5d` (2026-10-21, "klippy_connection: use dict view
  intersection in _process_status_update"); `git status` in the clone is clean.
- Where that commit is written down today: only `docs/archive/plans/hub-side.md:25` and
  `docs/archive/plans/ui-ux-study.md:109` (short form `b559b9a`). **Not** in `docs/audits/klipper.md`,
  not in `scripts/klipper-audit-check.py`, not at the top of `crates/hub/src/devices/simplyprint.rs`, and
  `docs/rules/drivers.md` has no Klipper/Moonraker section. CLAUDE.md rule 2 asks for it at the top of the
  module and in the audit.
- Our side: `crates/hub/src/devices/simplyprint.rs` (650 lines); the hub is the server, Moonraker the client.
- Current checker state (`python3 -I scripts/klipper-audit-check.py`, run 2026-12-06): 275 Moonraker items,
  281 audit rows, 281 `UNCHECKED`, 0 with a named test; 77 hub items, 71 Moonraker's, 6 named in section 6.
  #9 says "282 rows"; the checker and `docs/audits/README.md:10` say 281.

**Line drift:** the audit cites `simplyprint.rs` lines (e.g. `:283` for `_ => {}`, `:215` for
`probed_matrix`, `:168`/`:169` for `tool0`/`bed`). In the file today these are `:278`, `:210`, `:164`/`:165`.
Every `simplyprint.rs:N` in sections 1-2 is off by about 4-5 lines. The checker does not check our line numbers.

## 2. What Moonraker sends (sections 1 and 2)

Envelope, every message (simplyprint.py:1139): `packet = {"type": evt_name, "data": data}`.
`job_id` is added to two types (simplyprint.py:1133-1138): `evt_name in ("file_progress", "job_info")` /
`and self._current_job_id is not None` / `data.update({"job_id": self._current_job_id})`.
Before setup only these may go out (simplyprint.py:56-58): `"connection", "state_change", "shutdown", "machine_data", "firmware",` `"ping"`.

| type | fields (verbatim) | file:line |
|---|---|---|
| `ambient` | `self.send_sp("ambient", {"new": self.amb_detect.ambient})` | 1106; also `self.simplyprint.send_sp("ambient", {"new": new_ambient})` 1291 |
| `connection` | `self.send_sp("connection", {"new": "connected"})` / `self.send_sp("connection", {"new": "disconnected"})` | 648, 659 |
| `cpu` | `self.send_sp("cpu", diff)`; keys built above it, e.g. `"flags": self.cache.throttled_state.get("bits", 0)`, `cpu_data["temp"] = int(temp + .5)`; `usage`, `memory` per the audit, lines not re-read | 811, 803, 807 |
| `cpu_info` | `self.send_sp("cpu_info", self.cache.cpu_info)` | 1105 |
| `filament_sensor` | `self.send_sp("filament_sensor", {"state": fstate})` | 608, 836 |
| `file_progress` | `{"state": "error", "message": "GCode Path not Registered"}`; `"file_progress", {"state": "downloading", "percent": percent}`; `state = "pending"` (1538), `state = "started"` (1552), `data = {"state": "started"}` (1581), `state = "ready"` (1556, 1572) | 1501, 1614 |
| `firmware` | `"firmware", {"fw": diff, "raw": False, "unsafe": unsafe}`; `fw` = `"firmware": "Klipper",` `"firmware_version": version,` `"firmware_date": firmware_date,` `"firmware_link": "https://github.com/Klipper3d/klipper",`; on reconnect `{"fw": self.cache.firmware_info, "raw": False})` (no `unsafe`) and `firmware_info` may also hold `"ui"`/`"ui_version"` (`self.cache.firmware_info.update(ui_data)`) | 1061, 1052-1055, 1096, 629 |
| `gcode_executed` | `"identifier": ident,` `"success": success,` `"message": msg` (only `if ident is not None:`) | 413-419 |
| `job_info` | start: `job_info: Dict[str, Any] = {"filename": filename}`, `job_info["filament"] = round(filament)`, `job_info["time"] = est_time`, `job_info["started"] = True`; progress: `job_info["time"] = time_left`, `job_info["progress"] = pct_prog`, `job_info["layer"] = layer`; objects: `job_data.update({"object": current_object})`, `job_data.update({"skipped_objects": skipped_objects})`; ends: `{"paused": True}`, `{"cancelled": True}`, `payload: Dict[str, Any] = {"failed": True}` + `payload["error"] = msg`, `{"finished": True}`; replayed: `evt["delay"] = int((curtime - evt["delay"]) + .5)` | 681, 686, 689, 693, 882, 906, 912, 861, 864, 720, 731, 739, 742, 751, 1099 |
| `latency` | `self.send_sp("latency", {"ms": int(diff * 1000 + .5)})` | 331 |
| `machine_data` | `data["api"] = "Moonraker"`, `data["api_version"] = app_args["software_version"]`, `data["sp_version"] = COMPONENT_VERSION`, `data["python_version"] = ...`, `data["machine"] = model`, `data["os"] = sys_info["distribution"].get("name", "Unknown")`, `data["is_ethernet"] = int(not pub_intf["is_wifi"])`, `data["ssid"] = pub_intf.get("ssid", "")`, `data["local_ip"] = pub_intf.get("address", "Unknown")`, `data["hostname"] = pub_intf["hostname"]`, `data["core_count"] = os.cpu_count()`, `data["total_memory"] = mem * 1024`; plus `ui`/`ui_version` (`"ui": ws.client_data["name"],` `"ui_version": ws.client_data["version"]`), alone at 631/640 | 1012-1032, 626-627 |
| `mesh_data` | `mesh = self.printer_status["bed_mesh"]` / `# TODO: We are probably going to have to reformat the mesh` / `self.send_sp("mesh_data", mesh)`; subscribed fields `"bed_mesh": ["mesh_matrix", "mesh_min", "mesh_max"]` | 981-984, 540 |
| `objects` | `self.send_sp("objects", objects)` (a list: `objects = diff.get("objects", [])`) | 855-857 |
| `ping` | `self.send_sp("ping", None)` | 846 |
| `power_controller` | `self.send_sp("power_controller", {"on": is_on})` | 1087 (618 per audit) |
| `printer_error` | `self.send_sp("printer_error", {"error": kconn.state.message})` | 647, 655 |
| `shutdown` | `await self.send_sp("shutdown", None)`, then `self.ws.close(1001, "Client Shutdown")` | 1172, 1176 |
| `state_change` | `self.send_sp("state_change", {"new": new_state})`; values `operational`, `printing`, `paused`, `pausing`, `resuming`, `cancelling`, `error`, `offline` (audit 2b) | 976, 1090 |
| `stream` | `self.simplyprint.send_sp("stream", {"base": img})` | 1457 |
| `temps` | `ret = [` `int(reported_temp + .5),` `int(self.printer_status[printer_obj]["target"] + .5)`; target unchanged: `temp_data[key] = ret[:1]`; changed: `temp_data[key] = ret`; keys `tool_id = "tool0"`, `tool_id = "tool" + htr[8:]`, `self.heaters[htr] = "bed"` | 924-927, 944, 947, 560, 562, 566 |
| `term_update` | `self.send_sp("term_update", {"response": resp})` / `{"command": cmds}` (only `if self.gcode_terminal_enabled:`) | 777-786 |
| `tool` | `tool = "T0" if new_extruder == "extruder" else f"T{new_extruder[8:]}"`, `self.send_sp("tool", {"new": tool})` | 1065, 1069 |
| `webcam` | `"flipH": wc_cfg.get("flip_horizontal", False),` `"flipV": ...,` `"rotate90": wc_cfg.get("rotation", 0) == 90` | 1074-1078 |
| `webcam_status` | `"webcam_status", {"connected": self.webcam_stream.connected}` | 529, 1114 |

All 24 types and 75 fields are already rows in `docs/audits/klipper.md` sections 1, 2, 2b, 2c, extracted by the checker.

## 3. What the hub does with each today

Hub reads in `heard()` (`simplyprint.rs:156-280`). No row is `identical` yet: the one test
(`what_moonraker_says_becomes_a_report`, `simplyprint.rs:588`) feeds hand-typed JSON, not Moonraker output.
"read" below = the hub uses the field; whether that use matches Moonraker's meaning is "not checked" unless named.

| type / field | hub today | verdict |
|---|---|---|
| `temps.tool0`, `temps.bed` | `"tool0" =>`, `"bed" =>` (:164-165); `[now]` alone keeps the old target (:169-171) | read; matches 944/947 shape by reading, not by test |
| `temps.tool<N>` | `_ => continue` (:166) | **differs**: extra extruders dropped |
| `state_change.new` | `state()` (:295-304); `offline` and unknown fall to Disconnected; clears `problem` unless error | read; mapping is ours (UI side), `offline` path not tested |
| `printer_error.error` | `t.problem = data["error"]` (:183) | read |
| `connection.new` | only `disconnected` (:185); `connected` ignored | partly read |
| `firmware.fw.firmware`, `.firmware_version` | read (:188-196); `firmware_date`, `firmware_link`, `ui`, `ui_version`, `raw`, `unsafe` not read | partly read; `unsafe` (dirty Klipper) dropped |
| `machine_data` | `api_version`, `os`, `machine`, `hostname`, `local_ip` read (:197-206); `api`, `sp_version`, `python_version`, `is_ethernet`, `ssid`, `core_count`, `total_memory`, `ui`, `ui_version` not | partly read. A `ui`-only `machine_data` (631/640) overwrites the whole AgentInfo with `"Moonraker ?"`, `os "linux"`: **differs** (not checked by test) |
| `mesh_data` | reads `data["probed_matrix"]` (:210) | **differs**: Moonraker subscribes only `mesh_matrix`, `mesh_min`, `mesh_max` (540); the mesh never arrives. The test (:610) feeds `probed_matrix` |
| `job_info.filename`, `.progress`, `.finished`, `.cancelled`, `.failed`, `.error` | read (:232-251) | read |
| `job_info.time` | stored as `remaining_s` (:238-239) | **differs**: first `time` is `est_time` (689), the whole-job estimate; later ones are `time_left` (882) |
| `job_info` any other key (`paused`, `object`, `skipped_objects`, `layer`, `delay`, `filament`, `started`, `job_id`) | not read; but any `job_info` creates a `JobProgress` with `file ""` via `get_or_insert_with` (:225) | not built; side effect "not checked" |
| `file_progress` | only `state == "error"` + `message` (:255-258); `downloading/percent`, `pending`, `started`, `ready`, `job_id` ignored | partly read |
| `gcode_executed` | `identifier` parsed to the command id, `success == true`, `message` (:266-276) | read |
| `term_update.response` / `.command` | `response` read (:259-264); `command` not | partly read |
| `ping` | answered `{"type": "pong"}` without data (:128) | read (section 3/#104 territory for what the hub sends) |
| `ambient`, `cpu`, `cpu_info`, `filament_sensor`, `latency`, `objects`, `power_controller`, `shutdown`, `stream`, `tool`, `webcam`, `webcam_status` | `_ => {}` (:278) | not built |

## 4. Proposed checker approach

Keep `scripts/klipper-audit-check.py` as the coverage/extraction half (it already finds every item mechanically).
Add the "same examples on both sides" half that rule 2 asks for, in the style of `scripts/usbscale-audit-check.py`
(reference code run as extracted, our code run, outputs compared, harness changes listed H1, H2, ...):

1. **Moonraker side, run not typed.** Import `simplyprint.py` at `b559b9a` with stub modules for what it imports
   (`moonraker.*` components, tornado), each stub named in an H-list. Construct the component with a fake
   server/config, replace `send_sp`'s socket write (`_send_wrapper`, 1142-1145) with a capture, and drive its own
   handlers with fixture inputs: `_on_print_start`-family / `_on_print_cancelled` / `_on_print_error` /
   `_on_print_complete` (728-752), `_update_job_progress` (869), the temps routine (919-959), `_send_mesh_data`
   (980), `_send_firmware`-routine (1051-1061), `_send_machine_data` (1009), `_handle_gcode_demand` (403),
   `_on_gcode_response` (776), `_push_initial_state` (1089). Output: the exact `{"type","data"}` packets, as JSONL.
   Feasibility of stubbing (constructor needs config, file_manager, klippy_apis, machine, webcam) is "not checked".
2. **Hub side.** A small example binary (e.g. `crates/hub/examples/simplyprint_heard.rs`) that feeds those
   packets through `heard()` and prints the resulting `Telemetry`/`Printer` as JSON. Needs `heard` reachable from
   an example (today private): a code change, for Claude Max after approval.
3. **Compare per row.** For each `sent:` row: the field present in Moonraker's packets, and whether the hub's
   output changed because of it. Result per row: `identical` (field read, value carried as Moonraker gives it),
   `not read` (named), or `differs` (named, with the two outputs). Rewrite a generated block in
   `docs/audits/klipper.md` like `usbscale.md` does; exit 1 on anything not identical and not named.
4. Also make the checker verify our `simplyprint.rs:N` citations (they drifted) and write the pinned commit
   into the audit header (compare with `git -C reference/moonraker rev-parse HEAD`).

## 5. Open questions for the owner

1. The hub is the *server*: Moonraker sends, the hub only reads. Is "the hub ignores a type/field Moonraker
   sends" (`_ => {}`, 12 types) allowed as a named "not used" row, or must every type be handled? Rule 2 is
   written for what goes *to* a device; for what we read it does not say.
2. `mesh_data`: switch to `mesh_matrix` (what Moonraker sends), and what to do with `mesh_min`/`mesh_max`?
   Note Moonraker's own `# TODO: We are probably going to have to reformat the mesh` (982).
3. `job_info.time`: the first value is the job estimate, later ones time left. Show both, or only treat values
   after `started` as time left?
4. Extra extruders (`tool1`...) and `tool` (`T0`, `T1`): wanted now, or named as not built?
5. Pin the commit: write `b559b9a81161f958a43c2f527b6ad96f73310d5d` at the top of `simplyprint.rs`, in
   `docs/audits/klipper.md`, and add a Klipper section to `docs/rules/drivers.md`?
6. Is stubbing Moonraker internals to run `simplyprint.py` (step 4.1) an acceptable harness, given it changes
   what surrounds the reference code (not the code itself)?
7. #9 says 282 rows, the checker counts 281: which is meant (likely just an outdated count, not checked).
