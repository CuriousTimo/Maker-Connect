//! # Maker Connect agent
//!
//! The module next to a machine. Two devices in this step, each its own SDK printer with its own
//! settings file, registration and socket (`docs/design/wire.md`, "The unit: one printer per
//! device"): the DYMO LabelManager PnP (labelle's port, `maker_connect_engine::ports::labelle`;
//! "The first device") and the DYMO LabelWriter 450 (DYMO's CUPS driver,
//! `maker_connect_engine::ports::dymo_cups`; "The second device"). Each is linked to the hub over
//! the Prusa Connect printer protocol: registration with a code over `/p/register`, then `/p/ws`
//! with telemetry, events and commands (`maker_connect_sdk`). A label comes as
//! `START_CONNECT_DOWNLOAD` with `printing` and `tape_size_mm` or `page_size`: the SDK's download
//! (`maker_connect_sdk::download`) fetches it in its own thread, then the port prints it.
//!
//! A small page on the agent (`--listen`, default `0.0.0.0:8470`): the hub's address, each
//! device's module on or off, its registration code and its link's state.

use maker_connect_engine::Order;
use maker_connect_engine::{
    Engine, MachineId, Port,
    ports::dymo_cups::{
        LabelWriter,
        cups::usb_backend::{Found, NusbHost},
        models::Model,
        port::legacy_uri,
    },
    ports::labelle::DymoPnp,
    ports::laserfoundry::port::{LaserFoundryPort, MachineStateHook},
    ports::octoprint::port::{LcdInputs, OctoPrintPort},
};

// The nokhwa camera driver (#94) is not on the SDK's configurator yet: nothing calls it from `main`.
#[allow(dead_code)]
mod camera;
mod cameras;
mod child;
mod cutter;
mod deck;
mod files;
mod instances;
mod job;
mod laser;
mod marlin;
mod psu;
mod sd_card;
mod serial_ports;
mod server_info;
mod update;
mod web;
mod wireguard;
use files::*;
use maker_connect_gcode_metadata::py::repr_str;
use maker_connect_protocol::JobOrder;
use maker_connect_protocol::MachineState;
use maker_connect_sdk::command::HandlerError;
use maker_connect_sdk::command::{Command, CommandHandler, Finish};
use maker_connect_sdk::consts::TransferType;
use maker_connect_sdk::consts::{self, Source, State, StorageType};
use maker_connect_sdk::download::{
    ConnDetailsCallback, DownloadFinishedCallback, DownloadMgr, PrintedFileCallback, Transfer,
};
use maker_connect_sdk::files::{Filesystem, InotifyHandler};
use maker_connect_sdk::models::{EventCallback, Kwargs};
use maker_connect_sdk::pyos;
use maker_connect_sdk::util::{py_float_repr, py_truthy};
use maker_connect_sdk::ws::PrinterWs;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use web::*;

/// The devices this agent carries (`docs/design/wire.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// The DYMO LabelManager PnP ("The first device").
    Pnp,
    /// A DYMO LabelWriter ("The second device"), any model with a PPD (#220): picked from the printers
    /// attached; its model's wire type and its device URI are in its settings file.
    LabelWriter,
    /// A Marlin printer, not a Prusa (`docs/design/prusa-sdk-extension.md`, part 9).
    Marlin,
    /// A GRBL laser (`docs/design/prusa-sdk-extension.md`, part 4).
    Laser,
    /// The agent's USB cameras (`docs/design/prusa-sdk-extension.md`, part 5, `maker-connect.cameras`).
    Cameras,
    /// A Riden RD6006 bench power supply (`docs/design/prusa-sdk-extension.md`, part 11).
    Psu,
    /// A MegaCell Charger on the LAN (`docs/design/prusa-sdk-extension.md`, part 12).
    MegaCell,
    /// A Silhouette cutter on USB, through `mc-silhouette` (`docs/design/prusa-sdk-extension.md`, part 13).
    Cutter,
    /// A DYMO M-series USB scale (`docs/design/prusa-sdk-extension.md`, part 8).
    Scale,
    /// A Brother QL-580N on USB or the LAN, through the brother_ql port (#307).
    Ql580n,
    /// A Brother QL-1060N on USB or the LAN, through the brother_ql port (#307).
    Ql1060n,
    /// A Star TSP143IIILAN receipt printer on the LAN, through Star's CUPS driver port (#311).
    Tsp143,
    /// An SCPI instrument by its pyvisa resource name, over the pyvisa-py port (#319,
    /// `docs/design/prusa-sdk-extension.md`, part 14).
    Scpi,
    /// An OpenEPaperLink radio (an ESP32-C6) on a serial port, through `mc-oepl` (#316,
    /// `docs/design/prusa-sdk-extension.md`, part 15).
    Oepl,
    /// A ZOYI ZT702S/703S/706S on OpenOSC, found on USB by its id (plan `openosc-meters.md`,
    /// `docs/design/prusa-sdk-extension.md`, part 16).
    OpenOsc,
}

impl Kind {
    const ALL: [Kind; 15] = [
        Kind::Pnp,
        Kind::LabelWriter,
        Kind::Marlin,
        Kind::Laser,
        Kind::Cameras,
        Kind::Psu,
        Kind::MegaCell,
        Kind::Cutter,
        Kind::Scale,
        Kind::Ql580n,
        Kind::Ql1060n,
        Kind::Tsp143,
        Kind::Scpi,
        Kind::Oepl,
        Kind::OpenOsc,
    ];

    /// The kind of a type on the wire (`[printer] type` in a device's file).
    fn from_type(t: &str) -> Option<Kind> {
        if Model::by_type(t).is_some() {
            return Some(Kind::LabelWriter);
        }
        Kind::ALL.into_iter().find(|k| k.printer_type() == t)
    }

    /// A type as the file keeps it: a LabelWriter's model's own (#220), any other kind's.
    fn type_of(t: &str) -> &'static str {
        Model::by_type(t).map_or_else(
            || Kind::from_type(t).map_or("", |k| k.printer_type()),
            |m| m.printer_type,
        )
    }

    /// Ours (#219): why one agent runs at most one of it; `None`: as many as are added. A
    /// LabelWriter is not one of them (#220): each is its printer's URI, serial and all.
    fn one_only(self) -> Option<&'static str> {
        match self {
            // PrusaLink gives cameras to one printer only (`config_component.py:330`, `:346`)
            Kind::Cameras => Some("one per agent: all cameras are added in this one card"),
            // labelle's `find_and_select_device(None)` takes the first (`device_manager.rs`)
            Kind::Pnp => {
                Some("one per agent: labelle's port takes the first LabelManager it finds")
            }
            // `UsbScale::new(None)`: the one HID device with usage page 0x8D
            Kind::Scale => Some("one per agent: the scale port takes the one scale it finds"),
            // inkscape-silhouette `Graphtec.py:525-530`: `usb.core.find(idVendor, idProduct)`, the first match
            Kind::Cutter => {
                Some("one per agent: inkscape-silhouette takes the first cutter it finds over USB")
            }
            // each in its own process (`child.rs`)
            Kind::Marlin
            | Kind::Laser
            | Kind::Psu
            | Kind::MegaCell
            | Kind::Ql580n
            | Kind::Ql1060n
            | Kind::Tsp143
            | Kind::Scpi
            | Kind::Oepl
            | Kind::LabelWriter => None,
            // `autoConnect` takes the meter only when exactly one is listed (`mainwindow.cpp:847-850`)
            Kind::OpenOsc => {
                Some("one per agent: the meter port takes the one ZOYI meter it finds")
            }
        }
    }

    /// An instance's number by its folder (#219): the kind's own folder from before is 1,
    /// `<folder>-<n>` is n.
    fn number(self, name: &str) -> Option<u32> {
        if name == self.folder() {
            return Some(1);
        }
        name.strip_prefix(self.folder())?
            .strip_prefix('-')?
            .parse()
            .ok()
            .filter(|n| *n > 0)
    }

    /// Its type on the wire (`docs/design/prusa-sdk-extension.md`, parts 2 and 3).
    fn printer_type(self) -> &'static str {
        match self {
            Kind::Pnp => "dymo.labelmanager-pnp",
            // a new one's until a printer is picked; each device's own model's type is in its file
            Kind::LabelWriter => "dymo.labelwriter-450",
            Kind::Marlin => "marlin.fdm",
            Kind::Laser => "grbl.laser",
            Kind::Cameras => "maker-connect.cameras",
            Kind::Psu => "riden.rd6006",
            Kind::MegaCell => "megacell.charger",
            Kind::Cutter => "silhouette.cutter",
            Kind::Scale => "dymo.m-scale",
            Kind::Ql580n => "brother.ql-580n",
            Kind::Ql1060n => "brother.ql-1060n",
            Kind::Tsp143 => "star.tsp143",
            Kind::Scpi => "scpi.instrument",
            Kind::Oepl => "oepl.radio",
            Kind::OpenOsc => "openosc.meter",
        }
    }

    /// Its folder under the agent's: its settings file and its labels' storage.
    fn folder(self) -> &'static str {
        match self {
            Kind::Pnp => "dymo",
            Kind::LabelWriter => "dymo-labelwriter",
            Kind::Marlin => "marlin",
            Kind::Laser => "laser",
            Kind::Cameras => "cameras",
            Kind::Psu => "riden",
            Kind::MegaCell => "megacell",
            Kind::Cutter => "silhouette",
            Kind::Scale => "scale",
            Kind::Ql580n => "brother-ql-580n",
            Kind::Ql1060n => "brother-ql-1060n",
            Kind::Tsp143 => "star-tsp143",
            Kind::Scpi => "scpi",
            Kind::Oepl => "oepl",
            Kind::OpenOsc => "meter",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Kind::Pnp => "DYMO LabelManager PnP",
            Kind::LabelWriter => "DYMO LabelWriter",
            Kind::Marlin => "Marlin printer",
            Kind::Laser => "GRBL laser",
            Kind::Cameras => "Cameras",
            Kind::Psu => "Riden RD6006 bench power supply",
            Kind::MegaCell => "MegaCell Charger",
            Kind::Cutter => "Silhouette cutter",
            Kind::Scale => "DYMO M-series scale",
            Kind::Ql580n => "Brother QL-580N",
            Kind::Ql1060n => "Brother QL-1060N",
            Kind::Tsp143 => "Star TSP143IIILAN",
            Kind::Scpi => "SCPI instrument",
            Kind::Oepl => "OpenEPaperLink radio",
            Kind::OpenOsc => "ZOYI meter",
        }
    }

    /// The additions of `docs/design/prusa-sdk-extension.md` this device uses (part 6a's names).
    fn extensions(self) -> &'static [&'static str] {
        match self {
            Kind::Pnp => &[
                "type.string",
                "pnp.telemetry",
                "label.tape_size_mm",
                "agent.id",
                "server.info",
            ],
            Kind::LabelWriter => &[
                "type.string",
                "cups.states",
                "label.page_size",
                "label.stop",
                "agent.id",
                "server.info",
            ],
            Kind::Marlin => &[
                "type.string",
                "agent.id",
                "server.info",
                "marlin.fdm",
                "gcode.output",
            ],
            // Part 4: its telemetry and its commands (#171).
            Kind::Laser => &[
                "type.string",
                "agent.id",
                "server.info",
                "grbl.telemetry",
                "grbl.commands",
            ],
            // Part 5: no telemetry keys and no commands of its own.
            Kind::Cameras => &["type.string", "agent.id", "server.info"],
            // Part 11: its telemetry keys and `SET_VALUE` kwargs.
            Kind::Psu => &[
                "type.string",
                "agent.id",
                "server.info",
                "riden.telemetry",
                "riden.set_value",
            ],
            // Part 12: its slots as telemetry; `SLOT_ACTION` (`mCap`, `stop`).
            Kind::MegaCell => &[
                "type.string",
                "agent.id",
                "server.info",
                "megacell.telemetry",
                "megacell.slot_action",
            ],
            // Part 13: its type; part 4's `machine_state` and `firmware_info` reused.
            Kind::Cutter => &[
                "type.string",
                "agent.id",
                "server.info",
                "silhouette.cutter",
            ],
            // Part 8: its three telemetry keys; no commands.
            Kind::Scale => &["type.string", "agent.id", "server.info", "scale.telemetry"],
            // brother_ql's label identifier as `page_size` (part 3's kwarg, owner 2026-12-03).
            Kind::Ql580n | Kind::Ql1060n => {
                &["type.string", "label.page_size", "agent.id", "server.info"]
            }
            // the PPD's `PageSize` choice as `page_size` (part 3's kwarg), as a LabelWriter's
            Kind::Tsp143 => &["type.string", "label.page_size", "agent.id", "server.info"],
            // Part 14: its `*IDN?` answer in INFO; no telemetry keys, no commands.
            Kind::Scpi => &["type.string", "agent.id", "server.info", "scpi.idn"],
            // Part 15: its type; `tag_mac` on a download.
            Kind::Oepl => &["type.string", "agent.id", "server.info", "oepl.tag_mac"],
            Kind::OpenOsc => &[
                "type.string",
                "agent.id",
                "server.info",
                "scpi.idn",
                "openosc.info",
                "openosc.telemetry",
                "openosc.set_value",
                "openosc.stream",
            ],
        }
    }

    /// Whether it is a Brother QL (the brother_ql port).
    fn brother(self) -> bool {
        matches!(self, Kind::Ql580n | Kind::Ql1060n)
    }

    /// Whether it is a DYMO LabelWriter (the 450's stack).
    fn labelwriter(self) -> bool {
        matches!(self, Kind::LabelWriter)
    }

    /// Whether it is on a serial port the agent's page chooses (its connection form).
    fn serial(self) -> bool {
        matches!(self, Kind::Marlin | Kind::Laser | Kind::Psu | Kind::Oepl)
    }

    /// The device's port; none for a Marlin or a laser whose chosen USB device is not there
    /// now, or a laser with no port chosen (LaserFoundry has no AUTO: its port is required, G14).
    /// `hook` is told a laser's GRBL state (part 4's `machine_state`).
    /// `lcd` is what a Marlin's screen shows (#189, `marlin::show`).
    fn port(self, s: &Settings, hook: MachineStateHook, lcd: LcdInputs) -> Option<Box<dyn Port>> {
        Some(match self {
            Kind::Pnp => Box::new(DymoPnp::new()),
            // #220: its model by its wire type; its URI as Add device saved it, or (a folder from
            // before #220) the model's URI with no serial: the first printer of that model
            Kind::LabelWriter => {
                let model = Model::by_type(s.printer_type)?;
                let uri = if s.device_uri.is_empty() {
                    legacy_uri(model)
                } else {
                    s.device_uri.clone()
                };
                Box::new(LabelWriter::new(model, uri))
            }
            // The port and baud rate chosen on the agent's page; AUTO is OctoPrint's own
            // detection (`None`). A USB port is opened under the name its device has now.
            Kind::Marlin => Box::new({
                // `[octoprint]`: the user's config.yaml over OctoPrint's defaults, given before
                // the port reads its first setting. Taken once per agent run (OctoPrint's
                // settings are made once too); a change needs a restart.
                if !s.octoprint.is_empty()
                    && maker_connect_engine::ports::octoprint::settings::configure(
                        octoprint_config(&s.octoprint),
                    )
                    .is_err()
                {
                    log::debug!("[octoprint] settings were given already; kept as they are");
                }
                OctoPrintPort::new(
                    marlin_port_name(s)?,
                    (s.baudrate != 0).then_some(s.baudrate),
                )
                .with_lcd(lcd)
            }),
            // LaserFoundry's baud rate (`DEFAULT_BAUD`): its connection panel has no choice.
            Kind::Laser => Box::new(
                LaserFoundryPort::new(Some(marlin_port_name(s)??), None)
                    .with_machine_state_hook(hook),
            ),
            // Part 5: its cameras are the SDK's, not a port of the engine (`cameras.rs`).
            Kind::Cameras => return None,
            // Part 11: its port and baud rate chosen on the agent's page (riden-dongle's default 9600,
            // `platformio.ini:19`; ours at 115200 as set on the supply).
            Kind::Psu => Box::new(maker_connect_engine::ports::riden::Riden::new(
                marlin_port_name(s)??,
                if s.baudrate == 0 { 9600 } else { s.baudrate },
            )),
            // Part 8: the one HID device with usage page 0x8D (E2); nothing sent to it.
            Kind::Scale => Box::new(maker_connect_engine::ports::usbscale::UsbScale::new(None)),
            // Part 12: the charger's IP address, given on the agent's page (megacnc's `Device.ip`).
            Kind::MegaCell => Box::new(maker_connect_engine::ports::megacell::MegaCell::new(
                s.host.parse().ok()?,
            )),
            // Part 13: `mc-silhouette` beside the agent's own program.
            Kind::Cutter => Box::new(maker_connect_engine::ports::silhouette::Silhouette::new(
                cutter::program(),
            )),
            // Part 14: the pyvisa resource name and read termination given on the agent's page.
            // Part 16: the one meter with its USB id; nothing chosen on the page.
            Kind::OpenOsc => Box::new(maker_connect_engine::ports::openosc::OpenOsc),
            Kind::Scpi => Box::new(maker_connect_engine::ports::pyvisa::Scpi::new(
                &s.host,
                s.read_termination.clone(),
            )),
            // Part 15: `mc-oepl` beside the agent's own program, on the port chosen on the agent's
            // page; its baud rate is the port's own (115200, `serialap.cpp:320`).
            Kind::Oepl => Box::new(maker_connect_engine::ports::oepl::Oepl::new(
                cutter::program_named("mc-oepl"),
                marlin_port_name(s)??,
            )),
            // #311: the printer's IP address, given on the agent's page; `DEVICE_URI` socket://<it>.
            Kind::Tsp143 => Box::new(maker_connect_engine::ports::star_cups::Tsp143::new(&s.host)),
            // #307: brother_ql's model and its printer identifier (`-p`), chosen on the agent's page.
            Kind::Ql580n | Kind::Ql1060n => {
                let model = if self == Kind::Ql580n {
                    "QL-580N"
                } else {
                    "QL-1060N"
                };
                Box::new(
                    maker_connect_engine::ports::brother_ql::port::BrotherQl::new(model, &s.host),
                )
            }
        })
    }
}

/// A Marlin's chosen USB device is not plugged in, or cannot be told from another of its kind
/// (ours, the agent's page only).
const NOT_THERE: &str =
    "the chosen serial port is not there: plug it in, or turn off and choose it";

/// The port field's value for "the chosen port that is not there": keep it.
const KEEP: &str = "KEEP";

/// The name to open a Marlin's port by: AUTO (`None` inside), the chosen USB device's name now,
/// or a port that is not USB by its name. `None` outside: the USB device is not there.
fn marlin_port_name(s: &Settings) -> Option<Option<String>> {
    if s.serial_port.is_empty() {
        return Some(None);
    }
    match serial_ports::UsbId::from_setting(&s.usb) {
        Some(usb) => serial_ports::find(&serial_ports::list(), &usb).map(|l| Some(l.name.clone())),
        None => Some(Some(s.serial_port.clone())),
    }
}

/// `[octoprint]`'s dotted keys as the nested JSON of OctoPrint's `config.yaml`:
/// `serial.sdCancelCommand = M524` is `{"serial": {"sdCancelCommand": "M524"}}`. A value that is
/// JSON (`true`, `5`, `["M25"]`) is taken as that, as YAML would; any other is a string.
fn octoprint_config(pairs: &[(String, String)]) -> Value {
    let mut root = Value::Object(Default::default());
    for (key, value) in pairs {
        let value = serde_json::from_str(value).unwrap_or_else(|_| Value::String(value.clone()));
        let mut node = &mut root;
        let mut parts = key.split('.').peekable();
        while let Some(part) = parts.next() {
            let map = match node {
                Value::Object(map) => map,
                other => {
                    *other = Value::Object(Default::default());
                    other.as_object_mut().unwrap()
                }
            };
            if parts.peek().is_none() {
                map.insert(part.to_owned(), value.clone());
                break;
            }
            node = map
                .entry(part.to_owned())
                .or_insert_with(|| Value::Object(Default::default()));
        }
    }
    root
}

const SDK_VERSION: &str = "0.9.0dev0";
/// The build's stamp, kept in the program's bytes: the hub reads it from a download to show which
/// build it is (`add_machine_page.rs`, `stamp`): `MC-BUILD:<version> <commit> <built>`.
#[used]
static STAMP: &str = concat!(
    "MC-BUILD:",
    env!("MC_VERSION"),
    " ",
    env!("MC_COMMIT"),
    " ",
    env!("MC_BUILT"),
    "\n"
);
/// The build this agent is: a release's tag (`scripts/build-release.sh` sets
/// `MAKER_CONNECT_RELEASE`), or the crate's version. The page, `--version` and the hub see it.
const VERSION: &str = match option_env!("MAKER_CONNECT_RELEASE") {
    Some(tag) => tag,
    None => env!("CARGO_PKG_VERSION"),
};

/// Part 14: the read terminations the agent's page offers, as the settings file writes them.
const TERMINATIONS: &[(&str, &str)] = &[("\\n", "\n"), ("\\r\\n", "\r\n"), ("\\r", "\r")];

/// `[pyvisa] read_termination` as written to the value pyvisa takes; another text is none.
fn termination_from_file(v: &str) -> Option<String> {
    TERMINATIONS
        .iter()
        .find(|(file, _)| *file == v)
        .map(|(_, t)| (*t).to_owned())
}

/// A read termination as the file writes it.
fn termination_to_file(t: &str) -> &'static str {
    TERMINATIONS
        .iter()
        .find(|(_, v)| *v == t)
        .map_or("", |(file, _)| file)
}

/// The device's settings file, as PrusaLink's `prusa_printer_settings.ini` (`wire.md`, "What the
/// agent keeps"): `[service::connect] hostname, tls, port, token`, `[printer] type, serial`, and
/// ours: `[module] on` and, for a Marlin, `[connection] port, baudrate` as chosen on the
/// agent's page (empty and 0: AUTO), and `[octoprint]`: OctoPrint settings by their dotted path
/// (`serial.sdCancelCommand = M524`), what OctoPrint's `config.yaml` would hold.
#[derive(Debug, Clone, Default)]
struct Settings {
    printer_type: &'static str,
    hostname: String,
    tls: bool,
    port: u16,
    token: String,
    serial: String,
    on: bool,
    serial_port: String,
    baudrate: u32,
    /// the USB device behind `serial_port` (`serial_ports::UsbId`), to find it again by
    usb: String,
    /// a device on the LAN: its IP address (`[connection] host`, part 12)
    host: String,
    /// a LabelWriter's `DEVICE_URI` (`[connection] device_uri`, #220), as the `usb` backend made it
    device_uri: String,
    /// an SCPI instrument's `read_termination` as pyvisa takes it (`[pyvisa] read_termination`,
    /// written `\n`, `\r\n`, `\r`); `None`: pyvisa's default (part 14)
    read_termination: Option<String>,
    /// `[octoprint]`, in file order
    octoprint: Vec<(String, String)>,
}

impl Settings {
    /// In the device's own folder.
    fn path(dir: &Path) -> PathBuf {
        dir.join("prusa_printer_settings.ini")
    }

    /// `printer_type` when the file names none (a new device's).
    fn load(dir: &Path, printer_type: &'static str) -> Settings {
        let mut s = Settings::read(&Self::path(dir));
        if s.printer_type.is_empty() {
            s.printer_type = printer_type;
        }
        if s.serial.is_empty() {
            s.serial = random_serial();
            s.save(dir);
        }
        s
    }

    /// The file as it is; its `[printer] type` when it is one we know.
    fn read(path: &Path) -> Settings {
        Settings::parse(&std::fs::read_to_string(path).unwrap_or_default())
    }

    /// The file's text, as [`Settings::read`] takes it (a Marlin's process sends it, `child.rs`).
    fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        let mut section = String::new();
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('[') {
                section = line.trim_matches(['[', ']']).to_owned();
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let (k, v) = (k.trim(), v.trim().to_owned());
            match (section.as_str(), k) {
                ("service::connect", "hostname") => s.hostname = v,
                ("service::connect", "tls") => s.tls = v == "True",
                ("service::connect", "port") => s.port = v.parse().unwrap_or(0),
                ("service::connect", "token") => s.token = v,
                ("printer", "type") => s.printer_type = Kind::type_of(&v),
                ("printer", "serial") => s.serial = v,
                ("module", "on") => s.on = v == "True",
                ("connection", "port") => s.serial_port = v,
                ("connection", "baudrate") => s.baudrate = v.parse().unwrap_or(0),
                ("connection", "usb") => s.usb = v,
                ("connection", "host") => s.host = v,
                ("connection", "device_uri") => s.device_uri = v,
                ("pyvisa", "read_termination") => s.read_termination = termination_from_file(&v),
                ("octoprint", _) => s.octoprint.push((k.to_owned(), v)),
                _ => {}
            }
        }
        s
    }

    fn save(&self, dir: &Path) {
        let path = Self::path(dir);
        let _ = std::fs::create_dir_all(path.parent().unwrap());
        let _ = std::fs::write(&path, self.text());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
    }

    /// The file's text.
    fn text(&self) -> String {
        let py = |b: bool| if b { "True" } else { "False" };
        let text = format!(
            "[printer]\ntype = {}\nserial = {}\n\n[service::connect]\nhostname = {}\ntls = {}\nport = {}\ntoken = {}\n\n[module]\non = {}\n",
            self.printer_type,
            self.serial,
            self.hostname,
            py(self.tls),
            self.port,
            self.token,
            py(self.on)
        );
        let mut text = text;
        if !self.serial_port.is_empty() || self.baudrate != 0 {
            text += &format!(
                "\n[connection]\nport = {}\nbaudrate = {}\nusb = {}\n",
                self.serial_port, self.baudrate, self.usb
            );
        }
        if !self.host.is_empty() {
            text += &format!("\n[connection]\nhost = {}\n", self.host);
        }
        if !self.device_uri.is_empty() {
            text += &format!("\n[connection]\ndevice_uri = {}\n", self.device_uri);
        }
        if let Some(t) = &self.read_termination {
            text += &format!(
                "\n[pyvisa]\nread_termination = {}\n",
                termination_to_file(t)
            );
        }
        if !self.octoprint.is_empty() {
            text += "\n[octoprint]\n";
            for (k, v) in &self.octoprint {
                text += &format!("{k} = {v}\n");
            }
        }
        text
    }

    fn server(&self) -> Option<String> {
        if self.hostname.is_empty() {
            return None;
        }
        // WireGuard (#194): while the tunnel runs, the hub is its local port
        if let Some(local) = wireguard::local_hub() {
            return Some(format!("http://{local}"));
        }
        let protocol = if self.tls { "https" } else { "http" };
        Some(if self.port != 0 {
            format!("{protocol}://{}:{}", self.hostname, self.port)
        } else {
            format!("{protocol}://{}", self.hostname)
        })
    }

    /// SHA-256 of the serial, as PrusaLink makes it (`prusa/link/util.py:153-159`).
    fn fingerprint(&self) -> String {
        Sha256::digest(self.serial.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }
}

/// Random bytes, from the system (`getrandom`: `/dev/urandom` on Unix, `BCryptGenRandom` on Windows).
fn random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    getrandom::getrandom(&mut bytes).expect("the system has no random source");
    bytes
}

/// A serial drawn once (the port reads none; `wire.md`).
fn random_serial() -> String {
    format!(
        "MC{}",
        random_bytes::<8>()
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<String>()
    )
}

/// The agent's id (`docs/design/prusa-sdk-extension.md` part 6a, `wire.md` "What the agent
/// keeps"): `[agent] id` in `agent.ini` in the agent's folder, 32 lower-case hex digits drawn on
/// the first start and kept; the same for all its devices.
static AGENT_ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// WireGuard inside the agent (`wireguard.rs`, #194): an optional tunnel to the hub.
static WG: std::sync::OnceLock<Arc<wireguard::Wg>> = std::sync::OnceLock::new();

/// The Stream Deck module (`deck.rs`; #190, idea, work in progress): local to the agent.
static DECK: std::sync::OnceLock<Arc<deck::Deck>> = std::sync::OnceLock::new();

fn load_agent_id(dir: &Path) -> String {
    let path = dir.join("agent.ini");
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let mut section = "";
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            section = line.trim_matches(['[', ']']);
        } else if let Some((key, value)) = line.split_once('=')
            && section == "agent"
            && key.trim() == "id"
        {
            let value = value.trim();
            if value.len() == 32
                && value
                    .chars()
                    .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
            {
                return value.to_owned();
            }
        }
    }
    let id: String = random_bytes::<16>()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let _ = std::fs::create_dir_all(dir);
    if let Err(e) = std::fs::write(&path, format!("[agent]\nid = {id}\n")) {
        log::warn!("{}: {e}", path.display());
    }
    id
}

/// A print's tape (`tape_size_mm`), page (`page_size`) or tag (`tag_mac`, part 15).
type Media = (Option<u32>, Option<String>, Option<String>);

/// One device: what the page shows and its link shares.
struct Agent {
    kind: Kind,
    /// Its own folder (`instances.rs`): `<kind's folder>-<n>`, or the kind's folder from before #219.
    dir: PathBuf,
    /// Removed on the page (#219): its threads end, its card is gone.
    removed: AtomicBool,
    settings: Mutex<Settings>,
    code: Mutex<Option<String>>,
    status: Mutex<String>,
    /// The agent's one engine, shared by its devices.
    engine: Arc<Mutex<Engine>>,
    dymo: Mutex<Option<MachineId>>,
    printing: AtomicBool,
    ws: Mutex<Option<Arc<PrinterWs>>>,
    command: Mutex<Option<Arc<Command>>>,
    event_cb: Mutex<Option<EventCallback>>,
    /// The SDK's `queue` for events (`event_cb` puts, `loop_step` sends: `__init__.py:319-339`,
    /// `858-905`), each as its payload. Telemetry is sent from the link loop, not queued.
    queue: Mutex<std::collections::VecDeque<Value>>,
    /// Held while the socket is checked and dialled: the queue's sender and the link loop's
    /// telemetry share one socket, as the SDK's one loop does.
    dialling: Mutex<()>,
    /// What a Marlin printer's M115 said, in `INFO` (part 9 of the extension).
    firmware: Mutex<Option<marlin::Firmware>>,
    /// A laser's GRBL state by LaserFoundry's name, as its port last told it (part 4).
    machine_state: Arc<Mutex<Option<&'static str>>>,
    /// What a laser said of itself, in `INFO` (part 4).
    laser: Mutex<laser::Known>,
    transfer: Arc<Transfer>,
    /// The SDK's `self.fs` and `self.inotify_handler` (`__init__.py:168-169`, `:903-904`).
    fs: Mutex<Option<Arc<Filesystem>>>,
    inotify: Mutex<Option<Arc<InotifyHandler>>>,
    /// `FolderStorage`'s `attached_set` (`StorageData`, `module_data_classes.py`).
    folders: Mutex<std::collections::HashSet<String>>,
    /// A Marlin's SD card: the list its `SD Card` storage was last given, `None` while it is not
    /// attached (`sd_card.rs`).
    sd_files: Mutex<Option<Vec<maker_connect_protocol::SdFile>>>,
    download: Mutex<Option<Arc<DownloadMgr>>>,
    /// The tape or page each download's print is for, by its command (`tape_size_mm`,
    /// `page_size`).
    media: Mutex<std::collections::HashMap<i64, Media>>,
    /// The state the last `STATE_CHANGED` said.
    last_state: Mutex<Option<State>>,
    /// The Star's `printer-state-message` the last `STATE_CHANGED` carried (#311 part 2).
    last_reason: Mutex<Option<String>>,
    /// A Marlin printer's job number, as PrusaLink keeps it (`job.rs`).
    job: Mutex<job::Job>,
    /// The label being printed: its job (the download's command) and file. A Marlin's print.
    label: Mutex<Option<(i64, PathBuf)>>,
    /// A Marlin's print that ended, `FINISHED` or `STOPPED`, and when (`marlin::tick`).
    print_end: Mutex<Option<(State, Instant)>>,
    /// A Marlin's base state is `READY`, not `IDLE` (PrusaLink's `state_manager.ready()`,
    /// `marlin::set_ready`).
    ready: AtomicBool,
    /// A cutter's job that ended, its state and reason, and when (part 13, `cutter::tick`).
    cut_end: Mutex<Option<(State, Instant, Option<String>)>>,
    /// Its link to the hub as the page shows it (ours, UI only).
    hub: Mutex<HubLink>,
    /// What a Marlin's screen shows (#189), kept by `marlin::show`.
    lcd: LcdInputs,
    /// The cameras device's running cameras while its module is on (part 5, `cameras.rs`).
    cameras: Mutex<Option<cameras::Cameras>>,
    /// The hub's last `SET_SERVER_INFO` on this socket (part 6a); none once the link drops.
    server: Mutex<Option<server_info::ServerInfo>>,
    /// In the main process, a Marlin's own process while it runs (`child.rs`).
    child: Mutex<Option<child::Link>>,
}

/// Since when the hub takes this device's telemetry, and when it last did.
#[derive(Default, Clone, Copy)]
struct HubLink {
    since: Option<Instant>,
    last: Option<Instant>,
}

impl Agent {
    fn transfer(&self) -> Arc<Transfer> {
        self.transfer.clone()
    }

    fn settings(&self) -> Settings {
        self.settings.lock().unwrap().clone()
    }

    fn new(kind: Kind, dir: PathBuf, settings: Settings, engine: Arc<Mutex<Engine>>) -> Agent {
        let job = Mutex::new(job::Job::load(&dir));
        Agent {
            kind,
            dir,
            removed: AtomicBool::new(false),
            settings: Mutex::new(settings),
            code: Mutex::new(None),
            status: Mutex::new("starting".into()),
            engine,
            dymo: Mutex::new(None),
            printing: AtomicBool::new(false),
            ws: Mutex::new(None),
            command: Mutex::new(None),
            event_cb: Mutex::new(None),
            queue: Mutex::new(Default::default()),
            dialling: Mutex::new(()),
            firmware: Mutex::new(None),
            machine_state: Arc::new(Mutex::new(None)),
            laser: Mutex::new(laser::Known::default()),
            transfer: Arc::new(Transfer::new()),
            fs: Mutex::new(None),
            inotify: Mutex::new(None),
            folders: Mutex::new(Default::default()),
            sd_files: Mutex::new(None),
            download: Mutex::new(None),
            media: Mutex::new(Default::default()),
            last_state: Mutex::new(None),
            last_reason: Mutex::new(None),
            job,
            hub: Mutex::new(HubLink::default()),
            label: Mutex::new(None),
            print_end: Mutex::new(None),
            ready: AtomicBool::new(false),
            cut_end: Mutex::new(None),
            lcd: Arc::new(Mutex::new(marlin::lcd_inputs())),
            cameras: Mutex::new(None),
            server: Mutex::new(None),
            child: Mutex::new(None),
        }
    }

    /// Whether the last send to the hub went through.
    fn hub_seen(&self, sent: bool) {
        let mut hub = self.hub.lock().unwrap();
        if sent {
            let now = Instant::now();
            hub.since.get_or_insert(now);
            hub.last = Some(now);
            update::reached_hub();
        } else {
            hub.since = None;
            *self.server.lock().unwrap() = None;
        }
    }

    /// Its folder's name: its id on the page (#219).
    fn id(&self) -> String {
        self.dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// Its card's title (ours, #219): its kind's, with its number from the second on; a LabelWriter's
    /// its model's PPD `*ModelName` (#220), with its serial.
    fn title(&self) -> String {
        if self.kind == Kind::LabelWriter {
            let s = self.settings();
            let name = Model::by_type(s.printer_type).map_or("DYMO LabelWriter", |m| m.model_name);
            return match uri_serial(&s.device_uri) {
                Some(sn) => format!("{name} · {sn}"),
                None => name.to_owned(),
            };
        }
        match self.kind.number(&self.id()) {
            Some(n) if n > 1 => format!("{} {n}", self.kind.title()),
            _ => self.kind.title().to_owned(),
        }
    }

    fn gone(&self) -> bool {
        self.removed.load(Ordering::SeqCst)
    }

    fn set_status(&self, status: impl Into<String>) {
        *self.status.lock().unwrap() = status.into();
    }

    /// The common headers (`make_headers`, `__init__.py:273-292`), empty ones left out.
    fn headers(&self, token: bool) -> Vec<(String, Option<String>)> {
        let s = self.settings();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let mut h = vec![
            ("Fingerprint".to_owned(), Some(s.fingerprint())),
            ("Timestamp".to_owned(), Some(now.to_string())),
            (
                "User-Agent".to_owned(),
                Some(format!("Prusa-Connect-SDK-Printer/{SDK_VERSION}")),
            ),
            (
                "User-Agent-Printer".to_owned(),
                Some(s.printer_type.to_owned()),
            ),
            ("User-Agent-Version".to_owned(), Some(VERSION.to_owned())),
        ];
        if token && !s.token.is_empty() {
            h.push(("Token".to_owned(), Some(s.token)));
        }
        h
    }

    /// Whether the device's module runs: its port in the engine, or the cameras device's cameras.
    fn module_running(&self) -> bool {
        match self.kind {
            Kind::Cameras => self.cameras.lock().unwrap().is_some(),
            _ => self.dymo.lock().unwrap().is_some(),
        }
    }

    /// Turn the device's module on: its port in the engine; the cameras device's cameras.
    fn module_on(self: &Arc<Self>) {
        if self.kind == Kind::Cameras {
            // Ours: started in a thread of its own, outside the lock. Opening a camera can block
            // for ever (v4l's `dequeue` polls with no timeout, nokhwa sets none), and on .67 that
            // kept the agent's page from opening (2026-12-08).
            if self.cameras.lock().unwrap().is_some() {
                return;
            }
            let me = self.clone();
            std::thread::spawn(move || {
                let Some(started) = cameras::Cameras::start(&me) else {
                    return;
                };
                let mut slot = me.cameras.lock().unwrap();
                if slot.is_none() && me.settings().on && !me.gone() {
                    *slot = Some(started);
                } else {
                    drop(slot);
                    started.stop();
                }
            });
            return;
        }
        let mut dymo = self.dymo.lock().unwrap();
        if dymo.is_none() {
            let told = self.machine_state.clone();
            let hook: MachineStateHook = Arc::new(move |state| *told.lock().unwrap() = state);
            if self.kind == Kind::Marlin {
                // OctoPrint's `getBaseFolder("logs")`: the module's own folder holds `logs/serial.log`
                // (written with `[octoprint] serial.log = true`, as OctoPrint's setting).
                maker_connect_engine::ports::octoprint::serial_log::set_logs_folder(
                    &self.dir.join("logs"),
                );
            }
            match self.kind.port(&self.settings(), hook, self.lcd.clone()) {
                Some(port) => *dymo = Some(self.engine.lock().unwrap().add(port)),
                None => log::warn!("{}: {NOT_THERE}", self.title()),
            }
        }
    }

    fn module_off(&self) {
        if let Some(cameras) = self.cameras.lock().unwrap().take() {
            cameras.stop();
        }
        if let Some(id) = self.dymo.lock().unwrap().take() {
            let _ = self.engine.lock().unwrap().remove(id);
        }
        // Part 4: `Unknown` until the next status report.
        *self.machine_state.lock().unwrap() = None;
        // The socket is set up once (`setup_link`) and kept: the next send dials it again.
        if let Some(ws) = self.ws.lock().unwrap().clone() {
            ws.disconnect();
        }
    }

    fn send(&self, payload: &Value) -> bool {
        let Some(ws) = self.ensure_ws() else {
            return false;
        };
        ws.send(payload)
    }

    /// The socket, dialled when an item is to be sent and none is open (`ensure_ws_connected`,
    /// `__init__.py:631-638`).
    fn ensure_ws(&self) -> Option<Arc<PrinterWs>> {
        let s = self.settings();
        let server = s.server()?;
        if s.token.is_empty() {
            return None;
        }
        let ws = self.ws.lock().unwrap().clone()?;
        let _dialling = self.dialling.lock().unwrap();
        if !ws.connected() {
            let url = format!(
                "{}/p/ws",
                server
                    .replacen("https://", "wss://", 1)
                    .replacen("http://", "ws://", 1)
            );
            ws.connect(&url, &self.headers(true));
        }
        Some(ws)
    }
}

fn main() {
    log::set_logger(&LOGGER).ok();
    log::set_max_level(log::LevelFilter::Info);
    update::supervise_if_asked();
    let mut dir = std::env::var("HOME").map_or(PathBuf::from("."), |h| {
        PathBuf::from(h).join(".maker-connect-agent")
    });
    let mut listen = "0.0.0.0:8470".to_owned();
    let mut marlin = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--dir" => dir = args.next().map(PathBuf::from).unwrap_or(dir),
            child::FLAG => marlin = args.next(),
            "--listen" => listen = args.next().unwrap_or(listen),
            "--version" => {
                println!("maker-connect-agent {VERSION}");
                return;
            }
            _ => {}
        }
    }
    // a Marlin's own process (`child.rs`): no page, no update of its own
    if let Some(folder) = marlin {
        child::run(&dir, &folder);
        return;
    }
    update::at_start();
    AGENT_ID.get_or_init(|| load_agent_id(&dir));
    let engine = Arc::new(Mutex::new(Engine::new()));
    // #219: the devices added, each in its own folder (`instances.rs`)
    let list = instances::List::load(&dir);
    let mut loaded: Vec<(Kind, PathBuf, Settings)> = list
        .folders
        .iter()
        .filter_map(|f| {
            let Some(kind) = instances::kind_of(&dir, f) else {
                log::warn!("{f}: no device type in its settings file; not loaded");
                return None;
            };
            let d = dir.join(f);
            // #220: a LabelWriter folder from before #220 keeps its model's type
            let s = Settings::load(&d, instances::legacy_type(f).unwrap_or(kind.printer_type()));
            Some((kind, d, s))
        })
        .collect();
    for (_, d, s) in loaded.iter_mut().filter(|(_, _, s)| s.hostname.is_empty()) {
        set_hub(s, &list.hub);
        s.save(d);
    }
    *HUB.lock().unwrap() = list.hub.clone();
    let devices: Vec<Arc<Agent>> = loaded
        .into_iter()
        .map(|(kind, d, s)| Arc::new(Agent::new(kind, d, s, engine.clone())))
        .collect();
    for agent in &devices {
        launch(agent);
    }
    let wg = WG
        .get_or_init(|| Arc::new(wireguard::Wg::load(&dir)))
        .clone();
    if wg.settings().on {
        wg.start(&hub_target());
    }
    let deck = DECK
        .get_or_init(|| Arc::new(deck::Deck::load(&dir)))
        .clone();
    let home = Home {
        dir,
        engine,
        devices: Arc::new(Mutex::new(devices)),
    };
    let shown = home.devices.clone();
    std::thread::spawn(move || {
        deck::run(deck, move || deck_snapshot(&shown.lock().unwrap().clone()))
    });
    let _ = LISTEN.set(listen.clone());
    println!("maker-connect-agent {VERSION} on http://{listen}");
    web(&home, &listen);
}

/// The agent's hub (`devices.ini` `[hub]`, #219): the page's Hub form, given to each device's
/// file as before.
static HUB: Mutex<instances::Hub> = Mutex::new(instances::Hub {
    hostname: String::new(),
    port: 0,
    tls: false,
});

fn set_hub(s: &mut Settings, hub: &instances::Hub) {
    s.hostname = hub.hostname.clone();
    s.port = hub.port;
    s.tls = hub.tls;
}

/// The agent's hub as a device's settings would have it.
fn hub_settings() -> Settings {
    let mut s = Settings::default();
    set_hub(&mut s, &HUB.lock().unwrap());
    s
}

/// The agent's folder, its one engine and its devices, which the page adds and removes (#219).
struct Home {
    dir: PathBuf,
    engine: Arc<Mutex<Engine>>,
    devices: Arc<Mutex<Vec<Arc<Agent>>>>,
}

impl Home {
    fn devices(&self) -> Vec<Arc<Agent>> {
        self.devices.lock().unwrap().clone()
    }

    fn save_list(&self) {
        instances::List {
            hub: HUB.lock().unwrap().clone(),
            folders: self.devices().iter().map(|d| d.id()).collect(),
        }
        .save(&self.dir);
    }

    /// Add device (#219): a new folder for the kind, its own serial drawn, the agent's hub; off
    /// until turned on. `Err`: why not, for the page. A LabelWriter (#220) is a printer picked from
    /// those attached: its device URI, whose model gives its type.
    fn add(&self, kind: Kind) -> Result<Arc<Agent>, String> {
        self.add_with(kind, None)
    }

    /// #220: a LabelWriter, a printer the backend listed (`list_cb`): its device URI, its model by its
    /// device ID.
    fn add_labelwriter(&self, found: &Found) -> Result<Arc<Agent>, String> {
        let uri = found.uri.as_str();
        let model = Model::by_device_id(&found.device_id)
            .ok_or_else(|| format!("{uri}: not supported (no PPD for this model)"))?;
        if self
            .devices()
            .iter()
            .any(|d| d.settings().device_uri == uri)
        {
            return Err(format!("{uri}: added already."));
        }
        self.add_with(Kind::LabelWriter, Some((model, uri)))
    }

    fn add_with(
        &self,
        kind: Kind,
        lw: Option<(&'static Model, &str)>,
    ) -> Result<Arc<Agent>, String> {
        let devices = self.devices();
        if let Some(why) = kind.one_only()
            && devices.iter().any(|d| d.kind == kind)
        {
            return Err(format!("{}: {why}.", kind.title()));
        }
        let ids: Vec<String> = devices.iter().map(|d| d.id()).collect();
        let listed: Vec<(&str, Kind)> = ids
            .iter()
            .zip(&devices)
            .map(|(f, d)| (f.as_str(), d.kind))
            .collect();
        let d = self
            .dir
            .join(instances::next_folder(&self.dir, kind, &listed));
        let mut s = Settings::load(&d, kind.printer_type());
        set_hub(&mut s, &HUB.lock().unwrap());
        if let Some((model, uri)) = lw {
            s.printer_type = model.printer_type;
            s.device_uri = uri.to_owned();
        }
        s.save(&d);
        let agent = Arc::new(Agent::new(kind, d, s, self.engine.clone()));
        launch(&agent);
        self.devices.lock().unwrap().push(agent.clone());
        self.save_list();
        Ok(agent)
    }

    /// Remove device (#219), confirmed on the page: its module off, its threads ended, its folder
    /// deleted (PrusaLink deletes the printer's directory, `config_component.py:392-400`). The hub
    /// keeps the machine as it is.
    fn remove(&self, id: &str) {
        let Some(agent) = self.devices().into_iter().find(|d| d.id() == id) else {
            return;
        };
        agent.removed.store(true, Ordering::SeqCst);
        child::stop(&agent);
        agent.module_off();
        if let Some(mgr) = agent.download.lock().unwrap().as_ref() {
            mgr.stop_loop();
        }
        self.devices.lock().unwrap().retain(|d| d.id() != id);
        self.save_list();
        if let Err(e) = std::fs::remove_dir_all(&agent.dir) {
            log::warn!("{}: {e}", agent.dir.display());
        }
    }
}

/// The main process's start of a device: a Marlin in its own process (`child.rs`), any other here.
fn launch(agent: &Arc<Agent>) {
    if agent.kind == Kind::Marlin {
        child::supervise(agent);
    } else {
        start(agent);
    }
}

/// A device's link, module and threads, at the start or when it is added; they end when it is
/// removed.
fn start(agent: &Arc<Agent>) {
    setup_link(agent);
    if agent.settings().on {
        agent.module_on();
    }
    let events = agent.clone();
    std::thread::spawn(move || {
        while !events.gone() {
            if !loop_step(&events) {
                std::thread::sleep(Duration::from_secs_f64(consts::TIMESTAMP_PRECISION));
            }
        }
    });
    let agent = agent.clone();
    std::thread::spawn(move || link_loop(&agent));
}

/// The SDK's `loop_step` (`__init__.py:858-905`) for an event: the next one in the queue goes over
/// the socket; with no socket to be had it is put back, kept for when the connection is back.
/// No server or no token: skipped. Returns whether an item was taken (`queue.get`'s timeout is the
/// caller's sleep).
fn loop_step(agent: &Agent) -> bool {
    let Some(item) = agent.queue.lock().unwrap().pop_front() else {
        return false;
    };
    let s = agent.settings();
    if s.server().is_none() {
        log::warn!("Server is not set, skipping item: {item}");
        return true;
    }
    if s.token.is_empty() {
        log::warn!("No token, skipping item: {item}");
        return true;
    }
    match agent.ensure_ws() {
        Some(ws) if ws.connected() => {
            ws.send(&item);
        }
        _ => {
            agent.queue.lock().unwrap().push_back(item);
            std::thread::sleep(Duration::from_secs_f64(consts::TIMESTAMP_PRECISION));
        }
    }
    true
}

/// The SDK's command and socket, with this device's handlers.
fn setup_link(agent: &Arc<Agent>) {
    let events = agent.clone();
    let event_cb: EventCallback = Arc::new(move |event, source, ts, command_id, kwargs| {
        if events.settings().token.is_empty() {
            return;
        }
        let mut kwargs = kwargs;
        event_transfer_id(&events, &mut kwargs);
        let e = maker_connect_sdk::models::Event::new(event, source, ts, command_id, kwargs);
        let mut payload = e.to_payload();
        if let Value::Object(map) = &mut payload
            && !map.contains_key("state")
        {
            map.insert("state".into(), current_state(&events).value().into());
        }
        // "Create event and push it to queue."
        events.queue.lock().unwrap().push_back(payload);
    });
    *agent.event_cb.lock().unwrap() = Some(event_cb.clone());
    setup_storage(agent, &event_cb);
    let command = Arc::new(Command::new(event_cb.clone()));
    let me = agent.clone();
    let info: CommandHandler =
        Arc::new(move |_| send_info(&me).map_err(|err| HandlerError::Failed(err.repr())));
    command.set_handler(consts::Command::SendInfo, info);
    // `UPGRADE` (part 6b), its `path` as the file handlers take one.
    let me = agent.clone();
    update::setup(&command, move |path| {
        abs_os_path(fs_and_handler(&me).1.as_deref(), path)
    });
    setup_files(agent, &command);
    server_info::setup(agent, &command);
    if agent.kind == Kind::Marlin {
        marlin::setup(agent, &command);
    }
    if agent.kind == Kind::Laser {
        laser::setup(agent, &command);
    }
    if agent.kind == Kind::Psu {
        psu::setup(agent, &command);
    }
    if agent.kind == Kind::MegaCell {
        psu::setup_cells(agent, &command);
    }
    if agent.kind == Kind::OpenOsc {
        psu::setup_meter(agent, &command);
    }
    if agent.kind == Kind::Cutter {
        cutter::setup(agent, &command);
    }
    // A laser takes no download yet (#163): its jobs come with #164. A supply takes none (part 11).
    if !matches!(
        agent.kind,
        Kind::Laser | Kind::Cameras | Kind::Psu | Kind::MegaCell | Kind::Scale | Kind::Scpi
    ) {
        setup_download(agent, &command, event_cb);
    }
    let incoming = command.clone();
    let ws = Arc::new(PrinterWs::new(Arc::new(move |message: String| {
        handle_ws_message(&incoming, &message)
    })));
    *agent.ws.lock().unwrap() = Some(ws);
    *agent.command.lock().unwrap() = Some(command.clone());
    // The runner (PrusaLink `command_handler.py:23-34`); ours: it ends when the device is removed.
    let me = agent.clone();
    std::thread::spawn(move || {
        while !me.gone() {
            command.new_cmd_evt.wait(Some(Duration::from_secs(1)));
            command.run();
        }
    });
    let me = agent.clone();
    std::thread::spawn(move || inotify_loop(&me));
}

/// A file in the device's folder as its Connect path: `/<storage>/<path in it>` (ours, on Windows:
/// its `\\` written `/`).
pub(crate) fn connect_path(agent: &Agent, file: &Path) -> Option<String> {
    let rest = file.strip_prefix(&agent.dir).ok()?;
    Some(format!("/{}", rest.to_string_lossy().replace('\\', "/")))
}

/// `handle_ws_message` (`__init__.py:640-724`).
fn handle_ws_message(command: &Command, message: &str) {
    if message.len() < 9 {
        log::warn!("Too short message: {message}");
        return;
    }
    let (kind, rest) = message.split_at(1);
    let Ok(command_id) = i64::from_str_radix(&rest[..8], 16) else {
        command.reject(Source::Connect, "Invalid command_id", None, Kwargs::new());
        return;
    };
    let body = &rest[8..];
    let (name, args, kwargs, force) = match kind {
        "T" => return,
        "G" | "F" => (
            "GCODE".to_owned(),
            Some(json!([body])),
            Some(json!({"gcode": body})),
            kind == "F",
        ),
        "J" => {
            let Ok(data) = serde_json::from_str::<Value>(body) else {
                command.failed(
                    Source::Connect,
                    "Invalid JSON body",
                    Some(command_id),
                    Kwargs::new(),
                );
                return;
            };
            (
                data["command"].as_str().unwrap_or("").to_owned(),
                data.get("args").cloned(),
                data.get("kwargs").cloned(),
                false,
            )
        }
        _ => {
            log::warn!("Unknown message type: {kind}");
            return;
        }
    };
    if command.check_state(command_id, &name) {
        command.accept(command_id, &name, args, kwargs, force);
    }
}

/// `send_info` (`__init__.py:393-434`), as far as this device has it. Its `storages` are
/// `self.fs.storages()` (`:413`), whose error the command fails with.
/// The agent's listener (`--listen`), for `stream_url`.
static LISTEN: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// A meter's `stream_url`: the listener's port at the address this computer reaches out from
/// (PrusaLink's `get_local_ip`, `util.py:76`); none when there is no such address.
fn stream_url(agent: &Agent) -> Option<String> {
    let port = LISTEN.get()?.rsplit(':').next()?.to_owned();
    let ip = maker_connect_engine::ports::prusalink::lcd_printer::get_local_ip().ok()?;
    Some(format!("http://{ip}:{port}/meters/{}/waveform", agent.id()))
}

fn send_info(agent: &Agent) -> Result<Finish, maker_connect_sdk::files::Error> {
    let s = agent.settings();
    let mut finish = Finish::new(Source::Connect);
    finish.event = Some(consts::Event::Info);
    let known = agent.firmware.lock().unwrap().clone().unwrap_or_default();
    let laser = agent.laser.lock().unwrap().clone();
    let kwargs: Kwargs = json!({
        "type": s.printer_type,
        // The SDK's "Printer firmware version" (`__init__.py:88`): a Marlin's M115 name (part 9);
        // a device the agent cannot ask, the agent's.
        "firmware": known.name.as_deref().unwrap_or(VERSION),
        "sdk": SDK_VERSION,
        "sn": s.serial,
        "fingerprint": s.fingerprint(),
        // Ours: none before `setup_link` made the SDK's `Filesystem`.
        "storages": match agent.fs.lock().unwrap().clone() {
            Some(fs) => fs.storages()?,
            None => Vec::new(),
        },
        // As PrusaLink fills it (`printer_polling.py:501-506`), as far as the agent knows it.
        "network_info": {"hostname": maker_connect_system::computer().host},
        // Part 6a of the extension.
        "agent_id": AGENT_ID.get().cloned().unwrap_or_default(),
        "extensions": agent.kind.extensions(),
        // Part 6a: the computer, for the hub's opt-in usage statistics (#318).
        "computer": computer_info(),
    })
    .as_object()
    .unwrap()
    .clone();
    finish.kwargs = kwargs;
    // Part 4: the laser's settings.
    if agent.kind == Kind::Laser {
        laser::info(&mut finish.kwargs, laser.settings.as_ref());
    }
    // Part 9: what the printer answered M115, once it did.
    if let Some(info) = known.info {
        finish.kwargs.insert("firmware_info".into(), info.into());
    }
    if let Some(caps) = known.capabilities {
        finish
            .kwargs
            .insert("firmware_capabilities".into(), caps.into());
    }
    if let Some(area) = known.area {
        finish.kwargs.insert("firmware_area".into(), area.into());
    }
    // Part 14: an SCPI instrument's `*IDN?` answer, once it answered.
    if let Some(idn) = known.idn {
        finish.kwargs.insert("idn".into(), idn.into());
    }
    // Part 16: a ZOYI meter's `SYST:CAP?` and `SYST:MODE?` answers.
    if let Some(caps) = known.scpi_capabilities {
        finish
            .kwargs
            .insert("scpi_capabilities".into(), caps.into());
    }
    if let Some(mode) = known.instrument_mode {
        finish.kwargs.insert("instrument_mode".into(), mode.into());
    }
    // Part 16, step 6: where the hub reads the waveforms, on this agent's own listener.
    if agent.kind == Kind::OpenOsc
        && let Some(url) = stream_url(agent)
    {
        finish.kwargs.insert("stream_url".into(), url.into());
    }
    Ok(finish)
}

/// `INFO`'s `computer` (part 6a, #318): what the hub's usage statistics say of this computer.
fn computer_info() -> Value {
    let c = maker_connect_system::computer();
    let mut m = serde_json::Map::new();
    m.insert("os".into(), std::env::consts::OS.into());
    m.insert("platform".into(), std::env::consts::ARCH.into());
    m.insert("bits".into(), usize::BITS.into());
    if let Some(n) = c.cores {
        m.insert("cores".into(), n.into());
    }
    if let Some(n) = c.memory {
        m.insert("ram".into(), n.into());
    }
    if let Some(system) = c.system {
        m.insert("system".into(), system.into());
    }
    if let Some(board) = c.board {
        m.insert("board".into(), board.into());
    }
    Value::Object(m)
}

/// PrusaLink's `_send_info_if_changed` (`printer_polling.py:1078-1083`): `INFO` again, as
/// `event_cb(**get_info())` sends it (source `CONNECT`, `__init__.py:409-411`).
pub(crate) fn info_changed(agent: &Agent) {
    let Some(event_cb) = agent.event_cb.lock().unwrap().clone() else {
        return;
    };
    let info = match send_info(agent) {
        Ok(info) => info,
        Err(err) => {
            log::error!("INFO: {}", err.repr());
            return;
        }
    };
    event_cb(
        consts::Event::Info,
        Source::Connect,
        None,
        None,
        info.kwargs,
    );
}

/// `download_finished_cb(transfer)`, as PrusaLink's (`prusa_link.py:519-540`) starts the print of
/// a download with `to_print`: the label goes to the DYMO port (ours: the port in place of
/// PrusaLink's `StartPrint`), its state `PRINTING` as `set_state` says it.
fn label_downloaded(agent: &Agent, transfer: &Transfer) {
    let d = transfer.data().clone();
    let (tape, page_size, tag_mac) = d
        .start_cmd_id
        .and_then(|id| agent.media.lock().unwrap().remove(&id))
        .unwrap_or_default();
    if agent.kind == Kind::Marlin {
        marlin::downloaded(agent, transfer);
        return;
    }
    if d.to_print != Some(true) {
        return;
    }
    let (Some(job), Some(file)) = (d.start_cmd_id, d.os_path.clone()) else {
        return;
    };
    let file = PathBuf::from(file);
    let Some(id) = *agent.dymo.lock().unwrap() else {
        set_state(agent, State::Error, Some("the DYMO module is off"));
        set_state(agent, State::Idle, None);
        return;
    };
    let order = JobOrder {
        id: job,
        name: d.path.clone().unwrap_or_default(),
        download: d.url.clone().unwrap_or_default(),
        size: std::fs::metadata(&file).map_or(0, |m| m.len()),
        from_line: None,
        tape_mm: tape,
        label_length_mm: None,
        page_size,
        tag_mac,
    };
    log::info!("label {job}: downloaded, to the printer");
    agent.printing.store(true, Ordering::SeqCst);
    *agent.label.lock().unwrap() = Some((job, file.clone()));
    *agent.last_reason.lock().unwrap() = None;
    set_state(agent, State::Printing, None);
    let sent = agent
        .engine
        .lock()
        .unwrap()
        .send(id, Order::Job { order, file });
    if sent.is_err() {
        label_ended(agent, false, Some("the DYMO port has ended".into()));
    }
}

/// A label printed, or not: the file goes, the state is `ERROR` with the port's reason when it
/// failed, then `IDLE` (`docs/design/wire.md`, "The first device").
///
/// A job that printed ended in the driver's `PRINTING` (the LabelWriter's driver ends a job only
/// once the printer is ready again): when the last `STATE_CHANGED` said otherwise, that comes
/// first (`docs/design/wire.md`, "The second device").
fn label_ended(agent: &Agent, ok: bool, reason: Option<String>) {
    log::info!(
        "label ended: {}",
        if ok {
            "printed"
        } else {
            reason.as_deref().unwrap_or("failed")
        }
    );
    if let Some((_, file)) = agent.label.lock().unwrap().take() {
        let _ = std::fs::remove_file(file);
    }
    agent.printing.store(false, Ordering::SeqCst);
    if ok && *agent.last_state.lock().unwrap() != Some(State::Printing) {
        set_state(agent, State::Printing, None);
    }
    if !ok {
        let reason = reason.unwrap_or_else(|| "the label did not print".into());
        set_state(agent, State::Error, Some(&reason));
    }
    set_state(agent, State::Idle, None);
}

/// Why an `Action` could not be handed to the device's port.
pub(crate) enum Gone {
    /// The device's module is off: no port.
    Off,
    /// Its port has ended.
    Ended,
}

/// An `Action` to the device's port, waited for until the port says it is done (the Marlin's
/// `run`, PrusaLink's `do_command`, `command_queue.py:69-90`): what the device said, or the port's
/// reason.
pub(crate) fn run_action(
    agent: &Agent,
    command_id: i64,
    action: maker_connect_protocol::Action,
) -> Result<Result<Vec<String>, String>, Gone> {
    let Some(id) = *agent.dymo.lock().unwrap() else {
        return Err(Gone::Off);
    };
    let order = command_id as u32;
    agent
        .engine
        .lock()
        .unwrap()
        .send(id, Order::Command { id: order, action })
        .map_err(|_| Gone::Ended)?;
    loop {
        // Ours: how often the port's report is looked at, not on the wire.
        std::thread::sleep(Duration::from_millis(100));
        let report = agent
            .engine
            .lock()
            .unwrap()
            .report(id)
            .map_err(|_| Gone::Ended)?;
        if let Some(i) = report.done.iter().position(|d| d.id == order) {
            let done = report.done[i].clone();
            let _ = agent.engine.lock().unwrap().reported(id, i + 1, 0);
            return Ok(if done.ok {
                Ok(done.output)
            } else {
                Err(done.reason.unwrap_or_else(|| "failed".to_owned()))
            });
        }
    }
}

/// `set_state(state, source, **kwargs)` (`__init__.py`): the `STATE_CHANGED` event. The source
/// is ours: the device.
fn set_state(agent: &Agent, state: State, reason: Option<&str>) {
    set_state_by(agent, state, reason, Source::Firmware, None);
}

/// [`set_state`] with PrusaLink's expected change (`state_manager.py:378-384`): its source and
/// `command_id`.
fn set_state_by(
    agent: &Agent,
    state: State,
    reason: Option<&str>,
    source: Source,
    command_id: Option<i64>,
) {
    *agent.last_state.lock().unwrap() = Some(state);
    // A Marlin printer's job (PrusaLink's `pre_state_change` → `job.state_changed`, before the state
    // goes out, `prusa_link.py:1019-1024`).
    if agent.kind == Kind::Marlin {
        agent.job.lock().unwrap().state_changed(state);
    }
    let Some(event_cb) = agent.event_cb.lock().unwrap().clone() else {
        return;
    };
    let mut kwargs = Kwargs::new();
    kwargs.insert("state".into(), state.value().into());
    if let Some(reason) = reason {
        kwargs.insert("reason".into(), reason.into());
    }
    // The SDK's `event_cb` adds the printer's job while there is one (`__init__.py:322-323`).
    if agent.kind == Kind::Marlin
        && let Some(id) = agent.job.lock().unwrap().for_api()
    {
        kwargs.insert("job_id".into(), id.into());
    }
    event_cb(
        consts::Event::StateChanged,
        source,
        None,
        command_id,
        kwargs,
    );
    // `post_state_change` → `job.tick` (`prusa_link.py:1026-1029`): after the state went out.
    if agent.kind == Kind::Marlin {
        agent.job.lock().unwrap().tick();
    }
}

fn current_state(agent: &Agent) -> State {
    // Part 5: `IDLE` while its module is on; that state is ours, it prints nothing.
    if agent.kind == Kind::Cameras {
        return State::Idle;
    }
    let report = agent
        .dymo
        .lock()
        .unwrap()
        .and_then(|id| agent.engine.lock().unwrap().report(id).ok());
    if agent.kind == Kind::Marlin {
        return marlin::state(agent, report.as_ref());
    }
    if agent.kind == Kind::Laser {
        return laser::state(agent, report.as_ref());
    }
    // Part 8: the scale is IDLE always, as its port reports (`usbscale/port.rs:81-88`).
    // Part 14: an SCPI instrument is IDLE while it is there.
    if matches!(
        agent.kind,
        Kind::Psu | Kind::MegaCell | Kind::Scale | Kind::Scpi | Kind::OpenOsc
    ) {
        return psu::state(report.as_ref());
    }
    // Part 15: a radio online is IDLE, PRINTING while a tag's picture waits for its tag; failed,
    // or needing a reboot, ERROR.
    // ponytail: one picture at a time, as a label; per-tag jobs when the hub sends to many tags.
    if agent.kind == Kind::Oepl {
        return match report.map(|r| r.telemetry.state) {
            Some(MachineState::Error) => State::Error,
            _ if agent.printing.load(Ordering::SeqCst) => State::Printing,
            _ => State::Idle,
        };
    }
    if agent.kind == Kind::Cutter {
        return cutter::state(agent, report.as_ref());
    }
    if agent.printing.load(Ordering::SeqCst) {
        return match (agent.kind, report) {
            (Kind::LabelWriter, Some(r)) => lw450_state(&r.telemetry),
            _ => State::Printing,
        };
    }
    match report {
        Some(r) if r.telemetry.state == MachineState::Busy => State::Printing,
        _ => State::Idle,
    }
}

/// The LabelWriter's state during a job: the driver's job state by its `STATE:` keyword
/// (`docs/design/prusa-sdk-extension.md`, part 3; driver `src/common/CupsPrintEnvironment.cpp:159-194`):
/// `jsPaperOut` `ATTENTION`, `jsError` `ERROR`, otherwise `PRINTING`.
fn lw450_state(t: &maker_connect_protocol::Telemetry) -> State {
    match t.state_reason.as_deref() {
        Some("com.dymo.out-of-paper-error") => State::Attention,
        Some("com.dymo.general-error") => State::Error,
        _ => State::Printing,
    }
}

/// `STOP_PRINT` on the LabelWriter (`docs/design/prusa-sdk-extension.md`, part 3): the port's Stop,
/// a CUPS cancel. The job's end comes from the port.
fn stop_print(agent: &Agent) -> Result<Finish, HandlerError> {
    let id = *agent.dymo.lock().unwrap();
    if let Some(id) = id {
        let _ = agent
            .engine
            .lock()
            .unwrap()
            .send(id, Order::Control(maker_connect_protocol::JobControl::Stop));
    }
    Ok(Finish::new(Source::Connect))
}

/// The cameras device's turn of the link loop (part 5): registration, then `IDLE` with no keys of its
/// own while its module is on. Its cameras register themselves (`cameras.rs`).
fn cameras_link(agent: &Arc<Agent>, server: &str, s: &Settings) {
    if !agent.module_running() {
        agent.hub_seen(false);
        agent.set_status("the module is off");
        return;
    }
    if s.token.is_empty() {
        agent.hub_seen(false);
        register(agent, server, s);
        return;
    }
    let mut kwargs = Kwargs::new();
    if let Some(cmd) = agent.command.lock().unwrap().as_ref()
        && cmd.state().is_some()
    {
        kwargs.insert("command_id".into(), cmd.command_id().into());
    }
    let telemetry = maker_connect_sdk::models::Telemetry::new(current_state(agent), None, kwargs);
    let sent = agent.send(&telemetry.to_payload());
    agent.hub_seen(sent);
    agent.set_status(if sent {
        "linked to the hub"
    } else {
        "the hub cannot be reached"
    });
}

/// Registration, then telemetry once a second while the DYMO is there.
fn link_loop(agent: &Arc<Agent>) {
    while !agent.gone() {
        std::thread::sleep(Duration::from_secs(1));
        if agent.gone() {
            return;
        }
        let s = agent.settings();
        let Some(server) = s.server() else {
            agent.hub_seen(false);
            agent.set_status("no hub address");
            continue;
        };
        if agent.kind == Kind::Marlin {
            marlin::show(agent);
        }
        if agent.kind == Kind::Cameras {
            cameras_link(agent, &server, &s);
            continue;
        }
        let Some(id) = *agent.dymo.lock().unwrap() else {
            agent.hub_seen(false);
            agent.set_status(if s.on && agent.kind.serial() {
                NOT_THERE
            } else {
                "the module is off"
            });
            continue;
        };
        if s.token.is_empty() {
            agent.hub_seen(false);
            register(agent, &server, &s);
            continue;
        }
        let report = match agent.engine.lock().unwrap().report(id) {
            Ok(r) => r,
            Err(_) => continue,
        };
        let label = agent.label.lock().unwrap().as_ref().map(|(job, _)| *job);
        if agent.kind == Kind::Marlin {
            if marlin::present(&report) {
                marlin::tick(agent, &report);
            }
        } else if agent.kind == Kind::Laser {
            if laser::present(&report) {
                laser::tick(agent, &report);
            }
        } else if agent.kind == Kind::Psu {
            psu::firmware(agent, &report);
        } else if agent.kind == Kind::MegaCell {
            // Its firmware and its `who_am_i` answer (`firmware_info`, the hub's `ChT`): `INFO` again
            // when either changes.
            let firmware = marlin::Firmware {
                name: report.telemetry.firmware.clone(),
                info: report
                    .telemetry
                    .identity
                    .as_ref()
                    .and_then(|i| i.firmware_info.clone()),
                ..Default::default()
            };
            if firmware.name.is_some() && agent.firmware.lock().unwrap().as_ref() != Some(&firmware)
            {
                *agent.firmware.lock().unwrap() = Some(firmware);
                info_changed(agent);
            }
        } else if matches!(agent.kind, Kind::Ql580n | Kind::Ql1060n)
            && let Some(info) = report
                .telemetry
                .identity
                .as_ref()
                .and_then(|i| i.firmware_info.clone())
        {
            // A network Brother QL's SNMP answer of what it is (#309): `INFO` again with it.
            let firmware = marlin::Firmware {
                info: Some(info),
                ..Default::default()
            };
            if agent.firmware.lock().unwrap().as_ref() != Some(&firmware) {
                *agent.firmware.lock().unwrap() = Some(firmware);
                info_changed(agent);
            }
        } else if agent.kind == Kind::Cutter {
            cutter::tick(agent, &report);
        } else if agent.kind == Kind::Oepl {
            // Part 15: a tag's picture ends as a label does.
            if let Some(job) = label
                && let Some(end) = report.job_ends.iter().find(|e| e.id == job).cloned()
            {
                let _ = agent.engine.lock().unwrap().reported(
                    id,
                    report.done.len(),
                    report.job_ends.len(),
                );
                label_ended(agent, end.ok, end.reason);
            }
            // Each change a `STATE_CHANGED`, with OpenEPaperLink's text as its reason.
            let now = current_state(agent);
            if *agent.last_state.lock().unwrap() != Some(now) {
                set_state(agent, now, report.telemetry.problem.as_deref());
            }
        } else if matches!(agent.kind, Kind::Scpi | Kind::OpenOsc) {
            // Part 14: its `*IDN?` answer in `INFO`, sent again when it changed; part 16: the
            // meter's `SYST:CAP?` and `SYST:MODE?` answers beside it.
            let identity = report.telemetry.identity.as_ref();
            let firmware = marlin::Firmware {
                idn: identity.and_then(|i| i.idn.clone()),
                scpi_capabilities: identity.and_then(|i| i.scpi_capabilities.clone()),
                instrument_mode: identity.and_then(|i| i.instrument_mode.clone()),
                ..Default::default()
            };
            if firmware.idn.is_some() && agent.firmware.lock().unwrap().as_ref() != Some(&firmware)
            {
                *agent.firmware.lock().unwrap() = Some(firmware);
                info_changed(agent);
            }
        } else if let Some(job) = label
            && let Some(end) = report.job_ends.iter().find(|e| e.id == job).cloned()
        {
            let _ =
                agent
                    .engine
                    .lock()
                    .unwrap()
                    .reported(id, report.done.len(), report.job_ends.len());
            label_ended(agent, end.ok, end.reason);
        } else if label.is_some() && agent.kind.labelwriter() {
            // The driver's job state as it changes, each change a `STATE_CHANGED` (`set_state`).
            let state = lw450_state(&report.telemetry);
            if *agent.last_state.lock().unwrap() != Some(state) {
                // The PPD's own text for the driver's keyword as the event's `reason` (part 3).
                set_state(agent, state, report.telemetry.problem.as_deref());
            }
        } else if label.is_some() && agent.kind == Kind::Tsp143 {
            // #311 part 2: CUPS's `printer-state-message` (the port's `Cupsd`, job.c:5499-5503) as it
            // changes, each change a `STATE_CHANGED` PRINTING with it as the `reason` (ours, as part 3's).
            let message = report.telemetry.problem.clone();
            if *agent.last_reason.lock().unwrap() != message {
                set_state(agent, State::Printing, message.as_deref());
                *agent.last_reason.lock().unwrap() = message;
            }
        }
        // Gone: nothing is sent, the socket ends and the hub sees it away (`wire.md`).
        let gone = match agent.kind {
            Kind::Marlin => !marlin::present(&report),
            Kind::Laser => !laser::present(&report),
            Kind::Psu | Kind::MegaCell | Kind::Cutter | Kind::Scale => !report.connected,
            Kind::Pnp | Kind::LabelWriter => !report.connected,
            Kind::Ql580n | Kind::Ql1060n => !report.connected,
            Kind::Tsp143 | Kind::Scpi | Kind::Oepl | Kind::OpenOsc => !report.connected,
            Kind::Cameras => unreachable!("the cameras device has its own turn (cameras_link)"),
        };
        if gone {
            agent.hub_seen(false);
            let status = format!("the {} is not connected", agent.title());
            if *agent.status.lock().unwrap() != status {
                // why: the port's state and its text (OctoPrint's `getStateString`)
                log::warn!(
                    "{}: {:?} {:?}",
                    status,
                    report.telemetry.comm_state,
                    report.telemetry.problem
                );
            }
            agent.set_status(status);
            if let Some(ws) = agent.ws.lock().unwrap().clone()
                && ws.connected()
            {
                ws.disconnect();
            }
            continue;
        }
        // The LabelWriter adds no key: its reason is in its `STATE_CHANGED` (part 3).
        let mut kwargs = match agent.kind {
            Kind::Pnp => dymo_telemetry(&report.telemetry),
            Kind::LabelWriter => Kwargs::new(),
            Kind::Ql580n | Kind::Ql1060n => brother_telemetry(&report.telemetry),
            Kind::Tsp143 => Kwargs::new(),
            Kind::Marlin => marlin::telemetry(&report.telemetry),
            Kind::Laser => {
                laser::telemetry(&report.telemetry, *agent.machine_state.lock().unwrap())
            }
            Kind::Psu => psu::telemetry(&report.telemetry),
            Kind::MegaCell => psu::cells(&report.telemetry),
            Kind::Cutter => cutter::telemetry(&report.telemetry),
            Kind::Scale => psu::scale(&report.telemetry),
            Kind::Scpi => Kwargs::new(),
            Kind::OpenOsc => psu::meter(&report.telemetry),
            // Part 15: the radio's state as OpenEPaperLink's page names it, in part 4's
            // `machine_state`; its tags as they last checked in, in `oepl_tags` (ours).
            Kind::Oepl => {
                let t = &report.telemetry;
                let mut k: Kwargs = t
                    .comm_state
                    .iter()
                    .map(|s| ("machine_state".to_owned(), s.as_str().into()))
                    .collect();
                if !t.oepl_tags.is_empty() {
                    k.insert(
                        "oepl_tags".into(),
                        serde_json::to_value(&t.oepl_tags).unwrap_or_default(),
                    );
                }
                k
            }
            Kind::Cameras => unreachable!("the cameras device has its own turn (cameras_link)"),
        };
        if let Some(cmd) = agent.command.lock().unwrap().as_ref()
            && cmd.state().is_some()
        {
            kwargs.insert("command_id".into(), cmd.command_id().into());
        }
        // The SDK's `telemetry` adds the printer's job while there is one (`__init__.py:346-347`):
        // a Marlin printer's, as PrusaLink keeps it (`job.rs`).
        if agent.kind == Kind::Marlin
            && let Some(id) = agent.job.lock().unwrap().for_api()
        {
            kwargs.insert("job_id".into(), id.into());
        }
        if !telemetry_transfer(agent, &mut kwargs) {
            continue;
        }
        let telemetry =
            maker_connect_sdk::models::Telemetry::new(current_state(agent), None, kwargs);
        let sent = agent.send(&telemetry.to_payload());
        agent.hub_seen(sent);
        if sent {
            agent.set_status("linked to the hub");
        } else {
            agent.set_status("the hub cannot be reached");
        }
    }
}

/// What the DYMO tells beyond its state, as the hub reads it (`docs/design/wire.md`, "The first
/// device"): whether a cassette is in, its charge, its status bytes; what the port does not know
/// is left out.
fn dymo_telemetry(t: &maker_connect_protocol::Telemetry) -> Kwargs {
    let mut kwargs = Kwargs::new();
    if let Some(c) = t.cassette {
        kwargs.insert("media_loaded".into(), c.into());
    }
    if let Some(b) = t.battery_percent {
        kwargs.insert("battery_percent".into(), b.into());
    }
    if let Some(r) = &t.raw_status {
        kwargs.insert("raw_status".into(), r.clone().into());
    }
    kwargs
}

/// What a network Brother QL tells over SNMP (#309, ours): whether a roll is in, the roll's
/// name, its conditions.
fn brother_telemetry(t: &maker_connect_protocol::Telemetry) -> Kwargs {
    let mut kwargs = Kwargs::new();
    if let Some(c) = t.cassette {
        kwargs.insert("media_loaded".into(), c.into());
    }
    if let Some(m) = &t.media_name {
        kwargs.insert("media_name".into(), m.clone().into());
    }
    if t.cassette.is_some() {
        // "" when there is none: the SDK drops a null (`filter_null`), so the hub would keep the
        // last one.
        kwargs.insert(
            "problem".into(),
            t.problem.clone().unwrap_or_default().into(),
        );
    }
    kwargs
}

/// `register` and the poll (`__init__.py:726-757`, `:823-882`).
fn register(agent: &Agent, server: &str, s: &Settings) {
    let code = agent.code.lock().unwrap().clone();
    match code {
        None => {
            let body = json!({
                "sn": s.serial,
                "fingerprint": s.fingerprint(),
                "printer_type": s.printer_type,
                "firmware": VERSION,
            });
            let mut request = ureq::post(&format!("{server}/p/register"))
                .timeout(Duration::from_secs(consts::CONNECTION_TIMEOUT));
            for (k, v) in agent.headers(false) {
                if let Some(v) = v {
                    request = request.set(&k, &v);
                }
            }
            match request
                .set("Content-Type", "application/json")
                .send_string(&body.to_string())
            {
                Ok(r) => {
                    if let Some(code) = r.header("Code") {
                        *agent.code.lock().unwrap() = Some(code.to_owned());
                        agent.set_status(format!("enter code {code} on the hub"));
                    }
                }
                Err(e) => agent.set_status(format!("registration refused: {e}")),
            }
        }
        Some(code) => {
            let mut request = ureq::get(&format!("{server}/p/register"))
                .timeout(Duration::from_secs(consts::CONNECTION_TIMEOUT))
                .set("Code", &code);
            for (k, v) in agent.headers(false) {
                if let Some(v) = v {
                    request = request.set(&k, &v);
                }
            }
            match request.call() {
                Ok(r) if r.status() == 200 => {
                    if let Some(token) = r.header("Token") {
                        let mut settings = agent.settings.lock().unwrap();
                        settings.token = token.to_owned();
                        settings.save(&agent.dir);
                        *agent.code.lock().unwrap() = None;
                        agent.set_status("registered");
                    }
                }
                Ok(_) => agent.set_status(format!("enter code {code} on the hub")),
                Err(ureq::Error::Status(404, _)) => {
                    *agent.code.lock().unwrap() = None;
                }
                Err(e) => agent.set_status(format!("registration: {e}")),
            }
        }
    }
}

struct Logger;
static LOGGER: Logger = Logger;
impl log::Log for Logger {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Info
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            eprintln!("{} {}", r.level(), r.args());
        }
    }
    fn flush(&self) {}
}

#[cfg(test)]
mod tests;
