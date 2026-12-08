# Timelapse prep (D-R #115, step 1 = #116): OctoPrint's timelapse on our cameras, and the video

Read-only prep for #116, ahead of #117 (the pictures) and #118 (the video and the list). No code, issue or
commit was changed. All OctoPrint paths are under `reference/OctoPrint-1.11.8/src/octoprint/`, OctoPrint
1.11.8, commit `42be740` (AGPL-3.0, as `docs/audits/octoprint-marlin.md:3` names it). Line numbers read on
2026-12-06; quotes copied from those lines. These are **1.11.8** lines; the reference is now OctoPrint 2.0.2
(`38fd876`), whose `timelapse.py` differs only at `:190` (a comment) and `:514`; the design,
[docs/design/timelapse.md](../design/timelapse.md), cites 2.0.2.

## 1. What OctoPrint does

### 1.1 The kinds

- Three types, `timelapse.py:57`: `_valid_timelapse_types = ["off", "timed", "zchange"]`; the default is
  off, `schema/config/webcam.py:38`: `type: TimelapseTypeEnum = TimelapseTypeEnum.off`.
- Only one timelapse is configured at a time, for the whole instance (`timelapse.py:30-31`,
  `# currently configured timelapse` / `current = None`), from the one snapshot webcam
  (`schema/config/webcam.py:95`: `snapshotWebcam: str = "classic"`).
- Enabled only with a snapshot-capable webcam and an ffmpeg path, `timelapse.py:509-511`:
  `can_snapshot is True and ffmpeg_path is not None and ffmpeg_path.strip() != ""`, and
  `timelapse.py:520-526`: `not timelapse_enabled or not timelapse_precondition or type is None or type ==
  TimelapseTypeEnum.off` → `current = None`.
  In 1.11.8 the warning at `:514` can never fire (`if not timelapse_precondition and
  timelapse_precondition:`); 2.0.2 reads `if not timelapse_precondition and timelapse_enabled:`.

### 1.2 When it captures

Both kinds start and stop on the print events, `timelapse.py:633-636`:
`eventManager().subscribe(Events.PRINT_STARTED, self.on_print_started)`, `PRINT_FAILED` and `PRINT_DONE`
→ `self.on_print_done`, `PRINT_RESUMED` → `self.on_print_resumed` (which only starts one when none runs,
`:695-696`: `if not self._in_timelapse: self.start_timelapse(payload["name"])`).

**zchange** (`ZTimelapse`, `:969-1033`):
- subscribes `Z_CHANGE`, `:999`: `return [(Events.Z_CHANGE, self._on_z_change)]`.
- `Z_CHANGE` comes from the printer, `printer/standard.py:1564-1574` (`on_comm_z_change`): `if newZ !=
  oldZ:` → `eventManager().fire(Events.Z_CHANGE, {"new": newZ, "old": oldZ})`, with the comment "we have to
  react to all z-changes, even those that might "go backward" … Event subscribes should individually take
  care to filter out "wrong" z-changes".
- `on_comm_z_change` is called from the **sent** G-code, `util/comm.py:5205-5216` (`_gcode_G0_sent`; G1 is
  the same, `:5229` `_gcode_G1_sent = _gcode_G0_sent`): `if "Z" in cmd or "F" in cmd:` …
  `if self._currentZ != z:` … `self._callback.on_comm_z_change(z)`. So the trigger is a Z word in a G0/G1
  that OctoPrint itself sent, not the printer's position report.
- filter 1, z-hop, `:1012-1020`: `if self._retraction_zhop != 0 and payload["old"] is not None and
  payload["new"] is not None:` → `diff = round(abs(payload["new"] - payload["old"]), 3)`,
  `zhop = round(self._retraction_zhop, 3)`, `if diff == zhop: return`.
- filter 2, rate limit (timelapse.py: "anti vase mode"), `:1023-1030`: `now = time.monotonic()` … `if self._min_delay
  and self._last_snapshot and self._last_snapshot + self._min_delay > now:` → `return`.
- then `:1032-1033`: `self.capture_image()` / `self._last_snapshot = now`.

**timed** (`TimedTimelapse`, `:1036-1084`):
- `:1042-1043`: `if self._interval < 1:` / `self._interval = 1  # force minimum interval of 1s`.
- on print start, `:1062-1068`: `RepeatedTimer(self._interval, self._timer_task, run_first=True,
  condition=self._timer_active, on_finish=self._on_timer_finished)`; `run_first` means a picture at once,
  `util/__init__.py:1238`: "If set to True, the function will be run for the first time *before* the first
  wait period."
- `_timer_active` is `return self._in_timelapse` (`:1077`), so the timer ends when the print stops.

### 1.3 Capturing one picture

- `capture_image`, `:833-839`: the file is `_capture_format.format(prefix=self._file_prefix,
  number=self._image_number)` in `_capture_dir`, then `self._image_number += 1`; queued, not taken
  inline (`:847` `self._capture_queue.put(entry)`), one worker thread (`:855-877`).
- `_perform_capture`, `:892-900`: `snapshot = self._webcam.providerPlugin.take_webcam_snapshot(
  self._webcam.config.name)` and the chunks are written to the file as they come.
- a failed capture gives the number back, `:850-853`: `if self._image_number is not None and
  self._image_number > 0: self._image_number -= 1` (so numbers stay contiguous for ffmpeg's `%d`).
- events: `CAPTURE_START` (`:887`), `CAPTURE_DONE` (`:924`), `CAPTURE_FAILED` (`:929-938`).

### 1.4 Post roll and the end of a print

- `on_print_done`, `:678-689`: `success = event == Events.PRINT_DONE`; a movie is made when
  `render_after_print == always`, or `success` and `success`, or `failure` and not success.
- `stop_timelapse`, `:773-783`: no picture taken at all → nothing rendered; if every attempt failed, the
  fail handler with `reason="no_frames"`.
- post roll, `_copying_postroll`, `:951-960`: one new capture, then `for _ in range(self._post_roll *
  self._fps):` → `shutil.copyfile(filename, newFile)`. Both kinds use it (`ZTimelapse.process_post_roll`
  `:1004-1008`, "we always copy the final image for the whole post roll"; `TimedTimelapse.process_post_roll`
  `:1071-1074`, "we only use the final image as post roll").
  Not checked: `capturePostRoll` is documented in `schema/config/webcam.py:29-30` but no line of
  `timelapse.py` reads it (grep finds none); the code always copies.
- a failed print's movie gets a postfix, `:751`: `postfix=None if success else "-fail"`.

### 1.5 Settings and defaults

| setting | default | where |
|---|---|---|
| `webcam.timelapse.type` | `off` | `schema/config/webcam.py:38` |
| `webcam.timelapse.fps` | `25` | `:41` `fps: int = 25` |
| `webcam.timelapse.postRoll` | `0` (seconds of video) | `:44` |
| `webcam.timelapse.renderAfterPrint` | `always` (`off`, `always`, `success`, `failure`, `:17-21`) | `:47` |
| `options.interval` (timed) | `10` when unset or ≤ 0 | `timelapse.py:559-565` |
| `options.retractionZHop` (zchange) | `0` when unset or < 0 | `timelapse.py:534-540` |
| `options.minDelay` (zchange) | `5` when unset or ≤ 0 | `timelapse.py:542-548` |
| `webcam.timelapseEnabled` | `True` | `schema/config/webcam.py:59` |
| `webcam.ffmpeg` | `None` (timelapse off) | `:62` |
| `webcam.ffmpegThreads` | `1` | `:65` |
| `webcam.ffmpegVideoCodec` | `"libx264"` | `:68` |
| `webcam.bitrate` | `"10000k"` | `:71` |
| `webcam.watermark` | `True` (webcam.py: "created with OctoPrint") | `:74-75` |
| `webcam.cleanTmpAfterDays` | `7` | `:86` |
| `webcam.renderAfterPrintDelay` | `0` (s) | `:89` |

Quirk: the API accepts `renderAfterPrint` `"never"` (`server/api/timelapse.py:330`: `if renderAfterPrint in
["always", "success", "failure", "never"]:`), the enum has `off`, not `never` (`schema/config/webcam.py:18`).
`minDelay` is accepted by the API (`:313-322`) but not in `ZTimelapse.config_data` (`timelapse.py:1002`:
`{"type": "zchange", "options": {"retractionZHop": self._retraction_zhop}}`).

### 1.6 Rendering (ffmpeg)

- The command line template, `schema/config/webcam.py:77`:
  `'{ffmpeg} -framerate {fps} -i "{input}" -vcodec {videocodec} -threads {threads} -b:v {bitrate} -f {containerformat} -y {filters} "{output}"'`
- input pattern, `timelapse.py:1157-1166`: `_capture_format` with `number="%d"`, the prefix with `%` → `%%`
  ("ffmpeg, and ONLY that, needs % replaced").
- container, `:1371-1374`: `mpeg2video` → `vob`, else `mp4`; extension `:1151-1154`: `mpeg2video` → `mpg`,
  else `mp4`. With the default `libx264`: `-f mp4`, `.mp4`.
- filters, `:1417`: `filters = [f"format={pixfmt}"]` (`yuv420p`), then `hflip`, `vflip`, `transpose=2` from
  the webcam's flips/rotation (`:1420-1425`), the watermark as
  `"movie={} [wm]; [{{input_name}}][wm] overlay=10:main_h-overlay_h-10"` (`:1430`); with no watermark the
  string is `"[in] {} [out]".format(",".join(filters))` (`:1441`), passed as `"-vf " +
  sarge.shell_quote(filter_string)` (`:1388`).
- So the default command (no flip, watermark on) is, as far as read here (the exact quoting is "not
  checked" against `test/timelapse/test_timelapse_renderjob.py`, which `:1365` points to):
  `ffmpeg -framerate 25 -i "<tmp>/<prefix>-%d.jpg" -vcodec libx264 -threads 1 -b:v 10000k -f mp4 -y -vf '[in] format=yuv420p [postprocessed]; movie=<…>/static/img/watermark.png [wm]; [postprocessed][wm] overlay=10:main_h-overlay_h-10 [out]' "<out>/.<prefix>.mp4"`
- written to a hidden temporary `.<name>` (`:1182`) and moved on success (`:1237` `shutil.move(temporary,
  output)`); the temporary is removed in `finally` (`:1261-1262`).
- thumbnail after success, `schema/config/webcam.py:80`: `'{ffmpeg} -sseof -1 -i "{input}" -update 1 -q:v 0.7
  "{output}"'`, to `{movie}.thumb.jpg` (`timelapse.py:45`).
- progress: ffmpeg's stderr, `Duration:` and `time=` (`:49-50`), as a percentage (`:1275`).
- queue: one render thread (`:132-136`), paused while printing (`:94-107`: `PRINT_STARTED` →
  `disable_rendering`, `PRINT_DONE`/`PRINT_FAILED` → enable, after `renderAfterPrintDelay`).
- no pictures: `:1185-1193`, if none of numbers 0-3 exists, fail with `reason="no_frames"`.

### 1.7 File naming

- prefix, `:737-740`: `"{}_{}".format(os.path.splitext(self._gcode_file)[0], time.strftime("%Y%m%d%H%M%S"))`
  (local time, the G-code's base name).
- pictures, `:39`: `_capture_format = "{prefix}-{number}.jpg"`, numbers from 0 (`:732`), in the base folder
  `timelapse_tmp` (`:609`).
- movie, `:41`: `_output_format = "{prefix}{postfix}.{extension}"`, in the folder `timelapse` (`:610`).
- the list accepts the extensions `["mpg", "mpeg", "mp4", "m4v", "mkv"]` (`:167`).

### 1.8 Cleanup

- after a good render the pictures go, `:413`: `delete_unrendered_timelapse(name)` (pattern
  `f"{glob.escape(name)}*.jpg"`, `:307`).
- after a failed render they stay ("unrendered", listed, renderable again: `server/api/timelapse.py:231-249`,
  `POST /api/timelapse/unrendered/<name>` `{"command": "render"}`, 409 while printing).
- old unrendered sets, `:355-389`: older than `cleanTmpAfterDays` by `max(st_ctime, st_mtime)` (`:379`)
  are removed; this runs when the unrendered list is read (`:252` in `get_unrendered_timelapses`), not on a
  timer.
- a finished movie is removed only by the user, `DELETE /api/timelapse/<filename>` (`server/api/
  timelapse.py:185-220`), with its thumbnail.

### 1.9 The API (for the list in #118)

`server/api/timelapse.py`: `GET /api/timelapse` (`:100`; `config`, `enabled`, `files`, with
`?unrendered=true` also `unrendered`), `GET /api/timelapse/<filename>` (`:176`, redirect to
`downloads/timelapse/…`), `DELETE /api/timelapse/<filename>` (`:185`), `DELETE` and `POST
/api/timelapse/unrendered/<name>` (`:223`, `:231`), `POST /api/timelapse` (`:252`, the settings; defaults
in the request `:261-267`: `"postRoll": 0, "fps": 25, "renderAfterPrint": "always", "options": {}`).
Each file in the list: `name`, `size`, `bytes`, `thumbnail`, `timestamp`, `date` (`timelapse.py:233-243`).

## 2. What that maps to in our hub and agent

**Where a picture can come from today**
- Agent USB camera: stills arrive by the Connect SDK's `PUT /c/snapshot` (`crates/hub/src/cameras/agent.rs:
  82-106`); the hub keeps **only the newest** (`crates/hub/src/cameras/store.rs:203-221` `keep_snapshot`,
  table `camera_snapshots` with `camera_id` as primary key, `migrations/20261123000000_agent_cameras.sql`).
  When the agent sends is the SDK's trigger scheme (`TEN_SEC`/`THIRTY_SEC`/`SIXTY_SEC`/`EACH_LAYER`/
  `FIFTH_LAYER`/`MANUAL`, `crates/connect-sdk/src/consts.rs:451-489`; default `THIRTY_SEC`).
- Network camera (RTSP): the hub holds an RTSP session per camera (`crates/hub/src/cameras.rs`, retina);
  it takes `h264`, `h265` or `jpeg` streams (`cameras.rs:262`) and passes H.264 to MSE. There is **no JPEG
  still** from it today: no decoder of H.264 in the hub. ONVIF `GetSnapshotUri` is ported
  (`cameras/onvif.rs:214-219`) but only used for the `&snapshot` address form, not to fetch pictures
  (not checked further).
- A camera is linked to a printer by `cameras.machine_id` (`store.rs:11`, `machine_cameras` `:303-312`).

**Where the layer change / Z change is known**
- Plain Marlin on the agent (OctoPrint port): `Z_CHANGE` is ported and fires on the agent, in the engine,
  exactly as OctoPrint: `crates/engine/src/ports/octoprint/comm.rs:10903-10912` (`_gcode_G0_sent`) →
  `standard.rs:2218-2226` (`on_comm_z_change`, fires `Events::Z_CHANGE`). Nothing subscribes to it today
  and it does not reach the hub; the hub only gets `position_mm` in telemetry (`port.rs:622`,
  `marlin.rs:277-281` → `axis_z`), at the telemetry rate (rate not checked here).
- Prusa (Buddy / PrusaLink port): PrusaLink's layer trigger is `;LAYER_CHANGE` in the file
  (`crates/engine/src/ports/prusalink/file_printer.rs:441-443`), which calls `layer_trigger`, a no-op today
  (`prusa_link.rs:1501-1503`, "the SDK port has no camera controller"). Buddy printers on the hub report
  `axis_z` in telemetry only (`crates/hub/src/devices/prusa_connect.rs:972`).
- Print start/end on the hub: `follow_own_print` (`crates/hub/src/store/agents.rs:150`) and the job ends
  in the port (`port.rs:1250-1262`, `PRINT_DONE`/`PRINT_FAILED`). Which one #117 hooks is a choice (Q2).

**Where a timelapse would be stored**: nothing exists. OctoPrint keeps files in two folders
(`timelapse_tmp`, `timelapse`); the hub keeps camera stills in Postgres (`bytea`). Q5.

**ffmpeg**: none in the hub or agent. `docs/archive/plans/cameras.md:11`: "ffmpeg is too heavy" (#115:
"the cameras' rule is never ffmpeg"). The hub has a fragmented-MP4 muxer for H.264 only
(`crates/hub/src/cameras/mp4.rs`, go2rtc); no H.264 encoder, no MJPEG-in-MP4. Q1.

## 3. Build steps

Each step waits for the owner's answers in section 4; files are where it would land, not decided.

**#117: the pictures during a print**
1. Settings per printer: `type` (`off`/`zchange`/`timed`), `interval`, `retractionZHop`, `minDelay`,
   `fps`, `postRoll`, `renderAfterPrint`, OctoPrint's defaults (1.5). New migration under
   `crates/hub/src/cameras/migrations/` (or a `timelapse` module, Q6); `store.rs`.
2. Storage of a picture set: prefix `<gcode base>_<YYYYmmddHHMMSS>`, `<prefix>-<n>.jpg` from 0, the number
   given back on a failed capture (1.3). Files or table per Q5. New `crates/hub/src/timelapse.rs`
   (port of `Timelapse`, `ZTimelapse`, `TimedTimelapse`, with the OctoPrint header and licence line).
3. Start/stop on print start/done/failed/resumed (1.2): hook in the hub where the print's start and end are
   known (Q2: `store/agents.rs` `follow_own_print`, `devices/prusa_connect.rs` telemetry).
4. `timed`: a tokio interval per running print, a picture at once (`run_first=True`), minimum 1 s.
5. `zchange`: the event source per Q3 (agent `Z_CHANGE` forwarded over the agent's socket:
   `crates/agent/src/main.rs`/`marlin.rs`, `crates/protocol/src/lib.rs`; or `axis_z` changes in telemetry);
   the z-hop and `minDelay` filters as `:1012-1033`.
6. The capture itself per camera source (Q4): USB = the agent's still (needs the agent to send one when
   asked, `crates/agent/src/cameras.rs`, `crates/connect-sdk/src/camera_controller.rs` `trigger_pile`);
   RTSP = ONVIF snapshot URI or a JPEG stream frame (`cameras.rs`, `cameras/onvif.rs`).
7. Post roll: copy the last picture `postRoll * fps` times (1.4).
8. Tests: one per row of section 1.2-1.4 against OctoPrint's behaviour; an audit table
   (to write) octoprint-timelapse.md + `scripts/octoprint-timelapse-audit-check.py`, row in
   `docs/audits/README.md`.

**#118: the video and the list**
1. Render per Q1, one job at a time, held while that printer prints (1.6, `renderAfterPrintDelay` 0).
   Movie name `<prefix>[-fail].mp4`; temporary then moved; pictures removed on success (1.8).
2. Thumbnail: the last frame as `<movie>.thumb.jpg` (or the last picture itself, Q1).
3. Cleanup of unrendered sets after 7 days (1.8).
4. Routes after `server/api/timelapse.py` (1.9): list, download, delete, unrendered delete/render.
   `crates/hub/src/cameras/page.rs` or a new page module; `tests/routes.txt` regenerated (memory: same
   commit as any embedded CSS/JS change).
5. UI: where the list lives (Q7); `crates/hub/src/pages/machine_page.rs`, `machine.js`.
6. Tests + audit rows for 1.6-1.9.

## 4. Open questions for the owner

1. **ffmpeg.** OctoPrint renders with ffmpeg + libx264; our camera rule is no ffmpeg. Options: (a) ffmpeg
   on the hub only, as OctoPrint calls it (an approved exception, like nokhwa); (b) no video, a JPEG
   sequence the browser plays (not OctoPrint); (c) a native encoder crate (which? none chosen, not
   checked). Without (a) the render cannot be "identical" to OctoPrint.
2. **Which printers.** All printers, or plain Marlin on the agent (where OctoPrint's `Z_CHANGE` exists)
   first? Prusa/Buddy has no OctoPrint in between.
3. **Layer change source.** OctoPrint's `zchange` = a Z word in a sent G0/G1 (agent side). For Buddy
   printers: `axis_z` changes in telemetry (not OctoPrint, and at telemetry rate), or `;LAYER_CHANGE`
   (PrusaLink's, which is not OctoPrint either)? Or `timed` only for those?
4. **Where pictures are taken.** USB: the agent sends a still on the hub's ask (no SDK command reaches a
   camera, `docs/design/prusa-sdk-extension.md:429`), or the agent runs the timelapse itself next to its OctoPrint
   port and the hub only stores? RTSP: ONVIF snapshot URI, or decode a frame (needs a decoder)?
5. **Storage.** Files on disk (as OctoPrint, `timelapse_tmp` + `timelapse` folders: where on the hub?) or
   Postgres `bytea` (as the camera stills)? A 25 fps video can be large; backup impact (`backup.rs`).
6. **Settings scope.** OctoPrint has one timelapse config for the instance; we have many printers. Per
   printer (our UI choice), with OctoPrint's defaults?
7. **UI.** A Timelapse tab on the machine page, a list under Cameras, or both?
8. **Watermark.** OctoPrint's default is on ("created with OctoPrint", `webcam.py:74-75`); ours off, or our
   own mark?

Not covered here: OctoPrint's plugin hooks (`octoprint.timelapse.capture.pre/post`, `.extensions`), the
frontend (`static/js/app/viewmodels/timelapse.js`, not read), the websocket render-progress push
(`sendRenderProgress`, `:1280`).
