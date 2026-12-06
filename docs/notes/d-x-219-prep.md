# D-X #219 prep: agent modules become instances

Read-only prep for #218 / #219 / #221 (and where #220 touches it). Code at `main` d6dcaa7; refreshed at `main` 4774555 (section 0).
Reference for "one connection per printer": PrusaLink `3eb1917` (pin), `prusa/link/multi_instance/`; section 2's lines re-checked there, unchanged.
Nothing here is decided; section 5 holds the owner's questions.

Note: the issue texts cite `crates/agent/src/main.rs:624-633` for `Kind::ALL`; at d6dcaa7 that is
`:94-109` (`Kind::ALL`) and `:132-149` (`Kind::folder`). The line numbers below are d6dcaa7's.


## 0. Refresh at `main` 4774555

Section 1's line numbers are d6dcaa7's; at 4774555 they moved as below. Section 2's PrusaLink lines were
re-checked at `3eb1917` and hold (`const.py:27-30`, `:25`, `:35-40`, `:42-43`; `config_component.py:65-80`,
`:145-182`, `:212-217`, `:219-246`, `:311-351`, `:353-416`; `util.py:271` `ID_SERIAL_SHORT`, `:275` `VALID_SN_REGEX`).

**`crates/agent/src/main.rs`, one per kind, at 4774555:**
- `Kind::ALL` `:98-114`: 15 kinds (`Lw330`, `Lw400`, `Ql580n`, `Ql1060n`, `Tsp143` added since d6dcaa7).
- `printer_type` `:117-135`, `folder` `:138-156`, `title` `:158-177`, `extensions` `:180-246`, `port` `:268-330`: one arm per kind.
- `brother` `:248-251`, `labelwriter` `:253-256`, `serial` `:258-261`: kind groups.
- `Tsp143::new(&s.host)` `:318`; Brother `BrotherQl::new(model, host)`: already one device per settings (host typed on the page).
- The page: `device = agent.kind.folder()` `:2554` (form ids, `data-live` keys); Cameras nav/tab `:2893`, `:2901`; `deck_snapshot` short labels `:3115-3140`; groups `:3181-3214`; `cameras_page` `:3298-3333`.
- Startup over `Kind::ALL` `:864-877`; test `each_device_its_own_settings_file` `:3740-3760`.

**New since d6dcaa7:**
- `crates/agent/src/update.rs` (#57): agent-wide, not per device. `UNDER_WAY` `:36` (one update at a time), `ON_TRIAL` `:39`
  (confirmed when any device reaches the hub, `reached_hub`), the handover restarts the whole process. #219: an
  `UPGRADE` to any instance updates them all; keep it one guard per process.
- `crates/agent/src/server_info.rs` (#53): per device (`Agent.server`, cleared when that device's socket drops).
  #219: already per instance.

## 0b. Built (#219, lane d-x-219)

- `crates/agent/src/instances.rs`: `devices.ini` (`[hub]` + `[devices]`, a folder per line); folder `<kind folder>-<n>`; next number past the highest listed (`_get_highest_printer_number`, `config_component.py:212-217`, computed from the printers configured now) and past any folder still on disk. First start after #219: the old kind folders that were on or registered become the list as they are (instance 1); unused ones are not devices.
- Kind read from `[printer] type` (`Settings::read`, `Kind::from_type`); the page's id is the folder name (`Agent::id`); title = kind title, plus its number from 2 on.
- Page: "Add device" (type list), "Remove device…" (confirm; folder deleted, hub registration left alone).
- **Known limit, one per agent** (`Kind::one_only`, shown on the page): Marlin (OctoPrint port statics, section 1; PrusaLink runs one process per printer, `const.py:42-43`: one process per Marlin is a later step), Cameras (`config_component.py:330`, `:346`), PnP (labelle `devices[0]`), LabelWriters (`DEVICE_URI` by model, #220), Scale (`UsbScale::new(None)`), Cutter (not checked). Many allowed: Laser, Riden (`serial_ports::find`), MegaCell, Brother QL, Star (typed address).

## 1. Every one-per-kind assumption

### crates/agent/src/main.rs

| Line | What | Why it assumes one per kind |
|---|---|---|
| 61-91 | `enum Kind` | a kind is the device; no instance id anywhere |
| 94-109 | `const ALL: [Kind; 14]` | the list of devices is the list of kinds, fixed at compile time |
| 131-149 | `fn folder(self) -> &'static str` | "Its folder under the agent's: its settings file and its labels' storage." One fixed name per kind |
| 151-169 | `fn title` | the card's title is the kind's; two instances would show the same title (also used in the log, `:747`, and the banner, `:2705`) |
| 374-375, 398 | `Settings { printer_type: &'static str }`, `Settings::load(dir, printer_type)` | the type is given from the kind, not read from the file (`[printer] type` is written, `:440-441`, never read back, `:415-427`) |
| 566-569 | `struct Agent { kind, dir }`, doc "Its own folder (`Kind::folder`)" | an `Agent` is per device already; only its `dir` comes from the kind |
| 738-743 | `serial_log::set_logs_folder(&self.dir.join("logs"))` | sets a process-wide handler (see engine below): a second Marlin moves the first one's `serial.log` |
| 247-254 | `octoprint::settings::configure(...)` | "Taken once per agent run (OctoPrint's settings are made once too)": the second Marlin's `[octoprint]` is ignored (`log::debug!("[octoprint] settings were given already; kept as they are")`) |
| 275 | `Kind::Scale => UsbScale::new(None)` | "the one HID device with usage page 0x8D": no device chosen |
| 236 | `Kind::Pnp => DymoPnp::new()` | no device chosen; labelle's `find_and_select_device` takes `devices[0]` (engine below) |
| 237-240 | `LabelWriter450::new()` etc. | no device chosen; the fixed `DEVICE_URI` (engine below) |
| 281-283 | `Kind::Cutter => Silhouette::new(cutter::program())` | no device chosen (not checked what `mc-silhouette` does with two cutters) |
| 818-825 | `Kind::ALL.into_iter().map(|kind| dir.join(kind.folder()))` | the startup loads exactly one folder per kind |
| 827-831 | `Kind::ALL.into_iter().zip(loaded)` | one `Agent` per kind |
| 2162-2177 | `share_hub` | works on any list; no kind assumption (fine) |
| 2187-2189 | POST: `devices.iter().find(|d| d.kind.folder() == f)` | the form's `device` field is the kind's folder: the form names a kind, not an instance |
| 2192-2200 | `/hub` writes every device's file | fine for N |
| 2428 | `shape: format!("{}:...", agent.kind.folder(), ...)` | the live page's shape keyed by kind folder |
| 2554 | `device = agent.kind.folder()` | every card's form ids (`module-{device}`), `data-live` keys and hidden `device` field |
| 2807 | `live()`: `let f = d.kind.folder()` | `/events` keys `{f}.state`, `{f}.hub`, ...: two instances of a kind would overwrite each other |
| 2893, 2901 | nav count and Cameras tab by `d.kind == Kind::Cameras` | Cameras is treated as one device |
| 2972-2974 | `hub_target`: `devices[0].settings()` | the first device stands for the agent's hub (fine while one hub per agent) |
| 3115-3140 | `deck_snapshot`: `short:` per kind (`"LW450"`, `"Marlin"`, ...), `title: d.kind.title()` | two instances get the same key label on the Stream Deck |
| 3181-3214 | `page`: groups by `group(d.kind)`, `rows.len()` | fine for N (counts become right) |
| 3217-3218 | `cameras_page`: `.filter(|d| d.kind == Kind::Cameras)` | one cameras device |
| 3617-3640 | test `each_device_its_own_settings_file`: `Kind::ALL.map(|k| (k.folder(), k.printer_type()))` | pins the fixed folders |
| 4062-4074 | test `turn_on_and_off_on_every_card`: `for kind in Kind::ALL`, `let device = kind.folder()` | pins the folder as the card id |

Kind-dispatch lines that are **not** one-per-kind (they branch on what a device is, and stay as they are
for instances): `:919-940`, `:980-992`, `:1259`, `:1441`, `:1525-1535`, `:1649-1826`, `:1902-2042`,
`:2307-2327`, `:2452-2468`, `:2501-2520`.

### Process-wide state in the engine ports (one per process, not per device)

| File:line | What |
|---|---|
| `crates/engine/src/ports/octoprint/settings.rs:107`, `:122-126` | `static INSTANCE: OnceLock<Settings>`; `configure` is `INSTANCE.set(settings).map_err(|_| config)`: once per process |
| `crates/engine/src/ports/octoprint/serial_log.rs:47`, `:60-69` | `static HANDLER: Mutex<Handler>`; `set_logs_folder` sets `h.base_filename = Some(folder.join("serial.log"))` for the whole process |
| `crates/engine/src/ports/octoprint/events.rs:125` | `static INSTANCE: OnceLock<Arc<EventManager>>`: one event manager for all Marlins (OctoPrint has one per process too; not checked whether events of two printers would mix) |
| `crates/engine/src/ports/octoprint/plugin.rs:43` | `static INSTANCE: OnceLock<PluginManager>` (same remark) |
| `crates/engine/src/ports/dymo_cups/stderr.rs:10-13` | `thread_local!` `LINES`, `CALLBACK`: per thread, so fine if each LabelWriter port runs its own thread (not checked) |
| `crates/agent/src/main.rs:521-527` | `AGENT_ID`, `WG`, `DECK`: per agent on purpose (part 6a: "the same for all its devices") |
| `crates/agent/src/wireguard.rs:34` | `LOCAL_HUB`: per agent on purpose |

### How each port picks its device today

| Port | File:line | Picks |
|---|---|---|
| Marlin, laser, Riden | `crates/agent/src/main.rs:309-317`, `crates/agent/src/serial_ports.rs:206-...` | the chosen USB device: "the same serial number at the same place; else its serial number, when no other device of its kind has it; else its place; else the only device of its kind. Never a guess between two." Already per instance |
| LabelWriter 450/320/330/400 | `crates/engine/src/ports/dymo_cups/port.rs:33-38`, `cups/usb_backend.rs:740-743` | `DEVICE_URI = "usb://DYMO/LabelWriter%20450"`; `find_device(manufacturer, model)`: "`print_cb`'s match without serial number and interface". First match wins: two of one model cannot be told apart |
| LabelManager PnP | `crates/engine/src/ports/labelle/device_manager.rs:101-115` | `find_and_select_device(None)`: `Ok(devices[0].clone())`, "sorted by hash" |
| Scale | `crates/engine/src/ports/usbscale/port.rs:44-45` | `UsbScale::new(None)`: "`--port` as given, or the one device with usage page 0x8D" — a `port` argument exists, unused by the agent |
| Brother QL | `crates/agent/src/main.rs:285-294`, `:2317-2327` | the identifier typed on the page (`usb://...` or `tcp://...`): already per instance |
| MegaCell | `crates/agent/src/main.rs:277-279`, `:2310-2316` | the IP typed on the page: already per instance |
| Cutter | `crates/agent/src/main.rs:281-283` | nothing chosen; not checked how `mc-silhouette` picks |
| Cameras | `crates/agent/src/cameras.rs:19` | "The configurator's ini is `cameras.ini` in the device's folder"; one cameras device holds all cameras |

### Docs that name the fixed folders

- `docs/design/wire.md:258`: "the PnP's in `dymo/`, the 450's in `labelwriter-450/`, each with its own `labels/` storage."

## 2. What the reference does (PrusaLink 1424f4a, multi_instance)

PrusaLink runs **one PrusaLink process per printer**, each with its own config file, its own data
folder and its own serial port symlink; a manager keeps the list.

- One entry per printer, numbered: `prusa/link/multi_instance/const.py:27-28`
  `PRINTER_NAME_PATTERN = "printer{printer_number}"`, `PRINTER_FOLDER_NAME_PATTERN = "PrusaLink{number}"`;
  `:30` `CONFIG_PATH_PATTERN = "/etc/prusalink/prusalink{number}.ini"`.
- The list lives in one file: `const.py:25` `MULTI_INSTANCE_CONFIG_PATH = "/etc/prusalink/multi_instance.ini"`;
  each section holds `("number", int, ...)`, `("serial_number", str, ...)`, `("config_path", str, ...)`
  (`config_component.py:72-76`).
- `configure_instance` (`config_component.py:145-182`), in this order:
  - `:149` `symlink_path = self._create_udev_rule(printer, printer_number)`
  - `:152-153` "save multi_instance_config first / we rely on it for deleting the config stuff if anything fails"
  - `:161-165` the data folder: `PRINTER_FOLDER_NAME_PATTERN.format(number=printer_number)` under `self.user_info.pw_dir`
  - `:168-172` `self._create_printer_config(printer_number=printer_number, serial_port=symlink_path, data_folder=data_folder, config_path=config_path)`
  - `:174-182` on any exception: `self.remove_printers(numbers_to_remove=[printer_number])`, `self._drop_leftovers(printer_number)`, `raise`.
- The device is tied by its USB serial number through a udev symlink, not by port name:
  `const.py:35-40` `RULE_PATTERN = 'SUBSYSTEM=="tty", ' 'ATTRS{{idVendor}}=="{vendor_id}", ' 'ATTRS{{idProduct}}=="{model_id}", ' 'ATTRS{{serial}}=="{serial_number}", ' 'SYMLINK+="{symlink_name}"'`,
  `:33` `PRINTER_SYMLINK_PATTERN = "ttyPRINTER{number}"`.
- Only printers with a valid serial are taken: `util.py:271-277` reads `ID_SERIAL_SHORT`, then
  `valid_sn = VALID_SN_REGEX.match(serial_number)` and `if not is_supported or not valid_sn or not path: continue`;
  `const.py:23` `VALID_SN_REGEX = re.compile(r"^(?P<sn>^CZPX\d{4}X\d{3}X.\d{5})$")`.
- Adding is a scan, not a choice: `configure_new` (`config_component.py:219-246`) loops `for printer in get_usb_printers():`,
  `if self.is_configured(printer.serial_number): continue`, `printer_number += 1`.
- Numbers only go up: `_get_highest_printer_number` (`:212-217`) and `printer_number = self.highest_printer_number` (`:227`).
- Per-instance settings (`_create_printer_config`, `:311-351`): `config.daemon.data_dir = data_folder`,
  `config.printer.port = serial_port`, `config.printer.settings = Path(data_folder, "prusa_printer_settings.ini")`,
  `config.printer.directory = Path(data_folder, "PrusaLink gcodes")`, `config.http.port = port` with
  `port = self.multi_instance_config.web.port_range_start + printer_number` (`:329`).
- Cameras on the first only: `:330` `auto_detect_cameras = printer_number == 1`, `:346` "Only the first printer gets cameras, whichever that ends up being".
- Removing (`remove_printers`, `:353-415`): deletes the pid, power-panic and threshold files, `delete_folder(config.printer.directory)`,
  `delete_file(config.printer.settings)`, then "If the data directory is now empty, delete it" (`:397-400`),
  the instance's config file and udev rule, and its `multi_instance_config.ini` entry.
- Each instance is its own process: `const.py:42-43` `PRUSALINK_START_PATTERN = 'su {username} -c "{prepend}prusalink -i -c {config_path} start"'`.

What this means for us (to check with the owner, not decided):
- Each instance has its own `prusa_printer_settings.ini` in its own data folder: we already do that per kind folder (`main.rs:368-372`, `:393-396`).
- PrusaLink isolates instances by **process**, so its process-wide singletons are never shared; our agent runs all devices in one process, so OctoPrint's `settings`/`serial_log`/`event_manager`/`plugin_manager` statics (section 1) would be shared between two Marlins. PrusaLink has no answer for that because it never has the case.
- The udev symlink + `ATTRS{serial}` is Linux only; our `serial_ports::find` already ties by serial number and place on all three OSes.
- PrusaLink's multi-instance applies to Prusa printers only (`SUPPORTED_PRINTERS = {"2c99": {"0001", "0002"}}`, `const.py:247-249` of `prusa/link/const.py`). For other kinds there is no reference: the instance model is **ours**, UI side (#219: "The UI is ours to choose. Nothing changes on the wire").

## 3. What #219 needs, in small ordered steps

Each step keeps the agent working and the hub unchanged (each instance stays one printer on the wire, its own serial/token).

1. **Read the type from the file.** `Settings::load` reads `[printer] type` (written today, `:440-441`); the kind comes from it.
   Files: `crates/agent/src/main.rs` (`Settings`, `:374-435`), a `Kind::from_printer_type`. Tests: round-trip per kind.
2. **Load the folders that exist, not `Kind::ALL`.** Startup scans `dir/*/prusa_printer_settings.ini` and builds one `Agent` per folder
   (`:818-831`). Migration: an install with today's folders (`marlin/`, `labelwriter-450/`, ...) loads as is, since the folder names stay valid instance names. Open: whether every kind still appears with no folder (question 5.2).
   Files: `main.rs:818-831`, test `:3617-3640`, `docs/design/wire.md:258`.
3. **An instance id in the page.** The card's `device` field, form ids, `data-live` keys and `shape` use the instance's folder name instead of `kind.folder()`.
   Files: `main.rs:2187-2189`, `:2428`, `:2554`, `:2807`, `deck_snapshot` `:3115-3140`, tests `:4062-4074`. Titles: kind title plus something to tell two apart (question 5.4).
4. **"Add module" / "Remove module" on the agent's page.** Add: kind → device (from what is plugged in now, as #219 says) → a new folder; remove: the folder goes (PrusaLink deletes its printer files and the folder if empty, `config_component.py:383-400`). Need a decision on what happens to its `labels/`/`gcodes/` and its hub registration (question 5.5).
   Files: `main.rs` `web` (`:2179-2240`), `page` (`:3181-3214`), a new POST route; `Vec<Arc<Agent>>` becomes changeable at run time (today fixed after `:831`; threads per device spawned at `:832-847`).
5. **Tie each kind to its device**, kind by kind, each its own small step:
   - Marlin, laser, Riden: already (`serial_ports::find`). Nothing.
   - Brother QL, MegaCell: already (typed identifier / IP). Nothing.
   - Scale: pass a device to `UsbScale::new(Some(..))` (`usbscale/port.rs:45`); what the `port` string is and whether DYMO M-scales carry a USB serial: not checked.
   - PnP: labelle's `find_and_select_device` takes `devices[0]` (`device_manager.rs:101-115`); choosing one would depart from labelle's CLI path. Not checked what labelle offers for a chosen device (`matching_devices(patterns)` takes patterns in the Python, `device_manager.py:60`, ours only `None`).
   - LabelWriter: #220 (CUPS's `?serial=` in the URI; not checked here).
   - Cutter: not checked.
   - Cameras: stays one device per agent? (question 5.3)
6. **Process-wide engine state for two Marlins.** `octoprint::settings` (`settings.rs:107`), `serial_log` (`serial_log.rs:47`), `events` (`events.rs:125`), `plugin` (`plugin.rs:43`). Until solved, a second Marlin on one agent shares them. OctoPrint itself is one printer per process; no reference for two in one. Question 5.1.
7. **#221 test on .67** with two devices of one kind (after 1-6 for that kind).

## 4. Clashes with work in flight

- **Star TSP143 (#311)**, builder in worktree `.claude/worktrees/agent-ab61a917241dc8959` (lane `star-tsp143`). Its brief
  (atlas `journal:star-tsp143:0013`): "Agent kind: wire type `star.tsp143`, folder `star-tsp143`, added the same way the QL kinds are (the multi-instance rework #218/#219 is separate; do not start it)."
  It adds one more arm to every `Kind` match (`:61-297`, `:980-992`, `:1525-1535`, `:1993-2033`, `:2452-2468`, `:2501-2520`, `:3124-3138`) and grows `Kind::ALL` to 15 and the test `:3617-3640`. Steps 1-3 above touch exactly these lines: do them after #311 lands, or rebase. The folder `star-tsp143` stays valid as an instance name under step 2.
  The worktree had no uncommitted changes when read (`git status --short` empty); its commits, if any, not checked.
- **DYMO step 2 (#232/#230)**, builder in worktree `.claude/worktrees/agent-a0a39afad1d997d2a` (lane `dymo-step2`). Plan (atlas `journal:dymo-step2:0002`): "give lw330t, lw400t, lw450t, lw450dl, lwduol ... their own PPD ... per model ... port Model, agent Kind". That adds up to five `Kind`s (`Lw330t`, ...) with fixed folders and five more `DEVICE_URI`/`MODEL` constants in `crates/engine/src/ports/dymo_cups/port.rs`, and edits `docs/design/labelwriter-models.md:42` ("a `Kind` in `crates/agent/src/main.rs`: its wire type `dymo.labelwriter-<model>`, its config name ..."). This runs **against #220**, which wants "One kind, "DYMO LabelWriter", in place of `Lw450`. The model comes from the printer itself, never from a dropdown." Each extra fixed LabelWriter `Kind` is one more to fold back in #220. Whether #220 replaces the per-model kinds or the per-model kinds stay: question 5.6.
  Its `find_device(manufacturer, model)` without serial (`usb_backend.rs:740-743`) stays the reason two LabelWriters of one model cannot be told apart (#220 research).

## 5. Open questions for the owner

1. **Two Marlins in one agent process**: OctoPrint's settings, serial log, event manager and plugin manager are one per process in the port (they are in OctoPrint too). Options: one agent process per Marlin instance (as PrusaLink runs one process per printer, `const.py:42-43`), or make them per port (departs from the port's structure). Which?
2. **Kinds with no folder**: today every kind shows a card (off) even when never used. After #219, does the page show only added instances, with "Add module" for the rest?
3. **Cameras**: stays one device per agent (as PrusaLink gives cameras to the first printer only, `config_component.py:330`, `:346`), or also instances?
4. **Instance folder name**: `marlin-1/` (numbered, as PrusaLink's `PrusaLink{number}`, numbers only going up, `config_component.py:212-217`), or named after the device's serial (#219 offers both)? And the card title for two of one kind: a number, the serial, or a name the user types?
5. **Remove module**: delete its `labels/`/`gcodes/` too (PrusaLink deletes `config.printer.directory`, `config_component.py:392-393`)? And its registration at the hub: leave the machine at the hub, or tell the hub?
6. **LabelWriter models**: the DYMO step 2 builder is adding fixed kinds per model (330 Turbo, 400 Turbo, 450 Turbo, 450 DUO Label, DUO Label); #220 wants one LabelWriter kind with the model read from the printer. Keep the builder's per-model kinds and fold them in #220 later, or stop at the PPDs and wait for #220?
7. **Order**: #218 says "Starts after the LabelWriter 320 work (#25)". Start #219 after #311 and DYMO step 2 land, so the `Kind` matches are edited once?
8. **PnP and scale device choice**: labelle and usbscale pick the first / only device; tying one instance to one device changes how the port finds it. Allowed as ours (agent side, not on the wire), or does it need a reference?
