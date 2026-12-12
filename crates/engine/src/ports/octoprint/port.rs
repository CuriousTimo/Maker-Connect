//! The top edge of the Marlin port (`--mode marlin`): the [`Port`] that gives OctoPrint's ported code
//! (`standard.rs`, `comm.rs`, ...) its orders and tells the engine what it reports. OURS, every piece
//! of it, as `docs/archive/plans/agent-engine.md` decided it (O1-O8, S1-S5, M1-M5, B1-B9, Sections G-J); what it
//! decided nothing about is listed below as K-items, "to approve (proxy)". Nothing of ours reaches the
//! printer: each byte comes from the ported OctoPrint code.
//!
//! # What it does
//!
//! * `run`: fires `Events::STARTUP`, registers the prompt plugin, creates the `Printer` with the default
//!   profile, installs the event sink (`events.rs`) and the top edge's listener (`Printer::set_top_edge`),
//!   then `connect(port, baudrate)` as the agent's options give them (`None`: OctoPrint's own detection).
//!   On `Order::Close`: `disconnect`, then `Events::SHUTDOWN`.
//! * M1: each `Action` is the OctoPrint call M1 lists, after the refusals of the API endpoint that
//!   makes it (`api_printer.rs`, S5/B3); a refusal is a failed `CommandDone` with OctoPrint's text.
//! * M2: what OctoPrint has no control for is a failed `CommandDone` with the text `OctoPrint has no such control`.
//! * M3: the state table; `getStateString` as `problem` where it is not plain; the prompt plugin's open
//!   prompt is Attention with its text and buttons.
//! * M4: a `CommandDone` once the command's lines are sent and `ok`-ed, the lines received meanwhile as
//!   its output: from the tags (`maker-connect:<id>`) the lines carry through comm's `gcode.queuing` and
//!   `gcode.sent` hooks, and from comm's own terminal log (`on_comm_log`), not a reader of ours.
//! * Telemetry: from the `MachineComPrintCallback` calls comm already makes. No polling of our own.
//! * Jobs: `select_file(file, sd=false)` then `start_print`, without a position (`job.py:38,45`).
//!
//! # Ours, to approve (proxy): the K-items
//!
//! * K1: typed G-code goes as typed: the terminal page's upper-casing (`terminal.js:425-442`) is the web
//!   page's JavaScript, not ported. The text is split at `\n` into the lines a user would enter one by one
//!   (`terminal.js:419-452`): a line that is the empty string sends nothing (`if (!command) return`,
//!   `terminal.js:421`), the others, not trimmed, go to `commands` in one call (a trailing `\r` is dropped:
//!   the terminal's one-line input never carries one).
//! * K2: `job.py`'s and `files.py`'s refusals, ported into `api_printer.rs` (extends S5).
//! * K3: a `JobOrder` with `from_line` gets a failed `JobEnd` with the text `OctoPrint has no such control`.
//! * K4: `Gone` is comm's state going to `STATE_CLOSED` or `STATE_CLOSED_WITH_ERROR` (the connection is
//!   over: unplugged, an error, or a disconnect), once; `Back` is comm's state `STATE_OPERATIONAL` after
//!   that. OctoPrint itself connects again only when it is asked to (its `connect`), so `Back` happens
//!   only if something connects again: this port does not.
//! * K6: OctoPrint selects a file by a name with a machinecode extension (`valid_file_type`), and the
//!   agent keeps a job's file as `job-<id>`. The port gives OctoPrint the file under the job's name, a
//!   hard link (a copy where that fails) in `job-<id>.d/` beside it, removed when the job ends.
//! * K7: SdPrint is `select_file(sd=True)` with `printAfterSelect` (the way the files API prints from the
//!   card: the card's answer to the selection starts the print), not a `start_print` straight after.
//! * K8: a refusal of a `Control` or an `Answer` (they have no `CommandDone`) is the report's `problem`
//!   with OctoPrint's text, until the printer's state changes or the next order comes.
//! * K9: `problem` is `getStateString` unless it is `Offline`, `Operational`, `Printing` or `Paused`
//!   (the plain text of Disconnected, Idle, Busy and Paused); an Error's text stays.
//! * K10: progress `done`/`total` are the file position and the file's size in bytes, `elapsed_s` is
//!   `getPrintTime`, `remaining_s` is `printTimeLeft` of `_updateProgressDataCallback` (`standard.py:1140`,
//!   `estimation.py`, seconds; `None` when it has none). The position is
//!   the last `PositionUpdate` with x, y and z. The tools are listed when there is more than one.
//! * K11: a `CommandDone` of a command that sent no line is `ok` at once; of SdList it comes with the
//!   card's file list (one line per file: its name), at once when no card is ready. A command whose
//!   lines are never sent or never `ok`-ed (an `M112`) is given up when comm closes or on `Order::Close`
//!   (K18), or by the hub's agent-gone rule (K18).
//! * K19: ours, port to agent, nothing on the wire: the telemetry's `sd_files` is comm's `getSdFiles`
//!   (`[name, size, longname or name, timestamp]`) each time `on_comm_sd_files` gives it, and empty when
//!   `on_comm_sd_state_change` says the card is gone (comm has emptied `_sdFiles` then). The agent makes
//!   the SDK's `SD Card` storage of it (`docs/design/prusa-sdk-extension.md`, part 9, Storages).
//! * K20: ours, engine and hub, nothing on the wire: an `Order::SdJob` is a job from its selection (K7)
//!   until OctoPrint's `PrintDone` or `PrintFailed` ends it, as a streamed one. When the card cannot open
//!   the file OctoPrint starts nothing and says nothing (comm skips SD errors, `_sd_card_errors`); such a
//!   job, never started, ends stopped on `Stop`, after OctoPrint's own answer to the cancel. Its `file` is
//!   the printer's `get_sd_files` name (2.0.2 `standard.py:1101`), as `SdPrint`'s.
//!   The Stop rule: owner-proxy, 2026-11-25 (#238), asked by the owner ("vraag aan een agent"): OctoPrint
//!   gives no trigger for a card that cannot open the file, and no own time-out is added.
//! * K21 (#152, extension part 9 `firmware_area`): ours, engine and hub, nothing on the wire: a
//!   `gcode.received` hook (serial_comm.py:764-766, as a plugin reads a line) keeps the `area:` line of the M115
//!   answer (Marlin `M115.cpp:277-323`, `M115_GEOMETRY_REPORT`), which OctoPrint does not read, and hands
//!   the line back unchanged. Kept only in Marlin's form ([`marlin_area`]); otherwise left out.
//! * K18: ours, engine and hub, nothing on the wire to the device: on `Gone` and on `Order::Close` the port
//!   sends `Done { ok: false }, "the printer connection closed"` for every command still pending.
//!   K18-1 (comm's own lines after an emergency stop credit no pending command): `_trigger_emergency_stop`
//!   (serial_comm.py:5603-5636) sends `M112`, `M104 T0 S0`, `M140 S0` itself through `_do_send_without_checksum`
//!   (:5148-5153): `>>> ` in the log, no tags, no `gcode.queuing`/`sent` hook. `emergency` is set by a
//!   `gcode.queuing` hook with gcode `M112` (comm's `_gcode_M112_queuing` follows it) or by `on_comm_error` with
//!   consequence `emergency` (serial_comm.py:4234-4259), and until `Gone`/`Back` the received lines credit nothing: an
//!   `M109` pending at an `M112` fails with the close, never `ok` (`the_top_edge_on_a_fake_printer`).
//! * K12: `start_print` that starts nothing (OctoPrint answers 204 either way) ends the job as failed,
//!   `OctoPrint did not start the print`.
//! * K13: `M4`'s output is every line received from the `>>> ` of the command's line to the `ok` that
//!   answers it, the `ok` line included (it can carry the answer, as `ok T:21.0 /0.0`).

use super::action_command_prompt::ActionCommandPromptPlugin;
use super::api_printer::{self, ApiError, PrinterCommand};
use super::comm::{MachineCom, MachineComPrintCallback, TempTuple};
use super::events::{EventSink, Events, event_manager};
use super::plugin::{HookFn, MessageReceiver, plugin_manager};
use super::profile::PrinterProfileManager;
use super::py_collections::PyDict;
use super::standard::{LocalFileManager, Printer, PrinterError};
use crate::ports::prusalink::lcd_printer::{self, LCDPrinter, PRODUCT, Printed};
use crate::ports::prusalink::print_stats::{PrintStats, print_stats_command};
use crate::{Event, Order, Port};
use maker_connect_protocol::{
    Action, Axis, CommandDone, Heater, JobControl, JobEnd, JobOrder, JobProgress, MachineState,
    Prompt, Telemetry,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};

/// What a refusal or a failure of an order says when OctoPrint has no control for it (M2, K3)
pub const NO_SUCH_CONTROL: &str = "OctoPrint has no such control";

/// K1: the lines of typed G-code, each as one Enter in the terminal (`terminal.js:421`): split at
/// `\n`, a trailing `\r` dropped, lines that are the empty string skipped, nothing trimmed.
fn gcode_lines(text: &str) -> Vec<&str> {
    text.split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .filter(|l| !l.is_empty())
        .collect()
}

/// K12
const NOT_STARTED: &str = "OctoPrint did not start the print";

/// The hooks' identifier, as the plugin identifier of a hook (`core.py`'s `get_hooks` keys)
const IDENTIFIER: &str = "maker_connect_top_edge";

/// The Marlin port: OctoPrint's `Printer`, connected to the serial port of the agent's options
pub struct OctoPrintPort {
    port: Option<String>,
    baudrate: Option<i64>,
    comm_state: Option<CommStateHook>,
    lcd: Option<LcdInputs>,
}

/// #189, the owner's exception (`docs/audits/octoprint-marlin.md`, "The printer's screen"): what
/// PrusaLink's `LCDPrinter` reads, kept up to date by the agent; with it the port shows PrusaLink's
/// screens on the printer as `M117` (`ports::prusalink::lcd_printer`).
pub type LcdInputs = Arc<Mutex<lcd_printer::Inputs>>;

/// Told comm's state (`MachineCom.STATE_*`, `serial_comm.py:470-485`) at each `on_comm_state_change`: the
/// device contract's adapter (`crate::device::marlin`) reports OctoPrint's own state from it. Ours,
/// nothing on the wire: it only reads what comm already tells the port.
pub type CommStateHook = Arc<dyn Fn(i64) + Send + Sync>;

impl OctoPrintPort {
    /// `port` and `baudrate` as the agent's `--port` and `--baud`; `None` is OctoPrint's own choice
    /// (`connect`: the settings, then detection)
    pub fn new(port: Option<String>, baudrate: Option<u32>) -> OctoPrintPort {
        OctoPrintPort {
            port,
            baudrate: baudrate.map(i64::from),
            comm_state: None,
            lcd: None,
        }
    }

    /// The same port, showing PrusaLink's screens from `inputs` (#189).
    pub fn with_lcd(mut self, inputs: LcdInputs) -> OctoPrintPort {
        self.lcd = Some(inputs);
        self
    }

    /// The same port, telling `hook` each state comm changes to.
    pub fn with_comm_state_hook(mut self, hook: CommStateHook) -> OctoPrintPort {
        self.comm_state = Some(hook);
        self
    }
}

impl Port for OctoPrintPort {
    fn run(self: Box<Self>, orders: Receiver<Order>, events: Sender<Event>) {
        // events.py: nothing is delivered before STARTUP
        event_manager().fire(Events::STARTUP, None);

        let printer = Printer::new(
            Arc::new(LocalFileManager),
            Arc::new(PrinterProfileManager::new()),
        );
        let plugin = ActionCommandPromptPlugin::new(printer.clone());
        plugin.register();

        let edge = Edge::new(events);
        *lock(&edge.comm_state) = self.comm_state.clone();
        edge.printer
            .set(Arc::downgrade(&printer))
            .expect("set once");
        edge.install();
        event_manager().set_sink(edge.clone());
        printer.set_top_edge(edge.clone());
        // StateMonitor's `_update_callback`: the telemetry is sent again when the progress was computed
        printer.set_update_callback({
            let edge = edge.clone();
            Arc::new(move || edge.publish())
        });

        edge.publish();
        printer.connect(self.port.clone(), self.baudrate, None);
        let lcd = self
            .lcd
            .clone()
            .map(|inputs| Lcd::start(printer.clone(), inputs));

        for order in orders {
            match order {
                Order::Command { id, action } => edge.command(&printer, id, action),
                Order::Job { order, file } => edge.start_job(&printer, order, &file),
                Order::SdJob { order, file } => edge.start_sd_job(&printer, order, &file),
                Order::Control(control) => edge.control(&printer, control),
                Order::Answer(button) => edge.answer(&plugin, button),
                Order::Close => break,
            }
        }

        if let Some(lcd) = lcd {
            lcd.stop();
        }
        // K18
        edge.fail_pending();
        printer.disconnect();
        edge.uninstall();
        event_manager().fire(Events::SHUTDOWN, None);
        *lock(&edge.out) = None;
    }
}

/// #189: PrusaLink's `LCDPrinter` thread (`lcd_printer.py:_lcd_printer`), its lines sent as comm's
/// own commands, as the `M73` of #187. Differences (ours, the owner's for Marlin, 2026-11-23):
/// - no chimes: the `M300` lines are not sent (owner, "Nee, niet op Marlin": a Marlin without a buzzer
///   answers `Unknown command`, `gcode/gcode.cpp:774-776`);
/// - no wizard (`Inputs::wizard_needed` is never set on Marlin: owner, "Alles, behalve de wizard");
/// - the thread starts when comm is first operational, and sends nothing while it is not: PrusaLink
///   starts with its serial connection, which here is comm's.
struct Lcd {
    stop: Arc<std::sync::atomic::AtomicBool>,
    thread: std::thread::JoinHandle<()>,
}

impl Lcd {
    fn start(printer: Arc<Printer>, inputs: LcdInputs) -> Lcd {
        use std::sync::atomic::Ordering;
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let thread = std::thread::spawn({
            let stop = stop.clone();
            move || {
                let now = || {
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs_f64())
                        .unwrap_or(0.0)
                };
                let send = |printed: Printed| {
                    if let Some(comm) = printer.comm() {
                        comm.send_command(
                            super::comm::QueuedCommand::Command(printed.m117),
                            None,
                            false,
                            false,
                            false,
                            None,
                            None,
                        );
                    }
                };
                // `self.notiff_event.wait(wait_for)`: nothing here notifies, so the wait is the
                // whole interval; the stop is looked at every `QUIT_INTERVAL` of it
                let wait = |seconds: f64| {
                    let end = now() + seconds;
                    while !stop.load(Ordering::SeqCst) && now() < end {
                        std::thread::sleep(std::time::Duration::from_secs_f64(
                            (end - now()).clamp(0.0, lcd_printer::QUIT_INTERVAL),
                        ));
                    }
                };
                let mut lcd: Option<LCDPrinter> = None;
                while !stop.load(Ordering::SeqCst) {
                    if !printer.is_operational() {
                        wait(lcd_printer::QUIT_INTERVAL);
                        continue;
                    }
                    let lcd = lcd.get_or_insert_with(|| {
                        let mut lcd = LCDPrinter::new(None, PRODUCT, now());
                        send(lcd.start(now()));
                        lcd
                    });
                    let inputs = lock(&inputs).clone();
                    if let Some(printed) = lcd.iteration(&inputs, now()) {
                        send(printed);
                    }
                    wait(lcd.wait_interval(now()));
                }
                if let Some(mut lcd) = lcd
                    && printer.is_operational()
                {
                    send(lcd.stop_line(now()));
                }
            }
        });
        Lcd { stop, thread }
    }

    fn stop(self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = self.thread.join();
    }
}

/// K18: the reason of a command given up when comm closes or the port is told to close
pub const CONNECTION_CLOSED: &str = "the printer connection closed";

/// A command waiting for its lines to be sent and `ok`-ed (M4)
struct Pending {
    id: u32,
    tag: String,
    /// lines comm queued with the tag (`gcode.queuing`), counted until `queued_all`
    queued: usize,
    /// the call that queues them has returned
    queued_all: bool,
    sent: usize,
    acked: usize,
    output: Vec<String>,
    /// SdList: done when comm has the file list (K11)
    sd_list: bool,
}

/// The job being run, from its order until its end
struct ActiveJob {
    id: i64,
    name: String,
    size: u64,
    /// `job-<id>.d` (K6), removed at the end
    dir: Option<PathBuf>,
    started: bool,
}

/// Temperatures as comm's last report gave them
#[derive(Default, Clone, PartialEq)]
struct Temps {
    tools: Vec<(i64, TempTuple)>,
    bed: TempTuple,
    chamber: TempTuple,
}

#[derive(Default)]
struct Inner {
    /// comm's state, as `on_comm_state_change` told it
    state: Option<i64>,
    /// `getStateString` of that state, from comm at the time
    state_text: String,
    gone: bool,
    temps: Temps,
    position: Option<[f32; 3]>,
    sd_ready: Option<bool>,
    /// K19: comm's `getSdFiles` as `on_comm_sd_files` last gave it
    sd_files: Option<Vec<maker_connect_protocol::SdFile>>,
    prompt: Option<Prompt>,
    job: Option<ActiveJob>,
    pending: VecDeque<Pending>,
    /// the lines received since the last `>>> ` of the terminal log, and whether one was an `ok`
    recent: Vec<String>,
    ok_since_send: bool,
    /// Marlin's `busy:` keepalive came since the last `ok` (shown only, `Telemetry::firmware_busy`)
    firmware_busy: bool,
    /// K18-1: comm has begun `_trigger_emergency_stop` (serial_comm.py:5603): the lines it sends from there to the
    /// close are its own and credit no pending command, until the connection is gone or back
    emergency: bool,
    /// K8
    refusal: Option<String>,
    /// The printer's M115 answer, as comm hands it to `on_comm_firmware_info` (serial_comm.py:5915;
    /// OctoPrint keeps it as `Printer.firmware_info`, standard.py:1915-1916): its name and data
    firmware: Option<(String, serde_json::Map<String, Value>)>,
    /// Its `Cap:` lines, as comm hands them to the `capability_report` hook once the report
    /// ended (serial_comm.py:2735-2752)
    capabilities: Option<serde_json::Map<String, Value>>,
    /// K21: the M115 answer's `area:` line, as [`marlin_area`] reads it
    area: Option<serde_json::Map<String, Value>>,
    last: Option<Telemetry>,
}

/// What comm and the event manager call into
struct Edge {
    /// None once the port has ended: the engine's listener ends when the last sender is gone, and the
    /// hooks, the sink and the `Printer` keep this `Edge` alive after that
    out: Mutex<Option<Sender<Event>>>,
    printer: OnceLock<Weak<Printer>>,
    inner: Mutex<Inner>,
    receiver: Mutex<Option<MessageReceiver>>,
    /// The adapter's hook ([`CommStateHook`]), if any
    comm_state: Mutex<Option<CommStateHook>>,
    /// #187: PrusaLink's print stats of the file being printed (`PrintStats` and `gcode_number`), for
    /// the `M73` of `m73_before_file_line`; `None` when there is no job of ours
    stats: Mutex<Option<PrintStats>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// OctoPrint's web page sends a number as JSON, and Python reads `215` as an `int` and `215.5` as a
/// `float`: `S215`, not `S215.0`, goes to the printer
fn json_number(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 9.0e15 {
        Value::from(n as i64)
    } else {
        Value::from(n)
    }
}

fn f32_of(v: Option<f64>) -> Option<f32> {
    v.map(|v| v as f32)
}

/// M3: `MachineCom`'s states (`serial_comm.py:470-485`) to our six
pub fn machine_state(state: i64) -> MachineState {
    match state {
        MachineCom::STATE_NONE
        | MachineCom::STATE_OPEN_SERIAL
        | MachineCom::STATE_DETECT_SERIAL
        | MachineCom::STATE_CONNECTING
        | MachineCom::STATE_CLOSED => MachineState::Disconnected,
        MachineCom::STATE_OPERATIONAL => MachineState::Idle,
        MachineCom::STATE_STARTING
        | MachineCom::STATE_PRINTING
        | MachineCom::STATE_PAUSING
        | MachineCom::STATE_RESUMING
        | MachineCom::STATE_FINISHING
        | MachineCom::STATE_CANCELLING
        | MachineCom::STATE_TRANSFERING_FILE => MachineState::Busy,
        MachineCom::STATE_PAUSED => MachineState::Paused,
        MachineCom::STATE_ERROR | MachineCom::STATE_CLOSED_WITH_ERROR => MachineState::Error,
        // a state `comm.py` does not have: its own text says so (`getStateString`)
        _ => MachineState::Error,
    }
}

/// K9: `getStateString`'s text that says nothing more than our state
fn plain(text: &str) -> bool {
    matches!(text, "Offline" | "Operational" | "Printing" | "Paused")
}

/// What an `ApiError` says
fn api_text(e: ApiError) -> String {
    match e {
        ApiError::Abort { description, .. } => description,
        ApiError::Exception(text) => text,
    }
}

fn tags_for(api: &str, id: u32) -> BTreeSet<String> {
    ["source:api".to_string(), api.to_string(), tag_of(id)]
        .into_iter()
        .collect()
}

/// K19: one `[name, size, longname, timestamp]` of `on_comm_sd_files` (comm's `getSdFiles`)
fn sd_file(f: &Value) -> Option<maker_connect_protocol::SdFile> {
    Some(maker_connect_protocol::SdFile {
        name: f.get(0)?.as_str()?.to_owned(),
        size: f.get(1).and_then(Value::as_i64),
        longname: f.get(2)?.as_str()?.to_owned(),
        timestamp: f.get(3).and_then(Value::as_i64),
    })
}

fn tag_of(id: u32) -> String {
    format!("maker-connect:{id}")
}

impl Edge {
    fn new(events: Sender<Event>) -> Arc<Edge> {
        Arc::new(Edge {
            out: Mutex::new(Some(events)),
            printer: OnceLock::new(),
            inner: Mutex::new(Inner::default()),
            receiver: Mutex::new(None),
            comm_state: Mutex::new(None),
            stats: Mutex::new(None),
        })
    }

    fn printer(&self) -> Option<Arc<Printer>> {
        self.printer.get().and_then(Weak::upgrade)
    }

    fn send(&self, event: Event) {
        if let Some(out) = lock(&self.out).as_ref() {
            let _ = out.send(event);
        }
    }

    /// The hooks (M4, tags) and the prompt plugin's messages (M3)
    fn install(self: &Arc<Self>) {
        let manager = plugin_manager();
        for hook in [
            "octoprint.comm.protocol.gcode.queuing",
            "octoprint.comm.protocol.gcode.sent",
        ] {
            let me = self.clone();
            let handler: HookFn = Arc::new(move |args: &[Value]| {
                // (phase, command, command_type, gcode, subcode, tags)
                let phase = args.first().and_then(Value::as_str).unwrap_or("");
                // K18-1: comm's own `_gcode_M112_queuing` (serial_comm.py:5638) runs right after the hooks of this very
                // phase and calls `_trigger_emergency_stop`, whatever the command's tags are
                if phase == "queuing" && args.get(3).and_then(Value::as_str) == Some("M112") {
                    lock(&me.inner).emergency = true;
                }
                let tags = args.get(5).and_then(Value::as_array);
                // #187: a line of the file about to be queued
                if phase == "queuing"
                    && tags.is_some_and(|t| t.iter().any(|t| t.as_str() == Some("source:file")))
                {
                    me.m73_before_file_line();
                }
                if let Some(tag) = tags.and_then(|t| {
                    t.iter()
                        .filter_map(Value::as_str)
                        .find(|t| t.starts_with("maker-connect:"))
                }) {
                    me.line_phase(phase, tag);
                }
                Value::Null
            });
            manager.register_hook(hook, IDENTIFIER, handler);
        }
        // comm's `capability_report` (serial_comm.py:2748-2752): `hook(comm, copy(_firmware_capabilities))`
        let me = self.clone();
        let report: HookFn = Arc::new(move |args: &[Value]| {
            if let Some(caps) = args.last().and_then(Value::as_object) {
                lock(&me.inner).capabilities = Some(caps.clone());
                me.publish();
            }
            Value::Null
        });
        manager.register_hook(
            "octoprint.comm.protocol.firmware.capability_report",
            IDENTIFIER,
            report,
        );
        // K21: the `area:` line, which comm does not read; the line goes back unchanged.
        let me = self.clone();
        let received: HookFn = Arc::new(move |args: &[Value]| {
            let line = args.last().and_then(Value::as_str).unwrap_or_default();
            if let Some(area) = marlin_area(line) {
                lock(&me.inner).area = Some(area);
                me.publish();
            }
            Value::String(line.to_owned())
        });
        manager.register_hook(
            "octoprint.comm.protocol.gcode.received",
            IDENTIFIER,
            received,
        );
        let me = self.clone();
        let receiver: MessageReceiver = Arc::new(move |plugin, data| {
            if plugin == super::action_command_prompt::IDENTIFIER {
                me.prompt_message(data);
            }
        });
        manager.register_message_receiver(receiver.clone());
        *lock(&self.receiver) = Some(receiver);
    }

    fn uninstall(&self) {
        if let Some(receiver) = lock(&self.receiver).take() {
            plugin_manager().unregister_message_receiver(&receiver);
        }
    }

    // ---- telemetry (M3) ----

    /// Our report as it is now; sent to the engine when it changed
    fn publish(&self) {
        let progress = self.printer().and_then(|p| p.comm()).map(|comm| {
            let position = comm.get_file_position().map(|f| f.pos);
            (position, comm.get_print_time(), comm.get_current_tool())
        });
        let remaining = self
            .printer()
            .and_then(|p| p.progress_data())
            .map(|progress| progress.print_time_left);
        let mut inner = lock(&self.inner);
        let mut t = Telemetry::default();
        let state = inner.state.unwrap_or(MachineCom::STATE_NONE);
        t.state = machine_state(state);
        t.comm_state = MachineCom::STATE_NAMES
            .iter()
            .find(|(_, n)| *n == state)
            .map(|(name, _)| (*name).to_owned());
        if !plain(&inner.state_text) && !inner.state_text.is_empty() {
            t.problem = Some(inner.state_text.clone());
        }
        t.firmware_busy = inner.firmware_busy && t.state == MachineState::Idle;
        if let Some(refusal) = &inner.refusal {
            t.problem = Some(refusal.clone());
        }
        if let Some(prompt) = &inner.prompt
            && t.state != MachineState::Disconnected
        {
            t.state = MachineState::Attention;
            t.prompt = Some(prompt.clone());
        }
        let current_tool = progress.as_ref().map(|p| p.2);
        let tool0 = inner
            .temps
            .tools
            .iter()
            .find(|(n, _)| *n == 0)
            .map(|(_, t)| *t);
        t.nozzle_c = tool0.and_then(|t| f32_of(t.0));
        t.nozzle_target_c = tool0.and_then(|t| f32_of(t.1));
        t.bed_c = f32_of(inner.temps.bed.0);
        t.bed_target_c = f32_of(inner.temps.bed.1);
        t.chamber_c = f32_of(inner.temps.chamber.0);
        t.chamber_target_c = f32_of(inner.temps.chamber.1);
        if inner.temps.tools.len() > 1 {
            t.tools = inner
                .temps
                .tools
                .iter()
                .map(|(n, temp)| maker_connect_protocol::ToolHeat {
                    number: *n as u32 + 1,
                    nozzle_c: f32_of(temp.0),
                    nozzle_target_c: f32_of(temp.1),
                    active: Some(*n) == current_tool,
                })
                .collect();
        }
        t.position_mm = inner.position.map(|p| p.map(Some));
        t.sd_card = inner.sd_ready;
        t.sd_files = inner.sd_files.clone();
        t.firmware = inner.firmware.as_ref().map(|(name, _)| name.clone());
        t.identity = inner
            .firmware
            .as_ref()
            .map(|(_, data)| maker_connect_protocol::Identity {
                machine_type: data
                    .get("MACHINE_TYPE")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                firmware_info: Some(data.clone()),
                firmware_capabilities: inner.capabilities.clone(),
                firmware_area: inner.area.clone(),
                ..Default::default()
            });
        if let Some(job) = &inner.job {
            // `printing_file_byte` (part 9): OctoPrint's `filepos`, `fileposition = job_progress.pos`
            // (`printer/standard.py:1392`, 2.0.2), of the file the agent streams.
            t.printing_file_byte = progress.as_ref().and_then(|p| p.0).map(|p| p.max(0) as u64);
            t.job = Some(JobProgress {
                file: job.name.clone(),
                done: progress
                    .as_ref()
                    .and_then(|p| p.0)
                    .map_or(0, |p| p.max(0) as u64),
                total: job.size,
                elapsed_s: progress
                    .as_ref()
                    .and_then(|p| p.1)
                    .map(|s| s.max(0.0) as u64),
                remaining_s: remaining.flatten().map(|s| s.max(0) as u64),
            });
        }
        if inner.last.as_ref() != Some(&t) {
            inner.last = Some(t.clone());
            self.send(Event::Telemetry(Box::new(t)));
        }
    }

    // ---- the terminal log, the hooks (M4) ----

    /// #187, the owner's exception (`docs/audits/octoprint-marlin.md`, "M73"): OctoPrint sends no
    /// `M73`; PrusaLink does, for a file without its own (`file_printer.py:261-286 print_gcode`).
    /// Called for each line of the file comm is about to queue (comm's "queuing" phase, tag
    /// `source:file`), which is where `print_gcode` is called for each G-code of the file. The line goes
    /// to comm's command queue, which `_continue_sending` (serial_comm.py:3652) serves before the file: the
    /// place of PrusaLink's `to_front=True`. Only when M115 said `Cap:BUILD_PERCENT:1`
    /// (`Marlin/src/gcode/host/M115.cpp:185`) and OctoPrint has its numbers.
    fn m73_before_file_line(&self) {
        let (send, build_percent) = {
            let mut stats = lock(&self.stats);
            let Some(stats) = stats.as_mut() else {
                return;
            };
            let build_percent = lock(&self.inner)
                .capabilities
                .as_ref()
                .and_then(|caps| caps.get("BUILD_PERCENT"))
                .and_then(Value::as_bool)
                == Some(true);
            (stats.next_gcode(), build_percent)
        };
        if !send || !build_percent {
            return;
        }
        let Some(printer) = self.printer() else {
            return;
        };
        let Some(progress) = printer.progress_data() else {
            return;
        };
        let Some(command) = print_stats_command(progress.completion, progress.print_time_left)
        else {
            return;
        };
        if let Some(comm) = printer.comm() {
            comm.send_command(
                super::comm::QueuedCommand::Command(command),
                None,
                false,
                false,
                false,
                None,
                None,
            );
        }
    }

    fn line_phase(&self, phase: &str, tag: &str) {
        {
            let mut inner = lock(&self.inner);
            let Inner {
                pending,
                recent,
                ok_since_send,
                ..
            } = &mut *inner;
            let Some(p) = pending.iter_mut().find(|p| p.tag == tag) else {
                return;
            };
            match phase {
                "queuing" => p.queued += 1,
                "sent" => {
                    p.sent += 1;
                    // the lines received since its `>>> ` (comm logs it before it writes)
                    p.output.extend(recent.iter().cloned());
                    if *ok_since_send {
                        p.acked += 1;
                    }
                }
                _ => {}
            }
        }
        self.settle();
    }

    /// Commands whose lines are all sent and `ok`-ed are done
    fn settle(&self) {
        let done: Vec<Pending> = {
            let mut inner = lock(&self.inner);
            let mut done = Vec::new();
            let mut i = 0;
            while i < inner.pending.len() {
                let p = &inner.pending[i];
                if !p.sd_list && p.queued_all && p.sent >= p.queued && p.acked >= p.sent {
                    done.extend(inner.pending.remove(i));
                } else {
                    i += 1;
                }
            }
            done
        };
        for p in done {
            self.send(Event::Done(CommandDone {
                id: p.id,
                ok: true,
                reason: None,
                output: p.output,
            }));
        }
    }

    /// K18 (ours): every command still pending is given up, "the printer connection closed"
    fn fail_pending(&self) {
        let pending: Vec<Pending> = lock(&self.inner).pending.drain(..).collect();
        for p in pending {
            self.send(Event::Done(CommandDone {
                id: p.id,
                ok: false,
                reason: Some(CONNECTION_CLOSED.to_owned()),
                output: p.output,
            }));
        }
    }

    fn done_now(&self, id: u32, ok: bool, reason: Option<String>, output: Vec<String>) {
        self.send(Event::Done(CommandDone {
            id,
            ok,
            reason,
            output,
        }));
    }

    // ---- orders ----

    fn command(self: &Arc<Self>, printer: &Arc<Printer>, id: u32, action: Action) {
        lock(&self.inner).refusal = None;
        let tag = tag_of(id);
        lock(&self.inner).pending.push_back(Pending {
            id,
            tag,
            queued: 0,
            queued_all: false,
            sent: 0,
            acked: 0,
            output: Vec::new(),
            sd_list: false,
        });
        let result = self.carry_out(printer, id, action);
        match result {
            Err(reason) => {
                lock(&self.inner).pending.retain(|p| p.id != id);
                self.done_now(id, false, Some(reason), Vec::new());
            }
            Ok(sd_list) => {
                {
                    let mut inner = lock(&self.inner);
                    if let Some(p) = inner.pending.iter_mut().find(|p| p.id == id) {
                        p.queued_all = true;
                        p.sd_list = sd_list;
                        if p.queued == 0 && !sd_list {
                            // K11: nothing was sent
                            let p = inner
                                .pending
                                .iter()
                                .position(|p| p.id == id)
                                .and_then(|i| inner.pending.remove(i));
                            drop(inner);
                            self.send(Event::Done(CommandDone {
                                id,
                                ok: true,
                                reason: None,
                                output: p.map(|p| p.output).unwrap_or_default(),
                            }));
                            return;
                        }
                    }
                }
                if sd_list {
                    // the list may have come while the order was carried out
                    self.sd_list_ready(printer);
                } else {
                    self.settle();
                }
            }
        }
        self.publish();
    }

    /// M1: the OctoPrint call for each action, after its API endpoint's refusals. `Ok(true)` is an
    /// SdList that waits for the card's list.
    fn carry_out(&self, printer: &Arc<Printer>, id: u32, action: Action) -> Result<bool, String> {
        let refuse = |e: ApiError| api_text(e);
        let printer_error = |e: PrinterError| e.to_string();
        match action {
            Action::Gcode { text } => {
                // `printerCommand` (printer.py:396): operational, then the command as the API makes it
                api_printer::check_operational(printer).map_err(refuse)?;
                // K1: one command for each non-empty line, as typed
                let lines = gcode_lines(&text);
                let PrinterCommand::Commands(commands) =
                    api_printer::printer_command(&json!({ "commands": lines })).map_err(refuse)?
                else {
                    unreachable!("a command, not a script")
                };
                printer.commands(
                    &Value::Array(commands),
                    Some(
                        api_printer::printer_command_tags()
                            .into_iter()
                            .chain([tag_of(id)])
                            .collect(),
                    ),
                    false,
                );
            }
            Action::Home { axes } => {
                api_printer::printer_printhead_command(printer, "home").map_err(refuse)?;
                let axes: Vec<Value> = axes
                    .iter()
                    .map(|a| {
                        Value::String(
                            match a {
                                Axis::X => "x",
                                Axis::Y => "y",
                                Axis::Z => "z",
                            }
                            .to_string(),
                        )
                    })
                    .collect();
                printer
                    .home(
                        &Value::Array(axes),
                        Some(tags_for("api:printer.printhead", id)),
                    )
                    .map_err(printer_error)?;
            }
            Action::Jog { x, y, z, feed } => {
                api_printer::printer_printhead_command(printer, "jog").map_err(refuse)?;
                let mut axes = serde_json::Map::new();
                for (name, value) in [("x", x), ("y", y), ("z", z)] {
                    if let Some(value) = value {
                        axes.insert(name.to_string(), json_number(value));
                    }
                }
                let speed = feed.map(json_number);
                printer
                    .jog(
                        &Value::Object(axes),
                        true,
                        speed.as_ref(),
                        &[],
                        Some(tags_for("api:printer.printhead", id)),
                    )
                    .map_err(printer_error)?;
            }
            Action::Extrude { mm } => {
                api_printer::printer_tool_command(printer).map_err(refuse)?;
                api_printer::printer_tool_extrude(printer).map_err(refuse)?;
                printer
                    .extrude(
                        &json_number(mm),
                        None,
                        Some(tags_for("api:printer.tool", id)),
                    )
                    .map_err(printer_error)?;
            }
            Action::Temperature { heater, celsius } => {
                let name = match heater {
                    Heater::Nozzle => {
                        api_printer::printer_tool_command(printer).map_err(refuse)?;
                        "tool0"
                    }
                    Heater::Bed => {
                        api_printer::printer_bed_command(printer).map_err(refuse)?;
                        "bed"
                    }
                };
                let api = if name == "bed" {
                    "api:printer.bed"
                } else {
                    "api:printer.tool"
                };
                printer
                    .set_temperature(
                        &Value::String(name.to_string()),
                        &json_number(celsius),
                        Some(tags_for(api, id)),
                    )
                    .map_err(printer_error)?;
            }
            Action::Fan { on } => {
                self.control_panel_command(printer, id, if on { "M106 S255" } else { "M106 S0" })?;
            }
            Action::MotorsOff => {
                self.control_panel_command(printer, id, "M18")?;
            }
            Action::Speed { percent } => {
                api_printer::printer_printhead_command(printer, "feedrate").map_err(refuse)?;
                printer
                    .feed_rate(
                        &Value::from(percent),
                        Some(tags_for("api:printer.printhead", id)),
                    )
                    .map_err(|_| "factor is invalid".to_string())?;
            }
            Action::Flow { percent } => {
                api_printer::printer_tool_command(printer).map_err(refuse)?;
                printer
                    .flow_rate(
                        &Value::from(percent),
                        Some(tags_for("api:printer.tool", id)),
                    )
                    .map_err(|_| "factor is invalid".to_string())?;
            }
            Action::SdList => {
                api_printer::printer_sd_command(printer).map_err(refuse)?;
                if printer.is_sd_ready() {
                    printer.refresh_sd_files(false, None);
                    return Ok(true);
                }
            }
            Action::SdPrint { file } => {
                api_printer::sd_file_select_and_print(printer, &file).map_err(refuse)?;
                // K7
                printer
                    .select_file(
                        &file,
                        true,
                        true,
                        None,
                        None,
                        Some(tags_for("api:files.sd", id)),
                    )
                    .map_err(printer_error)?;
            }
            Action::SdDelete { file } => {
                api_printer::sd_file_delete(printer, &file).map_err(refuse)?;
                if api_printer::selected_sd_file(printer).as_deref() == Some(file.as_str()) {
                    printer.unselect_file();
                }
                printer.delete_sd_file(&file, Some(tags_for("api:files.sd", id)));
            }
            // M2
            Action::LoadFilament { .. }
            | Action::UnloadFilament { .. }
            | Action::ProbeBed
            | Action::Unlock
            | Action::SetOrigin
            | Action::GoOrigin
            | Action::ReadSettings
            | Action::Frame { .. }
            | Action::PsuSet { .. }
            | Action::SlotAction { .. }
            | Action::MeterSet { .. } => return Err(NO_SUCH_CONTROL.to_string()),
        }
        Ok(false)
    }

    /// The control panel's buttons send `{type: "command", command}` through `printerCommand` (M1)
    fn control_panel_command(
        &self,
        printer: &Arc<Printer>,
        id: u32,
        text: &str,
    ) -> Result<(), String> {
        api_printer::check_operational(printer).map_err(api_text)?;
        let PrinterCommand::Commands(commands) =
            api_printer::printer_command(&json!({ "command": text })).map_err(api_text)?
        else {
            unreachable!("a command, not a script")
        };
        printer.commands(
            &Value::Array(commands),
            Some(
                api_printer::printer_command_tags()
                    .into_iter()
                    .chain([tag_of(id)])
                    .collect(),
            ),
            false,
        );
        Ok(())
    }

    /// `Order::Job`: K6, then `select_file(file, sd=false)` and `start_print` as the files and job APIs do
    fn start_job(self: &Arc<Self>, printer: &Arc<Printer>, order: JobOrder, file: &Path) {
        lock(&self.inner).refusal = None;
        let mut job = ActiveJob {
            id: order.id,
            name: order.name.clone(),
            size: order.size,
            dir: None,
            started: false,
        };
        let end = |me: &Edge, job: ActiveJob, why: String| {
            me.finish_job(
                job,
                JobEnd {
                    id: order.id,
                    ok: false,
                    stopped: false,
                    reason: Some(why),
                    restart_line: None,
                },
            );
        };
        // K3
        if order.from_line.is_some() {
            return end(self, job, NO_SUCH_CONTROL.to_string());
        }
        // K6
        let name = Path::new(&order.name)
            .file_name()
            .map_or_else(|| "job".to_string(), |n| n.to_string_lossy().into_owned());
        let dir = file.with_file_name(format!("job-{}.d", order.id));
        let linked = dir.join(&name);
        let made = std::fs::create_dir_all(&dir).and_then(|()| {
            std::fs::hard_link(file, &linked).or_else(|_| std::fs::copy(file, &linked).map(|_| ()))
        });
        job.dir = Some(dir);
        if let Err(e) = made {
            return end(self, job, format!("could not give OctoPrint the file: {e}"));
        }
        lock(&self.inner).job = Some(ActiveJob {
            id: job.id,
            name: job.name.clone(),
            size: job.size,
            dir: job.dir.clone(),
            started: false,
        });
        let tags = || -> BTreeSet<String> {
            ["source:api", "api:job"]
                .iter()
                .map(|s| s.to_string())
                .collect()
        };
        let path = linked.to_string_lossy().into_owned();
        // #187: `print_stats.track_new_print(file_path)`; a file that is not UTF-8 gets no `M73`
        *lock(&self.stats) = PrintStats::track_new_print(&linked).ok();
        let attempt = (|| -> Result<(), String> {
            // files.py, `select`
            api_printer::file_select(printer, &path).map_err(api_text)?;
            printer
                .select_file(&path, false, false, None, None, Some(tags()))
                .map_err(|e| e.to_string())?;
            // job.py, `start`
            api_printer::job_start(printer).map_err(api_text)?;
            printer
                .start_print(None, None, Some(tags()))
                .map_err(|e| e.to_string())?;
            Ok(())
        })();
        if let Err(why) = attempt {
            if let Some(job) = lock(&self.inner).job.take() {
                end(self, job, why);
            }
            return;
        }
        // K12
        let started = lock(&self.inner).job.as_ref().is_some_and(|j| j.started);
        if !started
            && printer
                .comm()
                .is_none_or(|c| c.get_state() == MachineCom::STATE_OPERATIONAL)
        {
            if let Some(job) = lock(&self.inner).job.take() {
                end(self, job, NOT_STARTED.to_string());
            }
        }
        self.publish();
    }

    /// `Order::SdJob`: K7 as the files API prints from the card (`files.py` `gcodeFileCommand`, target
    /// `sdcard`, `print=true`), the job kept until OctoPrint's print event ends it (K20)
    fn start_sd_job(&self, printer: &Arc<Printer>, order: JobOrder, file: &str) {
        lock(&self.inner).refusal = None;
        let job = ActiveJob {
            id: order.id,
            name: order.name.clone(),
            size: order.size,
            dir: None,
            started: false,
        };
        let end = |me: &Edge, job: ActiveJob, why: String| {
            me.finish_job(
                job,
                JobEnd {
                    id: order.id,
                    ok: false,
                    stopped: false,
                    reason: Some(why),
                    restart_line: None,
                },
            );
        };
        // K3
        if order.from_line.is_some() {
            return end(self, job, NO_SUCH_CONTROL.to_string());
        }
        let tags = || -> BTreeSet<String> {
            ["source:api", "api:files.sd"]
                .iter()
                .map(|s| s.to_string())
                .collect()
        };
        if let Err(why) = api_printer::sd_file_select_and_print(printer, file).map_err(api_text) {
            return end(self, job, why);
        }
        lock(&self.inner).job = Some(job);
        // K7
        if let Err(e) = printer.select_file(file, true, true, None, None, Some(tags())) {
            if let Some(job) = lock(&self.inner).job.take() {
                end(self, job, e.to_string());
            }
            return;
        }
        self.publish();
    }

    /// `Order::Control` (`job.py:48-68`)
    fn control(&self, printer: &Arc<Printer>, control: JobControl) {
        let tags = || -> BTreeSet<String> {
            ["source:api", "api:job"]
                .iter()
                .map(|s| s.to_string())
                .collect()
        };
        let refused =
            match control {
                JobControl::Pause => api_printer::job_pause(printer)
                    .map(|()| printer.pause_print(None, Some(tags()))),
                JobControl::Resume => api_printer::job_pause(printer)
                    .map(|()| printer.resume_print(None, Some(tags()))),
                JobControl::Stop => api_printer::job_cancel(printer)
                    .map(|()| printer.cancel_print(None, Some(tags()))),
            };
        // K20: a card job OctoPrint never started (the card could not open the file: comm skips the
        // error, `_sd_card_errors`) ends on Stop, stopped; nothing more goes to the printer
        let unstarted = match control {
            JobControl::Stop => lock(&self.inner)
                .job
                .take_if(|j| j.dir.is_none() && !j.started),
            _ => None,
        };
        if let Some(job) = unstarted {
            let id = job.id;
            self.finish_job(
                job,
                JobEnd {
                    id,
                    ok: false,
                    stopped: true,
                    reason: None,
                    restart_line: None,
                },
            );
            lock(&self.inner).refusal = None;
            return self.publish();
        }
        lock(&self.inner).refusal = refused.err().map(api_text);
        self.publish();
    }

    /// `Order::Answer`: the prompt plugin's `select` (`action_command_prompt/__init__.py:122`)
    fn answer(&self, plugin: &ActionCommandPromptPlugin, button: u8) {
        lock(&self.inner).refusal = plugin
            .api_select(i64::from(button))
            .err()
            .map(|(_, text)| text);
        self.publish();
    }

    // ---- jobs ending ----

    fn finish_job(&self, job: ActiveJob, end: JobEnd) {
        if let Some(dir) = &job.dir {
            let _ = std::fs::remove_dir_all(dir);
        }
        self.send(Event::JobEnd(end));
    }

    /// A print event of OctoPrint's: the job it ends, if it is one of ours
    fn print_event(&self, event: &str, payload: Option<&Value>) {
        let reason = payload
            .and_then(|p| p.get("reason"))
            .and_then(Value::as_str);
        let error = payload
            .and_then(|p| p.get("error"))
            .and_then(Value::as_str)
            .filter(|e| !e.is_empty());
        let end = |id: i64, ok: bool, stopped: bool, why: Option<String>| JobEnd {
            id,
            ok,
            stopped,
            reason: why,
            restart_line: None,
        };
        let Some(job) = lock(&self.inner)
            .job
            .take_if(|_| event == Events::PRINT_DONE || event == Events::PRINT_FAILED)
        else {
            return;
        };
        *lock(&self.stats) = None;
        let end = match (event, reason) {
            (Events::PRINT_DONE, _) => end(job.id, true, false, None),
            (_, Some("cancelled")) => end(job.id, false, true, None),
            _ => end(
                job.id,
                false,
                false,
                Some(error.unwrap_or("OctoPrint: the print failed").to_string()),
            ),
        };
        self.finish_job(job, end);
        self.publish();
    }

    // ---- the prompt plugin's messages (M3) ----

    fn prompt_message(&self, data: &Value) {
        let prompt = match data.get("action").and_then(Value::as_str) {
            Some("show") => Some(Prompt {
                text: data
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                buttons: data
                    .get("choices")
                    .and_then(Value::as_array)
                    .map(|c| {
                        c.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default(),
            }),
            Some("close") => None,
            _ => return,
        };
        lock(&self.inner).prompt = prompt;
        self.publish();
    }

    fn sd_list_ready(&self, printer: &Arc<Printer>) {
        let done: Vec<Pending> = {
            let mut inner = lock(&self.inner);
            let mut done = Vec::new();
            let mut i = 0;
            while i < inner.pending.len() {
                if inner.pending[i].sd_list && inner.pending[i].queued_all {
                    done.extend(inner.pending.remove(i));
                } else {
                    i += 1;
                }
            }
            done
        };
        if done.is_empty() {
            return;
        }
        let names: Vec<String> = printer
            .get_sd_files(false)
            .iter()
            .filter_map(|f| f["name"].as_str().map(str::to_string))
            .collect();
        for p in done {
            self.send(Event::Done(CommandDone {
                id: p.id,
                ok: true,
                reason: None,
                output: names.clone(),
            }));
        }
    }
}

impl MachineComPrintCallback for Edge {
    /// comm's terminal log: `>>> ...` and `<<< ...` (M4; 2.0.2 serial_comm.py:5153, :4315)
    fn on_comm_log(&self, message: &str) {
        if message.starts_with(">>> ") {
            let mut inner = lock(&self.inner);
            inner.recent.clear();
            inner.ok_since_send = false;
            return;
        }
        let Some(line) = message.strip_prefix("<<< ") else {
            return;
        };
        let busy_changed = {
            let mut inner = lock(&self.inner);
            let ok = line.starts_with("ok");
            inner.recent.push(line.to_string());
            // ours, shown only: OctoPrint resets a timeout on it (comm.py `busy protocol handling`)
            let busy = if line.starts_with("echo:busy:") || line.starts_with("busy:") {
                true
            } else {
                inner.firmware_busy && !ok
            };
            let busy_changed = busy != inner.firmware_busy;
            inner.firmware_busy = busy;
            if ok {
                inner.ok_since_send = true;
            }
            // K18-1: from `_trigger_emergency_stop` on, the lines on the wire are comm's own (they carry no
            // tags and fire no `gcode.queuing`/`sent` hook, serial_comm.py:5148-5153): they credit nothing
            // the command whose line is on the wire: its lines so far, and its `ok`
            if inner.emergency {
                // nothing is credited
            } else if let Some(p) = inner.pending.iter_mut().find(|p| p.sent > p.acked) {
                p.output.push(line.to_string());
                if ok {
                    p.acked += 1;
                }
            }
            busy_changed
        };
        if busy_changed {
            self.publish();
        }
        self.settle();
    }

    /// K18-1: comm's error path (serial_comm.py:4234-4259) calls `_trigger_emergency_stop(close=False)` right after
    /// this callback when its consequence is `emergency`
    fn on_comm_error(
        &self,
        _error: &str,
        _reason: &str,
        consequence: Option<&str>,
        _faq: Option<&str>,
        _logs: Option<&[String]>,
    ) {
        if consequence == Some("emergency") {
            lock(&self.inner).emergency = true;
        }
    }

    fn on_comm_temperature_update(
        &self,
        temp: &[(i64, TempTuple)],
        bed_temp: TempTuple,
        chamber_temp: TempTuple,
        _custom_temp: &[(String, TempTuple)],
    ) {
        lock(&self.inner).temps = Temps {
            tools: temp.to_vec(),
            bed: bed_temp,
            chamber: chamber_temp,
        };
        self.publish();
    }

    fn on_comm_progress(&self) {
        self.publish();
    }

    fn on_comm_position_update(
        &self,
        position: &BTreeMap<String, Option<f64>>,
        _reason: Option<&str>,
    ) {
        if let (Some(Some(x)), Some(Some(y)), Some(Some(z))) =
            (position.get("x"), position.get("y"), position.get("z"))
        {
            lock(&self.inner).position = Some([*x as f32, *y as f32, *z as f32]);
            self.publish();
        }
    }

    fn on_comm_firmware_info(&self, firmware_name: &str, firmware_data: &PyDict<String>) {
        let data = firmware_data
            .iter()
            .map(|(k, v)| (k.clone(), Value::String(v.clone())))
            .collect();
        lock(&self.inner).firmware = Some((firmware_name.to_owned(), data));
        self.publish();
    }

    /// K19: a card gone takes its list with it, as comm empties `_sdFiles` (`sd_ejected`, `M22`,
    /// "SD card released", OctoPrint 2.0.2 serial_comm.py:3118)
    fn on_comm_sd_state_change(&self, sd_ready: bool) {
        {
            let mut inner = lock(&self.inner);
            inner.sd_ready = Some(sd_ready);
            if !sd_ready {
                inner.sd_files = Some(Vec::new());
            }
        }
        self.publish();
    }

    /// K19
    fn on_comm_sd_files(&self, files: &[Value]) {
        lock(&self.inner).sd_files = Some(files.iter().filter_map(sd_file).collect());
        self.publish();
        if let Some(printer) = self.printer() {
            self.sd_list_ready(&printer);
        }
    }

    fn on_comm_print_job_started(&self, _suppress_script: bool, _user: Option<&str>) {
        if let Some(job) = lock(&self.inner).job.as_mut() {
            job.started = true;
        }
        self.publish();
    }

    /// K4, M3, and a job that a connection that ended leaves behind
    fn on_comm_state_change(&self, state: i64) {
        let hook = lock(&self.comm_state).clone();
        if let Some(hook) = hook {
            hook(state);
        }
        let text = self
            .printer()
            .and_then(|p| p.comm())
            .map(|c| c.get_state_string(Some(state)));
        let error = self
            .printer()
            .and_then(|p| p.comm())
            .map(|c| c.get_error_string())
            .filter(|e| !e.is_empty());
        let (gone, back, job) = {
            let mut inner = lock(&self.inner);
            inner.state = Some(state);
            inner.state_text = text.unwrap_or_default();
            inner.refusal = None;
            let closed =
                state == MachineCom::STATE_CLOSED || state == MachineCom::STATE_CLOSED_WITH_ERROR;
            let gone = closed && !inner.gone;
            let back = state == MachineCom::STATE_OPERATIONAL && inner.gone;
            if gone {
                inner.gone = true;
                inner.emergency = false;
            }
            if back {
                inner.gone = false;
                inner.emergency = false;
            }
            // `Printer.on_comm_state_change` fails a print that was printing; any other job that
            // the connection leaves behind ends here
            let ended = matches!(
                state,
                MachineCom::STATE_CLOSED
                    | MachineCom::STATE_CLOSED_WITH_ERROR
                    | MachineCom::STATE_ERROR
            );
            let job = if ended { inner.job.take() } else { None };
            (gone, back, job)
        };
        if let Some(job) = job {
            let why = error.unwrap_or_else(|| lock(&self.inner).state_text.clone());
            let id = job.id;
            self.finish_job(
                job,
                JobEnd {
                    id,
                    ok: false,
                    stopped: false,
                    reason: Some(why),
                    restart_line: None,
                },
            );
        }
        if gone {
            // K18
            self.fail_pending();
            self.send(Event::Gone);
        }
        if back {
            self.send(Event::Back);
        }
        self.publish();
    }
}

impl EventSink for Edge {
    fn fire(&self, event: &str, payload: Option<Value>) {
        if event == Events::PRINT_DONE || event == Events::PRINT_FAILED {
            self.print_event(event, payload.as_ref());
        }
    }
}

/// K21: a Marlin `area:` line (`M115.cpp:289-321`: `area:{full:{min:{x:-4.00,y:-26.00,z:0.00},max:{…}},
/// work:{…}}`, the axes the printer has) as `{"full": {"min": {"x": -4.0, …}, "max": {…}}, "work": …}`.
/// `None` for any other line, and for one not in exactly that form.
pub fn marlin_area(line: &str) -> Option<serde_json::Map<String, Value>> {
    let body = line.trim_end().strip_prefix("area:")?;
    // Marlin's keys are bare words: quote each word before its `:`, then read it as JSON.
    let mut json = String::with_capacity(body.len() + 64);
    let mut word = String::new();
    for c in body.chars() {
        if c.is_ascii_lowercase() {
            word.push(c);
            continue;
        }
        if !word.is_empty() {
            if c != ':' {
                return None;
            }
            json.push('"');
            json.push_str(&word);
            json.push('"');
            word.clear();
        }
        json.push(c);
    }
    if !word.is_empty() {
        return None;
    }
    let Value::Object(area) = serde_json::from_str(&json).ok()? else {
        return None;
    };
    let range = |v: Option<&Value>| -> Option<()> {
        let r = v?.as_object()?;
        (r.len() == 2).then_some(())?;
        for end in ["min", "max"] {
            let axes = r.get(end)?.as_object()?;
            let named = |a: &String| "xyzijkuvw".contains(a.as_str()) && a.len() == 1;
            (!axes.is_empty() && axes.iter().all(|(a, n)| named(a) && n.is_number()))
                .then_some(())?;
        }
        Some(())
    };
    (area.len() == 2 && range(area.get("full")).is_some() && range(area.get("work")).is_some())
        .then_some(area)
}

#[cfg(test)]
mod tests {
    //! OURS, all of them: the top edge has no test of OctoPrint's. None opens a real device: the
    //! printer is a recording fake in memory that stands in for the serial object (`comm.rs`'s test seam
    //! in `_open_serial`), its name a path in the temp directory, as the test guard of `comm.rs` wants.
    //! The firmware answers `ok` to each line, as Marlin does.
    use super::*;
    use crate::{Engine, MachineId, Report};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    #[test]
    fn m3_each_state_of_comm_is_one_of_our_six() {
        use MachineState::*;
        let table = [
            (MachineCom::STATE_NONE, Disconnected),
            (MachineCom::STATE_OPEN_SERIAL, Disconnected),
            (MachineCom::STATE_DETECT_SERIAL, Disconnected),
            (MachineCom::STATE_CONNECTING, Disconnected),
            (MachineCom::STATE_CLOSED, Disconnected),
            (MachineCom::STATE_OPERATIONAL, Idle),
            (MachineCom::STATE_STARTING, Busy),
            (MachineCom::STATE_PRINTING, Busy),
            (MachineCom::STATE_PAUSING, Busy),
            (MachineCom::STATE_RESUMING, Busy),
            (MachineCom::STATE_FINISHING, Busy),
            (MachineCom::STATE_CANCELLING, Busy),
            (MachineCom::STATE_TRANSFERING_FILE, Busy),
            (MachineCom::STATE_PAUSED, Paused),
            (MachineCom::STATE_ERROR, Error),
            (MachineCom::STATE_CLOSED_WITH_ERROR, Error),
        ];
        // all sixteen states of `serial_comm.py:470-485` are in the table
        assert_eq!(table.len(), MachineCom::STATE_NAMES.len());
        for (state, ours) in table {
            assert_eq!(ours, machine_state(state), "state {state}");
        }
    }

    #[test]
    fn k9_the_plain_texts_say_nothing_more() {
        for text in ["Offline", "Operational", "Printing", "Paused"] {
            assert!(plain(text), "{text}");
        }
        for text in [
            "Connecting",
            "Starting",
            "Pausing",
            "Cancelling",
            "Error",
            "Offline after error",
            "Printing from SD",
        ] {
            assert!(!plain(text), "{text}");
        }
    }

    /// The AtomX MK3's `area:` line (Marlin 2.1.2.10 with `M115_GEOMETRY_REPORT`, #152).
    const AREA: &str = "area:{full:{min:{x:-4.00,y:-26.00,z:0.00},max:{x:112.00,y:112.00,z:180.00}},work:{min:{x:0.00,y:0.00,z:0.00},max:{x:110.00,y:110.00,z:180.00}}}";

    /// K21: Marlin's `area:` line is read as it is printed, and nothing else is.
    #[test]
    fn an_area_line_is_read_in_marlins_form_only() {
        let area = Value::Object(marlin_area(&format!("{AREA}\n")).unwrap());
        assert_eq!(
            area,
            json!({"full": {"min": {"x": -4.0, "y": -26.0, "z": 0.0}, "max": {"x": 112.0, "y": 112.0, "z": 180.0}},
                   "work": {"min": {"x": 0.0, "y": 0.0, "z": 0.0}, "max": {"x": 110.0, "y": 110.0, "z": 180.0}}})
        );
        for line in [
            "ok",
            "Cap:AUTOLEVEL:1",
            "area:",
            "area:{full:{min:{x:0},max:{x:1}}}",
            "area:{full:{min:{x:0},max:{x:1}},work:{min:{x:0},max:{x:a}}}",
            "area:{full:{min:{x:0},max:{x:1}},work:{min:{q:0},max:{x:1}}}",
            "area:{full:{min:{x:0},max:{x:1}},work:{min:{},max:{x:1}}}",
            "area:{full:{min:{x:0},max:{x:1}},work:{min:{x:0},max:{x:1}},more:{}}",
            "echo:area:{full:{min:{x:0},max:{x:1}},work:{min:{x:0},max:{x:1}}}",
        ] {
            assert_eq!(marlin_area(line), None, "{line}");
        }
    }

    /// M115's `MACHINE_TYPE`, as comm hands it on (`on_comm_firmware_info`, serial_comm.py:5915), is the
    /// report's identity (part 9 of the extension: the agent's `machine_type` in `INFO`)
    #[test]
    fn the_machine_type_of_m115_is_reported() {
        let (tx, rx) = std::sync::mpsc::channel();
        let edge = Edge::new(tx);
        let mut data = PyDict::new();
        data.insert("PROTOCOL_VERSION", "1.0".to_string());
        data.insert("MACHINE_TYPE", "Crearibo CR10".to_string());
        edge.on_comm_firmware_info("Marlin", &data);
        let Ok(Event::Telemetry(t)) = rx.try_recv() else {
            panic!("no report");
        };
        assert_eq!(t.firmware.as_deref(), Some("Marlin"));
        let identity = t.identity.unwrap();
        assert_eq!(identity.machine_type.as_deref(), Some("Crearibo CR10"));
        assert_eq!(
            identity.firmware_info.unwrap()["PROTOCOL_VERSION"],
            json!("1.0")
        );
        assert_eq!(identity.firmware_capabilities, None);
    }

    /// Marlin's `busy:` keepalive sets `firmware_busy` until the next `ok` (ours, shown only)
    #[test]
    fn firmware_busy_lasts_from_a_busy_line_to_the_ok() {
        let (tx, _rx) = std::sync::mpsc::channel();
        let edge = Edge::new(tx);
        let busy = |e: &Edge| lock(&e.inner).firmware_busy;
        edge.on_comm_log(">>> G28");
        edge.on_comm_log("<<< echo:busy: processing");
        assert!(busy(&edge));
        edge.on_comm_log("<<< X:32.00 Y:50.00 Z:10.00 E:0.00 Count X:2560 Y:4000 Z:4000");
        assert!(busy(&edge));
        edge.on_comm_log("<<< ok");
        assert!(!busy(&edge));
        edge.on_comm_log("<<< busy: paused for user");
        assert!(busy(&edge));
    }

    /// The page's numbers are JSON numbers: whole ones are Python `int`s (`S215`, not `S215.0`)
    #[test]
    fn numbers_are_as_the_web_page_sends_them() {
        assert_eq!(json!(215), json_number(215.0));
        assert_eq!(json!(-10), json_number(-10.0));
        assert_eq!(json!(0.5), json_number(0.5));
        assert!(json_number(215.0).is_i64());
    }

    /// A fake printer in memory, the serial object comm opens (`comm.rs`'s test seam): records every
    /// line written, answers like Marlin, and can say lines of its own.
    struct FakePrinter {
        name: String,
        received: Mutex<Vec<String>>,
        to_comm: Mutex<std::sync::mpsc::Sender<Vec<u8>>>,
        from_printer: Mutex<std::sync::mpsc::Receiver<Vec<u8>>>,
        /// the delay of each answer (a print that takes a while)
        slow: Mutex<Duration>,
        closed: AtomicBool,
        /// the cable is pulled: reading fails, as pyserial's does
        unplugged: AtomicBool,
        /// M115 says `Cap:BUILD_PERCENT:1`
        build_percent: AtomicBool,
    }

    /// K18: every command still pending is given up on close (the `Order::Close` path calls this; the
    /// `Gone` path is in `the_top_edge_on_a_fake_printer`), each with what it had received
    #[test]
    fn k18_pending_commands_fail_when_the_port_closes() {
        let (tx, rx) = std::sync::mpsc::channel();
        let edge = Edge::new(tx);
        let pending = |id: u32, output: &[&str]| Pending {
            id,
            tag: tag_of(id),
            queued: 1,
            queued_all: true,
            sent: 1,
            acked: 0,
            output: output.iter().map(|l| l.to_string()).collect(),
            sd_list: false,
        };
        lock(&edge.inner)
            .pending
            .extend([pending(1, &["echo:busy"]), pending(2, &[])]);
        edge.fail_pending();
        let done: Vec<CommandDone> = rx
            .try_iter()
            .map(|e| match e {
                Event::Done(d) => d,
                _ => panic!("only Done events"),
            })
            .collect();
        let why = Some("the printer connection closed".to_string());
        assert_eq!(
            vec![
                CommandDone {
                    id: 1,
                    ok: false,
                    reason: why.clone(),
                    output: vec!["echo:busy".to_string()]
                },
                CommandDone {
                    id: 2,
                    ok: false,
                    reason: why,
                    output: Vec::new()
                },
            ],
            done
        );
        assert!(lock(&edge.inner).pending.is_empty());
    }

    #[test]
    fn ours_typed_gcode_lines() {
        assert_eq!(vec!["G28", "G1 X1"], gcode_lines("G28\n\nG1 X1"));
        // not trimmed: a line with leading spaces keeps them; a blank-but-not-empty line is a line
        assert_eq!(vec!["  G1 X1", " "], gcode_lines("  G1 X1\n \n"));
        assert_eq!(vec!["G28", "G1"], gcode_lines("G28\r\n\r\nG1\r\n"));
        assert!(gcode_lines("").is_empty());
    }

    fn strip(line: &str) -> String {
        // `N<n> <text>*<checksum>`
        let mut text = line.trim();
        if text.starts_with('N') {
            if let Some((_, rest)) = text.split_once(' ') {
                text = rest;
            }
            if let Some((rest, sum)) = text.rsplit_once('*') {
                if sum.chars().all(|c| c.is_ascii_digit()) {
                    text = rest;
                }
            }
        }
        text.to_string()
    }

    impl super::super::comm::SerialTransport for FakePrinter {
        fn port(&self) -> Option<Option<String>> {
            Some(Some(self.name.clone()))
        }
        fn close(&self) -> Result<(), String> {
            self.closed.store(true, Ordering::SeqCst);
            Ok(())
        }
        fn str(&self) -> String {
            "FakePrinter".to_string()
        }
        fn set_timeout(&self, _timeout: f64) {}
        fn timeout(&self) -> Option<f64> {
            Some(1.0)
        }
        fn set_baudrate(&self, _baudrate: i64) {}
        fn readline(&self) -> Result<Vec<u8>, super::super::comm::SerialError> {
            if self.unplugged.load(Ordering::SeqCst) {
                return Err(super::super::comm::SerialError::serial_exception(
                    "device reports readiness to read but returned no data (device disconnected or multiple access on port?)",
                ));
            }
            let rx = lock(&self.from_printer);
            // a timeout, as pyserial's, is an empty line
            match rx.recv_timeout(Duration::from_millis(500)) {
                Ok(line) if !self.closed.load(Ordering::SeqCst) => Ok(line),
                _ => Ok(Vec::new()),
            }
        }
        fn write(&self, data: &[u8]) -> Result<Option<i64>, super::super::comm::SerialError> {
            for line in String::from_utf8_lossy(data).lines() {
                let text = strip(line);
                lock(&self.received).push(line.trim().to_string());
                let delay = *lock(&self.slow);
                std::thread::sleep(delay);
                let answer = match text.split_whitespace().next().unwrap_or("") {
                    "M105" => "ok T:21.0 /0.0 B:20.0 /0.0 @:0 B@:0".to_string(),
                    "M115" => format!(
                        "FIRMWARE_NAME:Marlin 2.1.2 (fake) PROTOCOL_VERSION:1.0 MACHINE_TYPE:AtomX MK3 EXTRUDER_COUNT:1\nCap:PROMPT_SUPPORT:1\nCap:AUTOLEVEL:0\n{}{AREA}\nok",
                        if self.build_percent.load(Ordering::SeqCst) {
                            "Cap:BUILD_PERCENT:1\n"
                        } else {
                            ""
                        }
                    ),
                    "M114" => {
                        "X:10.00 Y:20.00 Z:0.30 E:0.00 Count X:800 Y:1600 Z:120\nok".to_string()
                    }
                    "M21" => "echo:SD card ok\nok".to_string(),
                    "M20" => "Begin file list\nBENCHY.GCO 1234\nBROKEN.GCO 10\nEnd file list\nok"
                        .to_string(),
                    // Marlin's answers to M23 (`M23.cpp`, `cardreader.cpp` `openFileRead`) and the end of
                    // a card print (`M1001`, "Done printing file")
                    "M23" if text.to_lowercase().contains("broken") => {
                        "open failed, File: /broken.gco.\nok".to_string()
                    }
                    "M23" => "echo:Now fresh file: /benchy.gco\nFile opened: benchy.gco Size: 1234\nFile selected\nok"
                        .to_string(),
                    "M24" => "ok\nDone printing file".to_string(),
                    "M112" | "M109" => String::new(),
                    _ => "ok".to_string(),
                };
                for answer in answer.lines() {
                    self.say(answer);
                }
            }
            Ok(Some(data.len() as i64))
        }
    }

    impl FakePrinter {
        fn new() -> Arc<FakePrinter> {
            static COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let name = std::path::Path::new(&super::super::comm::test_serial_dir())
                .join(format!(
                    "ttyFAKE{}-{}",
                    std::process::id(),
                    COUNT.fetch_add(1, Ordering::SeqCst)
                ))
                .to_string_lossy()
                .into_owned();
            let (tx, rx) = std::sync::mpsc::channel();
            let printer = Arc::new(FakePrinter {
                name: name.clone(),
                received: Mutex::new(Vec::new()),
                to_comm: Mutex::new(tx),
                from_printer: Mutex::new(rx),
                slow: Mutex::new(Duration::ZERO),
                closed: AtomicBool::new(false),
                unplugged: AtomicBool::new(false),
                build_percent: AtomicBool::new(false),
            });
            lock(&super::super::comm::TEST_TRANSPORTS).push((name, printer.clone()));
            printer
        }

        /// the commands received so far, without line numbers and checksums, and without the
        /// temperature polls comm makes by itself
        fn commands(&self) -> Vec<String> {
            lock(&self.received)
                .iter()
                .map(|l| strip(l))
                .filter(|c| c != "M105")
                .collect()
        }

        /// a line from the printer
        fn say(&self, line: &str) {
            let _ = lock(&self.to_comm).send(format!("{line}\n").into_bytes());
        }
    }

    fn until(
        engine: &Engine,
        id: MachineId,
        what: &str,
        ready: impl Fn(&Report) -> bool,
    ) -> Report {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let report = engine.report(id).unwrap();
            if ready(&report) {
                return report;
            }
            assert!(
                Instant::now() < deadline,
                "waited for {what}; the report: {report:#?}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn done_of(engine: &Engine, id: MachineId, command: u32) -> CommandDone {
        let report = until(engine, id, &format!("command {command} done"), |r| {
            r.done.iter().any(|d| d.id == command)
        });
        report.done.into_iter().find(|d| d.id == command).unwrap()
    }

    fn job_order(id: i64, name: &str, size: u64) -> JobOrder {
        JobOrder {
            id,
            name: name.to_string(),
            download: String::new(),
            size,
            from_line: None,
            tape_mm: None,
            label_length_mm: None,
            page_size: None,
            tag_mac: None,
        }
    }

    fn command(engine: &Engine, id: MachineId, n: u32, action: Action) -> CommandDone {
        engine.send(id, Order::Command { id: n, action }).unwrap();
        done_of(engine, id, n)
    }

    /// The whole top edge on a fake printer, one port from `STARTUP` to `SHUTDOWN` (the event
    /// manager's worker ends with `SHUTDOWN`, so a process has one such run): connecting, M3, M1 and
    /// M4 for the controls, the refusals of OctoPrint's API, a job from `select_file` to its end,
    /// pause, resume and stop, a prompt, K4's Gone after an `M112` (K18-1), and closing.
    ///
    /// Own process (it shares OctoPrint's global event manager with nothing else), so the unit suite
    /// skips it. Run it with `scripts/octoprint-own-process-tests.sh`, or
    /// `cargo test -p maker-connect-engine --lib -- --ignored --exact ports::octoprint::port::tests::the_top_edge_on_a_fake_printer`.
    #[test]
    #[ignore = "own process: scripts/octoprint-own-process-tests.sh"]
    fn the_top_edge_on_a_fake_printer() {
        let printer = FakePrinter::new();
        let mut engine = Engine::new();
        let id = engine.add(Box::new(OctoPrintPort::new(
            Some(printer.name.clone()),
            Some(115_200),
        )));

        // M3: operational is Idle; the temperatures come from comm's own polling
        let report = until(&engine, id, "Idle", |r| {
            r.telemetry.state == MachineState::Idle && r.telemetry.nozzle_c.is_some()
        });
        assert_eq!(Some(21.0), report.telemetry.nozzle_c);
        assert_eq!(Some(20.0), report.telemetry.bed_c);
        assert_eq!(None, report.telemetry.problem, "Operational is plain");
        assert!(report.connected);
        // comm's own state by name, for the agent's part 9 states
        assert_eq!(
            Some("STATE_OPERATIONAL"),
            report.telemetry.comm_state.as_deref()
        );
        // part 9: its M115 `MACHINE_TYPE`, through `Printer` (comm's callback) to the top edge
        // and its Cap lines once the report ended (serial_comm.py:2735-2752)
        let report = until(&engine, id, "MACHINE_TYPE", |r| {
            r.telemetry
                .identity
                .as_ref()
                .is_some_and(|i| i.firmware_capabilities.is_some())
        });
        assert_eq!(
            report.telemetry.firmware.as_deref(),
            Some("Marlin 2.1.2 (fake)")
        );
        let identity = report.telemetry.identity.unwrap();
        assert_eq!(Some("AtomX MK3"), identity.machine_type.as_deref());
        assert_eq!(
            identity.firmware_info.unwrap()["EXTRUDER_COUNT"],
            json!("1")
        );
        assert_eq!(
            identity.firmware_capabilities,
            json!({"PROMPT_SUPPORT": true, "AUTOLEVEL": false})
                .as_object()
                .cloned()
        );
        // K21: its `area:` line (M115_GEOMETRY_REPORT), which comm does not read
        assert_eq!(identity.firmware_area, marlin_area(AREA));
        assert!(identity.firmware_area.is_some());

        // M1 + M4: a Home XY sends what `home(["x","y"])` sends, done after the `ok`s
        let done = command(
            &engine,
            id,
            1,
            Action::Home {
                axes: vec![Axis::X, Axis::Y],
            },
        );
        assert!(done.ok, "{done:?}");
        let sent = printer.commands();
        let at = sent.iter().position(|c| c == "G91").expect("G91 sent");
        assert_eq!(["G91", "G28 X0 Y0", "G90"], sent[at..at + 3]);
        assert!(
            done.output
                .iter()
                .all(|l| l.starts_with("ok") || l.contains("T:")),
            "{done:?}"
        );
        assert_eq!(
            3,
            done.output.iter().filter(|l| l.starts_with("ok")).count(),
            "an ok for each line: {done:?}"
        );

        // typed G-code as typed, whole; its answer is the output
        let done = command(
            &engine,
            id,
            2,
            Action::Gcode {
                text: "M105".into(),
            },
        );
        assert!(done.ok);
        assert!(
            done.output.iter().any(|l| l.starts_with("ok T:21.0")),
            "{done:?}"
        );
        assert!(
            command(
                &engine,
                id,
                20,
                Action::Gcode {
                    text: "m114".into()
                }
            )
            .ok
        );
        assert!(
            printer.commands().contains(&"m114".to_string()),
            "as typed (K1): {:?}",
            printer.commands()
        );

        // K1: a line each, empty ones send nothing, the others as typed (leading spaces kept)
        assert!(
            command(
                &engine,
                id,
                21,
                Action::Gcode {
                    text: "G28\n\nG1 X1".into()
                }
            )
            .ok
        );
        let sent = printer.commands();
        let at = sent.iter().position(|c| c == "G28").expect("G28 sent");
        assert_eq!(["G28", "G1 X1"], sent[at..at + 2], "{sent:?}");

        // M1: Z home, a jog with the numbers as the page sends them, fan, temperature
        assert!(
            command(
                &engine,
                id,
                3,
                Action::Home {
                    axes: vec![Axis::Z]
                }
            )
            .ok
        );
        assert!(printer.commands().contains(&"G28 Z0".to_string()));
        assert!(
            command(
                &engine,
                id,
                4,
                Action::Jog {
                    x: Some(10.0),
                    y: None,
                    z: None,
                    feed: Some(3000.0)
                }
            )
            .ok
        );
        assert!(
            printer.commands().contains(&"G0 X10 F3000".to_string()),
            "{:?}",
            printer.commands()
        );
        assert!(command(&engine, id, 5, Action::Fan { on: true }).ok);
        assert!(printer.commands().contains(&"M106 S255".to_string()));
        assert!(
            command(
                &engine,
                id,
                6,
                Action::Temperature {
                    heater: Heater::Nozzle,
                    celsius: 215.0
                }
            )
            .ok
        );
        assert!(
            printer.commands().iter().any(|c| c == "M104 S215"),
            "{:?}",
            printer.commands()
        );
        assert!(command(&engine, id, 7, Action::MotorsOff).ok);
        assert!(printer.commands().contains(&"M18".to_string()));

        // M2
        let done = command(
            &engine,
            id,
            8,
            Action::LoadFilament {
                nozzle_c: None,
                bed_c: None,
            },
        );
        assert!(!done.ok);
        assert_eq!(Some(NO_SUCH_CONTROL.to_string()), done.reason);
        let done = command(
            &engine,
            id,
            9,
            Action::Frame {
                download: String::new(),
            },
        );
        assert_eq!(Some(NO_SUCH_CONTROL.to_string()), done.reason);

        // the card: ready, SdList is done with its list (K11), and a file that is not on it is OctoPrint's 404
        until(&engine, id, "the SD card", |r| {
            r.telemetry.sd_card == Some(true)
        });
        let done = command(&engine, id, 11, Action::SdList);
        assert!(done.ok, "{done:?}");
        assert!(
            done.output
                .iter()
                .any(|n| n.eq_ignore_ascii_case("benchy.gco")),
            "{done:?}"
        );
        let done = command(
            &engine,
            id,
            12,
            Action::SdPrint {
                file: "nothere.gco".into(),
            },
        );
        assert!(!done.ok);
        assert!(
            done.reason
                .as_deref()
                .is_some_and(|r| r.starts_with("The requested URL was not found")),
            "{done:?}"
        );
        let done = command(
            &engine,
            id,
            13,
            Action::SdDelete {
                file: "nothere.gco".into(),
            },
        );
        assert!(!done.ok, "{done:?}");

        // K19: the card's list in the telemetry, as comm's `getSdFiles`
        let report = until(&engine, id, "the card's list", |r| {
            r.telemetry.sd_files.as_ref().is_some_and(|f| f.len() == 2)
        });
        let listed = report.telemetry.sd_files.unwrap();
        let name_of = |short: &str| {
            listed
                .iter()
                .find(|f| f.name.eq_ignore_ascii_case(short))
                // the printer's `get_sd_files` name (2.0.2 `standard.py:1108`, `x.path`)
                .map(|f| f.name.clone())
                .expect("listed")
        };
        assert_eq!(
            Some(1234),
            listed
                .iter()
                .find(|f| f.name.eq_ignore_ascii_case("benchy.gco"))
                .unwrap()
                .size
        );
        // K20: a card job, ended by OctoPrint's PrintDone
        let sd_order = |id: i64, name: &str| JobOrder {
            id,
            name: name.to_string(),
            download: String::new(),
            size: 1234,
            from_line: None,
            tape_mm: None,
            label_length_mm: None,
            page_size: None,
            tag_mac: None,
        };
        let benchy = name_of("benchy.gco");
        engine
            .send(
                id,
                Order::SdJob {
                    order: sd_order(40, &benchy),
                    file: benchy,
                },
            )
            .unwrap();
        let report = until(&engine, id, "the card job's end", |r| {
            r.job_ends.iter().any(|e| e.id == 40)
        });
        let end = report.job_ends.iter().find(|e| e.id == 40).unwrap();
        assert!(end.ok, "{end:?}");
        // K20: the card cannot open the file: nothing starts; Stop ends the job, stopped
        let broken = name_of("broken.gco");
        engine
            .send(
                id,
                Order::SdJob {
                    order: sd_order(41, &broken),
                    file: broken,
                },
            )
            .unwrap();
        until(&engine, id, "the card's answer", |_| {
            printer
                .commands()
                .iter()
                .any(|c| c.to_lowercase().starts_with("m23 broken"))
        });
        std::thread::sleep(Duration::from_millis(500));
        engine.send(id, Order::Control(JobControl::Stop)).unwrap();
        let report = until(&engine, id, "the unstarted card job's end", |r| {
            r.job_ends.iter().any(|e| e.id == 41)
        });
        let end = report.job_ends.iter().find(|e| e.id == 41).unwrap();
        assert!(!end.ok && end.stopped, "{end:?}");
        // both ends reached the hub (O3), as the agent says it
        engine.reported(id, 0, report.job_ends.len()).unwrap();

        // a job: the file given as `job-<id>`, a long one, slow enough to pause it
        let dir =
            std::env::temp_dir().join(format!("maker-connect-top-edge-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("job-42");
        let gcode: String = (0..60).map(|i| format!("G1 X{i}\n")).collect();
        std::fs::write(&file, &gcode).unwrap();
        *lock(&printer.slow) = Duration::from_millis(50);
        engine
            .send(
                id,
                Order::Job {
                    order: job_order(42, "benchy.gcode", gcode.len() as u64),
                    file: file.clone(),
                },
            )
            .unwrap();
        let report = until(&engine, id, "Busy", |r| {
            r.telemetry.state == MachineState::Busy && r.telemetry.job.is_some()
        });
        assert_eq!(Some(42), report.job);
        let progress = report.telemetry.job.unwrap();
        assert_eq!("benchy.gcode", progress.file);
        assert_eq!(gcode.len() as u64, progress.total);

        // OctoPrint's refusal while it prints, as its text
        let done = command(
            &engine,
            id,
            10,
            Action::Home {
                axes: vec![Axis::X],
            },
        );
        assert!(!done.ok);
        assert_eq!(
            Some("Printer is not operational or currently printing".to_string()),
            done.reason
        );
        assert!(
            !printer.commands().iter().any(|c| c == "G28 X0"),
            "nothing was sent"
        );
        // a second job is refused with job.py's text (files.py first: it is not ready)
        // pause, resume, stop: once it prints (a pause while it starts is overtaken by the print, as OctoPrint's)
        let deadline = Instant::now() + Duration::from_secs(60);
        while !printer.commands().contains(&"G1 X3".to_string()) {
            assert!(
                Instant::now() < deadline,
                "the print did not go on: {:?}",
                printer.commands()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        engine.send(id, Order::Control(JobControl::Pause)).unwrap();
        until(&engine, id, "Paused", |r| {
            r.telemetry.state == MachineState::Paused
        });
        engine.send(id, Order::Control(JobControl::Resume)).unwrap();
        until(&engine, id, "Busy again", |r| {
            r.telemetry.state == MachineState::Busy
        });
        // a pause of a printer that is paused is refused with job.py's text only when not active; stopping works
        engine.send(id, Order::Control(JobControl::Stop)).unwrap();
        let report = until(&engine, id, "the job's end", |r| !r.job_ends.is_empty());
        assert_eq!(42, report.job_ends[0].id);
        assert!(!report.job_ends[0].ok);
        assert!(report.job_ends[0].stopped, "{:?}", report.job_ends);
        assert_eq!(None, report.job);
        assert!(!dir.join("job-42.d").exists(), "K6: the link is removed");
        engine.reported(id, 0, 1).unwrap();
        until(&engine, id, "Idle after the stop", |r| {
            r.telemetry.state == MachineState::Idle
        });

        // a whole print, to its end
        *lock(&printer.slow) = Duration::ZERO;
        let short = dir.join("job-43");
        std::fs::write(&short, "G28\nG1 X1\nG1 X2\n").unwrap();
        engine
            .send(
                id,
                Order::Job {
                    order: job_order(43, "short.gcode", 16),
                    file: short,
                },
            )
            .unwrap();
        let report = until(&engine, id, "the end of job 43", |r| {
            r.job_ends.iter().any(|e| e.id == 43)
        });
        let end = report.job_ends.iter().find(|e| e.id == 43).unwrap();
        assert!(end.ok, "{end:?}");
        assert!(printer.commands().contains(&"G1 X2".to_string()));

        // a file that is not machinecode: OctoPrint's text, nothing sent
        let stl = dir.join("job-44");
        std::fs::write(&stl, "solid").unwrap();
        engine
            .send(
                id,
                Order::Job {
                    order: job_order(44, "part.stl", 5),
                    file: stl,
                },
            )
            .unwrap();
        let report = until(&engine, id, "the end of job 44", |r| {
            r.job_ends.iter().any(|e| e.id == 44)
        });
        let end = report.job_ends.iter().find(|e| e.id == 44).unwrap();
        assert_eq!(
            Some("Cannot select file for printing, not a machinecode file".to_string()),
            end.reason
        );
        // K3
        let resumed = dir.join("job-45");
        std::fs::write(&resumed, "G28\n").unwrap();
        let mut order = job_order(45, "again.gcode", 4);
        order.from_line = Some(3);
        engine
            .send(
                id,
                Order::Job {
                    order,
                    file: resumed,
                },
            )
            .unwrap();
        let report = until(&engine, id, "the end of job 45", |r| {
            r.job_ends.iter().any(|e| e.id == 45)
        });
        assert_eq!(
            Some(NO_SUCH_CONTROL.to_string()),
            report.job_ends.iter().find(|e| e.id == 45).unwrap().reason
        );

        // job.py's refusal of a stop with no job: the report says it (K8)
        engine.send(id, Order::Control(JobControl::Stop)).unwrap();
        let report = until(&engine, id, "the refusal", |r| {
            r.telemetry.problem.is_some()
        });
        assert_eq!(
            Some(
                "Printer is neither printing nor paused, 'cancel' command cannot be performed"
                    .to_string()
            ),
            report.telemetry.problem
        );

        // a question on the printer's screen is Attention, and its answer is `M876 S<n>`
        printer.say("//action:prompt_begin Change the filament?");
        printer.say("//action:prompt_button Continue");
        printer.say("//action:prompt_button Stop");
        printer.say("//action:prompt_show");
        let report = until(&engine, id, "Attention", |r| {
            r.telemetry.state == MachineState::Attention
        });
        let prompt = report.telemetry.prompt.expect("its prompt");
        assert_eq!("Change the filament?", prompt.text);
        assert_eq!(["Continue", "Stop"], prompt.buttons[..]);
        engine.send(id, Order::Answer(1)).unwrap();
        until(&engine, id, "Idle after the answer", |r| {
            r.telemetry.state == MachineState::Idle
        });
        assert!(
            printer.commands().contains(&"M876 S1".to_string()),
            "{:?}",
            printer.commands()
        );

        // M4 with several commands pending (the hub's gate is gone, K18): an M109 the printer does not
        // answer, then an M112 typed after it. Comm forces the M112 ahead (`serial.emergencyCommands`),
        // sends it and the heaters off by itself, and closes: Gone.
        engine
            .send(
                id,
                Order::Command {
                    id: 90,
                    action: Action::Gcode {
                        text: "M109 S200".into(),
                    },
                },
            )
            .unwrap();
        until(&engine, id, "the M109 on the wire", |_| {
            printer.commands().contains(&"M109 S200".to_string())
        });
        engine
            .send(
                id,
                Order::Command {
                    id: 91,
                    action: Action::Gcode {
                        text: "M112".into(),
                    },
                },
            )
            .unwrap();
        let report = until(&engine, id, "Gone", |r| !r.connected);
        assert!(!report.connected);
        // What the port reports (K18, K18-1): the M112 is failed by the close, as K18 says, and so is the
        // M109: the `ok`s that follow the M112 answer comm's own `M104 T0 S0` and `M140 S0` (serial_comm.py:5603-5636),
        // which carry no tags and fire no hook, so they credit no pending command.
        let m112 = done_of(&engine, id, 91);
        assert_eq!(
            CommandDone {
                id: 91,
                ok: false,
                reason: Some("the printer connection closed".to_string()),
                output: Vec::new()
            },
            m112
        );
        let m109 = done_of(&engine, id, 90);
        assert_eq!(
            CommandDone {
                id: 90,
                ok: false,
                reason: Some("the printer connection closed".to_string()),
                output: Vec::new()
            },
            m109,
            "the M109 fails with the close, never `ok`"
        );
        let sent = printer.commands();
        let at = sent
            .iter()
            .position(|c| c == "M109 S200")
            .expect("M109 sent");
        assert_eq!(
            ["M109 S200", "M112", "M112", "M104 T0 S0", "M140 S0"],
            sent[at..],
            "forced ahead, then the heaters off"
        );

        // closing: disconnect, then SHUTDOWN
        engine.remove(id).unwrap();
        let _ = std::fs::remove_dir_all(&dir);

        // the first blocking point of each thread this port started (py_threading.rs, `Thread::start`; the audit
        // lists them against their Python sources): the event worker waits on its empty queue, the monitor
        // reads the serial line, the two repeated timers and the resettable timer wait on their events; the
        // sender thread has one too (a send-queue entry, or `_clear_to_send`)
        #[cfg(debug_assertions)]
        {
            let seen: Vec<String> = crate::ports::python::py_threading::FIRST_BLOCKING
                .lock()
                .unwrap()
                .iter()
                .map(|(t, k, _)| format!("{t} | {k}"))
                .collect();
            let has = |start: &str, kind: &str| {
                seen.iter().any(|x| x.contains(start) && x.ends_with(kind))
            };
            assert!(has("EventManager::new", "Condition wait"), "{seen:?}");
            // the monitor and the sender, both started by `MachineCom::start` (by name: line
            // numbers of our own file move)
            assert!(has("MachineCom::start", "serial readline"), "{seen:?}");
            assert_eq!(
                seen.iter()
                    .filter(|x| x.contains("MachineCom::start"))
                    .count(),
                2,
                "{seen:?}"
            );
            assert!(has("RepeatedTimer::start", "Condition wait"), "{seen:?}");
            assert!(has("ResettableTimer::start", "Condition wait"), "{seen:?}");
        }
    }

    /// K4: the cable is pulled. Comm's reader gets pyserial's `SerialException` (`serial_comm.py:4288`), the connection
    /// ends with an error (`STATE_CLOSED_WITH_ERROR`), the report says `Gone`, and a command still pending is
    /// failed with the close (K18). The other phase of K4's `Gone` (an `M112`) is in `the_top_edge_on_a_fake_printer`.
    ///
    /// Own process, like that test (`scripts/octoprint-own-process-tests.sh`, or
    /// `cargo test -p maker-connect-engine --lib -- --ignored --exact ports::octoprint::port::tests::k4_an_unplugged_cable_is_gone`).
    #[test]
    #[ignore = "own process: scripts/octoprint-own-process-tests.sh"]
    fn k4_an_unplugged_cable_is_gone() {
        let printer = FakePrinter::new();
        let mut engine = Engine::new();
        let id = engine.add(Box::new(OctoPrintPort::new(
            Some(printer.name.clone()),
            Some(115_200),
        )));
        let report = until(&engine, id, "Idle", |r| {
            r.telemetry.state == MachineState::Idle && r.telemetry.nozzle_c.is_some()
        });
        assert!(report.connected);

        // an M109 the printer never answers, on the wire, then the cable is pulled
        engine
            .send(
                id,
                Order::Command {
                    id: 90,
                    action: Action::Gcode {
                        text: "M109 S200".into(),
                    },
                },
            )
            .unwrap();
        until(&engine, id, "the M109 on the wire", |_| {
            printer.commands().contains(&"M109 S200".to_string())
        });
        printer.unplugged.store(true, Ordering::SeqCst);

        let report = until(&engine, id, "Gone", |r| !r.connected);
        assert!(!report.connected);
        assert_eq!(
            CommandDone {
                id: 90,
                ok: false,
                reason: Some("the printer connection closed".to_string()),
                output: Vec::new()
            },
            done_of(&engine, id, 90)
        );
        engine.remove(id).unwrap();
    }

    /// #187: a print of `gcode` on a fake printer; what it received, in order
    fn print_on_fake(build_percent: bool, gcode: &str) -> Vec<String> {
        let printer = FakePrinter::new();
        printer.build_percent.store(build_percent, Ordering::SeqCst);
        let mut engine = Engine::new();
        let id = engine.add(Box::new(OctoPrintPort::new(
            Some(printer.name.clone()),
            Some(115_200),
        )));
        until(&engine, id, "Idle with its capabilities", |r| {
            r.telemetry.state == MachineState::Idle
                && r.telemetry
                    .identity
                    .as_ref()
                    .is_some_and(|i| i.firmware_capabilities.is_some())
        });
        let dir = std::env::temp_dir().join(format!("maker-connect-m73-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("job-42");
        std::fs::write(&file, gcode).unwrap();
        *lock(&printer.slow) = Duration::from_millis(3);
        engine
            .send(
                id,
                Order::Job {
                    order: job_order(42, "benchy.gcode", gcode.len() as u64),
                    file,
                },
            )
            .unwrap();
        until(&engine, id, "the job's end", |r| {
            r.job_ends.iter().any(|e| e.id == 42)
        });
        let sent = printer.commands();
        engine.remove(id).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        sent
    }

    /// #189, the owner's exception: the port shows PrusaLink's screens on a Marlin as `M117`, from
    /// the inputs the agent keeps ("Maker Connect started", the registration code, "stopped"), and no
    /// chimes (`M300`).
    ///
    /// Own process (`scripts/octoprint-own-process-tests.sh`).
    #[test]
    #[ignore = "own process: scripts/octoprint-own-process-tests.sh"]
    fn the_screen_shows_prusalinks_lines() {
        use crate::ports::prusalink::lcd_printer as lcd;
        let printer = FakePrinter::new();
        let inputs: LcdInputs = Arc::new(Mutex::new(lcd::Inputs {
            job_in_progress: false,
            selected_file_path: None,
            recovering: false,
            recovery_ready: false,
            state: lcd::State::Idle,
            error: None,
            lan: true,
            wizard_needed: false,
            network_error_chime: false,
            local_ip: Some("192.0.2.7".into()),
            speed: None,
            transfer: lcd::Transfer {
                in_progress: false,
                progress: 0.0,
                kind: lcd::TransferType::NoTransfer,
                transferred: 0,
                size: 0,
            },
            registration_code: Some("ABC-123".into()),
        }));
        let mut engine = Engine::new();
        let id = engine.add(Box::new(
            OctoPrintPort::new(Some(printer.name.clone()), Some(115_200)).with_lcd(inputs),
        ));
        until(&engine, id, "Idle", |r| {
            r.telemetry.state == MachineState::Idle
        });
        let start = std::time::Instant::now();
        while !printer
            .commands()
            .iter()
            .any(|c| c.starts_with("M117 ~Code: ABC-123"))
        {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "no code screen in {:?}",
                printer.commands()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        engine.remove(id).unwrap();
        let sent = printer.commands();
        let m117: Vec<&String> = sent.iter().filter(|c| c.starts_with("M117")).collect();
        eprintln!("M117 lines: {m117:?}");
        assert_eq!(
            m117.first().map(|s| s.as_str()),
            Some("M117 ~Maker Connect started")
        );
        assert!(
            m117.iter().any(|c| c.starts_with("M117 ~Code: ABC-123")),
            "{m117:?}"
        );
        assert!(!sent.iter().any(|c| c.starts_with("M300")), "{sent:?}");
    }

    fn x_lines(n: usize) -> String {
        (0..n).map(|i| format!("G1 X{i}\n")).collect()
    }

    /// #187, the owner's exception: a Marlin that says `Cap:BUILD_PERCENT:1` gets PrusaLink's `M73`
    /// (`file_printer.py:261-286`) every 100 lines of a file without its own, from OctoPrint's numbers
    ///
    /// Own process (`scripts/octoprint-own-process-tests.sh`).
    #[test]
    #[ignore = "own process: scripts/octoprint-own-process-tests.sh"]
    fn m73_goes_to_a_printer_with_build_percent() {
        let sent = print_on_fake(true, &x_lines(250));
        let m73: Vec<&String> = sent.iter().filter(|c| c.starts_with("M73")).collect();
        assert!(!m73.is_empty(), "no M73 in {sent:?}");
        let re = |l: &str| {
            let w: Vec<&str> = l.split(' ').collect();
            w.len() == 7
                && w[0] == "M73"
                && w[1].starts_with('Q')
                && w[2].starts_with('S')
                && w[3] == "C-1"
                && w[4].starts_with('P')
                && w[5].starts_with('R')
                && w[6] == "D-1"
                && w[1][1..] == w[4][1..]
                && w[2][1..] == w[5][1..]
        };
        assert!(m73.iter().all(|l| re(l)), "{m73:?}");
        // each M73 comes after the line it was decided before (comm sends the file's line first, then
        // the command queue): not before the 100th line of the file
        let first = sent.iter().position(|c| c.starts_with("M73")).unwrap();
        let before = sent[..first]
            .iter()
            .filter(|c| c.starts_with("G1 X"))
            .count();
        assert!(before >= 100, "{before}: {sent:?}");
        eprintln!("M73 lines: {m73:?}; the first after {before} lines of the file");
    }

    /// #187: no `Cap:BUILD_PERCENT:1`, no M73 (OctoPrint's own behaviour)
    #[test]
    #[ignore = "own process: scripts/octoprint-own-process-tests.sh"]
    fn m73_does_not_go_without_build_percent() {
        let sent = print_on_fake(false, &x_lines(250));
        assert!(sent.iter().any(|c| c == "G1 X249"), "{sent:?}");
        assert!(!sent.iter().any(|c| c.starts_with("M73")), "{sent:?}");
    }

    /// #187: a file with its own M73 gets no more (`print_stats.py:45`)
    #[test]
    #[ignore = "own process: scripts/octoprint-own-process-tests.sh"]
    fn m73_does_not_go_for_a_file_with_its_own() {
        let gcode = format!("M73 P0 R9\n{}", x_lines(250));
        let sent = print_on_fake(true, &gcode);
        assert!(sent.iter().any(|c| c == "G1 X249"), "{sent:?}");
        assert_eq!(
            1,
            sent.iter().filter(|c| c.starts_with("M73")).count(),
            "{sent:?}"
        );
    }
}
