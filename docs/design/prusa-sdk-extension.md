# Prusa Connect SDK: a proposed extension for devices that are not Prusa printers

**Status: proposal.** Nothing on this page is in Prusa-Connect-SDK-Printer, PrusaLink or Prusa Connect.
It is an addition on top of the SDK's protocol. That protocol is described in
[wire.md](https://github.com/CuriousTimo/Maker-Connect/blob/main/docs/design/wire.md), which follows the
SDK at `c0d7d233` to the letter. Source references below are to that commit unless they name another
project.

**Summary.** Maker Connect runs devices that are not Prusa printers (label printers, a GRBL laser, USB
cameras, a door controller, a USB scale, a plain Marlin printer) over the Prusa Connect printer protocol,
unchanged. This page lists every addition that needs: a string device type, a few telemetry keys, `INFO`
kwargs, commands, one event field and a camera stream address. Each addition is new, ignored by a peer
that does not know it, and checked against the SDK, PrusaLink, Buddy and Connect so that it does not
duplicate anything they have ([Every addition](#every-addition)).

**Sources.** A path in backticks is in one of these, at the commit given:

| Source | Where | Commit |
|---|---|---|
| the SDK | github.com/prusa3d/Prusa-Connect-SDK-Printer | `c0d7d233` |
| PrusaLink | github.com/prusa3d/Prusa-Link | `171148ce` |
| Buddy (`src/connect/`) | github.com/prusa3d/Prusa-Firmware-Buddy, v9.1.0 | `d63d016c5` |
| Prusa Connect Local (`internal/`, `adapters/`) | github.com/prusa3d/prusa-connect | `2e8c62b` |
| labelle | github.com/labelle-org/labelle | `5e8f1e5` |
| DYMO's CUPS driver (`src/`, `ppd/`) | dymo-cups-drivers 1.4.0, DYMO's tarball (download.dymo.com) | sha256 `c60797e7…` |
| the GRBL wiki | github.com/gnea/grbl.wiki | `86e8ecd` |
| LaserFoundry | github.com/CuriousTimo/laserfoundry, branch `maker-connect-grbl` | `2f3f311` |
| usbscale | github.com/erjiang/usbscale | `9ed1cb55` |
| riden-dongle (`src/`, `include/`) | github.com/morgendagen/riden-dongle | `1ebbc768` |
| OctoPrint (`comm.py`, `standard.py`) | github.com/OctoPrint/OctoPrint, 1.11.8 | `42be7409d` |
| Marlin (`M115.cpp`, `cardreader.cpp`, `Configuration_adv.h`) | github.com/MarlinFirmware/Marlin | `0978729` |
| Prusa's ESP32-CAM firmware | github.com/prusa3d/Prusa-Firmware-ESP32-Cam, v1.1.3 | |
| Maker Connect (`crates/`, `firmware/`) | github.com/CuriousTimo/Maker-Connect | `main` |

## Why

Makerspaces run more than 3D printers: laser cutters, label printers, cameras on the bench. The Prusa
Connect printer protocol already does most of what such a device needs:
- registration and pairing;
- one WebSocket per device;
- telemetry, events and commands with their `ACCEPTED`/`FINISHED`/`REJECTED` flow;
- file transfer, and cameras with snapshots.

What it lacks is small:
- a way to say what a device is, when it is not a Prusa model;
- a few telemetry keys;
- a few commands;
- live video.

This page proposes exactly those additions, for seven kinds of device:
- a tape label printer (DYMO LabelManager PnP);
- label printers on DYMO's CUPS driver (LabelWriter 3xx and 4xx);
- a laser cutter running GRBL;
- a USB camera with live view;
- a door controller with electric locks (part 7);
- a DYMO M-series USB scale (part 8);
- a Marlin printer that is not a Prusa (part 9).

And one for the program that hosts such devices (part 6): which devices belong to one agent, and
whether that agent and the server know the same additions.

## The parts

A part is written only
for what the SDK and PrusaLink do not have already: the bed mesh (`mbl` in `INFO`, the event
`MESH_BED_DATA`) and pictures per layer (the camera's layer triggers) are the SDK's, not parts here.

| Part | For | State |
|---|---|---|
| 1 | what a device is (a string `printer_type`) | written |
| 2 | the DYMO LabelManager PnP | written |
| 3 | label printers on DYMO's CUPS driver (the 450 and the 320) | written |
| 4 | a laser cutter on GRBL | written |
| 5 | a USB camera with live view | written |
| 6a | who the agent is, and what each side knows | written |
| 6b | updating the agent: the SDK's own `UPGRADE`, Connect's `path`; no addition | written |
| 7 | a door controller: its type, `locks` and `OPEN_LOCK` | written |
| 8 | a DYMO M-series scale: its type and three telemetry keys | written |
| 9 | a Marlin printer: its type only; the rest is PrusaLink's use of the SDK | written |
| 10 | an input device (a Stream Deck on the agent) | planned |
| 11 | a Riden RD6006 bench power supply: its type, nine telemetry keys and three `SET_VALUE` kwargs | proposal, for the owner |
| 13 | a cutting plotter (Silhouette): its type only; part 4's `machine_state` and `firmware_info` reused | proposal, for the owner |
| 14 | an SCPI instrument: its type and its `*IDN?` answer in `INFO` | proposal, for the owner |
| 15 | an OpenEPaperLink radio: its type only; part 4's `machine_state` reused | built, step 1 of #316 |
| 16 | a ZOYI ZT702S/703S/706S on OpenOSC: its type; part 14's `idn`; two `INFO` keys | approved, step 2 being built |
| 9 | + the print's place in its file, in bytes (`printing_file_byte`, for the G-code viewer #112) | approved, owner 2026-12-12 |

## Rules for every addition

- **Searched first, and listed.** Before an addition is written, the SDK, PrusaLink, Buddy's Connect client
  and Connect's printer side are searched for the same meaning. Every addition is a row
  of [Every addition](#every-addition), with what was searched; `scripts/sdk-extension-check.py` fails
  on a name a reference has and on an addition missing from that table.
- **Additive only.** No existing field, header, frame or command changes its meaning. An addition is a
  new value where the protocol has an open value, a new telemetry key, a new kwarg, a new command or a
  new endpoint.
- **The protocol's own words first.** Where the SDK or Connect already has a key or a command with the
  same meaning, it is used as it is (for example `axis_x`, `START_PRINT`, `/c/snapshot`). An addition is
  made only where nothing existing means the same.
- **The SDK's naming.** Commands are upper-case with underscores, like `LOAD_FILAMENT`
  (`const.py` `Command`). Telemetry keys and kwargs are lower-case snake_case, like `temp_bed`
  (prusa-connect `inbound.go:148`).
- **Ignored by a peer that does not know it.** The SDK reads only the kwargs it names
  (`__init__.py:436-483`). Connect maps only the telemetry keys it knows and drops the rest
  (prusa-connect `internal/connector/xbuddy/inbound.go:146-159`, `:273-299`). A command the SDK does
  not know is answered `REJECTED` "Unknown command" by the SDK itself (`command.py:181-183`); a known one
  with no handler, `REJECTED` "Not Implemented" (`:184-186`). A Prusa printer never sends an addition, so
  it is unaffected.

## Part 1: device types

- **Purpose:** to say what a device is, so the server picks its capabilities.
- **Shape:** a string `vendor-or-firmware.model`, lower case, in the registration body's
  `printer_type` (`__init__.py:733-738`) and in the `User-Agent-Printer` header of every request and of
  the upgrade (`:281`).
- **The SDK change it needs:** one, in `get_info`. A string in `Printer.type` already counts as set
  (`is_initialised` asks only that it is not `None`, `__init__.py:264-271`) and is sent as is by `str()`
  in the registration and the header (`:281`, `:736`). But `get_info` reads `self.__type.value`
  (`:397-398`), so `SEND_INFO` would end `FAILED` "Command error" (`command.py:192-198`). The extension has
  `get_info` send `type`, `version` and `subversion` as `null` for a string type, the values it sends
  when no type is set (`__init__.py:399-400`).

  | Type | Device |
  |---|---|
  | `dymo.labelmanager-pnp` | DYMO LabelManager PnP tape printer |
  | `dymo.labelwriter-300` | DYMO LabelWriter 300 |
  | `dymo.labelwriter-310` | DYMO LabelWriter 310 |
  | `dymo.labelwriter-315` | DYMO LabelWriter 315 |
  | `dymo.labelwriter-320` | DYMO LabelWriter 320 |
  | `dymo.labelwriter-330` | DYMO LabelWriter 330 |
  | `dymo.labelwriter-330-turbo` | DYMO LabelWriter 330 Turbo |
  | `dymo.labelwriter-400` | DYMO LabelWriter 400 |
  | `dymo.labelwriter-400-turbo` | DYMO LabelWriter 400 Turbo |
  | `dymo.labelwriter-450` | DYMO LabelWriter 450 |
  | `dymo.labelwriter-450-turbo` | DYMO LabelWriter 450 Turbo |
  | `dymo.labelwriter-450-duo-label` | DYMO LabelWriter 450 DUO Label |
  | `dymo.labelwriter-4xl` | DYMO LabelWriter 4XL |
  | `dymo.labelwriter-duo-label` | DYMO LabelWriter DUO Label |
  | `grbl.laser` | a laser cutter running GRBL. GRBL is the firmware; the vendor differs per machine |
| `marlin.fdm` | an FDM printer running Marlin that is not a Prusa (part 9) |
| `dymo.m-scale` | a DYMO M-series USB scale (M1, M2, M5, M10, M25): one type, as one port reads them all (part 8) |
| `riden.rd6006` | a Riden RD6006 or RD6006W bench power supply, over USB or its Wi-Fi dongle (part 11) |
| `maker-connect.cameras` | the device that carries an agent's USB cameras; not a machine (part 5) |
| `silhouette.cutter` | a Silhouette or Craft Robo cutting plotter on USB, any model of inkscape-silhouette's table (part 13) |
| `scpi.instrument` | a test instrument that speaks SCPI, on the LAN or a serial port, any make (part 14) |
| `oepl.radio` | an OpenEPaperLink radio (an ESP32-C6) on the agent's serial port (part 15) |
| `openosc.meter` | a ZOYI ZT702S, ZT703S or ZT706S running OpenOSC, on the agent's USB (part 16) |
| `brother.ql-580n` | a Brother QL-580N label printer, on USB or the LAN, through the brother_ql port (#307); its label as part 3's `page_size`, a brother_ql label identifier (`62`, `29x90`) |
| `brother.ql-1060n` | a Brother QL-1060N, as the QL-580N |

- **Why the protocol cannot carry it:** `printer_type` is `PrinterType`, an enum of Prusa models written
  as `a.b.c` numbers (`const.py:47-60`). A number for another device could collide with a model Prusa
  numbers later.
- **Compatibility:** Prusa printers send only `a.b.c` values. A Connect reads the model from the header
  (`xbuddy.go:816-829`). The string is not an `a.b.c` value, so it cannot be read as a Prusa model.

A LabelWriter's type is its model's, one per PPD of DYMO's driver that has a hub profile (#220); the agent
picks it from the printer's IEEE 1284 device ID (CUPS `backendGetMakeModel`, `backend/ieee1284.c:339`).

**Where the type comes from** (ours): the person picks the device's profile on the
agent's own page, where they also turn on its module (DYMO, laser, …) and see its registration code. The
agent keeps it as `[printer] type` in the device's settings file, where PrusaLink keeps its type
(Prusa-Link `prusa/link/config.py:280-289`). PrusaLink itself reads its type from the printer and writes it
there (`prusa/link/web/lib/wizard.py:188-191`); picking it on the page is ours.

A camera needs no type of its own: it registers through the camera protocol, under the device
`maker-connect.cameras` (part 5).

## Part 2: a tape label printer (`dymo.labelmanager-pnp`)

### States

The protocol's own: `IDLE` and `PRINTING` (`const.py:24-34`). A label that fails is a
`STATE_CHANGED` event with state `ERROR` and the reason in `reason` (`models.py:148-163`), then `IDLE`.
Pause and resume are answered `REJECTED` "Not Implemented" by the SDK itself, because the device has no
handler for them (`command.py:184-186`). `DIALOG_ACTION` is the SDK's own handler (`__init__.py:156`,
`:519-524`); the device raises no dialogs.

### Telemetry keys

Added to the telemetry object (`models.py:171-195`), and left out when unknown:

| Key | Type | Value |
|---|---|---|
| `media_loaded` | boolean | a tape cassette is in (bit `0x40` of status byte 0) |
| `battery_percent` | integer 0-100 | status byte 3, when at most 100 |
| `raw_status` | string | the first 8 status bytes in hex |

These are **not** the reference driver's: labelle `5e8f1e5` does not interpret these bytes
(`dymo_labeler.py:234`). They are what was seen on a PnP, an exception to the reference
(`crates/engine/src/ports/labelle/port.rs:91-103`). Connect's telemetry has no key for a cassette, a
battery or raw status bytes (`inbound.go:146-159`).

### Printing a label: `tape_size_mm`

A label is Connect's own "download and print". The server sends `START_CONNECT_DOWNLOAD` with `path`,
`hash`, `team_id` and `printing: true` (`__init__.py:457-483`). The file is a PNG fetched from
`/p/teams/{team_id}/files/{hash}/raw` with the device's headers (`:468`; `download.py:399-413`).

The file lands in a storage the device attaches with the SDK's own `Printer.attach`: a folder, as a
`LOCAL` storage (`__init__.py:888-904`). `attach` needs Linux, for inotify (`:899`). `path` must point
into the storage; otherwise `to_os_path` raises (`download.py:302`, `:314-334`) and the command ends
`FAILED` "Command error" (`command.py:192-198`). The storage's name and folder are ours.

The addition is one kwarg, `tape_size_mm`: an integer, one of `19`, `12`, `9` or `6`, default `12`.
That is labelle's own name, values and default (labelle `5e8f1e5` `lib/devices/dymo_labeler.py:243-257`). A Connect
print takes its settings from the G-code file. A PNG has none, and no Connect command carries a tape
width. The SDK's handler reads only `path`, `hash`, `team_id`, `printing` and `selecting`
(`__init__.py:467-477`), so it ignores the kwarg.

## Part 3: label printers on DYMO's CUPS driver (`dymo.labelwriter-<model>`)

The reference is DYMO's own CUPS driver 1.4.0 (`reference/dymo-cups-drivers-1.4.0`, filter `raster2dymolw`),
used for the 450, the 320 and the 400; other 3xx and 4xx models have PPDs whose options differ, checked when each is ported. The `Open/Default` lines of `ppd/lw450.ppd`, `ppd/lw320.ppd` and `ppd/lw400.ppd` are
identical. It is a stack apart from the tape printer
of part 2. Driver paths below are under its `src/` unless a PPD.

### States

| Driver | Protocol `state` |
|---|---|
| no job | `IDLE` |
| a job runs | `PRINTING` |
| `jsPaperOut` | `ATTENTION`: a person must load labels |
| `jsError` | `ERROR` |

The driver's job states are `common/PrinterDriver.h:54-66`. The 450's code sets only `jsOK`, `jsPaperOut` and
`jsError` (`lw/LabelWriterLanguageMonitor.cpp:261-271`). `IDLE` and `PRINTING` are this proposal's, as the
driver has no idle state of its own.

### The reason: the SDK's own

No addition. The `STATE_CHANGED` event that enters `ATTENTION` or `ERROR` carries, in its `reason`
(SDK `models.py:107-160`), the PPD's own text for the driver's CUPS `STATE:` keyword (`ppd/lw450.ppd:47-55`;
the keywords `common/CupsPrintEnvironment.cpp:160-190`), as PrusaLink sends a readable reason with its own
`ERROR` and `ATTENTION` (Prusa-Link `prusa/link/printer_adapter/state_manager.py:241`, `:383-387`). The
text is chosen over the bare keyword (wire.md "The second device").

### Printing a label: `page_size`

As on the tape printer, a label is Connect's own `START_CONNECT_DOWNLOAD` with `printing: true`, the file a
PNG. The addition is one kwarg, `page_size`: one of the PPD's own `PageSize` choices, for example
`w167h288`; without it the PPD's `DefaultPageSize` (`ppd/lw450.ppd:147-149`). Which page size a roll takes
is the server's data (DYMO Connect's roll catalogue), not part of the protocol.

### Stopping a label

`STOP_PRINT`, as the protocol has it, cancels the running job, as a CUPS cancel does: the driver sees
`jsDeleted` (`lw/LabelWriterLanguageMonitor.cpp:247`). CUPS's own side of the cancel is not checked.

## Part 4: a GRBL laser cutter (`grbl.laser`)

The reference for what the laser is sent is the gnea/grbl wiki, `Grbl-v1.1-Commands`,
`Grbl-v1.1-Interface`, `Grbl-v1.1-Jogging` and `Grbl-v1.1-Laser-Mode` (github.com/gnea/grbl.wiki,
`86e8ecd`), to the letter. Where the Ortur (grblHAL, OLF 190) differs from the wiki,
what was measured on it counts. LaserFoundry (fork `maker-connect-grbl` `2f3f311`) is
the library that sends it. Where the wiki is silent, LaserFoundry's own choice stays. A laser offers no raw G-code: nothing but a start can switch the beam on.

### States

The SDK requires one of its own states in every telemetry message and state event (`models.py:177-191`,
`const.py:24-34`). The laser sends the protocol state mapped from GRBL's state as below, and GRBL's
state itself, unchanged, in the new key `machine_state`.

| GRBL state | Protocol `state` |
|---|---|
| `Idle` | `IDLE` |
| `Run` while a job runs | `PRINTING` |
| `Run` otherwise (a frame, a go-to-origin) | `BUSY` |
| `Jog`, `Home`, `Check` | `BUSY` |
| `Hold` | `PAUSED` |
| `Door` | `ATTENTION`: a person must close the door |
| `Alarm` | `ERROR` |
| `Sleep` | `ATTENTION`: a person must wake it |
| `Unknown` (no status report yet) | `BUSY` |

The mapping is this proposal's. These rows follow the mapping the laser port already uses
(`crates/grbl/src/lib.rs:669-674`): `Idle`; `Jog`, `Home`, `Check` as `BUSY`; `Hold` as `PAUSED`;
`Alarm` as `ERROR`. These differ from it:
- `Run` is split, so that a running job is `PRINTING`; the port has `BUSY` for every `Run`.
- `Door` and `Sleep` are `ATTENTION`, because a person must act. The port has
  `PAUSED` for `Door` and `IDLE` for `Sleep`.
- `Unknown` is `BUSY`, so that nothing is sent to a machine whose state is not yet known. The port has `IDLE`.

### Telemetry keys

The protocol's own keys, with their Connect meaning (`inbound.go:146-159`):

| Key | Value |
|---|---|
| `axis_x`, `axis_y` | the machine position in mm (GRBL's `MPos`) |
| `progress` | the job's progress in percent |
| `job_id` | the job, as for a print (`inbound.go:155`) |

New key:

| Key | Type | Value |
|---|---|---|
| `machine_state` | string | GRBL's state as it reports it: `Idle`, `Run`, `Hold`, `Jog`, `Alarm`, `Door`, `Check`, `Home`, `Sleep`, or `Unknown` |

### The machine's settings: in `INFO`

What a machine is, rather than what it does now, is in `INFO`: the SDK sends the MMU's `slots` and the
`sheet_settings` there (`__init__.py:393-429`), Buddy 9.1.0 its `nozzle_diameter`
per tool, in `tools` (`src/connect/render.cpp:477`). Four new `INFO` kwargs, as the device read them from GRBL after
connecting:

| Kwarg | Type | Value |
|---|---|---|
| `max_power` | number | `$30`, the spindle/laser maximum |
| `laser_mode` | boolean | `$32` |
| `travel_x`, `travel_y`, `travel_z` | number, mm | `$130`, `$131`, `$132` |

To read them again, the server sends the SDK's own `SEND_INFO` (`const.py:124`); the device reads the
settings from GRBL and answers with `INFO`.

### What the laser is: `$I`, in `INFO`

GRBL says what it is in its answer to `$I`, "View build info" (gnea/grbl wiki, `Grbl-v1.1-Commands`):
`[VER:]` "contains build version info and build date", and "a string may appear after the second `:`
colon", which "a user via a `$I=line` command or OEM can place there"; `[OPT:]` follows
(`Grbl-v1.1-Interface`, "[VER:] and [OPT:]"). The device sends `$I` once after connecting, with `$$`.
That is ours: LaserFoundry's app asks it too since the fork's `maker-connect-grbl`, for the RX buffer.
The Ortur LM2 Pro S2 (grblHAL, OLF 190) answers lines the wiki does not have, measured on it:
`[MODEL: Ortur Laser Master 2 Pro S2]`, `[OLF: 190]`, `[OLH: OLM_ESP_PRO_V1.2]`, `[DATE:…]`.
As part 9 does with `M115`:

| Kwarg | Type | Value |
|---|---|---|
| `firmware` | string | the SDK's own, "Printer firmware version" (`__init__.py:88`): `[VER:]`'s build version and date, as GRBL sends them, before the second `:`, e.g. `1.1f(ESP32).20210403` |
| `firmware_info` | object | every `[KEY:value]` line of the `$I` answer up to its `ok`, the key as sent, the value as sent after the first `:` with the spaces around it left off, e.g. `{"VER": "1.1f(ESP32).20210403:", "OPT": "VNMZHSL,35,7680,3", "MODEL": "Ortur Laser Master 2 Pro S2", "OLF": "190", …}` |

Both are left out until the laser answered. When it answers after the first `INFO`, the agent sends
`INFO` again (as part 9). A controller that answers `$I` with an `error:` has neither.

The server picks the laser's profile by `firmware_info`'s `MODEL` when exactly one profile's brand and
model, the part in brackets left off, are that name, case aside (ours, as `MACHINE_TYPE` in part 9):
`Ortur Laser Master 2 Pro S2` is `ortur/lm2-pro-s2`. No `MODEL`, or a name no profile or several
profiles have: the space picks the profile by hand, as now. The machine page shows `firmware` and the
`MODEL`.

### Commands the protocol already has

| Command | On a laser | Kwargs | What GRBL is sent |
|---|---|---|---|
| `START_CONNECT_DOWNLOAD` | loads a job file onto the device; with `printing: false` only. A download never starts the laser | the SDK's (`__init__.py:457-483`) | nothing |
| `START_PRINT` | starts the loaded job | `path`, as PrusaLink reads it (Prusa-Link `prusa/link/printer_adapter/prusa_link.py:563-570`), and the new kwarg `from_line`: an integer ≥ 1, to start from a line of the file | the file's lines, by character counting (`Grbl-v1.1-Interface`, "Streaming Protocol: Character-Counting") against the RX buffer that `$I` reports (`[OPT:…,rx]`, "[VER:] and [OPT:]") |
| `PAUSE_PRINT` | feed hold | none | `!` ("Places Grbl into a suspend or HOLD state", `Grbl-v1.1-Commands`) |
| `RESUME_PRINT` | resumes a feed hold | none | `~` ("Resumes a feed hold", `Grbl-v1.1-Commands`) |
| `STOP_PRINT` | stops the job | none | `0x18` ctrl-x ("Immediately halts and safely resets Grbl", `Grbl-v1.1-Commands`) |

### New commands

These are general machine-motion commands, not laser-only. A CNC router needs the same ones. A jog
itself takes no `M` or `S` words ("All other g-codes, m-codes, and value words are not accepted in the
jog command", `Grbl-v1.1-Commands`, `$J=line`), but it keeps the laser state in force before it ("The
following jog motions will inherit and maintain the previous laser state", `Grbl-v1.1-Laser-Mode`). The
device adds no check of its own before a jog.

| Command | Does | Kwargs | What GRBL is sent |
|---|---|---|---|
| `HOME` | runs the machine's homing cycle | none | `$H` ("This command is the only way to perform the homing cycle in Grbl", `Grbl-v1.1-Commands`) |
| `UNLOCK` | clears an alarm lock | none | `$X` ("'$X' kill alarm lock will override the locks", `Grbl-v1.1-Commands`) |
| `JOG` | moves relative to the current position | `x`, `y`: mm; `feed`: mm/min | `$J=G91 G21 X<x> Y<y> F<feed>`, as LaserFoundry's `Link::jog` writes it: an axis left out when it is 0 (the wiki asks "One or more axis words with target value" and does not say whether a 0 is left out). "Jog executes based on current G20/G21 and G90/G91 g-code parser state. If one of the following optional words is passed, that state is overridden for one command only."; "F - Feed rate value … Each jog requires this value" (`Grbl-v1.1-Commands`, `$J=line`) |
| `SET_ORIGIN` | makes the current position the job's origin | none | `G92 X0 Y0`, as LaserFoundry's `Link::set_zero` sends it (see below) |
| `GO_TO_ORIGIN` | moves to the job's origin | none | `G90 G0 X0 Y0`, as LaserFoundry's `Link::go_to_zero` sends it (see below) |
| `FRAME` | traces the loaded job's bounds | `feed`: mm/min; `power`: percent 0-100, default 0 (beam off) | one `$J=G90 G21 X<x> Y<y> F<feed>` per corner of the job's bounds, in work coordinates, back to the first corner. With `power` above 0, first `G1 M3 S<s>` (`S` the percent of `$30`) and after the last corner `M5` (see below) |

Where the wiki says nothing, the choice is ours, and marked so:
- **`SET_ORIGIN` and `GO_TO_ORIGIN` as LaserFoundry does them.** The wiki has no command for either.
  `G92` stands in the wiki as: a reset "clears `G92`'s by G-code standard, which some users still
  incorrectly use to set their part zero" (`Grbl-v1.1-Interface`). LaserFoundry's way is taken: the origin is set
  per job, not kept in EEPROM.
- **`FRAME` as jogs.** The wiki defines no frame. A jog
  moves without changing the parser state ("Jogging does not alter the g-code parser state",
  `Grbl-v1.1-Jogging`), "All jogging motion(s) may be cancelled at anytime" (`Grbl-v1.1-Jogging`), and
  takes no `M` word ("All other g-codes, m-codes, and value words are not accepted in the jog
  command", `Grbl-v1.1-Commands`). The feed is the server's.
- **`FRAME`'s `power`: a dot to see where the job lands.** `Grbl-v1.1-Laser-Mode`: "To have the
  laser powered during a jog motion, first enable a valid motion mode and spindle state. The following
  jog motions will inherit and maintain the previous laser state. … This ability is primarily to allow
  turning on the laser on a _very low_ power to use the laser dot to jog and visibly locate the start
  position of a job." So `G1 M3 S<s>` before the corners and `M5` after them. With `power` 0 none of
  this is sent and the head moves with the beam off.
- **The bounds of `JOG` and of every `feed`** (which steps, which speeds) are the server's UI limits, not
  part of the protocol: the server offers only its own steps and speeds, and the device sends what it is
  given. If GRBL refuses a line ("If soft-limits are enabled, any jog command that exceeds a
  soft-limit will simply return an error", `Grbl-v1.1-Commands`), its `error:` is the `REJECTED` reason (ours: the
  protocol's mapping; the wiki has only the `error:`).

Every command is answered with the protocol's own flow: `ACCEPTED`, then `FINISHED` or `REJECTED` with
a `reason`. GRBL's settings (`$$`) are read by `SEND_INFO` (above), not a command of their own.

### Who may start the beam

`START_PRINT`, and `FRAME` with `power` above 0, switch the beam on. Whether a person is present is not something the protocol can
carry: the SDK has no idea of who sent a command. The server decides it before sending. In our server,
only a person's own session may send these, after framing the job (for `START_PRINT`) and confirming eye
protection.

## Part 5: a USB camera

### Snapshots: the SDK's camera protocol, unchanged

The camera side is the SDK's. Prusa's server side of these two endpoints is not in reference/prusa-connect,
so what the server answers is **ours**, built to what the SDK reads: a `200` with a `Token` header on
registration (`__init__.py:855-859`).

- **Register:** `POST /p/camera` with `config`, `options`, `capabilities` and `fingerprint`
  (`models.py:198-225`). The answer's `Token` header is the camera's token (`__init__.py:855-859`).
- **Both are HTTP**, not the WebSocket: "Register (/p/register) and CameraRegister (/p/camera) remain
  HTTP" (`__init__.py:783`); the camera's registration is sent with the printer's own headers
  (`:822-826`).
- **Snapshots:** `PUT /c/snapshot` from the camera controller's own loop (`camera_controller.py:166-186`),
  a JPEG body with the headers `Timestamp`, `Fingerprint`, `Token` and `Content-Type: image/jpg`, and the
  query parameter `printer_uuid` when the camera belongs to a printer (`camera.py:31`, `:54-77`).
- **A refused snapshot:** on `401` or `403` the SDK drops the camera's token, so the camera registers again
  (`camera_controller.py:176-179`).
- **When:** the trigger schemes every 10, 30 or 60 seconds, on a layer change, on every fifth layer
  change, or manual (`const.py:246-253`).
- **Settings:** resolution, rotation, exposure and focus, as capabilities (`const.py:237-242`).

### The device that carries an agent's cameras (`maker-connect.cameras`)

In the SDK a camera hangs under a printer: its registration is sent with the printer's own headers,
including its token (`__init__.py:822-826`). The cameras of an agent therefore get a device of their own,
the type `maker-connect.cameras` (Part 1's form). It is a device of the agent like the others (Part 6): its own registration code,
token and WebSocket, and its module is turned on or off on the agent's page. It holds the SDK's
`CameraController` and `CameraConfigurator`, and it registers every camera that the configurator's
auto-detect finds.

- **What it reports:** `IDLE` while its module is on. That state is ours: it prints nothing. It has no
  telemetry keys and no commands of its own.
- **In the server:** it is not a machine. Its cameras show up in Space → Cameras, and the link chosen there
  decides what a camera is for:
  - **on a printer:** timelapses and everything else of the SDK's trigger schemes, including the layer
    triggers.
  - **a general camera:** live view only, somewhere in a room.
- **To look at:** how a camera on a printer gets that printer's layer changes. In the SDK the printer
  calls `layer_trigger` on its own controller (`camera_controller.py`). Here the printer is another
  device, of this agent or of another one.

### Live view: the server reads the camera's stream, as Prusa Connect Local does

The SDK has snapshots only, and no command that reaches a camera (`const.py` `Command`). Prusa Connect
Local (`reference/prusa-connect` `2e8c62b`) has live view for a camera that pushes its stills, its generic
camera (`adapters/camera/generic/generic.go:34-37`): "The still images are the frames the device sends to
PUT /api/v1/cameras/{camera}/snapshot, or, when snapshot_url is set, the image this server fetches from it.
The stream is optional: an rtsp:// address is read as H.264 and served to a browser through the WebRTC
relay, and an http:// address is relayed as MJPEG. It is read only while somebody watches." Live view
follows it.

**The stream.** The agent serves each camera's MJPEG stream (no page of its own: a camera is set up in the server,
as a network camera), as Prusa's
ESP32-CAM firmware serves `/stream.mjpg` (Prusa-Firmware-ESP32-Cam v1.1.3 `WebServer.cpp:1175`), and in its format
(`WebStream.cpp:15-18`): `Content-Type: multipart/x-mixed-replace;boundary=` and the boundary, then per
frame `\r\n--` boundary `\r\n`, `Content-Type`, `Content-Length`, an empty line and the JPEG. Prusa
Connect Local's MJPEG driver "fits the Prusa ESP32-CAM firmware" (`adapters/camera/mjpeg/mjpeg.go:5`).
The path per camera is ours: the agent has several cameras where the ESP32-CAM has one. One capture per
camera feeds the stream and the snapshots: a USB camera can be opened once.

**The address: `stream_url` in the registration.** The agent puts the stream's address in the `config` of
`POST /p/camera`, beside the SDK's own `name`, `camera_id`, `token` and settings (`models.py:207-212`,
`camera.py:522-531`). The name is Prusa Connect Local's option for the same thing (`generic.go`, option
`stream_url`). A camera without it has snapshots only. So a camera the agent finds (the SDK's auto-detect,
`camera_configurator.py`) shows up in the server's Space → Cameras with no address typed in; there it is named
and linked to a machine or a room, as a network camera.

**Reading it.** The server opens the stream when the first viewer opens the camera and closes it after the
last one, and hands it to the same player as a network camera. The server dials the agent here: the one
exception to "the device dials the server". In between, snapshots go on as
before.

**Not through the agent's own WireGuard.** The agent's WireGuard (onetun, `crates/wireguard`) forwards
connections outwards only; its remote forwards are unused (`config.rs:17-18`). Behind it a camera has
snapshots only. Live view works on the server's LAN and through the system's own WireGuard.

**Compatibility:** Prusa's Connect ignores a key of `config` it does not know: not checked (its server
side of `/p/camera` is not in `reference/prusa-connect`).

## Part 6: the agent and the server

One agent hosts several devices, each a printer of its own on the protocol: its own registration,
token and WebSocket (wire.md). The protocol has no idea of a host: nothing says that the LabelWriter
and the PnP run in the same program, and nothing says which of the additions above either side knows.
Part 6a adds both. Part 6b says how an agent is updated, with nothing added.

### 6a. Who the agent is, and what each side knows

**What already says it, unchanged:**
- **The agent's release:** `User-Agent-Version` on every request and the upgrade
  (`__init__.py:282`), and `firmware` in `INFO` (`:409`). Shown, never compared: a release name says
  nothing of what a build can do.
- **The computer:** `network_info` in `INFO` (`:411`), as PrusaLink fills it (`hostname`, `lan_ipv4`,
  …; Prusa-Link `prusa/link/printer_adapter/printer_polling.py:110-112`, `:501-506`).

**Three new `INFO` kwargs** (in the answer to `SEND_INFO`, which the server sends 100 ms after every
attach, wire.md "The WebSocket"):

| Kwarg | Type | Meaning |
|---|---|---|
| `agent_id` | string, 32 lower-case hex digits | the agent that hosts this device: made once at random by the agent and kept in its folder (`agent.ini`, `[agent] id`), the same for all its devices, never changed by a re-registration |
| `extensions` | array of strings | the additions of this page that this device uses, by the names below |
| `computer` | object | the agent's computer, for the hub's opt-in usage statistics (#318): `os`, `platform`, `bits`, `cores`, `ram` (bytes), `system` (the distribution: `Linux 13 Debian GNU/Linux`) and `board` (`Raspberry Pi 2 Model B Rev 1.1`, `Xunlong Orange Pi PC`); a key it cannot tell is left out |

Not the hostname and not the fingerprint: two agents can share a hostname, a hostname changes, and
the SDK's fingerprint is per printer (`__init__.py:415`).

**One new command, server to device:**

| Command | Does | Kwargs |
|---|---|---|
| `SET_SERVER_INFO` | tells the device what the server is and knows; the device answers `FINISHED` | `release`: the server's release, shown only: its version and the build stamp its binary carries, `v0.3.0 · build 1a2b3c4` (owner 2026-12-06); `extensions`: array, the names the server knows; `wants`: array, the names the server needs from a device of this type: exactly the names the server's code uses for that type (owner 2026-12-06) |

The server sends it after an `INFO` whose `extensions` hold `server.info`, and only then: a Prusa printer
never sends `extensions`, so it never gets the command, and a device without `server.info` (the door
controller, Part 7) does not get it either, as it would answer it `REJECTED` "Unknown command". The server sends it once per `INFO`, so after every attach (and so after a registration); no retry of its own. A device keeps the last one until its socket drops.

**The names.** One per addition, in the order of this page. A change that a peer of the old meaning
cannot read gets a new name with `@` and a number (`label.page_size@2`); the old name then stays as it
was, so a side may know both.

| Name | The addition |
|---|---|
| `type.string` | Part 1: a string `printer_type`, and `get_info`'s `null` type |
| `pnp.telemetry` | Part 2: its states and telemetry keys |
| `label.tape_size_mm` | Part 2: `tape_size_mm` on a download |
| `cups.states` | Part 3: its states, the PPD's text as the event's `reason` |
| `label.page_size` | Part 3: `page_size` on a download |
| `label.stop` | Part 3: stopping a label |
| `grbl.telemetry` | Part 4: its states, `machine_state` and the settings in `INFO` |
| `grbl.commands` | Part 4: the new commands |
| `camera.stream` | Part 5: `stream_url` in a camera's registration |
| `agent.id` | Part 6a: `agent_id` |
| `server.info` | Part 6a: `extensions` and `SET_SERVER_INFO` |
| `door.lock` | Part 7: `lock_count`, `locks` and `OPEN_LOCK` |
| `scale.telemetry` | Part 8: its three telemetry keys |
| `marlin.fdm` | Part 9: the type, and the states of OctoPrint's serial layer |
| `gcode.output` | Part 9: `gcode_output` on a `GCODE` command's `FINISHED` |
| `riden.telemetry` | Part 11: its states and telemetry keys |
| `riden.set_value` | Part 11: its `SET_VALUE` kwargs |
| `megacell.telemetry` | Part 12: its slots in telemetry |
| `megacell.slot_action` | Part 12: `SLOT_ACTION` with `slots` and `action` |
| `silhouette.cutter` | Part 13: the type, with part 4's `machine_state` and `firmware_info` |
| `scpi.idn` | Part 14: the type, and `idn` in `INFO` |
| `oepl.tag_mac` | Part 15: `tag_mac` on a download |
| `openosc.info` | Part 16: the type, and `scpi_capabilities` and `instrument_mode` in `INFO` (beside `scpi.idn` for `idn`) |
| `openosc.telemetry` | Part 16: `dmm_result`, `dmm_statistics`, `dmm_ranges`, `dmm_temperature_unit` and `generator` in telemetry |
| `openosc.set_value` | Part 16: its `SET_VALUE` kwargs |
| `openosc.stream` | Part 16: `stream_url` in `INFO`, read by the server while somebody watches the scope |

**Whether they fit** (the same rule on both sides; shown, nothing refused):
- a name in the device's `extensions` that is not in the server's: **the agent is newer than the
  server** for that addition, "the server does not know `label.page_size@2`";
- a name in the server's `wants` that is not in the device's `extensions`: **the agent is older**
  for it, "the agent does not have `cups.states`";
- neither: they fit, whatever their releases are. A newer agent that adds nothing this device uses
  fits an older server.

Each side shows it where its people look (ours, UI only): the server on the device's page, the agent
on that device's card and its About page. The issue's short line on top, "agent too new for this hub"
or "agent too old", and the lines above under it, one per name (owner 2026-12-06, #50). The device keeps working; what it does with an addition the other side lacks
is that addition's own compatibility rule above (an unknown kwarg ignored, an unknown command
`REJECTED`).

**Compatibility:**
- An agent without 6a sends no `extensions` (or none with `server.info`): the server sends no `SET_SERVER_INFO` and shows "the agent
  does not say what it knows" beside its release.
- A server without 6a ignores both kwargs and never sends the command: the agent shows "the server does
  not say what it knows" and nothing more.
- Connect ignores the two kwargs: it reads only the `INFO` fields it names, `storages` and `firmware`
  (prusa-connect `internal/connector/xbuddy/files.go:388-393`, unmarshalled at `:406`; Go's
  `json.Unmarshal` drops unknown keys).
- An SDK without the command answers it `REJECTED` "Unknown command" (`command.py:181-183`).

### 6b. Updating the agent: the SDK's own `UPGRADE`

No addition: every piece below is the SDK's, PrusaLink's or Connect's.

**The command.** `UPGRADE` (`const.py:141`), sent to any one of the agent's devices; it updates the
agent, and so all its devices. The SDK has no handler of its own for it; PrusaLink sets one
(Prusa-Link `prusa/link/printer_adapter/prusa_link.py:207`, `:600-605`).

| `UPGRADE` | Whose form | What the agent does |
|---|---|---|
| no kwargs | PrusaLink's (`command_handlers.py:589-608`): it installs the newest release from its own source and restarts | takes the newest signed release from its own release host, as the server's own update does (`crates/update`) |
| `path` | Connect's (`internal/connector/xbuddy/verbs.go:265-280`): the image is a file already on the device's storage, named by its path; Connect never carries the image in the command | takes the release in that folder |

**The release onto the agent, with `path`.** The server first puts the release on the agent with the
SDK's own `START_CONNECT_DOWNLOAD`, `printing: false` (part 2: a `LOCAL` storage attached with
`Printer.attach`), one download per file, into a folder named by the release's tag: the build for the
agent's system, `SHA256SUMS` and `SHA256SUMS.sig`. `path` then names the build in that folder. As
Buddy's image, the release is a file like any other until `UPGRADE` names it.

**What the agent takes** (ours, the same rules as the server's own update, `crates/update`): only a build
whose `SHA256SUMS` is signed with the release key over its tag, the folder's name, and whose sum is on
that list; then the trial, and the way back to the build before. A release that fails any of these ends
the command `FAILED`, as PrusaLink's `CommandFailed` does ("No update available" when there is nothing
newer, `command_handlers.py:597-598`): the SDK answers a handler's error `FAILED` "Command error" with the
error itself (`command.py:192-198`). A build that passes restarts the agent, as PrusaLink restarts itself
(`:601`); the new build's `INFO` says its release (`firmware`) and its `extensions` (6a).

**When.** Only while the device it is sent to is `IDLE`, `READY`, `STOPPED` or `FINISHED`: Connect's
guard for `UPGRADE`, START_PRINT's states (`internal/connector/xbuddy/states.go:55-60`). The server holds
it to the other devices of the same agent too (ours: they stop with it).

**Which release** (ours): the server offers only the agent builds it carries itself, those of its own
release, so the agent and the server fit (6a) by construction.

**The server's side** (ours, #58, decided 2026-12-06; nothing on the wire changes):
- Hub and agent share the workspace version, so the hub's own agent release is `agent-v<its version>`,
  kept in its downloads folder as `scripts/build-release.sh` writes `dist/<tag>/`: the builds,
  `SHA256SUMS`, `SHA256SUMS.sig`. The Instance page offers the builds found there.
- Nothing on the wire says the agent's system: the instance admin picks the build. A wrong pick is
  refused by the agent (`FAILED`, "… is not this system's build").
- The files go to the first connected device of the agent that is in a space and has a storage that
  is not read-only (`INFO` `storages`), as `<mountpoint>/<tag>/<file>`, `/labels/agent-v0.2.0/SHA256SUMS` (the SDK's `to_os_path`:
  `_, storage_name, rest = path.split(self.fs.sep, 2)`, `download.py:320`), `team_id` its space,
  `hash` the file's sha256. `/p/teams/{team}/files/{hash}/raw` serves a release file by that hash to
  that device only; nothing is copied into a space.
- One file at a time (ours: build, `SHA256SUMS`, `SHA256SUMS.sig`), the next after the last one's `TRANSFER_FINISHED` (`start_cmd_id`): the SDK
  takes one transfer at a time (`"reason": "Another transfer in progress"`, `download.py:296`). Then
  `UPGRADE`. `REJECTED`/`FAILED` of a command, or `TRANSFER_ABORTED`/`TRANSFER_STOPPED`, ends it; the
  page shows the reason. No timeout and no retry. Success shows as the agent's new release (6a).
- An agent with no device with storage gets nothing; the page says "This agent has no device with
  storage".
- What is under way is kept in memory only: a restart of the hub forgets it. The agent's own page offers what its
release host has, as PrusaLink's page asks its own source (Prusa-Link `prusa/link/web/main.py:669-701`,
`:703-725`): it shows them all, and only the release of the hub's own version (the version in
`SET_SERVER_INFO`'s `release`; hub and agent are built with one) gets an Update button (#59).

**Compatibility:** an agent without 6b answers `UPGRADE` `REJECTED` "Not Implemented", having no handler
(`command.py:184-186`). Connect sends `UPGRADE` with `path` as this part reads it.

## Part 7: a door controller (`maker-connect.door-controller`)

A board beside a cabinet with a few small electric locks, each opened from the server for whoever may
open it. The first is a Kincony KC868-A6 (ESP32, relays and opto inputs) with four SARY XG-07C-12V
cabinet locks. The firmware is ours, in Rust.

### The link: Buddy's Connect client, ported

- **The board talks to the server itself**, without an agent, as a Buddy printer does: registration by
  code over HTTP, then one WebSocket. Its client is Buddy 6.4.0's own, `src/connect/`, ported to Rust
  function by function: registration (`registrator.cpp`), the WebSocket and its commands (`connect.cpp`,
  `command.cpp`, `planner.cpp`), what it sends (`render.cpp`), TLS (`tls/`). On the wire it is a Buddy
  6.4.0 printer in every respect, except the additions below. One difference off the wire: where Buddy
  stops registering after its retries (the person starts again on the screen), the board, which has no
  screen, starts again with a new code after a minute.
- **Buddy 9.1.0:** the rest of this page follows Buddy 9.1.0. The board's client is still the port of
  6.4.0; moving it to 9.1.0 is open.
- **What Buddy has and the board leaves out:** files and storages, transfers, print jobs, G-code, the
  printer's own states beyond those named here. `INFO` carries no `storages`.

### The type and `INFO`

- **Type:** `maker-connect.door-controller` (part 1's form). The board is not in the type: another
  board running the same firmware is the same kind of device.
- **New `INFO` kwargs:**

  | Kwarg | Type | Meaning |
  |---|---|---|
  | `lock_count` | integer | how many locks the board drives, numbered from 0 |
  | `extensions` | array of strings | part 6a; for this part `door.lock` |

  `agent_id` (part 6a) is not sent: the board is not hosted by an agent.

### States and telemetry

- **The device's state:** `IDLE`; `BUSY` while a lock's pulse runs; `ERROR` with a reason when the
  firmware finds a fault it can name (a relay or input that does not answer). A relay's fault holds until
  the board restarts; an input's clears when all inputs read again. Nothing else of the printer states
  is used.
- **New telemetry key `locks`:** an array, one object per lock, in lock order:

  | Key | Type | Meaning |
  |---|---|---|
  | `lock` | integer | its number, from 0 |
  | `door` | `"open"`, `"closed"` or `null` | what the lock's input reads; `null` only when the input cannot be read (the state is then `ERROR`) |
  | `resting_s` | integer | seconds until it may be opened again (0: it may) |

- **When:** at the protocol's pace, and at once when a door's switch changes. The server keeps the
  changes: the log of when each door opened and closed. A door change is not an event of its own: the
  telemetry says it, as a printer's telemetry says a temperature.
- **Doors without a switch:** the board cannot tell an input with no switch wired from an open door; both
  read `"open"`. The server keeps, per lock, whether a switch is fitted (ours, in the server's UI, with the
  lock's name and who may open it) and ignores `door` for a lock without one. The board has no settings.

### Opening a lock

| Command | Does | Kwargs |
|---|---|---|
| `OPEN_LOCK` | one pulse on that lock's relay; `FINISHED` when the pulse has ended | `lock`: its number; `expires_at`: Unix seconds, after which the command must not run |

- **The pulse** is the lock's own limit (its datasheet): at most 0.5 s, then at least 10 s of rest, about
  2 A. The firmware keeps both; nothing the server sends lengthens the pulse or shortens the rest.
- **Refused** as Buddy refuses: `REJECTED` with the text in `reason` and a code in `machine_reason`
  (Buddy 9.1.0 `src/connect/planner.cpp:829-889`, rendered at `render.cpp:382-383`; Buddy's own codes are
  `TRANSFER_IN_PROGRESS`, `FILE_EXISTS`, `STORAGE_FAILURE`, `NETWORK_FAILURE` and `NOT_READY`,
  `planner.cpp:302-321`). Four new codes:

  | `machine_reason` | `reason` | When |
  |---|---|---|
  | `NO_SUCH_LOCK` | `"No such lock"` | `lock` is not below `lock_count` |
  | `LOCK_RESTING` | `"Lock resting"` | within the lock's rest |
  | `EXPIRED` | `"Expired"` | the board's clock is past `expires_at` |
  | `NO_TIME` | `"No time"` | the board's clock is not set (SNTP), so `expires_at` cannot be checked |
- **Why `expires_at`:** Connect keeps a device's queue while its socket is away and drains it on the next
  attach (prusa-connect `internal/connector/xbuddy/link.go:327-353`, `xbuddy.go:793-804`). A lock must
  never open minutes later, when nobody stands there. The server sets `expires_at` 5 seconds after
  the person pressed Open (the doors spring open by themselves, so a late open would leave one standing
  open); a command that arrives late is refused, and the person presses
  again.
  The board checks `expires_at` again just before the pulse: a command it took in time but could not
  answer `ACCEPTED` for (the socket dropped) ends `FAILED` with `"Expired"` and `EXPIRED` when it is late.
- **The server, too** (ours): sends `OPEN_LOCK` only to a device whose socket is up, and drops it from
  the queue when the socket goes.

### Without the server: fail-secure

- **No server, no opening:** the board has no local way to open a lock, no button,
  no page that opens. Its own page shows its state only.
- **No power:** the XG-07C opens on a pulse and stays locked without power, so a power cut leaves every
  lock shut.
- **A door that is open** stays as it is: the board cannot close a door, only a lock that is pushed shut.

### Updating the firmware

By part 6b's `UPGRADE` **without kwargs** (PrusaLink's form: the newest build from the device's own
source). The board's source is its server: on `UPGRADE` it answers `ACCEPTED`, fetches
`/p/door-controller/firmware` with its `Token` (the build the server carries, an ESP-IDF app image), writes
it into the other app slot and answers `FINISHED`, then restarts into it; anything that fails ends
`FAILED` with the reason. ESP-IDF checks the image (its esp_ota_end: its form and its SHA-256). The new
build runs on trial and is kept once it reached the server; a build that does not get there is undone by the
bootloader at the next restart (ESP-IDF's app rollback). No signature and no Secure Boot. The server sends `UPGRADE` only while the board is
connected and `IDLE` (part 6b's guard). Over USB the first time (`firmware/door-controller-esp32/flash.sh`:
two app slots), over the server after that.

### Compatibility

- Connect would read the board as an unknown printer type (part 1) and ignore `locks` and `lock_count`.
- A server without this part never sends `OPEN_LOCK`; the board then only reports its doors.
- A board that does not know `OPEN_LOCK` answers `REJECTED` "Unknown command", as Buddy does.

## Part 8: a USB scale (`dymo.m-scale`)

A DYMO M-series scale on the agent's computer, its weight live to the server; read only, nothing is sent
to the scale. The reference is usbscale `9ed1cb55`, already ported (`crates/engine/src/ports/usbscale`,
[audit](https://github.com/CuriousTimo/Maker-Connect/blob/main/docs/audits/usbscale.md)); its `print_scale_data` (`usbscale.c:380-456`) reads the scale's report
as the USB-IF HID Point of Sale scale has it.

### States

`IDLE`, always: the scale has no state of its own beyond its report, and the port reports `Idle`
(`crates/engine/src/ports/usbscale/port.rs:81-88`). What the scale says of its reading is in
`scale_status`. Every printer command is answered as the SDK answers one with no handler (`REJECTED`
"Not Implemented", `command.py:184-186`); `SEND_INFO` is the SDK's own.

### Telemetry keys

Added to the telemetry object, at the agent's pace, and left out while there is no reading:

| Key | Type | Value |
|---|---|---|
| `weight` | number | the report's weight bytes times ten to its exponent, in the scale's own unit, as usbscale computes it (`usbscale.c:384-391`); not converted |
| `weight_unit` | string | usbscale's name for the unit byte, from its `UNITS` (`usbscale.c:93-107`, for example "g" or "kg") |
| `scale_status` | integer | the report's status byte as sent: `1` fault, `2` stable at zero, `3` in motion, `4` stable, `5` under zero, `6` over weight, `7` calibration needed, `8` re-zeroing needed (usbscale's cases, `usbscale.c:407-450`) |

Connect's telemetry has no key for a weight that is read: its one weight is a material's
(`actual_netto_full_weight`, `internal/connector/xbuddy/tools.go:511`), and the SDK's has none, and Buddy 9.1.0's are a material's too (`consumed_weight`,
`actual_netto_full_weight`, `src/connect/render.cpp:280`, `:529`).

### Compatibility

Connect would read the scale as an unknown printer type (part 1) and drop the three keys. A server
without this part shows an `IDLE` device.

## Part 9: a Marlin printer (`marlin.fdm`)

An FDM printer on Marlin that is not a Prusa, on the agent's USB. Added: the type (part 1), what its firmware says of itself in `INFO`, and what the printer answered a `GCODE` (below):
PrusaLink is itself a host of a Marlin printer on the SDK, so it is the reference for what goes over the
protocol; OctoPrint 1.11.8 is the reference for every byte to the printer (its serial layer, ported:
`crates/engine/src/ports/octoprint`, [audit](https://github.com/CuriousTimo/Maker-Connect/blob/main/docs/audits/octoprint-marlin.md)). An SDK command becomes the
port's `Action`, OctoPrint's own call (`port.rs:589-746`), never PrusaLink's G-code: PrusaLink speaks to
a Prusa's firmware, OctoPrint to any Marlin.

### Commands

The handlers PrusaLink sets (Prusa-Link `prusa/link/printer_adapter/prusa_link.py:203-217`), as far as a
plain Marlin has them:

| SDK command | PrusaLink's kwargs | On the printer (the port, OctoPrint's call) |
|---|---|---|
| `START_PRINT` | `path` (`prusa_link.py:563-570`) | streams the file from the agent's storage, or prints it from the printer's SD card (`SdPrint`) |
| `PAUSE_PRINT`, `RESUME_PRINT`, `STOP_PRINT` | none | `JobControl` `Pause`, `Resume`, `Stop` |
| `GCODE` | `gcode` (`prusa_link.py:545-552`) | `Gcode`, sent as OctoPrint sends a command |
| `SET_VALUE` | one of `speed`, `flow`, `nozzle_temperature`, `bed_temperature` (`command_handlers.py:395-415`) | `Speed`, `Flow`, `Temperature`; PrusaLink's ranges are the MK3's (`LimitsMK3`) and are not used: the ranges are the server's UI's (ours) |
| `SEND_JOB_INFO` | none | PrusaLink's `job_info` (`prusa_link.py:607-612`, `JobInfo` `command_handlers.py:615-644`): the job, its file and the latest times and progress as a `JOB_INFO`; refused as there while no job runs or its file is not known (`crates/agent/src/job.rs` `info`) |
| `SEND_INFO`, `SEND_FILE_INFO`, `DELETE_FILE` | the SDK's | the SDK's own, over the storages below |
| `START_CONNECT_DOWNLOAD` | the SDK's (`__init__.py:457-483`) | the file into the agent's `LOCAL` storage (part 2) |
| `UPGRADE` | part 6b | the agent |

Left without a handler, so the SDK answers them `REJECTED` "Not Implemented" (`command.py:184-186`):
`LOAD_FILAMENT` and `UNLOAD_FILAMENT` (a Prusa's own menus), `RESET_PRINTER` (PrusaLink's line reset of
a Prusa's board), `SET_PRINTER_READY` and `CANCEL_PRINTER_READY`.

### What the printer answered: `gcode_output` on `FINISHED`

PrusaLink sends a `GCODE` command's lines and answers `FINISHED` with nothing of what the printer said
(`command_handlers.py:332-385`, `prusa_link.py:545-552`); Buddy's `FINISHED` carries no data either
(`render.cpp`). A server with a terminal shows the answer (an `M115`'s firmware name and Cap lines, an
M503's settings). One new event field:

| Field | Of | Type | Value |
|---|---|---|---|
| `gcode_output` | `FINISHED` of `GCODE`, in `data` | list of strings | the lines the printer sent while the command's lines were sent and acknowledged, in order, without the line ends, as the port collects them (OctoPrint's terminal log, `port.rs` M4) |

Left out when the printer sent nothing; a server that does not know it drops it (below). A `FAILED` or `REJECTED` stays the SDK's: its `reason` says why.

**Compatibility:** the SDK passes an event's `data` as it is (`__init__.py` `event_cb`); Connect reads
only the fields it names of an event and drops the rest. A server without this part sees the SDK's
`FINISHED`; an agent without it sends no `gcode_output`, and the terminal shows only that the command
finished.

### Storages

As PrusaLink's: the agent's folder as a `LOCAL` storage, and the printer's SD card as `SD_CARD`
(Prusa-Link `prusa_link.py:945`), listed by the port (`SdList`, OctoPrint's `M20`).

**The SD card.** Two references, each on its own side:

- **To the printer, OctoPrint's only.** OctoPrint lists the card itself: when the card is inserted or
  initialised (`M21`), on `//action:sd_inserted` and `sd_updated`, and after a delete
  (`refreshSdFiles`, `comm.py:2051`), with `M20 L T` when the printer reports `Cap:EXTENDED_M20:1`,
  otherwise `M20`. The agent never asks for a list itself. A print from the card is `SdPrint`
  (`select_file(sd=True)`, port K7). Nothing of PrusaLink's own card handling (`sd_card.py`: `M20 LT`,
  `M21` to decide presence, `SD_INTERVAL`, the 52-character names) is sent.
- **To the server, PrusaLink's.** The storage `SD Card` (`SD_STORAGE_NAME`, `const.py:128`) is attached
  when OctoPrint reports the card ready, with an empty storage path, no inotify and type `SD_CARD`
  (`sd_attach`, `prusa_link.py:942-945`). Each new listing replaces its tree (`replace_sd_tree`,
  `sdk_augmentation/printer.py:110-130`: `FILE_CHANGED` with `rescan` only when the tree changed), and
  the storage is detached when the card is gone (`sd_detach`, `prusa_link.py:951-953`). Its root and
  every node are read only (`get_root`, `sd_card.py:62`; `SDFile.add_node`), so `DELETE_FILE` is refused
  as for any read-only file. `SEND_FILE_INFO` of a card file is the node's info and the metadata of its
  name (`sd_file_info`, `from_path`, `sdk_augmentation/printer.py:94-150`).
- **The tree, made from OctoPrint's list** (`getSdFiles`: name, size, long name, timestamp). Marlin with
  `LONG_FILENAME_HOST_SUPPORT` answers `M20 L` with the full long path after each file
  (`cardreader.cpp:300-365`, `prependLong`), e.g. `PRINTS~1/BENCHY~1.GCO 1234 0x5B2A6C3F
  Prints/Benchy.gcode`. The long path's parts are the folders and the file's name in the tree; without a
  long name (the option is off by default, `Configuration_adv.h:1977`) the short path's parts are, and
  (ours) also where the long path has another number of parts than the short one. Each
  node keeps its short name as `sfn` (as `SDFile.add_node`), and a print joins the short names back into
  the name OctoPrint's files API selects it by (`get_sd_files`, `standard.py:942`: comm's name without its
  leading `/`). Size and timestamp are OctoPrint's (`size`, `m_timestamp`).
- **Ours:** the port passes OctoPrint's list to the agent in its telemetry (`sd_files`), each time comm
  has a new one (`on_comm_sd_files`); a print from the card is a job of the port (`Order::SdJob`) so its
  progress and end reach the server as a streamed print's do.

### Its firmware: `firmware`, `firmware_info` and `firmware_capabilities` in `INFO`

A Prusa says its model by its type (`printer_type`, Buddy `render.cpp:394`; PrusaLink by `M862.2`) and
its firmware's version by the SDK's own `firmware` (`__init__.py:88`, "Printer firmware version",
filled by PrusaLink from the printer's answer, `printer_polling.py:530-533`, `:931`). A Marlin printer
has no type code; it says what it is and what it can do in its `M115` answer, which OctoPrint keeps
(`comm.py:2865-2990`, `:2811-2814`). The SDK's key, as the SDK means it, and two new `INFO` kwargs:

| Kwarg | Type | Value |
|---|---|---|
| `firmware` | string | the SDK's own: the firmware's name as OctoPrint makes it of `M115` (`FIRMWARE_NAME`, or `NAME` and `VER`, `comm.py:2873-2898`), e.g. `Marlin 2.0.9.3 (Github)` |
| `firmware_info` | object | every key and value of the `M115` answer's first line, as OctoPrint keeps it (`Printer.firmware_info["data"]`, `standard.py:1915-1916`, of `parse_firmware_line`): `MACHINE_TYPE`, `EXTRUDER_COUNT`, `SOURCE_CODE_URL`, … |
| `firmware_capabilities` | object | each `Cap:` line as OctoPrint keeps it (`_firmware_capabilities`, `comm.py:2811-2814`, of `parse_capability_line`, `:6593-6627`): the name in upper case, `true` for `1`, `false` for `0`, e.g. `{"AUTOLEVEL": true, "LEVELING_DATA": true}` |
| `firmware_area` | object | the `area:` line of the `M115` answer, as Marlin prints it (`M115.cpp:277-323`, only with `M115_GEOMETRY_REPORT`, `Configuration_adv.h:4193`, off by default): `full`, the travel (`X_MIN_POS` to `X_MAX_POS`, …), and `work`, the bed (`0` to `X_BED_SIZE`, …, within the travel), each with `min` and `max` of the axes the printer has, in mm, e.g. `{"full": {"min": {"x": -4, "y": -26, "z": 0}, "max": {"x": 112, "y": 112, "z": 180}}, "work": {"min": {"x": 0, "y": 0, "z": 0}, "max": {"x": 110, "y": 110, "z": 180}}}` |

Each is left out until the printer answered; `firmware_capabilities` once its report ended (the first
line after the `Cap:` lines, `comm.py:2655-2660`). OctoPrint does not read the `area:` line (`comm.py` has no
`area`); the agent takes it from the lines the port received, as an OctoPrint plugin reads a received line
(`octoprint.comm.protocol.gcode.received`, `comm.py:728-730`), and sends nothing to the printer for it. `firmware_area` is left
out when the printer printed no such line, and when the line is not in Marlin's form.

The server's bed size means what Connect's `build_volume` means, "The space a print may fill on this
printer" (prusa-connect `internal/transport/http/httpapi/devices.go:299-301`): width, depth and height in
mm. Connect takes it from a table of models (`internal/connector/xbuddy/buildvolume.go`); a Marlin printer
without a profile has no model there, so the server takes it from `firmware_area`'s `work`, `max` less
`min` for each axis, when the space set no bed size itself. A size the space set stays the size. The server finds the model's profile by
`firmware_info`'s `MACHINE_TYPE`, and shows a printer's bed mesh and its *Probe bed* only when
`AUTOLEVEL` and `LEVELING_DATA` say so (`M115.cpp:172-182`, Marlin at the commit of the port's audit).
When the printer answers after the first `INFO`, the agent sends `INFO` again, as PrusaLink does when its
printer info changes (`printer_polling.py:1078-1083`).

### Telemetry

PrusaLink's own keys (Prusa-Link `printer_adapter/structures/model_classes.py:39-72`), those the port reads:
`temp_nozzle`, `target_nozzle`, `temp_bed`, `target_bed` (`port.rs:407-410`), `axis_x`, `axis_y`, `axis_z`
(the position OctoPrint last parsed, `:426`), `progress` and `time_printing` (the file's position and the
time printed, `:429-440`). The others are left out, `time_remaining` too: the
port has no estimate (`:440`), OctoPrint's estimator is not in its serial layer. `INFO` leaves out what only a Prusa has (`mbl`, `sheet_settings`, `mmu`);
serial number and fingerprint are the agent's, as the PnP's (wire.md).

**The print's place in its file** (`printing_file_byte`, an integer; #112, owner 2026-12-12 "ja, akkoord, bouw #113";
"B, beide, exact"): the byte of the printed file the printer has reached, as the port counts it
(OctoPrint's `filepos`, `printer/standard.py:1392` `fileposition = job_progress.pos`, 2.0.2 `38fd876`).
OctoPrint's G-code viewer follows a print by it: `gcodeviewer.js:665`
`(data.progress.filepos * 100.0) / self.loadedFileSize`, only while `self.loadedFileSize === data.job.file.size`
(`:655`). `progress` alone cannot do it: a whole percent of a file of megabytes is thousands of lines.
The name is PrusaLink's own for the same value: `job.py:246-250` `def file_position(self, current, total):`
… `:param current: The byte number being printed` … `self.data.printing_file_byte = current`; PrusaLink keeps
it for its own page (`templates/link_info.html:84`) and sends it nowhere. Sent while a job runs from a file
the agent streams, left out otherwise (a print from the printer's SD card has no byte of the agent's).
The MK3 on the agent sends it from the same field of its PrusaLink port (`crates/engine/src/ports/prusalink/job.rs:416`).
A Buddy printer never sends it: its `progress` is the slicer's `M73` when there is one (Buddy
`marlin_server.cpp:3640-3647`, 9.1.0), so the viewer shows its file without following it.

**The job number** (`job_id`, in the telemetry and in `STATE_CHANGED` while there is a job): as the SDK
adds it (`__init__.py:322-323`, `:346-347`) and as PrusaLink keeps it (`printer_adapter/job.py`: a job
starts at `PRINTING` or `PAUSED`, ends at `FINISHED` or `STOPPED` after that state went out, or at once at
`ERROR`, `IDLE`, `BUSY`; `const.py:50-59`; the number only while a job runs, `module_data_classes.py:93-100`).
**One difference:** PrusaLink keeps the number in the
MK3's EEPROM (`D3 Ax0D05`, `job.py:147-158`); a plain Marlin has no such place, so the agent keeps it in the
device's folder (`job_id`, `crates/agent/src/job.rs`).

### States

| OctoPrint (`comm.py:445-460`) | Protocol `state` |
|---|---|
| `OPEN_SERIAL`, `DETECT_SERIAL`, `CONNECTING`, `TRANSFERING_FILE` | `BUSY` |
| `OPERATIONAL` | `IDLE` |
| `STARTING`, `PRINTING`, `RESUMING`, `FINISHING`, `CANCELLING` | `PRINTING` |
| `PAUSING`, `PAUSED` | `PAUSED` |
| `ERROR`, `CLOSED_WITH_ERROR` | `ERROR` |
| `NONE`, `CLOSED` | none: the printer is gone, the socket ends, as the DYMO's (wire.md) |

The mapping is this proposal's: OctoPrint's states have no SDK names. After a print, PrusaLink's own rule:
`FINISHED`, or `STOPPED` when it was stopped, held until `PRINT_END_TIMEOUT` (11 s, Prusa-Link
`prusa/link/const.py:100`) has passed and the printer confirms an instruction, then `IDLE`
(`state_manager.py:721-749`).

### Compatibility

Connect reads `marlin.fdm` as an unknown printer type (part 1); everything else it reads as a printer's.

## Part 11: a bench power supply (`riden.rd6006`)

**Proposal, for the owner.** A Riden RD6006 or RD6006W on the agent: over USB (Modbus RTU) first, later
over its Wi-Fi dongle with the Modbus firmware (Modbus TCP); one driver in the agent, only the transport
differs (decision 20261129). The reference is riden-dongle `1ebbc768` (MIT), with OTP (`0x0010` value 3)
from Riden's register PDF p4 (owner, 2026-11-29; register table in `docs/notes/riden-rd6006-registers.md`).

### States

| The supply | Protocol `state` |
|---|---|
| output off, no protection tripped | `IDLE` |
| output on | `BUSY` |
| a protection tripped (`protection` not `0`) | `ATTENTION` |

The mapping is ours, decided by the owner (question 1 below): riden-dongle has no states, only its values.

### Telemetry keys

Added to the telemetry object, at the agent's pace (question 3), from riden-dongle's `get_all_values`
with `subset` (`riden_modbus.cpp:137-150`: 20 registers per request). The names are riden-dongle's
`AllValues` fields (`riden_modbus.h:55-67`):

| Key | Type | Value (register, scale: the notes' table) |
|---|---|---|
| `voltage_set` | number | V-SET in V (`0x0008`, ÷100) |
| `current_set` | number | I-SET in A (`0x0009`, ÷1000 on the RD6006) |
| `voltage_out` | number | V-OUT in V (`0x000A`, ÷100) |
| `current_out` | number | I-OUT in A (`0x000B`, ÷1000) |
| `power_out` | number | W in W (`0x000C`–`0x000D`, ÷100) |
| `voltage_in` | number | V-INPUT in V (`0x000E`, ÷100) |
| `output_on` | boolean | `0x0012` |
| `output_mode` | integer | `0x0011` as sent: `0` CV, `1` CC |
| `protection` | integer | `0x0010` as sent: `0` none, `1` OVP, `2` OCP, `3` OTP |
| `over_voltage_protection` | number | preset M0's OVP in V (`M0_OVP` 82, ÷100), read as `get_preset(0)` (`riden_modbus.cpp:548-560`) after the subset |
| `over_current_protection` | number | preset M0's OCP in A (`M0_OCP` 83, ÷1000 on the RD6006) |

OVP and OCP added on the owner's word (2026-11-29, "ovp en ocp tonen en instelbaar maken"). riden-dongle's
README: "If they are set by selecting a preset, M0 does not reflect the new values."
Left out for now: the temperatures, Ah and Wh, the battery values, the presets M1-M9 and the settings; added
the same way when a page needs them.

### Setting a value: the SDK's `SET_VALUE`

No new command. `SET_VALUE` is the SDK's (`const.py:151`); Buddy already sets a switched output with it,
the XL/Core One's USB power: kwarg `addon_power`, a bool (`command.cpp:451-452`, `planner.cpp:1066-1068`),
reported back in `INFO` (`render.cpp:635`). Buddy also uses one name for a value both in telemetry and as
the `SET_VALUE` kwarg (`chamber.target_temp`, `command.cpp:447-448`, `render.cpp:209`). So here, one
kwarg per command, the telemetry key's name:

| kwarg | Value | On the supply (riden-dongle) |
|---|---|---|
| `voltage_set` | number, V | `set_voltage_set` (`riden_modbus.cpp:259-262`) |
| `current_set` | number, A | `set_current_set` (`riden_modbus.cpp:269-272`) |
| `output_on` | bool | `set_output_on` (`riden_modbus.cpp:319-322`) |
| `over_voltage_protection` | number, V | `set_over_voltage_protection` (`riden_modbus.cpp:636-639`) |
| `over_current_protection` | number, A | `set_over_current_protection` (`riden_modbus.cpp:641-644`) |

riden-dongle does not clamp; the ranges are the server's UI's (ours), 0–60 V and 0–6 A (owner, 2026-11-29),
as for the Marlin printer (part 9).
Every other command is answered as the SDK answers one with no handler (`REJECTED` "Not Implemented",
`command.py:184-186`).

### Who may switch the output

`output_on` true puts voltage on whatever is connected. As for the beam (part 4), the protocol cannot
carry who sent it; the server decides. Decided (question 4): Output off for anyone with 'operate' on the
machine; Output on and setting values the same, after the confirmation on the machine's page.

### Questions for the owner

1. Decided (owner, 2026-11-29: "1 a"): output on → `BUSY`, as the table above. A tripped protection →
   `ATTENTION`, as PrusaLink reads Marlin's "paused for user" (`ATTENTION_REGEX`, `regular_expressions.py:66`).
   Not checked: whether `0x0010` stays set until cleared, and how it clears; to measure on the supply.
   UniSoft's guide (context only, not the reference): "Once OCP is triggered, the ON/OFF button is taken
   to off state" (`reference/rd60xx-unisoft/rd60xx-unisoft.html`).
2. Decided (owner, 2026-11-29: "0-60"): the UI's ranges are 0–60 V and 0–6 A, riden-dongle's defaults
   `v_max = 60.1` and `i_max = 6.0` (`riden_modbus.cpp:62-63`) rounded down; the PDF allows `0..6100`.
3. Decided (owner, 2026-11-29: "1 sec standaard, 0.25 als keuze na meting"): one read and one telemetry
   object per second, not batched; 0.25 s as a choice on the page only after the supply's own refresh
   rate is measured. riden-dongle's own live graph reads once a second (`setInterval(tick, 1000);`,
   `src/riden_http_server/http_static.h:1275`); PrusaLink sends telemetry every 1 s while printing and
   every 0.25 s otherwise (`TELEMETRY_PRINTING_INTERVAL = 1`, `TELEMETRY_IDLE_INTERVAL = 0.25`,
   `prusa/link/const.py:67-68`); the SDK sends one object per call (`telemetry`, `__init__.py:334-359`).
   Measured on our RD6006W (fw 1.36, USB, 2026-11-29): one read of five registers takes 101–109 ms
   (139 reads in 15 s, none failed).
   Not checked: how often the supply renews V-OUT and I-OUT itself (to measure with the output on).
   The graph keeps the samples at the hub, at the register's steps (0.01 V, 0.001 A); no accuracy is claimed. Its windows are riden-dongle's: All, 1h, 5m, 30s
   (`http_static.h:424-427`; owner, 2026-11-29).
4. Decided (owner, 2026-11-29: "4 ok"): the proposal above.

### Compatibility

Connect reads `riden.rd6006` as an unknown printer type (part 1) and drops the nine keys; a
`SET_VALUE` with these kwargs never comes from it. A server without this part shows an `IDLE` device.

## Part 12: a cell tester (`megacell.charger`)

**Proposal, for the owner.** A multi-slot battery cell tester on the agent, the MegaCell Charger first
(owner, 2026-11-29: "en het sdk ontwerp moet ook werken met andere testers"). The charger is on the LAN
only; the agent polls it over HTTP and connects to the hub (decision 20261129), from the .67 agent (owner:
"de megacell gaat straks via de .67 agent"). The reference is megacnc `1d4ea31`: its client
`mccprolib/api.py` and its poller `megacellcnc/tasks.py`. Its `API_README.md` documents firmware 1.1.0
(MCCPro); our unit runs `MCCReg V1.0.2`, where `GET /api/settings` answers 404 (measured 2026-11-29).

### What megacnc sends

| What | megacnc | Where |
|---|---|---|
| Identify | `POST /api/who_am_i`, body `{}`, `content-type: application/json` | `api.py:112-115`, `:102-105` |
| Read the slots | `POST /api/get_cells_info` `{"start": 1, "end": 8}`, then `{"start": 9, "end": 16}` | `api.py:16-31` |
| Pace | every 5 s (`'schedule': 5.0`) | `dashboard/settings.py:176-181` |
| A command | `POST /api/set_cell` `{"cells": [{"CiD": .., "CmD": ..}]}`, at most two cells per request | `tasks.py:218-232` |
| A macro | `POST /api/set_cell_macro`, the same shape (`mCap`, `stop`) | `tasks.py:227-228`, `API_README.md:230-250` |
| Timeout | `API_TIMEOUT = 5` (s), no retries | `api.py:4` |

The README says `GET` for `who_am_i` (`API_README.md:11`); megacnc's code posts, so we post. Measured on
our unit (2026-11-29): `get_cells_info` 1-8 answers the 19 keys of `API_README.md:79-99`.

### Questions for the owner

1. The command. **Decided** (owner 2026-12-04, "ja, a) SLOT_ACTION"): the SDK's `SLOT_ACTION`
   (`const.py:157` at dea3ad5; nothing in the SDK, Buddy or Connect handles it or names its kwargs)
   with our kwargs `slots` (numbered 1-16, as on the charger) and `action` (`mCap` or `stop`);
   extension `megacell.slot_action`. The agent sends megacnc's macro: `POST /api/set_cell_macro`
   `{"cells": [{"CiD": <slot - 1>, "CmD": "mCap"}]}`, two cells per request, one after the other
   (`megacellcnc_views.py:715-756`, `tasks.py:220-232`, `api.py:107-110`); an answer other than
   `success` fails the command with it.
2. The telemetry. One list of slots, each with generic names (voltage, current, capacities, ESR,
   temperature, state) that another tester can fill too, the agent mapping megacnc's `VlT`, `AmP`, … to
   them? Or megacnc's keys as sent?
3. The slot states. The charger's 33 `StS` names (`API_README.md:160-194`) passed as sent, and a grouping
   (idle, busy, done, attention, failed) on the page only, as the mockup? And the machine's state:
   `BUSY` while any slot is busy, `ATTENTION` when one failed?
4. The pace: megacnc's 5 s, as is?
5. Which actions on the page: megacnc's toolbar (`ach`, `adc`, `asc`, `esr`, `mCap`, stop), as the mockup
   `docs/design/ui/mockups/cell-charger.html`?

## Part 13: a cutting plotter (`silhouette.cutter`)

**Proposal, for the owner** (#297). A Silhouette or Craft Robo cutter on the agent's USB. The reference is
inkscape-silhouette `d3c97e4` (GPL-2.0); the agent starts the separate program `mc-silhouette` (GPL-2.0-only,
`crates/silhouette`, audit `docs/audits/silhouette.md`) per job and reads its JSON lines. One type for the whole
family, as `dymo.m-scale` (part 8): one port drives them all (`Graphtec.py` `DEVICE`, 19 models); the model is in
`INFO`.

### States

The cutter answers ESC ENQ with `0`, `1` or `2` (`Graphtec.py:189-196`, `status` :911-925). The reference asks
at a job's start (`require_media_loaded`, `sendto_silhouette.py:457-486`), after each 1024-byte chunk until
`ready` (`safe_write` :835-854), after the cut (:1293) and, with its option `wait_done`, every `wait_sec` while
the cutter answers `moving` (:1296-1317). It never asks while idle, and neither does the agent (question 1,
decided). The agent starts `mc-silhouette` with `--wait-done`, so the job ends when the cutter has stopped.

| The cutter | Protocol `state` |
|---|---|
| no job | `IDLE` |
| a job running (`mc-silhouette` started, not ended) | `PRINTING` |
| a job that ended well | `FINISHED`, then `IDLE` |
| a job ended by `STOP_PRINT` | `STOPPED`, then `IDLE` |
| a job that failed | `ERROR` with the reason, then `IDLE` |
| a job refused at its start because no media is loaded (`2`, their "No media is loaded") | `ERROR` with that reason, then `ATTENTION` until the next job |

The end of a job is part 9's (PrusaLink's): `FINISHED`, `STOPPED` or `ERROR` is held for
`PRINT_END_TIMEOUT` (`prusa/link/const.py:100`, 11 s) before the next state (question 3, decided).

The mapping is this proposal's. The cutter's own answer is passed on in `machine_state` (part 4's key,
the same meaning: the machine's own word for its state): `ready`, `moving`, `unloaded`, or the raw answer.
Known limit: while idle the page shows `IDLE` even with no media loaded; a job finds it.

### Telemetry and `INFO`

The protocol's own `job_id` (`inbound.go:155`). No `progress` while cutting: the reference reports progress
(`progress_cb`, `Graphtec.py:769-770`) only between 4096-byte pieces of one write, and `safe_write` writes
at most 1024 bytes at a time, so in a job its first report is "1 of 1" after the cut is sent (:1286).
`INFO` carries the SDK's `firmware` (their `get_version`, :1028-1030) and part 4's `firmware_info` with
`MODEL`, the model's name from their `DEVICE` table (`Silhouette_Portrait4`). Nothing new.

### Commands the protocol already has

| Command | On a cutter | Kwargs |
|---|---|---|
| `START_CONNECT_DOWNLOAD` | loads a job file; with `printing: false` only, as the laser (part 4) | the SDK's |
| `START_PRINT` | starts `mc-silhouette` with the loaded job | `path` |
| `STOP_PRINT` | ends `mc-silhouette` | none |

`PAUSE_PRINT` and `RESUME_PRINT` are answered as the SDK answers one with no handler (`command.py:184-186`):
the reference has no pause. Stopping ends our program; what the cutter has in its buffer it still cuts: the
reference has no stop command either (not covered).

### The job file

Ours: one JSON object, `{"setup": {...}, "plot": {...}}`, the values `sendto_silhouette.py` passes to
`dev.setup()` and `dev.plot()` (:1224-1281), written by our Inkscape extension (step 6 of #297) and read by
`mc-silhouette` unchanged. The SDK's `get_type_by_name` (`fileinfo.py`) knows G-code and firmware only; the
file's name ends in `.json` (question 2, decided).

### Questions for the owner

1. Decided (owner-proxy, 2026-12-01, owner away: "werk zelfstandig ... vraag het aan een eigen agent"):
   no status poll while idle, as the reference; a poll would be our own timing on the wire.
2. Decided (owner-proxy, 2026-12-01): `.json`; the file never reaches the cutter, it is ours between our
   Inkscape extension and `mc-silhouette`.
3. Decided (owner-proxy, 2026-12-01): a job's end as part 9's, held `PRINT_END_TIMEOUT`; no media is a
   failed job (`ERROR`), then `ATTENTION`. No new state, no new timing.

### Compatibility

Connect reads `silhouette.cutter` as an unknown printer type (part 1); a Prusa printer never gets a job file
of this kind.

## Part 14: an SCPI instrument (`scpi.instrument`)

**Proposal, for the owner** (#319). A test instrument that speaks SCPI (a multimeter, a supply, a function
generator, a scope), on the agent: over the LAN (a raw socket, port 5025) or a serial port. No instrument
is here yet, so this part is the general framework only: the type, and the instrument's answer to
`*IDN?`. Readings and control come later, per model, each from its maker's manual; control behind a
grant by name (#314). The reference is pyvisa-py `4a241ee` with pyvisa `a299772` (both MIT; owner,
2026-12-08), ported in `crates/engine/src/ports/pyvisa` (audit `docs/audits/scpi.md`). One type for every
instrument, as `dymo.m-scale` (part 8): one port talks to them all; what it is, is its `*IDN?` answer.

### The instrument

- **Which:** a pyvisa resource name, typed on the agent's page: `TCPIP::<host>::<port>::SOCKET` or
  `ASRL<port>::INSTR`. Those two classes only; USBTMC, VXI-11 and HiSLIP are not covered yet.
- **What the agent sends:** on Turn on, it opens the resource and asks `*IDN?` once, as pyvisa's
  `query("*IDN?")` does with its defaults: the bytes `*IDN?` CR LF, then a read of up to 20480 bytes,
  timeout 2 s. The read termination is pyvisa's default (none) unless one is picked on the agent's page
  (LF, CR LF or CR), as a pyvisa user sets it. With none, a raw socket's answer is never ended and the
  read ends in pyvisa's timeout; a serial read ends at LF (pyvisa-py's `VI_ATTR_ASRL_END_IN`).
- **Nothing else:** no poll, no retry. Turn off and on again asks again.

### States

| The instrument | Protocol `state` |
|---|---|
| it answered `*IDN?` | `IDLE` |
| the name, the open or the query failed | not connected (no socket, as any device of the agent that is gone); the reason on the agent's page |

Every printer command is answered as the SDK answers one with no handler (`REJECTED` "Not Implemented",
`command.py:184-186`); `SEND_INFO` is the SDK's own.

### `INFO` and telemetry

One new `INFO` kwarg; no telemetry key of its own:

| Kwarg | Type | Meaning |
|---|---|---|
| `idn` | string | the instrument's answer to `*IDN?`, as pyvisa's `query` returns it: one string, the read termination taken off when one is set; with none, as received (a serial answer keeps its LF). Not split into make, model, serial and firmware: no reference on disk splits it (IEEE 488.2 is not here, not checked) |

### Compatibility

Connect reads `scpi.instrument` as an unknown printer type (part 1) and ignores `idn`. A server without
this part shows an `IDLE` device.

## Part 15: an OpenEPaperLink radio (`oepl.radio`)

Owner, 2026-12-08 (#316): "ja, bouw de agent-driver voor de C6". An ESP32-C6 running OpenEPaperLink's radio
firmware, on the agent's serial port. The reference is OpenEPaperLink `fb76dc8` (CC BY-NC-SA 4.0); the agent
starts the separate program `mc-oepl` (`crates/oepl`, its port of the ESP32 AP's `serialap.cpp`, audit
`docs/audits/oepl-v2-link.md`) with the chosen port and reads its JSON lines; `mc-oepl` runs the AP's own
`APTask`, so what goes to the radio, and when, is the reference's. Step 1: the radio's state; then a picture per tag (below).

- **The port:** chosen on the agent's page as a laser's (no AUTO); no baud rate: every radio starts at
  115200 (`serialap.cpp:320`) and the AP itself moves it on.
- **Between the agent and `mc-oepl` (ours):** a line `{"ap_state": {"online", "state"}}` per `setAPstate`,
  `{"error"}` when the serial port fails; it ends then, or when the agent closes its stdin. The agent starts
  it again a second after it ended.

| The radio (`setAPstate`) | Protocol `state` |
|---|---|
| online | `IDLE` |
| `AP_STATE_FAILED`, `AP_STATE_REQUIRED_POWER_CYCLE` | `ERROR`, the reason OpenEPaperLink's page's text (`failed`, `AP requires reboot`) |
| any other state, `mc-oepl` failed or ended | not connected (no socket, as any device of the agent that is gone) |

The radio's state goes in part 4's `machine_state` (the same meaning: the machine's own word for its state),
as OpenEPaperLink's page names it (`wwwroot/main.js:22-31`: `online`, `failed`, …). Every printer command is
answered as the SDK answers one with no handler (`REJECTED` "Not Implemented"). No new key, no new name.

Connect reads `oepl.radio` as an unknown printer type (part 1).

- **In the server:** it is not a machine (owner, 2026-12-08: "het is ondersteunend als camera en door
  controller"); it is listed in Space → Displays with its state.

### A picture on a tag: `tag_mac`

Owner, 2026-12-09: "ja, akkoord met tag_mac". As a label (part 2), a tag's picture is Connect's own
`START_CONNECT_DOWNLOAD` with `printing: true`; the file is a PNG at the tag's pixels. The addition is one
kwarg, `tag_mac`: the tag's address as OpenEPaperLink prints it, 16 hex digits (OpenEPaperLink `tag_db.cpp:120-123`,
for example `782323579325B101`). Without it the job is refused. The agent gives the picture to `mc-oepl`
(stdin `{"image"}`); `mc-oepl` sends it at the tag's next check-in as the AP's `prepareDataAvail` and
`processBlockRequest` do. The job ends done when the radio reports the transfer complete; a tag that never checks in leaves it running
(a time limit is not chosen yet). Which picture a tag gets is the server's.

## Part 16: a ZOYI meter on OpenOSC (`openosc.meter`)

**Owner ok, 2026-12-11** ("ja, ga door met de agentcode"; plan `docs/design/openosc-meters.md`, step 2). A ZOYI ZT702S, ZT703S or
ZT706S (scope, multimeter, generator in one) running the OpenOSC firmware, on the agent's USB. One type for
all three, as `dymo.m-scale` (part 8): one port talks to all of them; what each one has, is its own
`SYST:CAP?` answer (owner, 2026-12-11: "bouw gewoon support voor alle 3"). The wire's reference is the
firmware itself (OpenOSC `545d809`, OpenOSC-ZT702S `ae858bb`; audit `docs/audits/openosc.md`); how a
client opens the link, zoyi_gui `cfb0c0d` (`docs/notes/openosc-link.md`).

### The meter

- **Which:** found by its USB id `0483:572A` (`descriptors.cpp:8`; zoyi_gui `mainwindow.cpp:74-75`), only
  with *USB Remote* on in the meter's settings (off: the meter is detached from USB,
  `instrument_usb.hpp:30-35`).
- **What the agent sends, step 2:** on Turn on it opens the serial port as zoyi_gui does (115200 8N1, no
  flow control, `scpiclient.cpp:512-516`; DTR on, `:525`; 200 ms, then the input is cleared, `:526`, `:870`)
  and asks, each with LF (`:1121`), reading up to LF with CR taken off (`:1263-1271`), timeout 1500 ms
  (`:509`): `*IDN?`, `SYST:CAP?`, `SYST:MODE?`.
- **Mode switch:** a new mode re-attaches the meter's USB (`data_actions.cpp:93`); the port goes and comes
  back under the same id. The agent finds it again as a device gone and back.
- Nothing else in step 2: readings, waveforms and control are later steps, each added here first.

### States

| The meter | Protocol `state` |
|---|---|
| it answered the three queries | `IDLE` |
| not found, or a query failed | not connected (as any device of the agent that is gone); the reason on the agent's page |

Every printer command is answered as the SDK answers one with no handler (`REJECTED` "Not Implemented",
`command.py:184-186`).

### `INFO`

Part 14's `idn` (the `*IDN?` answer, as read) and two new keys:

| Key | Type | Meaning |
|---|---|---|
| `scpi_capabilities` | string | the `SYST:CAP?` answer as read (`MODEL=ZT703S,FW=…,CHAN=2,…`, `system.cpp:56`): what this meter has. Not split by the agent; the server reads its `KEY=value` fields |
| `instrument_mode` | string | the `SYST:MODE?` answer: `SCOP`, `DMM` or `GEN` (`common.cpp:228-229`) |

Sent again when either changed (a mode switch is a re-attach, so a new `INFO` follows it).

### Step 3: readings and settings (owner ok, 2026-12-11: "ja, ga door met de code voor stap 3")

What zoyi_gui reads and sets on its DMM and generator pages, carried as it does. The agent asks; the
answers go to the hub **as read, not split**, as `idn` and `scpi_capabilities` (the hub parses them, as
zoyi_gui does). The scope's waveforms are not telemetry: step 6, a stream while somebody watches.

**Telemetry** (new keys), each sent when its answer changed:

| Key | Type | The query, and when zoyi_gui asks it |
|---|---|---|
| `dmm_result` | string | `SYST:DMM:RES?` every 250 ms while the DMM page is shown (`dmmpanel.cpp:268`, `:297`): `fn,primary,health,secondary,qty2,rangeIdx,auto,hold,rel,seq,ts` (`dmmpanel.cpp:343`; OpenOSC `meter.cpp:157`) |
| `dmm_statistics` | string | `SYST:DMM:STAT?` every fourth tick, 1 s (`dmmpanel.cpp:298-299`): `count,min,max,avg,qty,seq` (`dmmpanel.cpp:448`; `meter.cpp:176`) |
| `dmm_ranges` | string | `SYST:DMM:RANG:LIST?` when the function changed (`dmmpanel.cpp:357`): `count,max1,max2…` (`dmmpanel.cpp:471`) |
| `generator` | object | the ten answers of `readAll` (`genpanel.cpp:183-186`), each as read under its query: `SOUR:FUNC?`, `SOUR:FREQ?`, `SOUR:PULS:DCYC?`, `SOUR:LEV:PROF?`, `SOUR:LEV:LOW?`, `SOUR:LEV:HIGH?`, `SOUR:SQU:DRIV?`, `SOUR:LEV:PATH?`, `OUTP?`, `OUTP:STAR?`; the four level queries not asked on `GEN=PIN` (`genpanel.cpp:188`). Read when the GEN page opens and after each set (`:154-159`, `:194-199`) |

The agent asks the DMM queries while the meter is in `DMM`, `readAll` when it enters `GEN` and after each
generator set: the meter's mode stands in for zoyi_gui's page shown. `SYST:DMM:TEMP:UNIT?` once on
entering `DMM` (`dmmpanel.cpp:279`), in `dmm_temperature_unit`.

**Settings:** no new command. The SDK's `SET_VALUE` (`const.py:151`), one kwarg per setting as part 11,
each turned into zoyi_gui's exact command, then `SYST:ERR?` as zoyi_gui's client does after every set, and after a DMM set `SYST:DMM:RES?` at once (`dmmpanel.cpp:307`)
(`scpiclient.cpp:1500-1511`); a non-zero code is the command's `REJECTED` reason, as read:

| kwarg | Value | Sent (zoyi_gui) |
|---|---|---|
| `instrument_mode` | `SCOP`, `DMM`, `GEN` | `SYST:MODE <it>` (`mainwindow.cpp:745`) |
| `dmm_function` | a `CONF:` word of zoyi_gui's table: `VOLT:DC`, `VOLT:AC`, `RES`, `CONT`, `DIOD`, `CAP`, `CURR:DC`, `CURR:AC`, `MVOL:DC`, `MVOL:AC`, `MCUR:DC`, `MCUR:AC`, `TEMP` | `CONF:<it>` (`dmmpanel.cpp:31-37`, `:198`) |
| `dmm_auto` | bool | `AUTO 1` / `AUTO 0` (`:215`) |
| `dmm_range` | 1… | `RANG <n>` (`:221`) |
| `dmm_hold` | bool | `SYST:DMM:HOLD 1` / `0` (`:235`) |
| `dmm_relative` | bool | `SYST:DMM:REL 1` / `0` (`:237`) |
| `dmm_secondary` | `FREQ`, `NONE` | `FUNC2 <it>` (`:239`) |
| `dmm_temperature_unit` | `C`, `F` | `SYST:DMM:TEMP:UNIT <it>` (`:245`) |
| `dmm_statistics_reset` | true | `SYST:DMM:STAT:RES` (`:251`) |
| `generator_shape` | `SIN`, `SQU`, `TRI`, `HALF`, `POS`, `RAMP` | `SOUR:FUNC <it>`; with the output on, `OUTP 0`, it, `OUTP 1` (`genpanel.cpp:17`, `:54-61`) |
| `generator_frequency` | number, Hz | `SOUR:FREQ <it, 3 decimals>` (`:76`) |
| `generator_duty` | number, % | `SOUR:PULS:DCYC <it, 1 decimal>` (`:87`) |
| `generator_profile` | `DED`, `LOW`, `HIGH`, `CUST` | `SOUR:LEV:PROF <it>` (`:20`, `:97`) |
| `generator_low`, `generator_high` | 0–4095 | `SOUR:LEV:LOW <n>`, `SOUR:LEV:HIGH <n>` (`:114`, `:116`) |
| `generator_drive` | `FACT`, `PWM` | `SOUR:SQU:DRIV <it>` (`:123`) |
| `generator_output` | bool | `OUTP 1` / `OUTP 0` (`:41`) |
| `generator_startup` | `OFF`, `REST` | `OUTP:STAR <it>` (`:139`) |

`DMM:` before a DMM command while `SYST:PAR` is on (`dmmpanel.cpp:306`) is not in: step 3 does not switch
parallel on (part 16, "Never undo another program's setting").

**Who may:** reading for anyone who sees the machine. Setting for 'operate' on it; `generator_output` true
puts a signal on whatever is connected, so it asks for confirmation as the supply's Output on (part 11).
What the page greys out per model comes from `scpi_capabilities` (`CHAN`, `GEN`, `DMM`), as zoyi_gui
(`mainwindow.cpp:1418-1428`, `genpanel.cpp:162-176`).

### Step 6: waveforms while somebody watches (owner ok, 2026-12-11: "ja, zet de tekst erin")

**To the meter, as zoyi_gui over USB** (`framepump.cpp:425-428`): per frame `WAV:SNAP`, then `WAV:FRAM?`. The
answer is one block, `#9` + nine digits of length, then `seq,channels\n`, a `CHANn,<preamble>\n` per shown
channel, then their points (OpenOSC `waveform.cpp:457-498`). When the meter cannot send a frame or is rolling,
zoyi_gui asks `WAV:SNAP` then `WAV:SEQ?` and reads each channel separately (`framepump.cpp:429-431`). We do the
same.

**The stream.** The agent serves each meter's waveforms on its own listener (`:8470`) as
`/meters/<n>/waveform`. Every `WAV:FRAM?` answer goes through unchanged, block after block. The agent does not
decode it. The hub reads the preamble as the firmware writes it.

**The address.** `stream_url` goes in the meter's registration, as for cameras (part 5, Live view). The
meter registers through `INFO`, so there: `http://<the agent's address>:<its listener's port>/meters/<its
id>/waveform`, the address being the one PrusaLink's `get_local_ip` gives (`util.py:76`).

**Only while watched.** The hub opens the stream when the first person opens the scope and closes it after the
last one leaves. The agent sends `WAV:` queries only while the stream is open. Outside that, only the DMM/GEN
polling from step 3 runs. Here too the hub dials the agent. That is the same exception as for cameras, with the
same limit: it does not work through the agent's own WireGuard.

**Pace between frames, as zoyi_gui:** after a frame, the next `WAV:SNAP` goes out once at least
`m_minCycleMs` has passed since the cycle began, else at once (`framepump.cpp:1430-1435`: `const int minMs =
m_rolling ? qMax(m_minCycleMs, kRollCycleMs) : m_minCycleMs;`), with `int m_minCycleMs = 33;` and
`static constexpr int kRollCycleMs = 50;` (`framepump.h:286`, `:291`).

### Step 7: the scope page (owner ok, 2026-12-11: "ja, zet erin en schrijf de code")

What zoyi_gui's scope view reads and sets (`framepump.cpp`, `controldock.cpp`, `mainwindow.cpp`), carried
as steps 3 and 6 carry the rest: answers as read, sets as `SET_VALUE` kwargs. All of it only while the
waveform stream of step 6 is open, as zoyi_gui's pump runs only while its scope is shown.

**Telemetry** (new keys), each sent when an answer changed:

| Key | Type | The query, and when zoyi_gui asks it |
|---|---|---|
| `scope_state` | object | each answer as read under its query: `CHAN1:DISP?`, `:SCAL?`, `:OFFS?`, `:COUP?`, `:PROB?`, the same for `CHAN2`, `TRIG:EDGE:SOUR?`, `TRIG:EDGE:SLOP?`, `TRIG:EDGE:LEV?`, `TRIG:SWE?`, `TRIG:EDGE:NREJ?`, `TRIG:MODE?`, `ACQ:SRAT?`, `ACQ:MDEP?`, `SYST:PERF?`, `ACQ:ROLL?`, `MEAS:FCNT?`, `MEAS:FCNT:QUAL?` (`framepump.cpp:1828-1834`), one per frame gap, at most every 60 ms (`pollTick`, `:2114-2124`, `kPollGapMs`); and `TIM:SCAL?`, `TRIG:POS?`, `TRIG:STAT?` as step 6 reads them |
| `scope_measurements` | object | `WAV:MEAS?` as read, under `CHAN1` / `CHAN2`, after a frame, for a shown channel whose frame was thinned, at most every 250 ms (`:1408-1426`, `measDue`, `:135-139`). A channel sent whole is measured on the page, as zoyi_gui's `MeasBar` does (`measbar.cpp:273`) |

**Settings:** `SET_VALUE` kwargs, each zoyi_gui's command (sent unquiet, so `SYST:ERR?` after it as step 3),
then its query read back (`SSet`, `:2348-2357`):

| kwarg | Value | Sent (zoyi_gui) |
|---|---|---|
| `scope_channel` | `{"channel": 1 or 2, "setting": "DISP", "SCAL", "OFFS", "COUP" or "PROB", "value": …}` | `CHANn:<setting> <value>` (`setChannelValue`, `:2302-2358`); after `SCAL` or `PROB` also `CHANn:OFFS?` and `TRIG:EDGE:LEV?` (`:2348-2354`) |
| `scope_trigger` | `{"setting": "EDGE:SOUR", "EDGE:SLOP", "EDGE:LEV", "SWE", "EDGE:NREJ" or "MODE", "value": …}` | `TRIG:<setting> <value>` (`setTriggerValue`, `:2137-2198`); after `EDGE:SOUR` also `TRIG:EDGE:LEV?` |
| `scope_timebase` | s/div on the 1-2-5 ladder, 10 ns..20 s | `TIM:SCAL <it, %.2e>`, then the window again (`:1500-1535`) |
| `scope_position` | % of the record, 0..100 | `TRIG:POS <it>`, then the window again |
| `scope_run` | bool | `RUN` / `STOP`, then `TRIG:STAT?` (`runStop`, `:1788-1798`) |
| `scope_single` | true | `SING`, then `TRIG:STAT?` (`arm`, `:1800-1807`) |
| `scope_force` | true | `TFOR` (`mainwindow.cpp:120`) |
| `scope_auto` | true | `AUT` (`mainwindow.cpp:124`) |
| `scope_center` | true | `TIM:OFFS 0`, then the window again, only while running (`center`, `:1809-1820`) |

The page's own limits are zoyi_gui's: the offset clamped to ±4 div of the channel's V/div, the trigger level
to the screen, a trigger source refused while its channel is off (`:2143-2165`, `:2317-2333`).

Not in step 7: pan by drag (zoyi_gui's `viewShift`), the overview strip's record fetch (`startRecordFetch`,
`WAV:ENV?`), rolling, `DISP:SWAP`/`DISP:CONT`: step 9 with FFT/Bode, or a later step of their own.

### Step 8: the whole held record, for the protocol decoder (owner ok, 2026-12-11: "ja, zet erin en schrijf de code")

zoyi_gui decodes on the computer, from the whole record the meter holds after Stop or Single
(`decoderpanel.cpp:734`, `FramePump::record`, `mainwindow.cpp:441`). We do the same: the agent fetches the
record, the page decodes it with zoyi_gui's decoders (`core/decode*.cpp`, ported to JS).

**To the meter, as zoyi_gui** (`startRecordFetch(true)`, `framepump.cpp:1699-1706`; `KSeq`, `:607-647`). The
fetch runs once after the meter stops, as the next cycle (`frameDone`, `:1364-1366`). First `WAV:SNAP` and
`WAV:SEQ?`. Then, for each shown channel: `WAV:SOUR CHANn`, `WAV:STAR 1`, `WAV:STOP <recN>`, `WAV:POIN 0`,
`WAV:PRE?` and `WAV:DATA?`. That is one block per channel, not split up (`kMaxBlock = 4000000`,
`scpiclient.cpp:186`). If `SEQ?` gives no number, the fetch stays due. After that, idle with `TRIG:STAT?` every
300 ms (`finishRecord`, `:1771-1781`). The same watchdog applies (`watchdogMs`, `:108-115`).

**To the hub** (our own framing): on the waveform stream of step 6, one block in the layout of `WAV:FRAM?`:
`#9` + length, then `REC,<seq>,<channels>\n`, a `CHANn,<the PRE? answer>\n` per channel, then each channel's
`WAV:DATA?` points as read. The agent does not decode anything.

**Setting:** `scope_depth`: points per channel, 32768..524288, as `ACQ:MDEP <n>` (`decoderpanel.cpp:393-398`),
sent as zoyi_gui's `sendCommand` (`framepump.cpp:468-473`). `ACQ:MDEP?` is already in `scope_state`.

Not in step 8: the overview record while the meter runs (`WAV:ENV? 400`, `:1651-1697`): with the overview
strip.

### Step 9: FFT, Bode, screenshot, CSV, clean view (owner ok, 2026-12-11: "ja, zet erin en schrijf de code")

The meter computes the FFT and runs the Bode sweep itself; zoyi_gui polls the results and draws them
(`ui/analysispanel.cpp`). We do the same, only while the waveform stream of step 6 is open.

**To the meter, as zoyi_gui:**
- **FFT:** `WAV:SPEC?` every 250 ms, never two at once (`tick`, `:476-486`), while the page shows FFT and
  `SYST:CAP?` lists `SPEC`.
- **Bode:** `BODE:STAT?` on every second tick (500 ms); when its `sweep` is not 0 and `sweep,measured` changed,
  `BODE:DATA?` (`:562-594`), while the page shows Bode and `SYST:CAP?` lists `BODE`.
- **Bode setup**, where `SYST:CAP?` also lists `BODECTL`: per row (`START`, `STOP`, `DENSITY`, `SETTLE`,
  `AVERAGES`, `DRIVE`) `BODE:CONT:OPT? <row>`, then `BODE:CONT:OPT? <row>,<start>` per next page until the
  total, and `BODE:CONT? <row>`; when the Bode view opens, and after a setup change or an action
  (`loadSetup`, `:502-511`; `setupReply`, `:513-560`).
- **Screenshot:** `DISP:DATA?` once, on request (`mainwindow.cpp:132-133`); a 320×240 RGB565 BMP of 76866
  bytes as a block (OpenOSC `common.cpp:112-119`, `bmp.hpp:8-9`).

**To the hub:**
- **Blocks** (our own framing): each binary answer on the waveform stream as one block: `#9` + length, then
  `SPEC\n`, `BODE\n` or `SHOT\n`, then the meter's whole answer as read.
- **Telemetry:** new key `scope_analysis` (object): the text answers as read, `BODE:STAT?`, and per setup row
  its option list and current value.

**Settings** (`SET_VALUE` kwargs):

| kwarg | Value | Sent (zoyi_gui) |
|---|---|---|
| `scope_analysis_view` | `"FFT"`, `"BODE"` or `"OFF"` | nothing to the meter; what the agent polls, as zoyi_gui's open tab |
| `scope_bode_setup` | `{"row": "START".."DRIVE", "index": n}` | `BODE:CONT <row>,<n>`, then the setup again (`:343-351`) |
| `scope_bode_action` | `"OPEN"`, `"RUN"`, `"STOP"` or `"EXIT"` | `BODE:ACT <it>`, then the setup again except after `EXIT` (`bodeAction`, `:488-500`) |
| `scope_screenshot` | true | `DISP:DATA?` |

**On the page only, nothing on the wire:** CSV of the shown frame or the whole held record (`saveCsv`,
`mainwindow.cpp:1717-1797`); the clean view with only the plot, F11 (`:488-534`); the screenshot on Ctrl+P.

Not in step 9: zoyi_gui's MCP server.

### Step 10: calibration guide (owner ok, 2026-12-12: "ja, zet erin en schrijf de code")

The meter runs each calibration itself, from its own menu or over SCPI; zoyi_gui's guide
(`ui/calwizard.cpp`) tells the user what to connect, starts the run, follows it, and measures before
and after on its own captures. We do the same. The checks, the steps, the texts, the summary and the
report are the page's; on the wire it uses step 7's sets (`scope_channel`, `scope_timebase`,
`scope_trigger`, `scope_run`) and step 9's `scope_screenshot` (the meter's screen every 2.5 s during a
meter step, `tick`, `:965-970`), plus these.

**To the meter, as zoyi_gui:**
- **Start a run** (`startOnMeter`, `:1017-1038`; `calStatus`, `:1101-1115`): frames stop; `SYST:CAL:STAT?`
  (the baseline, its `run` counter); 400 ms later `WAV:SNAP` and the run's command: `SYST:CAL:ZERO HARD`,
  `SYST:CAL:ZERO SOFT`, `SYST:CAL:GAIN <ch>,<V/div>,<ref>` (`%1,%2,%3` with the reference to 4 decimals,
  `:410`) or `SYST:CAL:INT`. Then `SYST:CAL:STAT?` every 700 ms (`tick`, `:930-933`) until the page ends it.
- **During a gain run:** `SYST:CAL:GAIN:PROC` (reference applied, retry ground) and `SYST:CAL:GAIN:SAVE`
  (`:1145-1151`). **Cancel:** `SYST:CAL:ABOR` (`sendAbort`, `:1065-1070`); the polling goes on until `IDLE`.
- **End:** polling stops and frames come again (`calIdle`, `:1040-1047`).
- **Before the checks** (`take`, `:333-346`): `ACQ:INT?` and `OUTP?`, to put them back after.
- **Interleave** (`setInterleave`, `:1007-1015`): frames stop; 400 ms later `WAV:SNAP` and `ACQ:INT <ON|OFF|AUTO>`;
  frames again 900 ms after the start. While the interleave check measures: `ACQ:INT:STAT?` every 700 ms
  (`:960-964`).
- **Generator output:** `OUTP OFF` before the match check (`:839`), `OUTP ON` back if `OUTP?` was `1` (`:991-992`).
- Each set with `SYST:ERR?` after, as zoyi_gui's `sendCommand` (not quiet, `framepump.cpp:468-473`).

**To the hub:**
- **Telemetry:** new key `scope_calibration` (object): the last answer to each of `SYST:CAL:STAT?`,
  `ACQ:INT?`, `OUTP?` and `ACQ:INT:STAT?`, as read, and `base`: the baseline `SYST:CAL:STAT?`.

**Settings** (`SET_VALUE` kwargs):

| kwarg | Value | Sent (zoyi_gui) |
|---|---|---|
| `scope_calibration_start` | `"ZERO HARD"`, `"ZERO SOFT"`, `"INT"` or `{"channel": 1\|2, "vdiv": V, "reference": V}` | the start above |
| `scope_calibration_action` | `"PROC"`, `"SAVE"`, `"ABOR"` or `"END"` | `SYST:CAL:GAIN:PROC`, `SYST:CAL:GAIN:SAVE`, `SYST:CAL:ABOR`; `END` sends nothing |
| `scope_calibration_take` | true | `ACQ:INT?`, `OUTP?` |
| `scope_interleave` | `"ON"`, `"OFF"` or `"AUTO"` | `WAV:SNAP`, `ACQ:INT <it>` as above |
| `scope_interleave_watch` | true or false | `ACQ:INT:STAT?` every 700 ms while true |
| `scope_output` | true or false | `OUTP ON` / `OUTP OFF` |

**On the page only:** the setup page, the steps and their texts, the zero sweep (11 ranges × 3 positions),
the gain, match and interleave checks on the frames, the timeouts (`tick`, `:934-949`), the summary, the
report (`saveReport`, `:1227-1261`) and putting the scope settings back (`restore`, `:973-1005`).

### Step 7b: the overview strip (owner ok, 2026-12-12: "ja, zet erin en schrijf de code")

zoyi_gui draws the whole running record as a strip above the plot, with a box for the part on screen
(`startRecordFetch(false)`, `framepump.cpp:1643-1690`; `handleEnvBlock`, `:1235-1266`). We do the same,
only while the waveform stream is open and the meter runs (not stopped, not rolling).

**To the meter, as zoyi_gui:**
- **When:** one fetch at the start (`:170`); after a new capture that came 500 ms or more after the last
  (`WAV:SEQ?` changed, `:828-836`); when the record changed (`:728-736`, `:752-760`); after a channel went
  on or off (`:1906-1914`); after the last wheel step's window is settled (`:1368-1373`, `:1537`); and
  400 ms after the last channel, trigger, position or centre set (`m_ovPos`, `:45-52`, `:2190-2197`,
  `:2354-2372`). It takes the place of the next cycle (`frameDone`, `:1361-1391`).
- **What:** when the screen window already holds the record (within 1 % at each end), the frame is the
  strip: nothing is sent (`:1376-1386`). Otherwise, where `SYST:CAP?` lists `ENV`: `WAV:ENV? 400`, the
  whole record as 400 min/max pairs (`:1651-1655`). Without `ENV`, on the frame already leased: per shown
  channel `WAV:SOUR CHANn`, `WAV:STAR 1`, `WAV:STOP <recN>`, `WAV:POIN 0`, `WAV:DATA?` (`:1656-1690`).
  Then the screen window again (`finishRecord`, `:1787`): `WAV:STAR`, `WAV:STOP`, `WAV:POIN`, `WAV:STAR?`.
- A fetch that gets `NAN` or a bad block is tried again at the next chance (`:1239-1254`).

**To the hub:**
- **Blocks:** on the waveform stream as step 9's: `#9` + length, `ENV\n`, then the meter's `WAV:ENV?` block as
  read; or, without `ENV`, step 8's `REC` block with `OV` in place of `REC` (`OV,<seq>,<channels>\n`,
  `CHANn,<PRE?>\n` per channel, then each channel's `WAV:DATA?` points). The frame that already holds the
  record needs no block: the page draws the strip from it.

**Settings:** none. The page draws the strip and the box (`waveview.cpp`'s overview); a click or drag in
the strip is not in this step (it is zoyi_gui's pan, `setViewShift`, `:1539-1550`).


### Step 7c: pan by drag (owner ok, 2026-12-12: "ja, zet erin en schrijf de code, ook 7d en 7e")

zoyi_gui pans through the record without touching the meter's capture: a left drag in the plot, or a
click or drag in the overview strip, moves the screen window inside the record; the trigger stays where
it is (`setViewShift`, `framepump.cpp:1540-1550`; `computeScreenWindow`, `:356-383`). We do the same.

**Running, to the meter, as zoyi_gui:** the window again, nothing else: `WAV:STAR <start>`, `WAV:STOP`,
`WAV:POIN`, `WAV:STAR?` (`sendWindow(QString(), true, false)`, `:280-337`), the start moved by the shift
in samples and kept inside the record (`:367-369`). No `TIM:OFFS`, no `TRIG:POS` (`:1542-1543`). 400 ms
after the last move the strip is fetched again (`m_ovPos.start()`, `:1549`; step 7b). Not while rolling,
stopped or idle (`:1544-1545`). The shift is kept across a timebase step (`waveview.cpp:485`); it goes back
to 0 on `scope_center` (`:1815`) and when the meter runs again after a stop (`:1610-1617`, `:1637`).

**Stopped:** with the held record of step 8 the page pans inside it on its own; nothing goes to the meter
(`overviewMoveTo` and the drag send nothing with a held record, `waveview.cpp:1564`, `:1761`). zoyi_gui's
stopped window before the held record is in (`setViewWindow`, `:1552-1566`) is not here: the agent fetches
the held record at once after a stop (step 8), and until it is in the page does not pan.

**The page, as zoyi_gui:** a left drag in the plot, away from the channel and trigger tags and the
cursors, moves the view by `-dx × span / width` (`waveview.cpp:1667-1672`, `:1750-1765`), kept inside the
record (`clampView`, `:526-546`); a click in the strip beside the box centres the view there, on the box
grabs it (`overview.cpp:311-360`). The shift is sent at most every 80 ms while dragging and once on release
(`emitShift`, `waveview.cpp:495-503`).

**Settings:**

| kwarg | Value | Sent (zoyi_gui) |
|---|---|---|
| `scope_shift` | seconds from the meter's own window, a number | the window again as above, only while running (`setViewShift`, `:1540-1550`) |

### Step 7d: rolling (owner ok, 2026-12-12: "ja, zet erin en schrijf de code, ook 7d en 7e")

At 200 ms/div and slower with `ACQ:ROLL` on and the sweep `AUTO`, the meter rolls: no trigger, the record
grows from the roll start and then slides, newest last. zoyi_gui then fetches the newest screen of it each
cycle and scrolls the trace in from the right (`FramePump::rolling`, `framepump.cpp:1008-1017`; `readRoll`,
`:1019-1067`). We do the same.

**To the meter, as zoyi_gui:**
- **When:** running, not stopped, `TIM:SCAL` ≥ 0.2 s, `ACQ:ROLL?` not `0` (unknown counts as on), and
  `TRIG:SWE?` `AUTO` (`:1008-1017`). Checked at each cycle (`kickCycle`, `:385-404`).
- **Each cycle while rolling:** `WAV:SNAP`, `WAV:SEQ?` (`:428-431`); a `NAN` sequence: again 30 ms later
  (`:817-824`). Then `WAV:POIN 0`, `WAV:PRE?` (`:838-842`); fewer than 2 samples: again 30 ms later. Then
  `WAV:STAR <count − n + 1>`, `WAV:STOP <count>`, `WAV:POIN <0, or 4000 when n is more>`, `WAV:FRAM?`, with
  n the newest `(10 × TIM:SCAL + 0.4 s) / xinc` samples, at most `count` (`:1033-1050`, `kRollMarginS`).
  The frame's wait is the plain query timeout (`updateRecordWait`, `:117-126`). At most one cycle per 50 ms
  (`kRollCycleMs`, `:1433`).
- **Not while rolling:** the record re-read, the overview strip (`:1344-1350`), pan (`:1544`).
- **Leaving roll:** `WAV:POIN 0`, `WAV:PRE?` and the screen window as at the start, and the strip due
  (`:400-407`).
- **A timebase step while rolling, or into roll:** `TIM:SCAL <it>`, `TIM:SCAL?` only, then the next cycle
  decides (`:1513-1526`, `:798-811`).

**To the hub:** the `WAV:FRAM?` block as read, as step 6's frames; the agent tags it as
step 9's tagged blocks (`#9` + length, `ROLL\n`, the block), so the page knows to scroll it.

**The page, as zoyi_gui:** the frames go into a history of 1200 columns over four screens, the newest at
the right edge; the plot is the newest screen, scrolled on by the clock between frames (`histFeed`,
`waveview.cpp:1435-1508`; `:416-430`, `:739-746`); the strip shows the four screens with the box at the
right (`overviewBox`, `:1524-1530`); the chip says ROLL (`:397`).

**Settings:** none.

### Step 7e: swapped channels and the meter's sample reduction (owner ok, 2026-12-12: "ja, zet erin en schrijf de code, ook 7d en 7e")

zoyi_gui polls two display settings of the meter with the others of step 7 and follows them
(`kTeleCmd`, `framepump.cpp:1833-1834`; `mainwindow.cpp:576-577`). We do the same.

**To the meter, as zoyi_gui:** in step 7's poll round (`pollTick`), where `SYST:CAP?`'s `DATA` lists
`SWAP` or `CONT`: `DISP:SWAP?`, or without `SWAP` `SYST:SET? "display.swap_channels"` (`:1849-1853`,
`pollServed`, `:2130-2131`); where `DATA` lists `CONT`: `DISP:CONT? REDUCTION` (`:1854-1856`, `:2132-2133`).
`DISP:SWAP?` is asked at once once `SYST:CAP?` is known (`:446-448`). The answers go into `scope_state` as
read (step 7).

**The page, as zoyi_gui:**
- **Swap** (`1` or `true`): CH1 and CH2 change names and colours on the page, as the meter's own screen
  (`applySwap`, `mainwindow.cpp:1406-1415`; `channelNumber`, `theme.cpp:542-545`). Not on a one-input
  model (`:1421-1422`).
- **Reduction** (`index,"name"`: `0` Peak, `1` HD mean, `2` Auto): a channel whose frame is peak pairs is
  drawn as its column means at `1`, and at `2` once eight frames in a row were noise only
  (`setMeterReduction`, `waveview.cpp:354-369`; `:1000-1033`; `AutoMean`, `:371-387`). zoyi_gui's own
  Samples menu, which may override the meter, is not here.

**Settings:** none.
### Compatibility

Connect reads `openosc.meter` as an unknown printer type (part 1) and ignores the three keys. A server
without this part shows an `IDLE` device.

## Every addition

Every addition of this page, one row each, checked by `scripts/sdk-extension-check.py`. It fails on a name
that the SDK, PrusaLink, Buddy's Connect client or Connect's printer side (at the commits of wire.md)
already has, and on an addition named above but missing here. *Searched* says where the same meaning
was looked for under another name.

| Name | Kind | Of | Part | Searched |
|---|---|---|---|---|
| `printer_type` | value | registration | 1 | a string where the SDK has `PrinterType` (`const.py`); Buddy sends its own enum (`render.cpp`) |
| `media_loaded` | telemetry | | 2 | SDK `Telemetry` (`models.py`), Buddy telemetry (`render.cpp`), Connect `telemetryPaths` (`inbound.go`): no cassette |
| `battery_percent` | telemetry | | 2 | as `media_loaded`: no battery |
| `raw_status` | telemetry | | 2 | as `media_loaded`: no raw status |
| `tape_size_mm` | kwarg | START_CONNECT_DOWNLOAD | 2 | SDK `start_connect_download` (`__init__.py`), Buddy `command.cpp` kwargs: no media size |
| `page_size` | kwarg | START_CONNECT_DOWNLOAD | 3 | as `tape_size_mm` |
| `tag_mac` | kwarg | START_CONNECT_DOWNLOAD | 15 | SDK `start_connect_download` (`__init__.py`), Buddy `command.cpp` kwargs: no address of a target inside the device |
| `machine_state` | telemetry | | 4 | as `media_loaded`; the SDK's `State` (`const.py`) is required beside it |
| `max_power` | info | | 4 | SDK `get_info` (`__init__.py`), Buddy `INFO` (`render.cpp`): limits of a printer only |
| `MODEL` | sub-key | `firmware_info` | 4 | not GRBL's (gnea/grbl wiki: `$I` has `[VER:]` and `[OPT:]` only) but the Ortur's, measured; SDK `get_info` (`__init__.py`), Buddy `INFO` (`render.cpp`), PrusaLink (`printer_polling.py`): no model name of a non-Prusa |
| `laser_mode` | info | | 4 | SDK `get_info` (`__init__.py`), Buddy `INFO` (`render.cpp`): limits of a printer only |
| `travel_x` | info | | 4 | SDK `get_info` (`__init__.py`), Buddy `INFO` (`render.cpp`): limits of a printer only |
| `travel_y` | info | | 4 | SDK `get_info` (`__init__.py`), Buddy `INFO` (`render.cpp`): limits of a printer only |
| `travel_z` | info | | 4 | SDK `get_info` (`__init__.py`), Buddy `INFO` (`render.cpp`): limits of a printer only |
| `from_line` | kwarg | START_PRINT | 4 | PrusaLink `start_print` (`prusa_link.py`), Buddy `command.cpp`: `path`, `job_id`, `tool_mapping` only |
| `HOME` | command | | 4 | SDK `Command` (`const.py`), Buddy `command.cpp`: no motion but `GCODE`, which a laser may not take |
| `UNLOCK` | command | | 4 | as `HOME` |
| `JOG` | command | | 4 | as `HOME` |
| `x` | kwarg | JOG | 4 | a kwarg of a new command |
| `y` | kwarg | JOG | 4 | a kwarg of a new command |
| `feed` | kwarg | JOG | 4 | a kwarg of a new command |
| `SET_ORIGIN` | command | | 4 | as `HOME` |
| `GO_TO_ORIGIN` | command | | 4 | as `HOME` |
| `FRAME` | command | | 4 | as `HOME` |
| `power` | kwarg | FRAME | 4 | a kwarg of a new command |
| `stream_url` | value | `config` of `/p/camera` | 5 | SDK `CameraRegister.to_payload` (`models.py`), `Camera.get_settings` (`camera.py`): no stream; the name is Prusa Connect Local's camera option (part 5) |
| `agent_id` | info | | 6a | SDK `get_info` (`__init__.py`), Buddy `INFO` (`render.cpp`): `sn` and `fingerprint` are per printer |
| `extensions` | info | | 6a | SDK `get_info` (`__init__.py`), Buddy `INFO` (`render.cpp`): nothing says what a device knows; `features` is taken, a tool's own object in Connect (`tools.go`) |
| `extensions` | kwarg | SET_SERVER_INFO | 6a | a kwarg of a new command |
| `computer` | info | | 6a | SDK `get_info` (`__init__.py`), Buddy `INFO` (`render.cpp`), PrusaLink `util.py`: no key says the computer's system, cores or memory; `network_info.hostname` names it only |
| `os` | sub-key | computer | 6a | inside a new key |
| `platform` | sub-key | computer | 6a | inside a new key |
| `bits` | sub-key | computer | 6a | inside a new key |
| `cores` | sub-key | computer | 6a | inside a new key |
| `ram` | sub-key | computer | 6a | inside a new key |
| `system` | sub-key | computer | 6a | inside a new key |
| `board` | sub-key | computer | 6a | inside a new key |
| `SET_SERVER_INFO` | command | | 6a | SDK `Command`, Buddy `command.cpp`: `SET_TOKEN` and `SET_VALUE` set one value, nothing of the server |
| `release` | kwarg | SET_SERVER_INFO | 6a | a kwarg of a new command |
| `wants` | kwarg | SET_SERVER_INFO | 6a | a kwarg of a new command |
| `lock_count` | info | | 7 | SDK `get_info` (`__init__.py`): `slots`, a count of the MMU's, the same form; no locks |
| `locks` | telemetry | | 7 | as `media_loaded` |
| `lock` | sub-key | locks | 7 | inside a new key |
| `door` | sub-key | locks | 7 | inside a new key |
| `resting_s` | sub-key | locks | 7 | inside a new key |
| `OPEN_LOCK` | command | | 7 | as `HOME` |
| `expires_at` | kwarg | OPEN_LOCK | 7 | a kwarg of a new command |
| `weight` | telemetry | | 8 | SDK `Telemetry` (`models.py`), Buddy telemetry (`render.cpp`), Connect (`inbound.go`, `tools.go`): a material's weight only |
| `weight_unit` | telemetry | | 8 | as `weight` |
| `scale_status` | telemetry | | 8 | as `weight`; the SDK's `State` (`const.py`) is required beside it |
| `NO_SUCH_LOCK` | value | machine_reason | 7 | Buddy's `MachineReason` (`planner.hpp`): no lock codes |
| `LOCK_RESTING` | value | machine_reason | 7 | as `NO_SUCH_LOCK` |
| `EXPIRED` | value | machine_reason | 7 | as `NO_SUCH_LOCK` |
| `NO_TIME` | value | machine_reason | 7 | as `NO_SUCH_LOCK` |
| `gcode_output` | event-field | FINISHED | 9 | SDK `Event` and `event_cb` (`__init__.py`, `models.py`), PrusaLink `ExecuteGcode` (`command_handlers.py`): no lines back; Buddy `FINISHED` (`render.cpp`): no data |
| `firmware_info` | info | | 9 | SDK `get_info` (`__init__.py`: `type`, a Prusa's code; `firmware`, a version only), Buddy `INFO` (`render.cpp`: `printer_type`), PrusaLink (`printer_polling.py`: `M862.2`): no model name, no M115 fields |
| `firmware_capabilities` | info | | 9 | SDK `get_info` (`__init__.py`), Buddy `INFO` (`render.cpp`), PrusaLink (`printer_polling.py`): nothing of what a firmware can do; Connect `capabilities` (`link.go`) is the server's own set, not the printer's |
| `firmware_area` | info | | 9 | SDK `get_info` (`__init__.py`), Buddy `INFO` (`render.cpp`), PrusaLink (`printer_polling.py`): no bed size or area; Connect `build_volume` (`buildvolume.go`) is the server's table of models, not sent by a printer |
| `full` | sub-key | `firmware_area` | 9 | a sub-key of a new key, Marlin's own name in the `area:` line: not searched |
| `work` | sub-key | `firmware_area` | 9 | as `full` |
| `voltage_set` | telemetry | | 11 | SDK `Telemetry` (`models.py`), Buddy telemetry (`render.cpp`), Connect (`inbound.go`): no power supply |
| `current_set` | telemetry | | 11 | as `voltage_set` |
| `voltage_out` | telemetry | | 11 | as `voltage_set` |
| `current_out` | telemetry | | 11 | as `voltage_set` |
| `power_out` | telemetry | | 11 | as `voltage_set`; Buddy's `addon_power` (`render.cpp`) is a switch, not a power |
| `voltage_in` | telemetry | | 11 | as `voltage_set` |
| `output_on` | telemetry | | 11 | as `voltage_set` |
| `output_mode` | telemetry | | 11 | as `voltage_set` |
| `protection` | telemetry | | 11 | as `voltage_set`; the SDK's `State` (`const.py`) is required beside it |
| `over_voltage_protection` | telemetry | | 11 | as `voltage_set` |
| `over_current_protection` | telemetry | | 11 | as `voltage_set` |
| `voltage_set` | kwarg | SET_VALUE | 11 | Buddy `command.cpp` and PrusaLink `command_handlers.py` `SET_VALUE` kwargs: none for a supply |
| `current_set` | kwarg | SET_VALUE | 11 | as `voltage_set` (kwarg) |
| `over_voltage_protection` | kwarg | SET_VALUE | 11 | as `voltage_set` (kwarg) |
| `over_current_protection` | kwarg | SET_VALUE | 11 | as `voltage_set` (kwarg) |
| `output_on` | kwarg | SET_VALUE | 11 | as `voltage_set` (kwarg); Buddy's `addon_power` is the XL's own USB output |
| `idn` | info | | 14 | SDK `get_info` (`__init__.py`), Buddy `INFO` (`render.cpp`), PrusaLink (`printer_polling.py`): no instrument's identification; `firmware_info` (part 9) is a Marlin's M115 fields, not one string |
| `scpi_capabilities` | info | | 16 | SDK `get_info` (`__init__.py`), Buddy `INFO` (`render.cpp`), PrusaLink (`printer_polling.py`): no list of what an instrument has; the SDK camera's `capabilities` (`camera.py`) are a camera's own settings, not the device's |
| `instrument_mode` | info | | 16 | as `scpi_capabilities`; Buddy's `SendTelemetry::Mode` (`render.cpp:177`) is how much telemetry is sent, not the device's mode |
| `stream_url` | info | | 16 | as part 5's `stream_url` (the same name, the same meaning: where the server reads a live stream); SDK `get_info` (`__init__.py`), PrusaLink (`printer_polling.py`): no stream address in `INFO` |
| `dmm_result` | telemetry | | 16 | SDK `Telemetry` (`models.py`), Buddy telemetry (`render.cpp`), Connect `telemetryPaths` (`inbound.go`): no multimeter reading; part 11's `voltage_out` is a supply's set output, not a measured value of any function |
| `dmm_statistics` | telemetry | | 16 | as `dmm_result`: no min/max/average of a reading |
| `dmm_ranges` | telemetry | | 16 | as `dmm_result`: no list of a meter's ranges |
| `dmm_temperature_unit` | telemetry | | 16 | as `dmm_result`; Buddy's temperatures carry no unit, Celsius only |
| `generator` | telemetry | | 16 | as `dmm_result`: no signal generator; part 11's keys are a supply's |
| `dmm_function` | kwarg | SET_VALUE | 16 | SDK `SET_VALUE` (`command.py`), Buddy `command.cpp` kwargs (`addon_power`, `chamber.target_temp`): no meter function |
| `dmm_auto` | kwarg | SET_VALUE | 16 | as `dmm_function` (kwarg) |
| `dmm_range` | kwarg | SET_VALUE | 16 | as `dmm_function` (kwarg) |
| `dmm_hold` | kwarg | SET_VALUE | 16 | as `dmm_function` (kwarg) |
| `dmm_relative` | kwarg | SET_VALUE | 16 | as `dmm_function` (kwarg) |
| `dmm_secondary` | kwarg | SET_VALUE | 16 | as `dmm_function` (kwarg) |
| `dmm_statistics_reset` | kwarg | SET_VALUE | 16 | as `dmm_function` (kwarg) |
| `generator_shape` | kwarg | SET_VALUE | 16 | as `dmm_function` (kwarg): no generator |
| `generator_frequency` | kwarg | SET_VALUE | 16 | as `generator_shape` (kwarg) |
| `generator_duty` | kwarg | SET_VALUE | 16 | as `generator_shape` (kwarg) |
| `generator_profile` | kwarg | SET_VALUE | 16 | as `generator_shape` (kwarg) |
| `generator_low` | kwarg | SET_VALUE | 16 | as `generator_shape` (kwarg) |
| `generator_high` | kwarg | SET_VALUE | 16 | as `generator_shape` (kwarg) |
| `generator_drive` | kwarg | SET_VALUE | 16 | as `generator_shape` (kwarg) |
| `generator_output` | kwarg | SET_VALUE | 16 | as `generator_shape` (kwarg); part 11's `output_on` is a supply's output, another device's key |
| `generator_startup` | kwarg | SET_VALUE | 16 | as `generator_shape` (kwarg) |
| `printing_file_byte` | telemetry | | 9 | SDK `Telemetry` (`models.py`), Buddy telemetry (`render.cpp`: `progress` only), Connect `telemetryPaths` (`inbound.go`: `progress`, `time_printing`, `time_remaining`): no byte of the file; PrusaLink's own name for it (`printer_adapter/job.py`), kept local there |
| `scope_state` | telemetry | | 16 | SDK `Telemetry` (`models.py`), Buddy telemetry (`render.cpp`), Connect `telemetryPaths` (`inbound.go`): no scope; "trigger" in the SDK is a camera's `TRIGGER_SCHEME` (`const.py`), "probe" in Connect a JSON probe (`tools.go`), "scope" in Buddy a `scope_guard` include (`marlin_printer.cpp`) |
| `scope_measurements` | telemetry | | 16 | as `scope_state` |
| `scope_channel` | kwarg | SET_VALUE | 16 | as `dmm_function` (kwarg): no scope |
| `scope_trigger` | kwarg | SET_VALUE | 16 | as `scope_channel`; the SDK's `TRIGGER_SCHEME` (`const.py`) is when a camera takes a photo |
| `scope_timebase` | kwarg | SET_VALUE | 16 | as `scope_channel` |
| `scope_position` | kwarg | SET_VALUE | 16 | as `scope_channel` |
| `scope_run` | kwarg | SET_VALUE | 16 | as `scope_channel`; the SDK's `START_PRINT`/`STOP_PRINT` (`const.py`) are a print job, not acquisition |
| `scope_single` | kwarg | SET_VALUE | 16 | as `scope_run` |
| `scope_force` | kwarg | SET_VALUE | 16 | as `scope_channel` |
| `scope_auto` | kwarg | SET_VALUE | 16 | as `scope_channel` |
| `scope_center` | kwarg | SET_VALUE | 16 | as `scope_channel` |
| `scope_shift` | kwarg | SET_VALUE | 16 | as `scope_channel`; "shift" in the SDK, Buddy and Connect: none for a view (searched `const.py`, `connect/command.cpp`, `inbound.go`) |
| `scope_depth` | kwarg | SET_VALUE | 16 | as `scope_channel`; the SDK has no "depth", Buddy's `event.depth` is JSON nesting (`connect/command.cpp:148`) |
| `scope_analysis` | telemetry | | 16 | as `scope_state` |
| `scope_analysis_view` | kwarg | SET_VALUE | 16 | as `scope_channel` |
| `scope_bode_setup` | kwarg | SET_VALUE | 16 | as `scope_channel` |
| `scope_bode_action` | kwarg | SET_VALUE | 16 | as `scope_channel` |
| `scope_screenshot` | kwarg | SET_VALUE | 16 | as `scope_channel` |
| `scope_calibration` | telemetry | | 16 | as `scope_state` |
| `scope_calibration_start` | kwarg | SET_VALUE | 16 | as `scope_channel`; the SDK and Buddy have no calibration command (`const.py` `Command`, `connect/command.cpp`) |
| `scope_calibration_action` | kwarg | SET_VALUE | 16 | as `scope_calibration_start` |
| `scope_calibration_take` | kwarg | SET_VALUE | 16 | as `scope_channel` |
| `scope_interleave` | kwarg | SET_VALUE | 16 | as `scope_channel` |
| `scope_interleave_watch` | kwarg | SET_VALUE | 16 | as `scope_channel` |
| `scope_output` | kwarg | SET_VALUE | 16 | as `scope_channel`; `generator_output` is GEN mode only |
