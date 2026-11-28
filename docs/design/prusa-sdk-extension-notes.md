# The SDK extension: decisions and issue references

Internal notes for [prusa-sdk-extension.md](prusa-sdk-extension.md). That page is written for Prusa to read, so the owner's decisions
(with their dates and quotes), our issue numbers and links into `archive/` were taken out of it in `1065bf4` (2026-11-28).
They are kept here, word for word as they stood at `27ff0f8`, one entry per paragraph, so nothing is lost.

The page's parts are numbered as there; a line number is the line at `27ff0f8`.


## The parts and their issues

- (line 47) | 4 | a laser cutter on GRBL | written | #89 |
- (line 49) | 6a | who the agent is, and what each side knows | written | #51 |
- (line 50) | 6b | updating the agent: the SDK's own `UPGRADE`, Connect's `path`; no addition | written | #56 |
- (line 51) | 9 | a Marlin printer: its type only; the rest is PrusaLink's use of the SDK | written | #83 |
- (line 52) | 8 | a DYMO M-series scale: its type and three telemetry keys | written | #130 |
- (line 53) | 7 | a door controller: its type, `locks` and `OPEN_LOCK` | written | #121 |
- (line 54) | maybe | the print's place in its file (the G-code viewer), if the SDK has nothing for it | to look at | #112 |

## Rules for every addition

- (lines 58-61) - **Searched first, and listed.** Before an addition is written, the SDK, PrusaLink, Buddy's Connect client and Connect's printer side are searched for the same meaning (owner, 2026-11-21). Every addition is a row of [Every addition](#every-addition), with what was searched; `scripts/sdk-extension-check.py` fails on a name a reference has and on an addition missing from that table.

## Part 1: device types

- (lines 111-115) **Where the type comes from** (ours, owner 2026-11-20): the person picks the device's profile on the agent's own page, where they also turn on its module (DYMO, laser, …) and see its registration code. The agent keeps it as `[printer] type` in the device's settings file, where PrusaLink keeps its type (Prusa-Link `prusa/link/config.py:280-289`). PrusaLink itself reads its type from the printer and writes it there (`prusa/link/web/lib/wizard.py:188-191`); picking it on the page is ours.

## Telemetry keys

- (lines 140-144) These are **not** the reference driver's: labelle `5e8f1e5` does not interpret these bytes (`dymo_labeler.py:234`). They are what the owner saw on his PnP, an approved exception (owner, 2026-11-16; `crates/engine/src/ports/labelle/port.rs:91-103`, [device map](../archive/plans/hub-core-v2-device-map.md), the label printer's other options, item 3). Connect's telemetry has no key for a cassette, a battery or raw status bytes (`inbound.go:146-159`).

## Printing a label: `tape_size_mm`

- (lines 157-162) The addition is one kwarg, `tape_size_mm`: an integer, one of `19`, `12`, `9` or `6`, default `12`. That is labelle's own name, values and default (labelle `5e8f1e5` `lib/devices/dymo_labeler.py:243-257`; [device map](../archive/plans/hub-core-v2-device-map.md) row 1 of the label verbs). A Connect print takes its settings from the G-code file. A PNG has none, and no Connect command carries a tape width. The SDK's handler reads only `path`, `hash`, `team_id`, `printing` and `selecting` (`__init__.py:467-477`), so it ignores the kwarg.

## Part 3: label printers on DYMO's CUPS driver (`dymo.labelwriter-450`, `dymo.labelwriter-320`, `dymo.labelwriter-400`)

- (lines 166-169) The reference is DYMO's own CUPS driver 1.4.0 (`reference/dymo-cups-drivers-1.4.0`, filter `raster2dymolw`), used for the 450, the 320 and the 400; other 3xx and 4xx models have PPDs whose options differ, checked when each is ported. The `Open/Default` lines of `ppd/lw450.ppd`, `ppd/lw320.ppd` and `ppd/lw400.ppd` are identical ([device map](../archive/plans/hub-core-v2-device-map.md) §3). It is a stack apart from the tape printer of part 2. Driver paths below are under its `src/` unless a PPD.

## The reason: the SDK's own

- (lines 186-190) No addition. The `STATE_CHANGED` event that enters `ATTENTION` or `ERROR` carries, in its `reason` (SDK `models.py:107-160`), the PPD's own text for the driver's CUPS `STATE:` keyword (`ppd/lw450.ppd:47-55`; the keywords `common/CupsPrintEnvironment.cpp:160-190`), as PrusaLink sends a readable reason with its own `ERROR` and `ATTENTION` (Prusa-Link `prusa/link/printer_adapter/state_manager.py:241`, `:383-387`). The text is the owner's choice over the bare keyword (2026-11-21, wire.md "The second device").

## Part 4: a GRBL laser cutter (`grbl.laser`)

- (lines 207-213) The reference for what the laser is sent is the gnea/grbl wiki, `Grbl-v1.1-Commands`, `Grbl-v1.1-Interface`, `Grbl-v1.1-Jogging` and `Grbl-v1.1-Laser-Mode` (github.com/gnea/grbl.wiki, `86e8ecd`), to the letter (owner, 2026-11-21). Where the Ortur (grblHAL, OLF 190) differs from the wiki, what was measured on it counts, recorded in #165. LaserFoundry (fork `maker-connect-grbl` `2f3f311`) is the library that sends it. Where the wiki is silent, LaserFoundry's own choice stays (owner, 2026-11-22: "als de wiki zwijgt dan moeten wij dat niet zien als hun 60s is fout"). A laser offers no raw G-code: nothing but a start can switch the beam on ([decision](decisions/20261119-no-raw-gcode-on-a-laser.md)).

## States

- (lines 237-238) - `Door` and `Sleep` are `ATTENTION`, because a person must act (owner, 2026-11-20). The port has `PAUSED` for `Door` and `IDLE` for `Sleep`.
- (lines 239-240) - `Unknown` is `BUSY`, so that nothing is sent to a machine whose state is not yet known (owner, 2026-11-20). The port has `IDLE`.

## What the laser is: `$I`, in `INFO`

- (lines 276-283) GRBL says what it is in its answer to `$I`, "View build info" (gnea/grbl wiki, `Grbl-v1.1-Commands`): `[VER:]` "contains build version info and build date", and "a string may appear after the second `:` colon", which "a user via a `$I=line` command or OEM can place there"; `[OPT:]` follows (`Grbl-v1.1-Interface`, "[VER:] and [OPT:]"). The device sends `$I` once after connecting, with `$$`. That is ours: LaserFoundry's app asks it too since the fork's `maker-connect-grbl`, for the RX buffer. The Ortur LM2 Pro S2 (grblHAL, OLF 190) answers lines the wiki does not have, measured in #165: `[MODEL: Ortur Laser Master 2 Pro S2]`, `[OLF: 190]`, `[OLH: OLM_ESP_PRO_V1.2]`, `[DATE:…]`. As part 9 does with `M115`:

## New commands

- (lines 311-316) These are general machine-motion commands, not laser-only. A CNC router needs the same ones. A jog itself takes no `M` or `S` words ("All other g-codes, m-codes, and value words are not accepted in the jog command", `Grbl-v1.1-Commands`, `$J=line`), but it keeps the laser state in force before it ("The following jog motions will inherit and maintain the previous laser state", `Grbl-v1.1-Laser-Mode`). The device adds no check of its own before a jog (owner, 2026-11-22: "volg de wiki en ga niet zelf zaken verzinnen").
- (lines 328-331) - **`SET_ORIGIN` and `GO_TO_ORIGIN` as LaserFoundry does them.** The wiki has no command for either. `G92` stands in the wiki as: a reset "clears `G92`'s by G-code standard, which some users still incorrectly use to set their part zero" (`Grbl-v1.1-Interface`). The owner chose LaserFoundry's way (2026-11-22: "we volgen laserfoundry", "dit hoeft niet in EEPROM. set 0 is voor iedere job anders").
- (lines 337-342) - **`FRAME`'s `power`: a dot to see where the job lands.** `Grbl-v1.1-Laser-Mode`: "To have the laser powered during a jog motion, first enable a valid motion mode and spindle state. The following jog motions will inherit and maintain the previous laser state. … This ability is primarily to allow turning on the laser on a _very low_ power to use the laser dot to jog and visibly locate the start position of a job." So `G1 M3 S<s>` before the corners and `M5` after them. With `power` 0 none of this is sent and the head moves with the beam off (owner, 2026-11-22: power back, default 0).

## The device that carries an agent's cameras (`maker-connect.cameras`)

- (lines 383-389) In the SDK a camera hangs under a printer: its registration is sent with the printer's own headers, including its token (`__init__.py:822-826`). The cameras of an agent therefore get a device of their own, the type `maker-connect.cameras` (Part 1's form; owner, 2026-11-23, asked under which token: "Eigen apparaat 'camera'"). It is a device of the agent like the others (Part 6): its own registration code, token and WebSocket, and its module is turned on or off on the agent's page. It holds the SDK's `CameraController` and `CameraConfigurator`, and it registers every camera that the configurator's auto-detect finds.
- (lines 393-394) - **In the hub:** it is not a machine. Its cameras show up in Space → Cameras, and the link chosen there decides what a camera is for (owner, 2026-11-23):

## Live view: the server reads the camera's stream, as Prusa Connect Local does

- (lines 404-410) The SDK has snapshots only, and no command that reaches a camera (`const.py` `Command`). Prusa Connect Local (`reference/prusa-connect` `2e8c62b`) has live view for a camera that pushes its stills, its generic camera (`adapters/camera/generic/generic.go:34-37`): "The still images are the frames the device sends to PUT /api/v1/cameras/{camera}/snapshot, or, when snapshot_url is set, the image this server fetches from it. The stream is optional: an rtsp:// address is read as H.264 and served to a browser through the WebRTC relay, and an http:// address is relayed as MJPEG. It is read only while somebody watches." Live view follows it (owner, 2026-11-23, [decision](decisions/20261123-usb-camera-live-view-pulled.md)).
- (lines 412-419) **The stream.** The agent serves each camera's MJPEG stream (no page of its own: a camera is set up in the hub, as a network camera; owner, 2026-11-23: "een camera is een camera"), as Prusa's ESP32-CAM firmware serves `/stream.mjpg` (Prusa-ESP32-Cam v1.1.3 `WebServer.cpp:1175`), and in its format (`WebStream.cpp:15-18`): `Content-Type: multipart/x-mixed-replace;boundary=` and the boundary, then per frame `\r\n--` boundary `\r\n`, `Content-Type`, `Content-Length`, an empty line and the JPEG. Prusa Connect Local's MJPEG driver "fits the Prusa ESP32-CAM firmware" (`adapters/camera/mjpeg/mjpeg.go:5`). The path per camera is ours: the agent has several cameras where the ESP32-CAM has one. One capture per camera feeds the stream and the snapshots: a USB camera can be opened once.
- (lines 428-431) **Reading it.** The hub opens the stream when the first viewer opens the camera and closes it after the last one, and hands it to the same player as a network camera. The hub dials the agent here: the one exception to "the device dials the hub" (owner, 2026-11-23: "Ja, ophalen"). In between, snapshots go on as before.
- (lines 433-436) **Not through the agent's own WireGuard.** The agent's WireGuard (onetun, `crates/wireguard`) forwards connections outwards only; its remote forwards are unused (`config.rs:17-18`). Behind it a camera has snapshots only. Live view works on the hub's LAN and through the system's own WireGuard (owner, 2026-11-23: accepted for now).

## 6a. Who the agent is, and what each side knows

- (line 500) **Whether they fit** (the same rule on both sides; shown, nothing refused: owner 2026-11-21):

## Part 7: a door controller (`maker-connect.door-controller`)

- (lines 564-566) A board beside a cabinet with a few small electric locks, each opened from the server for whoever may open it. The first is a Kincony KC868-A6 (ESP32, relays and opto inputs) with four SARY XG-07C-12V cabinet locks. The firmware is ours, in Rust (owner, 2026-11-21).

## Opening a lock

- (lines 633-640) - **Why `expires_at`:** Connect keeps a device's queue while its socket is away and drains it on the next attach (prusa-connect `internal/connector/xbuddy/link.go:327-353`, `xbuddy.go:793-804`). A lock must never open minutes later, when nobody stands there. The server sets `expires_at` 5 seconds after the person pressed Open (owner, 2026-11-27: "ja 5s"; the doors spring open by themselves, so a late open would leave one standing open); a command that arrives late is refused, and the person presses again. The board checks `expires_at` again just before the pulse: a command it took in time but could not answer `ACCEPTED` for (the socket dropped) ends `FAILED` with `"Expired"` and `EXPIRED` when it is late.

## Without the server: fail-secure

- (lines 646-647) - **No server, no opening** (owner, 2026-11-21): the board has no local way to open a lock, no button, no page that opens. Its own page shows its state only.

## Updating the firmware

- (lines 654-663) By part 6b's `UPGRADE` **without kwargs** (PrusaLink's form: the newest build from the device's own source). The board's source is its hub: on `UPGRADE` it answers `ACCEPTED`, fetches `/p/door-controller/firmware` with its `Token` (the build the hub carries, an ESP-IDF app image), writes it into the other app slot and answers `FINISHED`, then restarts into it; anything that fails ends `FAILED` with the reason. ESP-IDF checks the image (its esp_ota_end: its form and its SHA-256). The new build runs on trial and is kept once it reached the hub; a build that does not get there is undone by the bootloader at the next restart (ESP-IDF's app rollback). No signature and no Secure Boot: owner, 2026-11-27, "wij zetten er ook geen beveiliging op". The server sends `UPGRADE` only while the board is connected and `IDLE` (part 6b's guard). Over USB the first time (`firmware/door-controller-esp32/flash.sh`: two app slots), over the hub after that (owner, 2026-11-27: "OTA ER NU DIRECT IN").

## Storages

- (line 756) **The SD card** (#238). Two references, each on its own side:

## Telemetry

- (lines 825-831) **The job number** (`job_id`, in the telemetry and in `STATE_CHANGED` while there is a job): as the SDK adds it (`__init__.py:322-323`, `:346-347`) and as PrusaLink keeps it (`printer_adapter/job.py`: a job starts at `PRINTING` or `PAUSED`, ends at `FINISHED` or `STOPPED` after that state went out, or at once at `ERROR`, `IDLE`, `BUSY`; `const.py:50-59`; the number only while a job runs, `module_data_classes.py:93-100`). **One difference, approved by the owner (2026-11-24, #201, option A):** PrusaLink keeps the number in the MK3's EEPROM (`D3 Ax0D05`, `job.py:147-158`); a plain Marlin has no such place, so the agent keeps it in the device's folder (`job_id`, `crates/agent/src/job.rs`).

## Every addition

- (line 870) | `MODEL` | sub-key | `firmware_info` | 4 | not GRBL's (gnea/grbl wiki: `$I` has `[VER:]` and `[OPT:]` only) but the Ortur's, measured (#165); SDK `get_info` (`__init__.py`), Buddy `INFO` (`render.cpp`), PrusaLink (`printer_polling.py`): no model name of a non-Prusa |
