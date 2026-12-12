//! What a machine is and reports, and what the hub asks of it: the types the device engine
//! (`maker-connect-engine`) and the hub share. Plain JSON with lowercase names.

use serde::{Deserialize, Serialize};

/// What kind of machine an agent drives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MachineKind {
    /// An FDM 3D printer.
    Fdm,
    Laser,
    Cnc,
    /// A cutting plotter: vinyl, paper, card (Cricut, Silhouette, Roland).
    Cutter,
    /// A label printer (Brother, DYMO, Zebra).
    Label,
    /// A paper printer.
    Paper,
    /// A scale: it reports a weight, nothing more (DYMO's M-series).
    Scale,
    /// A bench power supply (`riden.rd6006`, `docs/design/prusa-sdk-extension.md` part 11).
    Psu,
    /// A multi-slot battery cell tester (`megacell.charger`, `docs/design/prusa-sdk-extension.md` part 12).
    CellTester,
    /// An SCPI test instrument (`scpi.instrument`, `docs/design/prusa-sdk-extension.md` part 14):
    /// known by its `*IDN?` answer; no model yet.
    Instrument,
    Other,
    /// Not a machine: the device that carries an agent's USB cameras (`maker-connect.cameras`,
    /// `docs/design/prusa-sdk-extension.md` part 5). The hub keeps it for its token, which the
    /// cameras register with, and lists it among no machines: its cameras are in Space → Cameras.
    Cameras,
    /// Not a machine: a board that opens locks (`maker-connect.door-controller`,
    /// `docs/design/prusa-sdk-extension.md` part 7). Its locks belong to Space → Access, so it is
    /// in no list of machines.
    DoorController,
    /// Not a machine: an OpenEPaperLink radio on the agent (`oepl.radio`,
    /// `docs/design/prusa-sdk-extension.md` part 15); it is in Space → Displays, where its tags
    /// will be.
    Display,
}

impl MachineKind {
    pub fn label(self) -> &'static str {
        match self {
            MachineKind::Fdm => "3D printer",
            MachineKind::Laser => "Laser",
            MachineKind::Cnc => "CNC",
            MachineKind::Cutter => "Cutting plotter",
            MachineKind::Label => "Label printer",
            MachineKind::Paper => "Paper printer",
            MachineKind::Scale => "Scale",
            MachineKind::Psu => "Bench power supply",
            MachineKind::CellTester => "Cell tester",
            MachineKind::Instrument => "Test instrument",
            MachineKind::Other => "Machine",
            MachineKind::Cameras => "Cameras",
            MachineKind::DoorController => "Door controller",
            MachineKind::Display => "Display",
        }
    }
}

/// One lock of a door controller, as its telemetry's `locks` tells it (part 7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockState {
    /// Its number, from 0.
    pub lock: u32,
    /// What the lock's input reads; `None` when the input cannot be read.
    pub door: Option<DoorReading>,
    /// Seconds until it may be opened again (0: it may).
    pub resting_s: u32,
}

/// What a lock's input reads (part 7): `"open"` or `"closed"`. A lock without a switch reads open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DoorReading {
    Open,
    Closed,
}

/// What a machine is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MachineState {
    /// The agent runs, but its machine is not connected (switched off, no cable).
    #[default]
    Disconnected,
    /// Ready for a job.
    Idle,
    /// Running a job.
    Busy,
    Paused,
    /// Waits for someone to do something before it can work: a label printer without a
    /// cassette, a printer out of filament. Not an error: the reason is known
    /// ([`Telemetry::problem`]). Prusa Connect's ATTENTION.
    Attention,
    Error,
}

impl MachineState {
    pub fn label(self) -> &'static str {
        match self {
            MachineState::Disconnected => "Disconnected",
            MachineState::Idle => "Idle",
            MachineState::Busy => "Busy",
            MachineState::Paused => "Paused",
            MachineState::Attention => "Attention",
            MachineState::Error => "Error",
        }
    }
}

/// A job's progress on the machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobProgress {
    pub file: String,
    /// How far, as `done` of `total` (bytes of the file, or percent).
    pub done: u64,
    pub total: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elapsed_s: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remaining_s: Option<u64>,
}

/// A file on its way to the machine, as the machine itself counts it (a Buddy printer's
/// `transfer_*` telemetry, `render.cpp:159-162` of Buddy 9.1.0).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TransferProgress {
    /// `transfer_id`.
    pub id: u64,
    /// `transfer_transferred`: the bytes it has.
    pub transferred: u64,
    /// `transfer_progress`: percent, one decimal.
    pub percent: f32,
    /// `transfer_time_remaining`, seconds; 0 while it has no estimate (`monitor.cpp:258-267`).
    pub remaining_s: u64,
}

/// A question on a printer's screen, with its buttons in order (Marlin's host prompt:
/// `//action:prompt_begin`, `prompt_button`, `prompt_show`); answered with the button's
/// index (`M876 S<index>`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Prompt {
    pub text: String,
    pub buttons: Vec<String>,
}

/// One tool of a machine with several: its number (from 1, as on its screen), its nozzle's
/// temperature and target (0: off), and whether it is the one printing.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ToolHeat {
    pub number: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nozzle_c: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nozzle_target_c: Option<f32>,
    #[serde(default)]
    pub active: bool,
}

/// A file on a printer's SD card, as OctoPrint's `getSdFiles` gives it (`comm.py:2016`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SdFile {
    /// Its name on the card, the short (8.3) path OctoPrint selects it by ("/prints~1/benchy~1.gco").
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<i64>,
    /// The long path the printer gave (`M20 L`), or the name when it gave none.
    pub longname: String,
    /// Seconds since the epoch, when the printer gave a time (`M20 T`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<i64>,
}

/// An agent's report on its machine.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Telemetry {
    pub state: MachineState,
    /// The machine's firmware, once known ("Marlin 2.1.2", "Prusa-Firmware 3.14.0").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub firmware: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nozzle_c: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bed_c: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job: Option<JobProgress>,
    /// A file on its way to it, while one is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transfer: Option<TransferProgress>,
    /// The temperatures it heats to; 0 when off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nozzle_target_c: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bed_target_c: Option<f32>,
    /// Whether the heater has power now (Marlin's `@:` and `B@:` above 0), where told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nozzle_heating: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bed_heating: Option<bool>,
    /// A question on its screen with buttons, waiting for an answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<Prompt>,
    /// The chamber or enclosure, where the machine has one (Prusa's CORE One, the XL's
    /// enclosure): its temperature and what it heats or cools to (0: none set).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chamber_c: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chamber_target_c: Option<f32>,
    /// Each tool, where it has more than one (the XL's heads, an INDX's tools); `nozzle_c`
    /// above is the active one's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<ToolHeat>,
    /// Fan speeds, where the machine tells them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub print_fan_rpm: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hotend_fan_rpm: Option<u32>,
    /// Where the tool is: X, Y, Z (Marlin's M114); an axis the machine has not told is `None`
    /// (a Prusa on Connect that has told only Z).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position_mm: Option<[Option<f32>; 3]>,
    /// The speed factor (M220), 100 as sliced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed_percent: Option<f32>,
    /// The flow factor (M221), 100 as sliced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow_percent: Option<f32>,
    /// The material loaded ("PETG"), where the machine knows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    /// A door controller's locks as its last frame told them, in lock order (`locks`,
    /// `docs/design/prusa-sdk-extension.md` part 7).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locks: Option<Vec<LockState>>,
    /// A Buddy printer's heads as its last Full telemetry frame wrote them: by tool id (`"0"`,
    /// `"1"`), each member's value by Buddy's name (`nozzle_temp`, `active`, ...) (Buddy 9.1.0
    /// `render.cpp:223-292`). The values above (`nozzle_c`, `tools`, the fans) are read off it.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub tool_tree: std::collections::BTreeMap<String, serde_json::Map<String, serde_json::Value>>,
    /// The job the machine runs now (its progress is [`Telemetry::job`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job_id: Option<i64>,
    /// A GRBL machine's settings, once read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grbl: Option<GrblSettings>,
    /// A job that ended since the last report.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job_end: Option<JobEnd>,
    /// Commands from the hub carried out since the last report.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub done: Vec<CommandDone>,
    /// A bed mesh, once, when the machine has just measured or reported one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh: Option<Mesh>,
    /// What the machine says it is, so the hub can pick its profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<Identity>,
    /// A label printer: whether a cassette (or roll) is in. It cannot tell which: the owner
    /// says that on the website.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cassette: Option<bool>,
    /// A label printer: the roll's name as the printer gives it (a network Brother QL's
    /// `prtInputMediaName`, "38mm x 90mm / 1-1/2\" x 3-1/2\"").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_name: Option<String>,
    /// Why the machine cannot work now, in its own words ("no cassette").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// Someone said on the printer itself that its bed is clear (Prusa's "Set Ready" in its
    /// menu, `//action:ready`): news once, like a finished command.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bed_clear: bool,
    /// Someone took that back on the printer itself (Prusa's menu, `//action:not_ready`):
    /// news once.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not_ready: bool,
    /// Someone asked on the printer to print the last job again (Prusa's MK3: "Reprint" in
    /// its menu, `//action:start`): news once.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reprint: bool,
    /// The steel sheet chosen on the printer (Prusa's MK3: its name, "Smooth1").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet: Option<String>,
    /// How it prints: "normal" or "silent" (Prusa's MK3 mode, from its EEPROM).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub print_mode: Option<String>,
    /// Whether an SD card is in it, where it tells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sd_card: Option<bool>,
    /// The files on its SD card as its reference last listed them (OctoPrint's `getSdFiles`);
    /// `None` where it does not list the card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sd_files: Option<Vec<SdFile>>,
    /// Its MMU: the slot in use (0-based), and what it is doing ("Feeding to nozzle").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mmu_slot: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mmu_doing: Option<String>,
    /// Its lifetime totals as it keeps them (Prusa's MK3 EEPROM): filament in metres, and
    /// minutes of printing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_filament_m: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_print_min: Option<u32>,
    /// The time left is the agent's own estimate (from how long the lines so far took), not
    /// the slicer's (PrusaLink's `inaccurate_estimates`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub time_estimated: bool,
    /// How long until the next filament change in the print, in seconds (the slicer's
    /// `M73` C/D, "Change in mins").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filament_change_s: Option<u64>,
    /// Something it does by itself that takes a while and wants no commands meanwhile
    /// ("Calibrating its thermal model").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doing: Option<String>,
    /// A printer on OctoPrint's serial layer: Marlin's `busy:` keepalive (`HOST_KEEPALIVE_FEATURE`,
    /// `gcode.cpp:1299-1322`) came since the last `ok`. Shown only (owner, 2026-12-02: Busy on
    /// the hub, a deliberate difference from OctoPrint, which only resets its timeout on it).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub firmware_busy: bool,
    /// The byte of the printed file the printer has reached, while a job runs from a file the
    /// agent streams (`printing_file_byte`, SDK extension part 9; OctoPrint's `filepos`): the
    /// G-code viewer follows the print by it (#112).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub printing_file_byte: Option<u64>,
    /// A battery-powered machine's charge, in percent, as the machine itself says it (a
    /// DYMO LabelManager PnP: byte 3 of its status).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub battery_percent: Option<u8>,
    /// The machine's own status as it answered, in hex, where it is not yet understood
    /// in full (a DYMO's eight bytes), to find out what the rest says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_status: Option<String>,
    /// A label printer on DYMO's CUPS driver: the driver's own `STATE:` keyword during a job,
    /// unchanged (`com.dymo.out-of-paper-error`); none after `STATE: none`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state_reason: Option<String>,
    /// A printer on OctoPrint's serial layer: its `MachineCom` state as `comm.py:445-460` names it
    /// (`STATE_OPERATIONAL`), unchanged; [`Telemetry::state`] merges some of them. The agent maps it
    /// to the protocol's state (`docs/design/prusa-sdk-extension.md`, part 9).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comm_state: Option<String>,
    /// A scale's reading, as the scale says it (`ports/usbscale`, docs/archive/plans/agent-engine.md Step 3e).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<ScaleReading>,
    /// A bench power supply's values, as riden-dongle's `get_all_values` decodes them
    /// (`ports/riden`, `docs/design/prusa-sdk-extension.md` part 11).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub psu: Option<PsuReading>,
    /// A cell tester's slots, as the charger's `get_cells_info` sends them (`ports/megacell`, part 12).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cells: Option<Vec<CellReading>>,
    /// A ZOYI meter on OpenOSC: its DMM and generator answers, as read (part 16, step 3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub openosc: Option<OpenOscReading>,
    /// An OpenEPaperLink radio's tags, each as its last check-in told it (part 15, step 2).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub oepl_tags: Vec<OeplTag>,
    /// The agent itself: where it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentInfo>,
}

/// A tag's check-in (`struct AvailDataReq`, OpenEPaperLink `oepl-proto.h:74-85`), with its mac as
/// `mac2hex` prints it (`tag_db.cpp:120-123`) and when the agent heard it (Unix seconds, ours).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OeplTag {
    pub mac: String,
    pub lqi: u8,
    pub rssi: i8,
    pub temperature: i8,
    pub battery_mv: u16,
    pub hw_type: u8,
    pub wakeup_reason: u8,
    pub capabilities: u8,
    pub sw_version: u16,
    pub channel: u8,
    pub last_seen: i64,
}

/// A ZOYI meter's answers as read, not split (part 16, step 3): each `None` until asked.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OpenOscReading {
    /// `SYST:DMM:RES?`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dmm_result: Option<String>,
    /// `SYST:DMM:STAT?`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dmm_statistics: Option<String>,
    /// `SYST:DMM:RANG:LIST?`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dmm_ranges: Option<String>,
    /// `SYST:DMM:TEMP:UNIT?`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dmm_temperature_unit: Option<String>,
    /// `readAll`'s answers, each under its query (`SOUR:FUNC?` …).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generator: Option<std::collections::BTreeMap<String, String>>,
    /// Step 7: the scope's state polls, each answer under its query (`CHAN1:SCAL?` …).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope_state: Option<std::collections::BTreeMap<String, String>>,
    /// Step 7: `WAV:MEAS?` as read, under `CHAN1` / `CHAN2`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope_measurements: Option<std::collections::BTreeMap<String, String>>,
    /// Step 9: `BODE:STAT?`, `BODE:CONT:OPT? <row>` (all pages) and `BODE:CONT? <row>` as read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope_analysis: Option<std::collections::BTreeMap<String, String>>,
    /// Step 10: `SYST:CAL:STAT?`, `ACQ:INT?`, `OUTP?`, `ACQ:INT:STAT?` as read, and `base`: the run's
    /// baseline `SYST:CAL:STAT?`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope_calibration: Option<std::collections::BTreeMap<String, String>>,
}

/// A bench power supply's values (part 11): the names are riden-dongle's `AllValues` fields
/// (`riden_modbus.h:55-67`); `protection` and `output_mode` are the registers as sent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PsuReading {
    pub voltage_set: f64,
    pub current_set: f64,
    pub voltage_out: f64,
    pub current_out: f64,
    pub power_out: f64,
    pub voltage_in: f64,
    pub output_on: bool,
    /// `0x0011`: 0 CV, 1 CC.
    pub output_mode: u16,
    /// `0x0010`: 0 none, 1 OVP, 2 OCP, 3 OTP (the PDF's, owner's exception).
    pub protection: u16,
    /// Preset 0's OVP and OCP (`M0_OVP` 82, `M0_OCP` 83), as `get_preset(0)` reads them: riden-dongle's
    /// `Preset` field names. None from an agent that does not read them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub over_voltage_protection: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub over_current_protection: Option<f64>,
}

/// One slot of a cell tester (part 12): `get_cells_info`'s keys as the charger sends them
/// (megacnc `API_README.md:79-99`, the same 19 measured on MCCReg V1.0.2); the reserved
/// `ChC`, `CcO`, `DcO`, `StT` not kept. `StS` is the charger's state name as sent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CellReading {
    #[serde(rename = "CiD")]
    pub cid: u32,
    #[serde(rename = "VlT")]
    pub vlt: f64,
    #[serde(rename = "AmP")]
    pub amp: i64,
    #[serde(rename = "CaP")]
    pub cap: f64,
    #[serde(rename = "CCa")]
    pub cca: f64,
    #[serde(rename = "StS")]
    pub sts: String,
    pub esr: f64,
    #[serde(rename = "AcL")]
    pub acl: f64,
    #[serde(rename = "DiC")]
    pub dic: i64,
    #[serde(rename = "CoC")]
    pub coc: i64,
    #[serde(rename = "TmP")]
    pub tmp: f64,
    #[serde(rename = "MaV")]
    pub mav: f64,
    #[serde(rename = "StV")]
    pub stv: f64,
    #[serde(rename = "MiV")]
    pub miv: f64,
    #[serde(rename = "GiD")]
    pub gid: i64,
}

/// What a scale's report says, decoded as usbscale's `print_scale_data` does (HID POS 1.02 §6.2.4):
/// the scale's own status, unit and scaling exponent, and the weight in the scale's own unit (no
/// conversion to grams).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScaleReading {
    /// The status byte as the scale sent it.
    pub status: u8,
    /// usbscale's text for it ("Weighing...", "Scale reports Over Weight"), "unknown n" for a
    /// status it does not know; empty for 4, for which usbscale prints the weight instead.
    pub status_text: String,
    /// The unit byte as the scale sent it.
    pub unit: u8,
    /// usbscale's `UNITS` name ("g", "oz"), "unknown unit n" above 12.
    pub unit_name: String,
    /// The scaling exponent (a signed byte): the weight is `raw` times ten to it.
    pub exponent: i8,
    /// The weight bytes (little endian) as sent.
    pub raw: u16,
    /// `raw` times ten to `exponent`, in the scale's own unit.
    pub weight: f64,
}

/// The computer an agent runs on, as it tells.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentInfo {
    pub version: String,
    /// The git commit it was built from (`1d5c84c`, `-dirty` when files differed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<String>,
    /// When it was built: `2026-11-04 14:35 UTC`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub built: Option<String>,
    /// `windows`, `macos`, `linux`, and the processor: `x86_64`, `aarch64`.
    pub os: String,
    pub arch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hostname: Option<String>,
    /// Its address on the network it reaches the hub through.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
}

/// What a machine says it is: M115's `MACHINE_TYPE` ("Prusa-MINI"), and on a Prusa its
/// model code (M862.2 Q: 120 for a MINI, 302 for an MK3S).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Identity {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_code: Option<u32>,
    /// A Buddy-firmware Prusa's type as it tells Prusa Connect ("2.1.0" for a MINI).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub printer_type: Option<String>,
    /// Its serial number (Prusa's MK3: `PRUSA SN`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial: Option<String>,
    /// The nozzle's diameter as it says it, in mm ("0.40"; Prusa's MK3: `M862.1 Q`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nozzle_mm: Option<String>,
    /// Its MMU's firmware, where one is connected ("3.0.3+896"; Prusa's MK3: `M707`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mmu_firmware: Option<String>,
    /// A Marlin printer's `M115` answer, its first line's keys and values, as OctoPrint keeps it
    /// (`Printer.firmware_info["data"]`; extension part 9, `firmware_info`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub firmware_info: Option<serde_json::Map<String, serde_json::Value>>,
    /// Its `Cap:` lines, as OctoPrint keeps them (`_firmware_capabilities`; part 9,
    /// `firmware_capabilities`), once the report ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub firmware_capabilities: Option<serde_json::Map<String, serde_json::Value>>,
    /// Its `area:` line (Marlin `M115_GEOMETRY_REPORT`): the travel (`full`) and the bed (`work`), each
    /// `min` and `max` per axis in mm (part 9, `firmware_area`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub firmware_area: Option<serde_json::Map<String, serde_json::Value>>,
    /// An SCPI instrument's answer to `*IDN?`, as pyvisa's `query("*IDN?")` returns it: one string,
    /// not split (`ports/pyvisa`, `docs/design/prusa-sdk-extension.md` part 14, `idn`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idn: Option<String>,
    /// A ZOYI meter's `SYST:CAP?` answer as read, not split (part 16, `scpi_capabilities`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scpi_capabilities: Option<String>,
    /// A ZOYI meter's `SYST:MODE?` answer: `SCOP`, `DMM` or `GEN` (part 16, `instrument_mode`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instrument_mode: Option<String>,
}

/// A file for the machine to run (`download`: where the file is), streamed to the machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobOrder {
    pub id: i64,
    pub name: String,
    pub download: String,
    pub size: u64,
    /// Start at this 1-based line of the file, not at its start: resuming a job that was
    /// interrupted (the machine rebuilds where it was with the laser off, then goes on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_line: Option<u64>,
    /// A label printer's job: the width of the tape loaded, in mm, as the owner said. The
    /// file is then a PNG, one pixel per dot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tape_mm: Option<u32>,
    /// A label printer's job on die-cut labels: how long a label is, in mm (a DYMO
    /// LabelWriter finds the gap after it). None on tape or a continuous roll.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_length_mm: Option<u32>,
    /// A LabelWriter's job: the PPD's `PageSize` choice of the roll loaded (`w79h252.2`), as CUPS's
    /// `-o PageSize=<name>`; the port marks exactly that page (W2b). None: the length chooses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_size: Option<String>,
    /// A picture for an OpenEPaperLink tag (part 15, `tag_mac`): the tag's address, 16 hex digits
    /// as OpenEPaperLink prints it. The file is then a PNG at the tag's pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag_mac: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobControl {
    Pause,
    Resume,
    /// Stop now: motion stops, the laser or heaters go off.
    Stop,
}

/// How a job ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobEnd {
    pub id: i64,
    /// All of it ran.
    pub ok: bool,
    /// It was stopped on request (not ok, not a failure).
    #[serde(default)]
    pub stopped: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Where it could start again if it did not run to the end (a 1-based line of the file).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restart_line: Option<u64>,
}

/// A GRBL controller's settings that matter before a job: read with `$$`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GrblSettings {
    /// `$32`: laser mode. Off, the beam stays on while the head stops between moves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub laser_mode: Option<bool>,
    /// `$30`: the `S` value for full power.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_power: Option<f64>,
    /// `$130`, `$131`, `$132`: how far each axis travels, mm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub travel_mm: Option<[f64; 3]>,
}

/// What the hub asks of a machine, typed: the hub makes no G-code; the machine's port makes the
/// bytes, as its reference does (owner, 2026-11-12). Exactly the controls the hub's pages offer
/// today (owner's approval O8), nothing added. A label is printed as a job ([`JobOrder`] with
/// `tape_mm`, `label_length_mm`), and pause, resume and stop are [`JobControl`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    /// G-code a user typed in: passed through as typed.
    Gcode {
        text: String,
    },
    /// The jog pad: move by so many mm (relative, its step and sign), at the feed the page chose
    /// from its list, or (none chosen) the port's own as its reference has it.
    Jog {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        x: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        y: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        z: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        feed: Option<f64>,
    },
    /// Home these axes, as OctoPrint's API takes them (`home: ["x", "y"]`, `server/api/printer.py:297`):
    /// OctoPrint's panel has one button for X and Y and one for Z; the page's one button of other
    /// machines is all three.
    Home {
        axes: Vec<Axis>,
    },
    /// Extrude (positive) or retract (negative) so many mm.
    Extrude {
        mm: f64,
    },
    /// A heater's target (0: off). Preheat and cool down are this.
    Temperature {
        heater: Heater,
        celsius: f64,
    },
    /// The part-cooling fan on or off.
    Fan {
        on: bool,
    },
    /// Speed and flow factors, in percent.
    Speed {
        percent: u16,
    },
    Flow {
        percent: u16,
    },
    MotorsOff,
    /// Load or unload filament; the loaded spool's temperatures where the hub knows them.
    LoadFilament {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        nozzle_c: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bed_c: Option<f32>,
    },
    UnloadFilament {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        nozzle_c: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bed_c: Option<f32>,
    },
    /// Measure the bed (its mesh).
    ProbeBed,
    /// The machine's own card: list it, print a file of it, delete one.
    SdList,
    SdPrint {
        file: String,
    },
    SdDelete {
        file: String,
    },
    /// A laser: unlock after an alarm, set and go to the work origin, read settings.
    Unlock,
    SetOrigin,
    GoOrigin,
    ReadSettings,
    /// A laser: run a file's outline with the beam off; the file as a job's (`download`).
    Frame {
        download: String,
    },
    /// A power supply (part 11): one of `SET_VALUE`'s kwargs `voltage_set` (V), `current_set` (A)
    /// or `output_on` (0 or 1), as riden-dongle's setter of that name writes it.
    PsuSet {
        key: String,
        value: f64,
    },
    /// A ZOYI meter (part 16, step 3): one of `SET_VALUE`'s kwargs as sent; the port turns it
    /// into zoyi_gui's command.
    MeterSet {
        key: String,
        value: serde_json::Value,
    },
    /// A cell tester (part 12): `SLOT_ACTION`'s action on these slots (1-based, as on the
    /// charger), for a MegaCell `mCap` or `stop` (owner 2026-12-04, "ja, a) SLOT_ACTION").
    SlotAction {
        slots: Vec<u8>,
        /// `mCap` or `stop`.
        command: String,
    },
}

/// An axis to home, spelled as OctoPrint's `valid_axes` of the printhead API (`"x"`, `"y"`, `"z"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Axis {
    X,
    Y,
    Z,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Heater {
    Nozzle,
    Bed,
}

/// How a command went.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommandDone {
    pub id: u32,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// What the machine said while carrying it out (its terminal).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub output: Vec<String>,
}

/// A bed's height map, as the machine measured it: millimetres from where it expects the
/// bed, row by row from the front of the bed to the back, each row from left to right.
/// `None` where a point was not measured.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mesh {
    pub rows: Vec<Vec<Option<f32>>>,
}

impl Mesh {
    /// The lowest and the highest point.
    pub fn range(&self) -> Option<(f32, f32)> {
        let points = self.rows.iter().flatten().flatten().copied();
        points.fold(None, |range, z| match range {
            None => Some((z, z)),
            Some((low, high)) => Some((low.min(z), high.max(z))),
        })
    }
}

/// Part 6a of `docs/design/prusa-sdk-extension.md`, "Whether they fit", the same rule on both sides:
/// a name the device uses that the server does not know (the agent is newer), a name the server wants
/// that the device does not have (the agent is older). Empty: they fit. Each group is the issue's short
/// line, then 6a's line per name (owner 2026-12-06, #50). Shown only; nothing is refused.
pub fn fit_lines<A: AsRef<str>, B: AsRef<str>, C: AsRef<str>>(
    device: &[A],
    server: &[B],
    wants: &[C],
) -> Vec<String> {
    let has = |list: &[A], name: &str| list.iter().any(|n| n.as_ref() == name);
    let newer: Vec<&str> = device
        .iter()
        .map(AsRef::as_ref)
        .filter(|n| !server.iter().any(|s| s.as_ref() == *n))
        .collect();
    let older: Vec<&str> = wants
        .iter()
        .map(AsRef::as_ref)
        .filter(|n| !has(device, n))
        .collect();
    let mut lines = Vec::new();
    if !newer.is_empty() {
        lines.push("agent too new for this hub".to_owned());
        lines.extend(
            newer
                .iter()
                .map(|n| format!("the server does not know `{n}`")),
        );
    }
    if !older.is_empty() {
        lines.push("agent too old".to_owned());
        lines.extend(
            older
                .iter()
                .map(|n| format!("the agent does not have `{n}`")),
        );
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Part 6a: inside the range (a newer agent that adds nothing this device uses fits), and
    /// outside it either way.
    #[test]
    fn whether_agent_and_server_fit() {
        let server = ["type.string", "agent.id", "server.info", "label.page_size"];
        let none: [&str; 0] = [];
        assert!(
            fit_lines(
                &["type.string", "agent.id", "server.info"],
                &server,
                &["agent.id"]
            )
            .is_empty()
        );
        assert_eq!(
            fit_lines(&["agent.id", "label.page_size@2"], &server, &none),
            [
                "agent too new for this hub",
                "the server does not know `label.page_size@2`"
            ]
        );
        assert_eq!(
            fit_lines(&["agent.id"], &server, &["agent.id", "cups.states"]),
            ["agent too old", "the agent does not have `cups.states`"]
        );
    }

    /// Plain JSON with lowercase names.
    #[test]
    fn messages_are_plain_json() {
        let telemetry = Telemetry {
            state: MachineState::Idle,
            firmware: None,
            nozzle_c: Some(21.5),
            bed_c: None,
            job: None,
            identity: None,
            ..Telemetry::default()
        };
        let text = serde_json::to_string(&telemetry).unwrap();
        assert_eq!(text, r#"{"state":"idle","nozzle_c":21.5}"#);
        assert_eq!(serde_json::from_str::<Telemetry>(&text).unwrap(), telemetry);
    }

    /// A scale's reading is plain JSON, and a scale is a kind of machine.
    #[test]
    fn a_scale_reading_is_plain_json() {
        let telemetry = Telemetry {
            state: MachineState::Idle,
            scale: Some(ScaleReading {
                status: 4,
                status_text: String::new(),
                unit: 2,
                unit_name: "g".into(),
                exponent: -1,
                raw: 1234,
                weight: 123.4,
            }),
            ..Telemetry::default()
        };
        let text = serde_json::to_string(&telemetry).unwrap();
        assert_eq!(
            text,
            r#"{"state":"idle","scale":{"status":4,"status_text":"","unit":2,"unit_name":"g","exponent":-1,"raw":1234,"weight":123.4}}"#
        );
        assert_eq!(serde_json::from_str::<Telemetry>(&text).unwrap(), telemetry);
        assert_eq!(MachineKind::Scale.label(), "Scale");
        assert_eq!(
            serde_json::from_str::<MachineKind>("\"scale\"").unwrap(),
            MachineKind::Scale
        );
    }

    /// B5: a home names its axes, spelled as OctoPrint's printhead API has them.
    #[test]
    fn a_home_names_its_axes() {
        let home = Action::Home {
            axes: vec![Axis::X, Axis::Y, Axis::Z],
        };
        let text = serde_json::to_string(&home).unwrap();
        assert_eq!(text, r#"{"action":"home","axes":["x","y","z"]}"#);
        assert_eq!(serde_json::from_str::<Action>(&text).unwrap(), home);
    }
}

/// W2b (proxy, 2026-11-17): `page_size` is optional on the wire both ways.
#[cfg(test)]
mod job_order_page_size {
    use super::JobOrder;

    #[test]
    fn with_and_without_page_size() {
        let without = r#"{"id":1,"name":"a.png","download":"/f","size":3,"label_length_mm":89}"#;
        let order: JobOrder = serde_json::from_str(without).unwrap();
        assert_eq!(order.page_size, None);
        assert!(!serde_json::to_string(&order).unwrap().contains("page_size"));
        let with = r#"{"id":1,"name":"a.png","download":"/f","size":3,"label_length_mm":89,"page_size":"w79h252.2"}"#;
        let order: JobOrder = serde_json::from_str(with).unwrap();
        assert_eq!(order.page_size.as_deref(), Some("w79h252.2"));
        let back: JobOrder = serde_json::from_str(&serde_json::to_string(&order).unwrap()).unwrap();
        assert_eq!(back.page_size.as_deref(), Some("w79h252.2"));
    }
}
