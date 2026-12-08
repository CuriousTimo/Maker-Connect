# Timelapse (D-R #115, step 1 = #116)

The one reference: OctoPrint 2.0.2, `reference/OctoPrint-2.0.2`, commit `38fd876`, AGPL-3.0, its
`src/octoprint/timelapse.py` (below: `timelapse.py`, lines of 2.0.2). Against 1.11.8 (`42be740`, the lines of
[the prep](../notes/timelapse-prep.md)) that file differs only in a comment (`:190`) and `:514`. Quotes are
checked by `scripts/quote-check.py docs/design/timelapse.md`.

## Decision: the video as OctoPrint renders it

Owner, 2026-12-08: "volg gewoon octoprint voor die timelapse". The video is rendered as `timelapse.py`
renders it: its ffmpeg call, its arguments, their order. The cameras' rule (owner, 2026-11-16, "ffmpeg is too
heavy", [archive/plans/cameras.md](../archive/plans/cameras.md)) stays for live view and capture; this is the
one place ffmpeg is called.

## What OctoPrint does

### Kinds and settings

- The kinds, `timelapse.py:57`: "_valid_timelapse_types = ["off", "timed", "zchange"]".
- One timelapse for the whole instance, `timelapse.py:30-31`: "# currently configured timelapse current = None",
  from one snapshot webcam, `webcam.py:118` (`schema/config/webcam.py`): "snapshotWebcam: str = "classic"".
- On only with a snapshot webcam and an ffmpeg path, `timelapse.py:509-511`: "can_snapshot is True and
  ffmpeg_path is not None and ffmpeg_path.strip()"; webcam.py:66: "Timelapse support will be disabled if
  not set."
- `zchange` defaults, `timelapse.py:534-548`: "retractionZHop = 0" … "minDelay = 5"; `timed`,
  `timelapse.py:559`: "interval = 10".
- `webcam.py` defaults: "fps: int = 25" (`:38`), "postRoll: int = 0" (`:41`), "renderAfterPrint:
  RenderAfterPrintEnum = RenderAfterPrintEnum.always" (`:51`), "ffmpegThreads: int = 1" (`:68`),
  "ffmpegVideoCodec: str = "libx264"" (`:71`), "bitrate: str = "10000k"" (`:74`), "watermark: bool = True"
  (`:77`), "cleanTmpAfterDays: int = 7" (`:109`), "renderAfterPrintDelay: int = 0" (`:112`).

### When a picture is taken

- Start and stop on the print, `timelapse.py:633-636`: "eventManager().subscribe(Events.PRINT_STARTED,
  self.on_print_started)" … "eventManager().subscribe(Events.PRINT_RESUMED, self.on_print_resumed)".
- `zchange` listens to one event, `timelapse.py:999`: "return [(Events.Z_CHANGE, self._on_z_change)]".
  That event is fired by the serial connector on a G0/G1 OctoPrint itself **sent**, `serial_comm.py:5326-5329`
  (`plugins/serial_connector/serial_comm.py`): "if self._currentZ != z:" … "Events.Z_CHANGE, {"new": z,
  "old": self._currentZ}", and `serial_comm.py:5345`: "_gcode_G1_sent = _gcode_G0_sent".
- `zchange` filters, `timelapse.py:1017-1020`: "diff = round(abs(payload["new"] - payload["old"]), 3)" …
  "if diff == zhop:", and `timelapse.py:1023-1030`: "now = time.monotonic()" … "self._last_snapshot +
  self._min_delay > now".
- `timed`, `timelapse.py:1042-1043`: "self._interval = 1 # force minimum interval of 1s"; `timelapse.py:1062-1065`:
  "RepeatedTimer(" … "run_first=True,"; `util/__init__.py:1237`: "the function will be run for the first time
  *before* the first wait period".
- One picture, `timelapse.py:892-894`: "snapshot = self._webcam.providerPlugin.take_webcam_snapshot(". The
  classic webcam fetches its snapshot URL over HTTP, classicwebcam `__init__.py:128-134`:
  "def take_webcam_snapshot(self, _): snapshot_url = self._get_snapshot_url()" … "Capturing image from
  {snapshot_url}".
- Numbering, `timelapse.py:39`: `_capture_format = "{prefix}-{number}.jpg"`; a failed capture gives its
  number back, `timelapse.py:852-853`: "if self._image_number is not None and self._image_number > 0:
  self._image_number -= 1".
- Post roll for both kinds copies the last picture, `timelapse.py:952`: "for _ in range(self._post_roll *
  self._fps):"; `timelapse.py:1005`: "# we always copy the final image for the whole post roll";
  `timelapse.py:1072`: "# we only use the final image as post roll".

### The video

- Rendered or not, `timelapse.py:678-683`: "success = event == Events.PRINT_DONE" … "self.render_after_print
  == RenderAfterPrintEnum.always"; a failed print's movie, `timelapse.py:751`: "postfix=None if success else
  "-fail",".
- The command, `webcam.py:80`: "{ffmpeg} -framerate {fps} -i "{input}" -vcodec {videocodec} -threads
  {threads} -b:v {bitrate} -f {containerformat} -y {filters} "{output}"".
- Input, `timelapse.py:1163`: "# ffmpeg, and ONLY that, needs % replaced"; container, `timelapse.py:1371-1374`:
  `vob` for `mpeg2video`, else `mp4`.
- Filters, `timelapse.py:1417`: "filters = [f"format={pixfmt}"]"; watermark, `timelapse.py:1430`:
  "overlay=10:main_h-overlay_h-10"; passed as `timelapse.py:1388`: ""-vf " + sarge.shell_quote(filter_string)".
- Thumbnail, `webcam.py:96`: "{ffmpeg} -sseof -1 -i "{input}" -update 1 -q:v 0.7 "{output}"".
- No frames, `timelapse.py:1189`: "Cannot create a movie, no frames captured"; a hidden temporary, then moved,
  `timelapse.py:1182`: "temporary = os.path.join(self._output_dir, f".{output_name}")", `timelapse.py:1237`:
  "shutil.move(temporary, output)".
- Not while printing, `timelapse.py:105-107`: "eventManager().subscribe(Events.PRINT_STARTED, on_printing)" …
  "eventManager().subscribe(Events.PRINT_FAILED, on_idle)".
- After a good render the pictures go, `timelapse.py:411-412`: "def f(movie): delete_unrendered_timelapse(name)";
  older unrendered sets, `timelapse.py:378-379`: "# delete if both creation and modification time are older than
  the cutoff".

### List, watch, download, remove

`api/timelapse.py` (`server/api/timelapse.py`): "@api.route("/timelapse", methods=["GET"])" (`:101`),
"@api.route("/timelapse/<filename>", methods=["GET"])" (`:177`), "@api.route("/timelapse/<filename>",
methods=["DELETE"])" (`:186`), "@api.route("/timelapse/unrendered/<name>", methods=["DELETE"])" (`:224`),
"@api.route("/timelapse/unrendered/<name>", methods=["POST"])" (`:232`). Movies listed, `timelapse.py:167`:
"extensions = ["mpg", "mpeg", "mp4", "m4v", "mkv"]".

## Where it does not map 1:1 onto our hub (stopped, for the owner)

Steps #117 and #118 are not started: each point below is something `timelapse.py` takes as given that our
hub does not have, and choosing a way round is a direction of our own.

1. **The layer event.** OctoPrint's `zchange` is `Z_CHANGE` from its own serial connector (above). Ours
   fires it on the **agent**, in the engine's OctoPrint port (`crates/engine/src/ports/octoprint/standard.rs:2225`),
   nothing subscribes to it, and it does not reach the hub. Buddy/PrusaLink printers have no OctoPrint in
   between: their layer change is PrusaLink's file marker, file_printer.py:208-210: "# Trigger cameras on layer
   change" … "self.layer_trigger_signal.send()", which feeds the SDK's camera controller,
   camera_controller.py:128-134: "def layer_trigger(self):" … "self.trigger_pile(TriggerScheme.EACH_LAYER)",
   const.py:254: "EACH_LAYER = "On layer change"". That is a picture per layer, but not OctoPrint's `zchange`
   (no z-hop or `minDelay` filter, a G-code comment instead of a sent Z). Needed: where `zchange` runs (on the
   agent next to the engine's `Z_CHANGE`, or forwarded to the hub), and what `zchange` means for a Buddy printer.
2. **The picture.** OctoPrint asks a snapshot URL for one JPEG when it wants one (above). Our network cameras
   are RTSP sessions with no JPEG still (no decoder in the hub; ONVIF `GetSnapshotUri` is ported in
   `crates/hub/src/cameras/onvif.rs` but not used to fetch). USB cameras push stills on the SDK's own triggers and
   the hub keeps only the newest (`crates/hub/src/cameras/store.rs:203` `keep_snapshot`, one row per camera).
   Needed: the snapshot source per camera kind (ONVIF snapshot URI for network cameras; for USB, the SDK's
   `EACH_LAYER`/time triggers as they arrive, or a new ask the SDK does not have).
3. **One config, one webcam.** OctoPrint has one timelapse and one snapshot webcam per instance; the hub has
   many printers and cameras. Needed: per printer (our UI choice, OctoPrint's defaults), and which camera when a
   printer has more than one.
4. **Files and ffmpeg on the hub.** OctoPrint writes to two folders (`timelapse.py:609-610`:
   "settings().getBaseFolder("timelapse_tmp")" … "settings().getBaseFolder("timelapse")"); the hub keeps camera
   stills in Postgres and has no ffmpeg installed or configured (nothing under `crates/` or the deploy scripts
   names it). Needed: the folder on the hub (and whether backups take it), and ffmpeg as a hub dependency on
   .7 and in the release (OctoPrint's own rule: no ffmpeg path, no timelapse).
