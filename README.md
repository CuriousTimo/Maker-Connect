<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo-v2-dark.svg">
    <img src="assets/logo-v2.svg" alt="Maker Connect: the house mark, MC on a square in the house colour with one corner cut off, beside the name" width="420">
  </picture>
</p>

# Maker Connect

**Website: [maker-connect.xyz](https://maker-connect.xyz)** · public beta: what works, what does not yet, and the roadmap.

**Download:** the hub and the agent, v0.5.0-beta.2, from the [releases](https://github.com/CuriousTimo/Maker-Connect/releases).

**Make devices for makers?** How a device is supported and proved, and how a loan gets it verified on real hardware: [maker-connect.xyz/manufacturers](https://maker-connect.xyz/manufacturers/).

**Your whole workbench, not just your printers.** Print farm apps manage printers; Maker Connect
brings together the machines a maker actually uses, each managed its own way today. Working now:
3D printers, DYMO and Brother label printers, cameras, a bench power supply (Riden RD6006) and a battery cell
tester (MegaCell Charger). Almost there: GRBL lasers. On the list: CNC routers
([#235](https://github.com/CuriousTimo/Maker-Connect/issues/235)) and cutting plotters
([#234](https://github.com/CuriousTimo/Maker-Connect/issues/234); Silhouette under way, [#297](https://github.com/CuriousTimo/Maker-Connect/issues/297)). Watch them live, control them,
send them files, and see how their jobs go, from a website you host yourself (a Pi, Docker, an
old laptop, a NAS): **the hub**. It runs on your own network, not in someone's cloud. Shaped so
that it could one day be hosted for many makerspaces at once.

**Keep the software you know.** Maker Connect speaks the language your programs already use, so
they reach the machines on your hub without a plugin. First up: PrusaSlicer uploads to your
printers as if the hub were OctoPrint ([set it up](https://github.com/CuriousTimo/Maker-Connect/wiki/PrusaSlicer)).

A proof of concept, in Rust. Licence: [AGPL-3.0](LICENSE).

<p align="center">
  <img src="docs/screenshots/machines.png" alt="The machines of a space, grouped by kind: an AtomX MK3 on the agent and a Prusa MINI on built-in Connect, and two DYMO label printers, each with what it does now and its state" width="860">
</p>

| | |
|---|---|
| ![A printer's Controls tab: the bed with the head where it is, X, Y and Z, temperatures, speed and flow](docs/screenshots/control.png) | ![A printer's History tab: what ran on it and its temperatures over time](docs/screenshots/telemetry.png) |
| **Control**: the bed with the head where it is, the job, moves, heating, the fan | **Telemetry**: temperatures and fans, live, with a table view |
| ![The bed mesh as a surface to turn, with its range, lowest and highest point](docs/screenshots/bed-level.png) | ![The files page: filters by type and machine, labels and G-code with their pictures, where each was printed](docs/screenshots/files.png) |
| **Bed level**: the mesh as a surface, a map and a table | **Files**: sorted and filtered by type and machine, where each was printed, removed many at once |
| ![A label printer's label tab: text, font, a QR code, and the preview of the dots that will burn on 12 mm tape](docs/screenshots/label.png) || ![The picture the hub sends to a 1.54" e-paper tag while its printer prints: the printer, PRINTING in a red band with who started it, the ready time, the file and the temperatures](docs/screenshots/etag-154.png) |
| **Label**: text, a QR code or barcode, a drawing; the preview is the dots that will burn | |
| ![A laser's control tab: the work area, the loaded job with Frame, Start burn (not yet: frame it first) and Take it off, the emergency stop, and the jog pad](docs/screenshots/laser-control.png) | ![The Materials page: filament and label tapes with their spools and cassettes, where each is, a scan box](docs/screenshots/materials.png) |
| **A laser's Control**: the loaded job is framed, then started by a person at the laser (Start burn); the emergency stop; the jog pad | **Materials**: being rebuilt on OpenPrintTag (#275) |
| ![Prepare: the laser design tool, which opens in a new tab](docs/screenshots/prepare.png) | ![The LabelWriter 450's label tab: DYMO's S0722530 roll, two labels side by side on one page, with what the PPD says about it](docs/screenshots/labelwriter.png) |
| **Prepare**: the tools that make the work; today laser design (LaserFoundry in the browser) | **LabelWriter 450**: the label drawn on the roll loaded, from DYMO Connect's catalogue |
| ![The Now page: what is busy, free and needs someone, what ends next, and the whole fleet by kind](docs/screenshots/now.png) | ![A printer's Queue tab: what waits for it, next first](docs/screenshots/queue.png) |
| **Now**: what runs, what needs someone, what ends next and who started it, the fleet by kind; also as a wall screen | **Queue**: per machine, next first; it starts by itself once the bed is clear; drag your own prints, staff move any |
| ![Space → Permissions: who may use which machine group, and the machine groups with their machines](docs/screenshots/permissions.png) | ![The About page: release and build, system, processor and memory, and Updates saying this is the newest release](docs/screenshots/about.png) |
| **Members and permissions**: roles, and who may use or operate which machine group, in one matrix | **About**: what runs where, and **Updates** with a way back, from signed releases |

## What works

Every device follows **one working reference to the letter**: the agent's ports are
translations of that reference, file by file, and each is proved against the reference itself
(the audits in [docs/audits](docs/audits/README.md), each with a checker script and a test per
row). What a port does not know, it does not guess.

**One protocol for every device.** Every machine talks to the hub the way a Prusa printer talks
to Prusa Connect: the printer side of the [Prusa Connect SDK](https://github.com/prusa3d/Prusa-Connect-SDK-Printer)
(its `websockets` branch), registration with a code over `/p/register`, then telemetry, events
and commands over the WebSocket `/p/ws`. A Prusa MINI does it with its own firmware; the agent
does it for the machines beside it, a port of the SDK itself. What the SDK has no word for (a
label printer, a laser, a Marlin printer's M115) is an extension written down part by part in
[docs/design/prusa-sdk-extension.md](docs/design/prusa-sdk-extension.md).

- **Machines report themselves.** An agent next to a machine, or the machine's own firmware,
  connects to the hub: no port to open where the machine stands. Add one with the code it
  shows. Every page updates live (server-sent events).
- **One agent per computer** drives every device plugged into it, each with its own card on the
  agent's page ([#12](https://github.com/CuriousTimo/Maker-Connect/issues/12)). Builds for Linux
  (also a Raspberry Pi), macOS and Windows are offered on the hub's **Add machine** page.
- **Prusa printers on Buddy firmware need no agent.** Their own firmware connects to the hub over
  Prusa Connect's WebSocket; the hub is the server side of that, as Buddy 8.0.2's source asks
  for it ([audit](docs/audits/buddy.md)). Registering, the machine page, moves, heating, files
  sent to the printer's USB stick and the files on it listed with details and pictures, and
  printing through the hub to the end. Tried on a Prusa MINI (Buddy 8.0.2) and a Prusa MK3.5
  (Buddy 8.0.3) ([#87](https://github.com/CuriousTimo/Maker-Connect/issues/87),
  [#306](https://github.com/CuriousTimo/Maker-Connect/issues/306)); the MK4, XL and CORE One are
  not tested yet.
- **Printers on Marlin** through the agent: a port of **OctoPrint 1.11.8**'s serial layer,
  proved against OctoPrint itself on its own virtual printer ([audit](docs/audits/octoprint-marlin.md)). Files print as jobs from the
  agent's storage, with pause, resume and stop; the terminal shows what the printer answers.
  The printer names itself with M115, so a stock printer gets its profile by itself. **Probe
  bed** measures the bed and draws the mesh as OctoPrint's Bed Level Visualizer reads it ([audit](docs/audits/bed-level-visualizer.md)). Tried on a real printer: an AtomX MK3 on Marlin 2.1.2.10.
- **Lasers (GRBL)**: a port of [LaserFoundry](https://github.com/StitchFoundry/laserfoundry)
  (v0.6.0): homing, the jog pad, Set origin and Go to origin, Frame. **A laser never starts by
  itself**: a file sent to a laser is *loaded*, framed at the laser (after every Set origin it
  is framed again), and started only by a person there with **Start burn** (permission to
  operate it, safety glasses confirmed, laser mode on). Its Stop is LaserFoundry's soft reset.
  The port is proved and was tried on a real Ortur Laser Master 2 Pro S2 (homing, jogging,
  origin, framing; no burning yet). The laser is on the agent, reporting only so far
  ([#163](https://github.com/CuriousTimo/Maker-Connect/issues/163)); its buttons and jobs through
  the agent are next ([#164](https://github.com/CuriousTimo/Maker-Connect/issues/164)).
- **Prepare: making the work.** A part of its own for the tools that turn an idea into a job
  file; what they make goes to Files, and from there to a machine. Today **laser design** in the
  browser: the hub serves our fork of LaserFoundry's web version (built without Web Serial);
  *Send to <laser>* makes the design that laser's loaded job, and links to its page to frame and
  start it. The label editor is to follow.
- **Label printers**, each with its own reference: the **DYMO LabelManager PnP** (tape) as
  [labelle](https://github.com/labelle-org/labelle) does it, and the **DYMO LabelWriter 450**
  (die-cut labels) through a port of **DYMO's own CUPS driver** with the rolls and label
  shapes of DYMO Connect's catalogue. A label printer's page draws the label at the size of
  what is loaded, with QR codes and barcodes. Both print through the agent on the real
  printers (the 450 on S0722530, two labels side by side).
- **Brother QL label printers**: the **QL-580N** and **QL-1060N** print over your network through the agent,
  as [brother_ql](https://github.com/pklaus/brother_ql) does it: text in any size, upright or
  turned, left, centred or right, plus QR codes and barcodes. Tried on a QL-580N and a QL-1060N.
- **Star TSP143IIILAN** (receipt printer, labels) over your network through the agent, as
  Star's own CUPS driver 3.16.0 and CUPS 2.4.20's `socket` backend do it; the printer's state
  during a job as CUPS's scheduler reports it. Tried on a TSP143IIILAN.
- **Cameras**: network cameras (RTSP) straight to the hub, live in the browser (go2rtc's way,
  checked frame by frame), linked to a machine or a room; an `onvif://` address is resolved to
  the camera's RTSP stream as go2rtc does it. USB webcams on the agent (nokhwa) send a still
  every 30 s by the Prusa Connect SDK's camera protocol, as PrusaLink does, and show up in
  Space → Cameras like any other camera, with live view. A webcam that is unplugged is shown as
  gone, and comes back by itself when it is plugged in again.
- **Materials**: being rebuilt on [OpenPrintTag](https://openprinttag.org), Prusa's open standard
  for the tag on a spool ([#275](https://github.com/CuriousTimo/Maker-Connect/issues/275),
  [design](docs/design/materials.md)). Spoolman's API and its stock tables are gone. A material or a spool
  gets a label from its OpenPrintTag data, with a QR code back to it, for the LabelWriter 450 or 320
  ([#330](https://github.com/CuriousTimo/Maker-Connect/issues/330)).
- **Lockers**: our own firmware on a Kincony KC868-A6 relay board as a door controller, on the Prusa
  Connect protocol. Under Space → Devices each lock has a name; who may open it follows the same groups
  as the machines; Open works from the hub; a Door log keeps who opened what. Tried on the bench:
  four cabinet locks opened from the hub ([#124](https://github.com/CuriousTimo/Maker-Connect/issues/124)).
- **Prusa printers running PrusaLink** (MK2.5, MK2.5S, MK3, MK3S) can use the hub as their Connect:
  PrusaLink's own *connect* button opens the hub's Add machine page with its code; files go into
  PrusaLink's own storage; Home is PrusaLink's `G28 X Y Z`; the bed is measured with `G28 W` and `G80`,
  as Prusa's own start G-code does, and the mesh PrusaLink reports is drawn.
- **Scales**: a DYMO M5 on the agent (a port of usbscale); its weight live on Now, Machines and its own
  page ([#131](https://github.com/CuriousTimo/Maker-Connect/issues/131)).
- **Cutting plotters**: Silhouette cutters through `mc-silhouette`, a port of inkscape-silhouette
  ([audit](docs/audits/silhouette.md)), run by the agent per job; an
  Inkscape extension, *Send to Maker Connect (Silhouette)*, sends the job to the hub. Not yet tried on a
  real cutter ([#297](https://github.com/CuriousTimo/Maker-Connect/issues/297)).
- **Bench power supplies**: a Riden RD6006W on the agent over USB (Modbus RTU, a port of riden-dongle).
  Its own page: live volts, amps and watts with a graph (All, 1h, 5m, 30s: what the open page saw), set
  the voltage (0-60 V) and current limit (0-6 A), output on (after a confirmation) and off, and
  preset M0's OVP and OCP shown, and a tripped protection (OVP, OCP, OTP) shown. Part 11 of the
  [SDK extension](docs/design/prusa-sdk-extension.md).
- **Battery cell testers**: a MegaCell Charger (firmware MCCReg V1.0.2) on the agent over the LAN (a port
  of megacnc). Its own page: all 16 slots every 5 seconds, with state, voltage, current, charge and
  discharge capacity, ESR, temperature as the charger sends it, runtime and cycles, and per slot a graph
  of V, mA and °C over the slot's whole running measurement. Each **measurement** (from 50 mA until the
  cell is taken out, as megacnc) is kept with a report: capacities, ESR, duration, one V/A/°C graph,
  the phases, the cell's ID. It downloads as [Battery Data Format](https://github.com/battery-data-alliance/battery-data-format)
  (`.bdf.csv` with its metadata file), checked with BDF's own validator in CI
  ([#296](https://github.com/CuriousTimo/Maker-Connect/issues/296)). A capacity test is started per slot from the hub
  ([#295](https://github.com/CuriousTimo/Maker-Connect/issues/295)). A tested cell gets a receipt on the Star TSP143 or a sticker for the
  LabelWriter 320, with a QR code to its report ([#329](https://github.com/CuriousTimo/Maker-Connect/issues/329)). Part 12 of the SDK extension.
- **E-paper tags**: a 2.13" or 1.54" tag next to a printer shows its state: what it does, the file and
  its temperatures. Through the agent and an ESP32-C6 running [OpenEPaperLink](https://github.com/OpenEPaperLink/OpenEPaperLink);
  which printer a tag shows is chosen on Space → Displays ([#316](https://github.com/CuriousTimo/Maker-Connect/issues/316)).
- **Files, jobs and queues.** Drop G-code or a label on Files; the hub reads what the slicer
  wrote and offers only the machines it fits (and says why not, also when you lack
  permission). Printers have a queue that starts by itself once the bed is clear; lasers take
  one loaded job, no queue.
- **Binary G-code (`.bgcode`)**: Prusa's own [libbgcode](https://github.com/prusa3d/libbgcode)
  ported to Rust, byte-identical to the original ([audit](docs/audits/libbgcode.md)). The hub reads
  a `.bgcode`'s print time, filament, temperatures and thumbnail. Buddy printers take it as it is;
  a Marlin printer on the agent gets it converted to plain G-code. Tried on a Prusa MINI and an
  AtomX MK3.
- **PrusaSlicer sends to the hub as to OctoPrint**, without a plugin. Per printer, a *physical
  printer* with host type **OctoPrint**, the address `http://<hub>/octoprint/<machine id>/` (the id
  is in the address of the printer's page) and a space API token as its API key. **Upload** puts
  the file in Files; **Upload and print** puts it on the printer and starts it, and a busy printer
  gets it in its queue. The hub answers as **OctoPrint 1.11.8** does, checked row by row against
  OctoPrint's own code; every difference is in the [audit](docs/audits/octoprint-upload.md). Tried
  on a Prusa MINI and an AtomX MK3, `.bgcode` included. Setup, and what happens to a name already
  on the printer's stick: the wiki's
  [PrusaSlicer](https://github.com/CuriousTimo/Maker-Connect/wiki/PrusaSlicer).
- **Machine pages**, laid out after Prusa Connect: a head with live chips (nozzle, bed, speed,
  flow) and **Set ready**; tabs Now, Queue, Controls, Files, Cameras, Machine, History, and
  Advanced (terminal, bed level); a state that says what it does (printing, loaded, cooling,
  take the print).
- **331 machine profiles of 99 brands** (3D printers mostly from Marlin's and Klipper's configurations, lasers from LaserFoundry's own preset list), listed in the wiki's [Supported Machines](https://github.com/CuriousTimo/Maker-Connect/wiki/Supported-Machines).
- **Updates with a way back**: signed releases, a trial on a copy of the database, and back by
  itself if the new build does not confirm. Agents update the same way, from the hub's Instance
  page or from their own page; the hub and each agent show whether they fit each other.
- **One agent, many devices**: add a device on the agent's page by its type, more than one of a
  kind where its driver can tell them apart (two Brother QLs, two Riden supplies, …); each has
  its own folder and its own place at the hub.

## Supported devices

Per model, with its proof (verified on hardware, same driver but not tested, planned): [maker-connect.xyz/hardware](https://maker-connect.xyz/hardware/), made from [docs/hardware.json](docs/hardware.json).

| Devices | How they connect | The one reference | On real hardware |
|---|---|---|---|
| **Prusa MINI** (Buddy 8.0.2) | Its own firmware, Prusa Connect's WebSocket: no agent | Buddy 8.0.2 | Yes: a MINI on Buddy 8.0.2 |
| **Prusa MK3.5** (Buddy 8.0.3) | Its own firmware, Prusa Connect's WebSocket: no agent | Buddy 8.0.2 | Yes: an MK3.5 on Buddy 8.0.3 |
| **3D printers on Marlin** | Agent, USB serial (Linux and macOS; Windows in CI, not yet with a printer) | OctoPrint 1.11.8; Bed Level Visualizer 1.1.2 for the mesh | Yes: an AtomX MK3 on Marlin 2.1.2.10 |
| **DYMO LabelManager PnP** (tape) | Agent, USB HID: no driver | labelle | Yes |
| **DYMO LabelWriter 450** (labels) | Agent, USB: no driver | DYMO's CUPS driver 1.4.0, DYMO Connect's catalogue | Yes |
| **Brother QL-580N, QL-1060N** (labels) | Agent, over the network | brother_ql `0dee94b` | Yes: a QL-580N and a QL-1060N |
| **Star TSP143IIILAN** (receipt printer, labels) | Agent, over the network | Star CUPS Driver 3.16.0, CUPS 2.4.20 | Yes: a TSP143IIILAN |
| **Network cameras** (RTSP, ONVIF) | Straight to the hub | retina, go2rtc | Yes: an LSC Smart Connect camera |
| **Riden RD6006W** (bench power supply) | Agent, USB serial (Modbus RTU) | riden-dongle `1ebbc76` | Yes: an RD6006W on firmware 1.36 |
| **MegaCell Charger** (cell tester) | Agent, over the LAN (HTTP) | megacnc `1d4ea31` | Yes: a MegaCell Charger on MCCReg V1.0.2 |
| **USB webcams** (stills and live view) | Agent, USB (V4L2 on Linux) | PrusaLink's camera driver and the Connect SDK's camera protocol; nokhwa for the capture | Yes: a Logitech C270 |
| **DYMO M-series scales** | Agent, USB HID | usbscale `9ed1cb5` | Yes: a DYMO M5 (#131) |

Experimental: **laser jobs** (LaserFoundry v0.6.0; engraving not yet tried, #164), the **Prusa MK3
family on the agent** (PrusaLink, not yet tried on a printer, #79; a printer running PrusaLink itself
works with the hub as its Connect) and **Silhouette cutters** (inkscape-silhouette `d3c97e4`, not yet
tried on a real cutter, #297). **Klipper** through Moonraker connects by itself,
not yet checked against Moonraker nor tried on a real printer (#9).

| The agent runs on | Build | On real hardware |
|---|---|---|
| Linux ARM64: Raspberry Pi 4 and 5, Orange Pi Zero3 | `linux-aarch64` | Yes: a Raspberry Pi |
| macOS, Apple silicon | `macos-aarch64` | Builds; Windows and macOS are tried again before the first release (#141) |
| Windows 10/11, x64 | `windows-x86_64.exe` | Not yet (#141) |

Every machine with a profile, by brand: the wiki's
[Supported Machines](https://github.com/CuriousTimo/Maker-Connect/wiki/Supported-Machines).

## Try it

**On Proxmox VE**, one line in the Proxmox shell makes a Debian 13 container with the hub, PostgreSQL 17
and TimescaleDB in it, and an `update` command inside it
([scripts/proxmox-hub.sh](scripts/proxmox-hub.sh), the way the community-scripts.org scripts work; the wiki's
[Proxmox](https://github.com/CuriousTimo/Maker-Connect/wiki/Proxmox) page has the questions it asks):

```sh
bash -c "$(curl -fsSL https://raw.githubusercontent.com/CuriousTimo/Maker-Connect/main/scripts/proxmox-hub.sh)"
```

On any other Debian 13 machine, [scripts/hub-install.sh](scripts/hub-install.sh) does the inside part alone.

From a [hub release](https://github.com/CuriousTimo/Maker-Connect/releases) (`hub-v…`):
download the hub for the computer it will run on (macOS, Windows, Linux on a PC, a NAS or a Raspberry Pi),
unpack it and start it in its folder:

```sh
./maker-connect-hub                            # http://localhost:8460
```

The agent has releases of its own (`agent-v…`).
Printer profiles and filaments are inside the hub. The data is a PostgreSQL 17 database (TimescaleDB's image
`timescale/timescaledb:2.32.0-pg17`), given as `DATABASE_URL` (in the environment: never on the command line, where anyone on the computer can read it) with the hub's own login `maker_connect_hub` (the roles and the restore template come from [scripts/db-roles.sql](scripts/db-roles.sql), run once per server by its superuser; the database is owned by `maker_connect_owner`; the hub refuses a login that is a superuser or owns tables), and the folders
`maker-connect-files/` and `-dumps/` beside `--db /somewhere/maker-connect.db` (the
folder it starts in unless said). The hub dumps the database (`pg_dump`) every night and before an
update into `maker-connect-dumps/` (only for its own user), keeping the last 7 of each
(`--keep-dumps`, our choice); `pg_dump`, `pg_restore` and `psql` must be of the server's version, found on `PATH` (where the
computer has none, as a Raspberry Pi on Debian 11: built from PostgreSQL's source, see
[docs/pi-hub.md](docs/pi-hub.md); `--pg-command` can name a prefix that runs them elsewhere, such as
`docker exec -i -e PGPASSWORD <container>`, which gives the hub the rights of Docker). To upgrade, stop it, unpack the new
release over the old one, start it: the archive holds no data. Or update from **About → Updates**
(Linux and macOS): it dumps the database, tries the new build on a copy restored from that dump, and
goes back by itself, database and build together, if the new build does not work. A Pi set up this
way (the database's container, the hub as a `systemd --user` service): [docs/pi-hub.md](docs/pi-hub.md).
On macOS, the first time: `xattr -d com.apple.quarantine
maker-connect-hub` (the builds are not signed by Apple; the releases are signed with Maker
Connect's own key, which the updates check).

From the source:

```sh
cargo run -p maker-connect-hub                 # http://localhost:8460
cargo run -p maker-connect-hub --features dev-virtual   # with virtual machines: POST /virtual
```

`dev-virtual` adds machines simulated in the hub (`POST /virtual` with `profile=prusa/mk3s`, as an
admin), for development and the demo hub; release builds leave it off.

Then **Add machine** (the ＋ next to "Machines" in the sidebar). A Prusa with built-in Connect
gets a settings file for its USB stick with this hub's address, then you enter the code it shows.
A machine on USB gets the agent:

```sh
./maker-connect-agent                          # its page: http://<this computer>:8470
```

On the agent's page, give the hub's address and switch on the device that is plugged in (a DYMO
LabelManager PnP, a LabelWriter 450, a Marlin printer with its serial port): it shows a code,
which you enter on the hub's Add machine page. USB webcams have a tab of their own, Cameras:
switch it on and enter its code the same way; each webcam then appears in the hub under
Space → Cameras, where you name it and link it to a machine or a room. [Getting Started](https://github.com/CuriousTimo/Maker-Connect/wiki/Getting-Started)
in the wiki goes through it, [The Agent](https://github.com/CuriousTimo/Maker-Connect/wiki/The-Agent)
has the rest.

## Wiki

Guides and designs live in the [wiki](https://github.com/CuriousTimo/Maker-Connect/wiki):
getting started, the agent, lasers, label printers, materials, machine profiles; the designs
for devices behind smart plugs, a multi-tenant hub, and consumables and stock; and the
roadmap.

## How it is built

| Part | What |
|---|---|
| **hub** (`crates/hub`) | The website and the API: one binary over a Postgres database, uploaded files on disk. Every record belongs to a space |
| **agent** (`crates/agent`) | Next to machines: one program for several devices, each linked to the hub as its own Prusa Connect printer, each running one of the engine's ports; a small page of its own (`:8470`) |
| **connect-sdk** (`crates/connect-sdk`) | A port of Prusa-Connect-SDK-Printer (`dea3ad5`): registration, the WebSocket, telemetry, events, commands, downloads |
| **gcode-metadata** | A port of what the SDK uses: prusa3d/gcode-metadata (`7d8f25d`) |
| **engine** (`crates/engine`) | The ports, one per device, each a translation of its one reference (OctoPrint, labelle, DYMO's CUPS driver, LaserFoundry, usbscale, riden-dongle, megacnc) |
| **system** (`crates/system`) | What the computer a hub or an agent runs on is, for the About pages |
| **grbl** (`crates/grbl`) | GRBL machines (lasers), on LaserFoundry's `laserfoundry-device` and `laserfoundry-gcode`; used by the agent |
| **label** (`crates/label`) | Labels as rasters (PNG in, dots out), and the DYMO LabelManager's protocol over USB HID |
| **protocol** (`crates/protocol`) | What agents and the hub say to each other |
| **update** (`crates/update`) | Updating itself, for the hub and the agent: releases checked against the release key, a trial, and the way back; `examples/release-key.rs` makes the key and signs a release |
| **import** (`crates/import`) | Makes machine profiles and the filament catalogue (`filaments/`) from other projects' data (Marlin's example configurations, Klipper's printer configurations, PrusaSlicer's profiles) and the wiki's list of machines: `scripts/import-profiles.sh` |

The tools that make the jobs stay the makers' own: PrusaSlicer and Cura for printers,
LaserFoundry for lasers (also in the browser, served by the hub). Maker Connect takes it from
the file on. Before a commit, `scripts/check.sh` runs the CI checks and every audit's checker. See
[docs/api/integrations.md](docs/api/integrations.md), also for label printers.

## Signing in

Every page and API needs someone signed in; machines prove who they are with their own tokens
(agents, Prusa printers, Moonraker). On a fresh install the hub prints a **setup code** at
start: open it in a browser, and the first account (with that code) runs the server and owns
the first space, which it names. Passwords are kept as Argon2id hashes, sessions as hashes of a
random token in an HttpOnly cookie; a change must come from the site's own pages, and guessing
is slowed down and then refused for a while. Locked out:

```sh
maker-connect-hub reset-password <name> --db maker-connect.db
```

prints a new password and signs that account out everywhere. Behind a proxy with TLS, pass
`X-Forwarded-Proto: https` so the cookie is marked `Secure`.

**Organisations, spaces and roles.** An organisation (a makerspace, a club, a maker at home)
has one or more spaces (its locations, its workshops); every space and organisation has its
own id under the hood, apart from its name. Someone in the organisation is in all its
spaces; someone can also be in one space only. Roles: *owner*, *admin* (machines, members,
tokens), *member* (files, materials, machines), *guest* (looks only). A new machine needs
**permission** (a machine can also be open to every member). An admin gives it per machine
or per **machine group** ("3D printers": every printer in it, also those added later); the
most a member has counts. A member may only *use* it (jobs, labels) or *operate* it (also move, heat,
G-code) as far as an admin gave them, until a date if one is set. New people come in by an
**invite link** (a week, once; no email needed). Everything on the **Space** page, with the
space's **audit log** (who changed what).

**API tokens** (Space page) act in a space with a role: `Authorization: Bearer mct_…`, or in the
address for clients that send no headers: `http://maker-connect.local:8460/t/mct_…/…`.

Programs that make the work (a laser program such as LaserFoundry, a slicer, a script) send
finished files to a space with such a token: [docs/api/apps-api.md](docs/api/apps-api.md). The file
waits in Files with its machine chosen; nothing starts by itself.

## A Stream Deck for quick management and overview (work in progress)

> **Built in the agent, read-only:** the deck shows what the agent's own page shows of its devices; no key
> acts on a machine yet, and it does not talk to the hub. Tried on a Stream Deck Original V2 on macOS.
> The pictures below are renders of the demo with made-up data; the weigh station is still an idea. Plans and open questions are in
> [#190](https://github.com/CuriousTimo/Maker-Connect/issues/190) and the wiki's
> [Stream Deck](https://github.com/CuriousTimo/Maker-Connect/wiki/Design:-Stream-Deck) page.

An Elgato Stream Deck for quick management and overview, through our fork
[deckhand](https://github.com/CuriousTimo/deckhand): keys that show at a glance what the machines do and
let you act on them in one press; the lockers; and a weigh station
at the desk that scans a spool, weighs it into Materials and books the filament used on the member's
badge.

Printers on the deck (render) | The weigh station (idea)
---|---
![Idea: a Stream Deck showing printers, one in error](https://raw.githubusercontent.com/wiki/CuriousTimo/Maker-Connect/images/streamdeck-demo-5-printers-blink.png) | ![Idea: a Stream Deck as a weigh station: the spool on the scale, the grams used, a badge, Save](https://raw.githubusercontent.com/wiki/CuriousTimo/Maker-Connect/images/streamdeck-demo-7-weigh.png)

## Not yet

- **Laser jobs** are experimental: homing, jogging and framing are tried, engraving is not
  ([#164](https://github.com/CuriousTimo/Maker-Connect/issues/164)).
- **Marlin printers** print through the agent on Linux (tried on the .67), several on one agent. On Windows the agent's tests
  pass in CI, but it is not yet tried with a printer
  ([#185](https://github.com/CuriousTimo/Maker-Connect/issues/185)). Printing from the printer's own SD card works too.
- **Prusa MK3 family** on the agent is experimental: compared with PrusaLink
  ([audit](docs/audits/prusalink-port.md)), not yet tried on a printer
  ([#79](https://github.com/CuriousTimo/Maker-Connect/issues/79)).
- **DYMO scales**: unplugging a scale or switching it off is not yet tried
  ([#131](https://github.com/CuriousTimo/Maker-Connect/issues/131)).
- **Silhouette cutters** are experimental: not yet tried on a real cutter
  ([#297](https://github.com/CuriousTimo/Maker-Connect/issues/297)).
- **Riden supplies over their Wi-Fi dongle** (Modbus TCP); USB only for now
  ([#294](https://github.com/CuriousTimo/Maker-Connect/issues/294)).
- **Cells as their own record** (BattINFO).
- **Klipper** on a real printer ([#105](https://github.com/CuriousTimo/Maker-Connect/issues/105)).
- **The agent on Windows and macOS**: both run; a release for them, and what still differs, in
  [#141](https://github.com/CuriousTimo/Maker-Connect/issues/141).
- **Buddy printers**: Load/Unload filament ([#215](https://github.com/CuriousTimo/Maker-Connect/issues/215)),
  cancel objects ([#213](https://github.com/CuriousTimo/Maker-Connect/issues/213)) and an MMU or several
  tools ([#211](https://github.com/CuriousTimo/Maker-Connect/issues/211)).

The open work, in order: the [roadmap](https://github.com/CuriousTimo/Maker-Connect/issues/144). Values marked `# check` in the
profiles are not yet confirmed on the machines.

**Safety:** a laser and a heated printer can start a fire. Frame a laser job, wear the
glasses, and stay with a running machine. The jog pad keeps the laser off, but it moves a real
head: home first, and keep hands out of the work area.

## References and credits

- [LaserFoundry](https://github.com/StitchFoundry/laserfoundry) (MIT OR Apache-2.0): its
  `laserfoundry-device` and `laserfoundry-gcode` crates drive GRBL lasers here, as a dependency;
  the laser design page is our fork of its web version
  ([CuriousTimo/laserfoundry](https://github.com/CuriousTimo/laserfoundry), branch `maker-connect`).
- DYMO's CUPS driver 1.4.0 (GPL-2.0 or later) and CUPS 2.4.20 (Apache-2.0): ported for the
  LabelWriter 450; DYMO Connect's label catalogue read for its rolls.
- [usbscale](https://github.com/erjiang/usbscale) (GPL-3.0): the DYMO scale's reports.
- [riden-dongle](https://github.com/morgendagen/riden-dongle) (MIT) and modbus-esp8266 (BSD-3-Clause):
  ported for the Riden RD6006's registers and Modbus RTU.
- [megacnc](https://github.com/alex3dbros/megacnc) (GPL-3.0): its charger client and poller, ported for
  the MegaCell Charger.
- [Battery Data Format](https://github.com/battery-data-alliance/battery-data-format) (Apache-2.0): the
  export of a cell tester's measurements, checked with its validator batterydf 0.2.0.
- [retina](https://github.com/scottlamb/retina) (MIT OR Apache-2.0) for RTSP, and
  [go2rtc](https://github.com/AlexxIT/go2rtc) (MIT) for live video in the browser.
- [nokhwa](https://github.com/l1npengtul/nokhwa) (Apache-2.0) for USB webcams, and FFmpeg's
  `mjpeg2jpeg` (LGPL-2.1 or later) for their missing Huffman tables.
- [OctoPrint](https://github.com/OctoPrint/OctoPrint) (AGPL-3.0): its serial layer is ported
  for Marlin printers.
- [libbgcode](https://github.com/prusa3d/libbgcode) (AGPL-3.0) with heatshrink (ISC): the read
  side of binary G-code, ported.
- The [Prusa Connect SDK](https://github.com/prusa3d/Prusa-Connect-SDK-Printer) (printer side,
  "Freeware" in its `setup.py`) and [PrusaLink](https://github.com/prusa3d/Prusa-Link): the
  agent's link to the hub is a port of the SDK, with PrusaLink as the example of using it.
  Prusa-Firmware-Buddy (GPL-3.0 code) and Prusa's self-hosted Prusa Connect: read for the
  protocol's both sides (the Connect server is read, not ported).
- [gcode-metadata](https://github.com/prusa3d/gcode-metadata) (LGPL-2.0 or later): ported, as
  the SDK uses it. The SDK's file watching (`inotify_simple`) is not ported: the agent watches
  through the crate [notify](https://github.com/notify-rs/notify) (CC0-1.0) on every OS.
- [OctoPrint-BedLevelVisualizer](https://github.com/jneilliii/OctoPrint-BedLevelVisualizer)
  1.1.2: its reading of a printer's mesh, ported for Probe bed.
- [thermal-label](https://thermal-label.github.io/) (MIT): the DYMO LabelManager's protocol and
  its media list; [labelle](https://github.com/labelle-org/labelle) (Apache-2.0) for the same
  protocol in practice. Notes: [docs/api/integrations.md](docs/api/integrations.md).
- [Marlin's example configurations](https://github.com/MarlinFirmware/Configurations)
  (GPL-3.0): the facts (sizes, temperatures, names) the 3D printer profiles are made from.
- [Klipper's printer configurations](https://github.com/Klipper3d/klipper/tree/master/config)
  (GPL-3.0): the same facts for the printers Marlin's examples do not have.
- [PrusaSlicer's vendor profiles](https://github.com/prusa3d/PrusaSlicer-settings-prusa-fff)
  (shipped with [PrusaSlicer](https://github.com/prusa3d/PrusaSlicer), AGPL-3.0): the facts
  (type, density, empty spool, temperatures, price) the filament catalogue is made from.
- [qrcode](https://crates.io/crates/qrcode) and [barcoders](https://crates.io/crates/barcoders)
  (both MIT OR Apache-2.0): QR codes and barcodes on labels.

`reference/` holds read-only clones of these projects for study; it is not part of this
repository. Maker Connect is independent of the makers of the machines and software it names.
