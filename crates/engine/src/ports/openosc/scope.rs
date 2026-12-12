//! The scope's waveforms while somebody watches (`docs/design/prusa-sdk-extension.md` part 16, step 6).
//!
//! What goes to the meter is zoyi_gui's `FramePump` on a USB link (`cfb0c0d`, MIT,
//! `core/framepump.cpp`), synchronous here where zoyi_gui queues: the queries go out in its order and
//! each answer is handled as its handler does before the next goes out.
//!
//! - Start (`start`, `:536-543`): `*CLS`, then `CHAN1:DISP?`, `CHAN2:DISP?` (`:579-583`).
//! - Setup (`sendSetup`, `:233-263`): `TIM:SCAL?`, `TRIG:POS?`, `TRIG:STAT?`, `WAV:SOUR CHANn`,
//!   `WAV:MODE RAW`, `WAV:FORM BYTE`, `WAV:POIN:MODE PEAK` where `SYST:CAP?` lists `WAVE`
//!   (`devicestate.h:108-112`), `WAV:POIN 0`, `WAV:PRE?` (`SBase`, `:664-708`). No channel shown, or a
//!   preamble it cannot use: the same again after 2000 ms (`m_setupRetry`, `:58-70`).
//! - Window (`computeScreenWindow`, `:356-383`; `sendWindow`, `:280-337`): `WAV:STAR`, `WAV:STOP`,
//!   `WAV:POIN`, then `WAV:STAR?`, whose answer starts the cycle (`SWin`, `:765-797`).
//! - Cycle (`kickCycle`, `:425-428`): `WAV:SNAP`, `WAV:FRAM?`; the block read as `tryReadBlock`
//!   (`scpiclient.cpp:1419-1470`), its wait as `taskTimeoutMs` (`:301-306`) with `recordWaitMs`
//!   (`framepump.cpp:102-125`). A `NAN` instead: `handleFrameBlock` (`:1165-1181`).
//! - Between frames (`frameDone`, `:1305-1436`): the window again after a `TIM:SCAL?`/`TRIG:POS?`
//!   refresh moved it, the record re-read, `TRIG:STAT?` every 500 ms (`m_statTimer`), then the pace
//!   (33 ms, `framepump.h:286`). The refresh every 1500 ms (`refreshHoriz`, `:1438-1451`).
//! - Stopped (`onStatus`, `:1591-1630`): no cycles; `TRIG:STAT?` every 300 ms (`m_idlePoll`, `:37-44`)
//!   until it runs again (`resumeFromIdle`, `:1632-1641`).
//! - Watching ends: nothing is sent (`stop`, `:212-231`).
//!
//! Step 7b: the running overview (`startRecordFetch(false)`, `Scope::overview`). Not here: rolling (it needs `ACQ:ROLL?` and
//! `TRIG:SWE?`, `rolling()`, `:1008-1017`), and what the page sets. A meter without `WAVE` (none of the
//! three) gets no cycles: `WAV:SEQ?` per channel is not here.

use super::{QUERY_TIMEOUT, drain, query};
use std::io::{Read, Write};
use std::sync::mpsc::{SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// `m_points` (`framepump.h:238`): the most points a channel sends on a USB link (`effectivePoints`).
pub(super) const POINTS: i64 = 4000;
/// `m_minCycleMs` (`framepump.h:286`).
const MIN_CYCLE: Duration = Duration::from_millis(33);
const RETRY: Duration = Duration::from_millis(30);
const SETUP_RETRY: Duration = Duration::from_millis(2000);
const REFRESH: Duration = Duration::from_millis(1500);
const STAT: Duration = Duration::from_millis(500);
const IDLE_POLL: Duration = Duration::from_millis(300);
/// `kPollGapMs` (`framepump.cpp:1837`).
const POLL_GAP: Duration = Duration::from_millis(60);
/// `measDue` on a USB link (`:135-139`).
const MEAS_GAP: Duration = Duration::from_millis(250);
/// The polls of step 7 (`kFieldCmd`, `kTrigCmd`, `kTeleCmd`, `:1824-1834`), with step 7e's last two.
/// `TRIG:MODE?` is left out once it answered `NAN` (`m_noTrigMode`); `DISP:SWAP?` where `DATA` lists
/// `SWAP` or `CONT`, as `SYST:SET? "display.swap_channels"` without `SWAP`; `DISP:CONT? REDUCTION` where
/// it lists `CONT` (`pollServed`, `:2126-2134`; `submitPoll`, `:1849-1856`).
pub(super) const POLLS: [&str; 24] = [
    "CHAN1:DISP?",
    "CHAN1:SCAL?",
    "CHAN1:OFFS?",
    "CHAN1:COUP?",
    "CHAN1:PROB?",
    "CHAN2:DISP?",
    "CHAN2:SCAL?",
    "CHAN2:OFFS?",
    "CHAN2:COUP?",
    "CHAN2:PROB?",
    "TRIG:EDGE:SOUR?",
    "TRIG:EDGE:SLOP?",
    "TRIG:EDGE:LEV?",
    "TRIG:SWE?",
    "TRIG:EDGE:NREJ?",
    "TRIG:MODE?",
    "ACQ:SRAT?",
    "ACQ:MDEP?",
    "SYST:PERF?",
    "ACQ:ROLL?",
    "MEAS:FCNT?",
    "MEAS:FCNT:QUAL?",
    "DISP:SWAP?",
    "DISP:CONT? REDUCTION",
];
/// The 1-2-5 ladder, 10 ns..20 s (`ladderStep`, `:1465-1478`).
const LADDER_MIN: f64 = 1e-8;
const LADDER_MAX: f64 = 20.0;

/// A `NAN` sooner than this failed at once (`handleFrameBlock`, `:1167`).
const FAST_NAN: Duration = Duration::from_millis(250);

/// Who watches: each gets every `WAV:FRAM?` block as read. One meter per agent (`find` takes only
/// one), so one list.
pub static VIEWERS: Mutex<Vec<SyncSender<Arc<[u8]>>>> = Mutex::new(Vec::new());

pub(super) fn watched() -> bool {
    !VIEWERS.lock().unwrap().is_empty()
}

/// The block to each viewer; a viewer gone is let go, one that is behind misses it.
fn hand_out(block: Arc<[u8]>) {
    VIEWERS.lock().unwrap().retain(|v| {
        !matches!(
            v.try_send(block.clone()),
            Err(TrySendError::Disconnected(_))
        )
    });
}

/// A set as the pump sends it: quiet, so no `SYST:ERR?` after (`scpiclient.cpp:1500-1510`).
fn write(link: &mut (impl Read + Write + ?Sized), command: &str) -> Result<(), String> {
    link.write_all(format!("{command}\n").as_bytes())
        .and_then(|_| link.flush())
        .map_err(|e| format!("{command}: {e}"))
}

/// A query; a quiet one answered `NAN` has `SYST:ERR?` drained after it (`drainAfterQuietNan`,
/// `scpiclient.cpp:1309-1310`, `:1477-1486`).
fn ask(
    link: &mut (impl Read + Write + ?Sized),
    command: &str,
    quiet: bool,
) -> Result<String, String> {
    let answer = query(link, command)?;
    if quiet && answer == "NAN" {
        drain(link)?;
    }
    Ok(answer)
}

/// `recordWaitMs` (`framepump.cpp:102-106`).
fn record_wait(scal: f64) -> Duration {
    let rec = (10.0 * scal * 1000.0).min(200_000.0);
    Duration::from_millis(1000 + (rec + (rec / 4.0).max(1000.0)).ceil() as u64)
}

/// One block query's answer (`WAV:FRAM?`, `WAV:DATA?`): the whole block as read (`#`, digits,
/// length, data, LF), or `None` for `NAN`. The wait starts again on every byte that comes
/// (`scpiclient.cpp:1243-1246`). Nothing past the answer is read.
fn read_block(
    link: &mut (impl Read + Write + ?Sized),
    q: &str,
    wait: Duration,
) -> Result<Option<Vec<u8>>, String> {
    write(link, q)?;
    let mut got: Vec<u8> = Vec::new();
    let mut deadline = Instant::now() + wait;
    loop {
        // What is still owed: one byte while the header is not known, else the rest of the block.
        let want = match got.first() {
            Some(b'#') if got.len() >= 2 => {
                let digits = got[1].wrapping_sub(b'0') as usize;
                if !(1..=9).contains(&digits) {
                    return Err(format!("{q}: bad block digit count"));
                }
                if got.len() < 2 + digits {
                    1
                } else {
                    let len: usize = std::str::from_utf8(&got[2..2 + digits])
                        .ok()
                        .and_then(|t| t.parse().ok())
                        .filter(|&n| n <= 4_000_000) // `kMaxBlock` (`scpiclient.cpp:186`)
                        .ok_or_else(|| format!("{q}: bad block length"))?;
                    let end = 2 + digits + len + 1;
                    if got.len() >= end {
                        return Ok(Some(got));
                    }
                    (end - got.len()).min(64 * 1024)
                }
            }
            Some(b'#') | None => 1,
            Some(_) => {
                if got.last() == Some(&b'\n') {
                    let line = String::from_utf8_lossy(&got).trim().to_owned();
                    if line != "NAN" {
                        return Err(format!("{q}: text for a block query: {line}"));
                    }
                    drain(link)?;
                    return Ok(None);
                }
                1
            }
        };
        if Instant::now() >= deadline {
            return Err(format!("{q}: no answer"));
        }
        let at = got.len();
        got.resize(at + want, 0);
        match link.read(&mut got[at..]) {
            Ok(0) => return Err(format!("{q}: closed")),
            Ok(n) => {
                got.truncate(at + n);
                deadline = Instant::now() + wait;
            }
            Err(e) if e.kind() == std::io::ErrorKind::TimedOut => got.truncate(at),
            Err(e) => return Err(format!("{q}: {e}")),
        }
    }
}

/// The pump's state between answers, by zoyi_gui's names.
pub(super) struct Scope {
    /// `m_caps.peak`, `m_caps.frame`: `WAVE` in `SYST:CAP?`'s `DATA` (`devicestate.h:108-112`).
    peak: bool,
    frame: bool,
    on: [bool; 2],
    scal: f64,
    pos: f64,
    running: bool,
    idle: bool,
    deep_due: bool,
    rec_n: i64,
    base: f64,
    win_start: i64,
    win_count: i64,
    win_poin: i64,
    refresh_mask: u8,
    rec_poll: bool,
    nan_skips: u32,
    setup_at: Option<Instant>,
    cycle_at: Option<Instant>,
    refresh_at: Option<Instant>,
    stat_at: Instant,
    idle_poll_at: Instant,
    /// `m_caps.meas`: `MEAS` in `DATA`.
    meas: bool,
    /// Step 7: the answers as read, by query; `true` once one changed since `take_changed`.
    pub(super) state: std::collections::BTreeMap<String, String>,
    pub(super) measurements: std::collections::BTreeMap<String, String>,
    changed: bool,
    poll_idx: usize,
    poll_at: Instant,
    meas_at: Instant,
    no_trig_mode: bool,
    /// `m_sour`: the `WAV:SOUR` last sent.
    sour: usize,
    /// The thinning of the last frame per channel: `stride > 1` (`:1411`).
    thinned: [bool; 2],
    /// Step 9 (`analysispanel.cpp`): `SPEC`, `BODE`, `BODECTL` in `DATA`; the view the page shows; the
    /// 250 ms tick and its count; the Bode `sweep,measured` last fetched; the text answers as read.
    spec: bool,
    bode: bool,
    bode_ctl: bool,
    view: Analysis,
    an_at: Instant,
    an_tick: u64,
    bode_have: String,
    setup_due: bool,
    pub(super) analysis: std::collections::BTreeMap<String, String>,
    shot_due: bool,
    /// Step 10 (`calwizard.cpp`): a run started (frames stopped, `SYST:CAL:STAT?` every 700 ms until the
    /// page ends it); its command, sent 400 ms after the baseline; an interleave change and when it is
    /// sent and frames come again; `ACQ:INT:STAT?` every 700 ms; the answers as read.
    cal_on: bool,
    cal_cmd: Option<(Instant, String)>,
    cal_at: Instant,
    intl: Option<(Instant, String)>,
    intl_resume: Option<Instant>,
    intl_watch: bool,
    intl_at: Instant,
    take_due: bool,
    pub(super) calibration: std::collections::BTreeMap<String, String>,
    /// Step 7b (`startRecordFetch(false)`): `ENV` in `DATA`; `m_ovDue`; `m_ovPos`'s 400 ms; the last
    /// frame's `seq` and when it changed (`m_newSeqClock`); the last frame's channel lines.
    env: bool,
    ov_due: bool,
    ov_pos: Option<Instant>,
    seq: String,
    new_seq_at: Option<Instant>,
    heads: [Option<String>; 2],
    /// Step 7c: `m_viewShift`, seconds from the meter's own window (`setViewShift`, `:1540-1550`).
    view_shift: f64,
    /// Step 7d: `m_rolling` (`rolling`, `:1008-1017`).
    rolling: bool,
    /// Step 7e: `SWAP`, `CONT` in `DATA`.
    swap: bool,
    cont: bool,
}

/// What the analysis panel shows (step 9): zoyi_gui polls for its open tab.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Analysis {
    Off,
    Fft,
    Bode,
}

/// `m_timer->setInterval(250)` (`analysispanel.cpp:367`).
const AN_TICK: Duration = Duration::from_millis(250);
/// `m_calAsked.elapsed() > 700` (`calwizard.cpp:930`), `m_intlAsked` (`:961`).
const CAL_POLL: Duration = Duration::from_millis(700);
/// The start's `singleShot(400, …)` (`:1105`), `setInterleave`'s 400 and 900 ms (`:1010`, `:1014`).
const CAL_DELAY: Duration = Duration::from_millis(400);
const INTL_RESUME: Duration = Duration::from_millis(900);
/// `m_ovPos.setInterval(400)` (`framepump.cpp:48`); `slowMs` on a USB link (`:1200`).
const OV_POS: Duration = Duration::from_millis(400);
const NEW_SEQ: Duration = Duration::from_millis(500);
/// `kRollCycleMs`, `kRollMarginS` (`framepump.h:291-292`).
const ROLL_CYCLE: Duration = Duration::from_millis(50);
const ROLL_MARGIN: f64 = 0.4;
/// `kMv` (`calwizard.cpp:34`) in V/div as `QString::arg(double)` writes them (`:410`).
const CAL_VDIV: [&str; 11] = [
    "0.02", "0.04", "0.05", "0.1", "0.2", "0.5", "1", "2", "2.5", "5", "10",
];

/// `kNames` (`analysispanel.cpp:331`).
const BODE_ROWS: [&str; 6] = ["START", "STOP", "DENSITY", "SETTLE", "AVERAGES", "DRIVE"];

impl Scope {
    pub(super) fn new(capabilities: &str) -> Scope {
        let data = |w: &str| {
            capabilities
                .split(',')
                .find_map(|f| f.strip_prefix("DATA="))
                .is_some_and(|d| d.split(';').any(|x| x == w))
        };
        let wave = data("WAVE");
        let now = Instant::now();
        Scope {
            peak: wave,
            frame: wave,
            on: [false; 2],
            scal: 0.0,
            pos: 50.0,
            running: true,
            idle: false,
            deep_due: false,
            rec_n: 0,
            base: 0.0,
            win_start: 1,
            win_count: 0,
            win_poin: 0,
            refresh_mask: 0,
            rec_poll: false,
            nan_skips: 0,
            setup_at: None,
            cycle_at: None,
            refresh_at: None,
            stat_at: now + STAT,
            idle_poll_at: now,
            meas: data("MEAS"),
            state: Default::default(),
            measurements: Default::default(),
            changed: false,
            poll_idx: 0,
            // `m_pollClock.start()` at start (`:190`): the first poll a gap later.
            poll_at: now + POLL_GAP,
            meas_at: now,
            no_trig_mode: false,
            sour: 0,
            thinned: [false; 2],
            spec: data("SPEC"),
            bode: data("BODE"),
            bode_ctl: data("BODECTL"),
            view: Analysis::Off,
            an_at: now,
            an_tick: 0,
            bode_have: String::new(),
            setup_due: false,
            analysis: Default::default(),
            shot_due: false,
            cal_on: false,
            cal_cmd: None,
            cal_at: now,
            intl: None,
            intl_resume: None,
            intl_watch: false,
            intl_at: now,
            take_due: false,
            calibration: Default::default(),
            env: data("ENV"),
            // `m_ovDue = true; // one overview at connect` (`:170`).
            ov_due: true,
            ov_pos: None,
            seq: String::new(),
            new_seq_at: None,
            heads: [None, None],
            view_shift: 0.0,
            rolling: false,
            swap: data("SWAP"),
            cont: data("CONT"),
        }
    }

    /// `start`'s `*CLS` and the channels' `DISP?`.
    pub(super) fn start(&mut self, link: &mut (impl Read + Write + ?Sized)) -> Result<(), String> {
        write(link, "*CLS")?;
        // Step 7e: the labels at once, not a poll round later (`:446-448`).
        if self.served("DISP:SWAP?") {
            self.poll(link, "DISP:SWAP?")?;
        }
        self.disp(link, false)
    }

    /// True once an answer changed since the last call.
    pub(super) fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    fn keep(&mut self, query: &str, answer: &str) {
        if self.state.get(query).map(String::as_str) != Some(answer) {
            self.state.insert(query.to_owned(), answer.to_owned());
            self.changed = true;
        }
    }

    /// When it next has something to send.
    pub(super) fn due(&self) -> Instant {
        let mut t = [self.setup_at, self.cycle_at, self.refresh_at]
            .into_iter()
            .flatten()
            .min()
            .unwrap_or(Instant::now() + REFRESH);
        if self.idle {
            t = t.min(self.idle_poll_at);
        }
        if self.view != Analysis::Off {
            t = t.min(self.an_at);
        }
        if self.shot_due || self.setup_due || self.take_due {
            t = Instant::now();
        }
        if self.paused() {
            t = Instant::now() + REFRESH;
            if self.view != Analysis::Off {
                t = t.min(self.an_at);
            }
            if self.shot_due || self.take_due || self.setup_due {
                t = Instant::now();
            }
        }
        if self.cal_on {
            t = t.min(self.cal_at);
        }
        for at in [&self.cal_cmd, &self.intl].into_iter().flatten() {
            t = t.min(at.0);
        }
        if let Some(r) = self.intl_resume {
            t = t.min(r);
        }
        if self.intl_watch {
            t = t.min(self.intl_at);
        }
        t
    }

    /// `wantPumpPause(true)`: no frame traffic while a run or an interleave change is on (`:1036`, `:1009`).
    fn paused(&self) -> bool {
        self.cal_on || self.intl_resume.is_some()
    }

    /// What is due now.
    pub(super) fn tick(&mut self, link: &mut (impl Read + Write + ?Sized)) -> Result<(), String> {
        let now = Instant::now();
        self.cal_tick(link, now)?;
        if self.paused() {
            // The analysis panel and the screenshot are not the pump's work: they go on (`stop`,
            // `framepump.cpp:212-218`, drops only the pump's own).
            return self.analysis_tick(link, now);
        }
        if self.ov_pos.is_some_and(|t| now >= t) {
            self.ov_pos = None;
            if self.running && !self.idle {
                self.ov_due = true;
            }
        }
        if self.setup_at.is_some_and(|t| now >= t) {
            self.setup_at = None;
            self.disp(link, true)?;
        }
        if self.refresh_at.is_some_and(|t| now >= t) {
            self.refresh_at = Some(now + REFRESH);
            self.refresh(link)?;
        }
        if self.idle && now >= self.idle_poll_at {
            self.idle_poll_at = now + IDLE_POLL;
            let a = ask(link, "TRIG:STAT?", true)?;
            self.status(link, &a)?;
        }
        if self.cycle_at.is_some_and(|t| now >= t) {
            self.cycle_at = None;
            self.cycle(link)?;
        }
        self.analysis_tick(link, now)
    }

    /// Step 10: what `calwizard.cpp` sends on its timers.
    fn cal_tick(
        &mut self,
        link: &mut (impl Read + Write + ?Sized),
        now: Instant,
    ) -> Result<(), String> {
        if std::mem::take(&mut self.take_due) {
            // `take` (`:344-345`), as `FramePump::request`: quiet.
            for q in ["ACQ:INT?", "OUTP?"] {
                let a = ask(link, q, true)?;
                self.keep_cal(q, a.trim());
            }
        }
        if self.cal_cmd.as_ref().is_some_and(|c| now >= c.0) {
            let (_, cmd) = self.cal_cmd.take().unwrap_or((now, String::new()));
            // `WAV:SNAP` then the run's command, each as `sendCommand` (`:1108-1109`).
            let _ = super::set(link, "WAV:SNAP")?;
            let _ = super::set(link, &cmd)?;
            self.cal_at = now;
        }
        if self.cal_on && self.cal_cmd.is_none() && now >= self.cal_at {
            self.cal_at = now + CAL_POLL;
            let a = ask(link, "SYST:CAL:STAT?", true)?;
            self.keep_cal("SYST:CAL:STAT?", a.trim());
        }
        if self.intl.as_ref().is_some_and(|c| now >= c.0) {
            let (_, v) = self.intl.take().unwrap_or((now, String::new()));
            let _ = super::set(link, "WAV:SNAP")?;
            let _ = super::set(link, &format!("ACQ:INT {v}"))?;
        }
        if self.intl_resume.is_some_and(|t| now >= t) {
            self.intl_resume = None;
            self.resume();
        }
        if self.intl_watch && now >= self.intl_at {
            self.intl_at = now + CAL_POLL;
            let a = ask(link, "ACQ:INT:STAT?", true)?;
            self.keep_cal("ACQ:INT:STAT?", a.trim());
        }
        Ok(())
    }

    fn keep_cal(&mut self, query: &str, answer: &str) {
        if self.calibration.get(query).map(String::as_str) != Some(answer) {
            self.calibration.insert(query.to_owned(), answer.to_owned());
            self.changed = true;
        }
    }

    /// `wantPumpPause(false)`: the pump starts again (`FramePump::start`), so the setup again.
    fn resume(&mut self) {
        if self.paused() {
            return;
        }
        self.idle = false;
        self.cycle_at = None;
        self.setup_at = Some(Instant::now());
    }

    /// Step 10's sets (`calwizard.cpp`); `None` for a key that is not one of them.
    fn cal_set(
        &mut self,
        link: &mut (impl Read + Write + ?Sized),
        key: &str,
        value: &serde_json::Value,
    ) -> Result<Option<Result<(), String>>, String> {
        let now = Instant::now();
        Ok(Some(match key {
            "scope_calibration_start" => {
                let cmd = match value {
                    serde_json::Value::String(v)
                        if ["ZERO HARD", "ZERO SOFT", "INT"].contains(&v.as_str()) =>
                    {
                        format!("SYST:CAL:{v}")
                    }
                    serde_json::Value::Object(_) => {
                        let ch = value["channel"].as_u64().filter(|c| *c == 1 || *c == 2);
                        let vdiv = value["vdiv"].as_f64().and_then(|v| {
                            CAL_VDIV.iter().find(|s| {
                                (s.parse::<f64>().unwrap_or(0.0) - v).abs()
                                    < 1e-9 * v.abs().max(1.0)
                            })
                        });
                        let r = value["reference"]
                            .as_f64()
                            .filter(|r| r.is_finite() && r.abs() <= 400.0);
                        match (ch, vdiv, r) {
                            (Some(c), Some(v), Some(r)) => format!("SYST:CAL:GAIN {c},{v},{r:.4}"),
                            _ => return Ok(Some(Err("scope_calibration_start: {\"channel\": 1|2, \"vdiv\": one of zoyi_gui's V/div, \"reference\": V within 400}".into()))),
                        }
                    }
                    _ => {
                        return Ok(Some(Err(
                            "scope_calibration_start: ZERO HARD, ZERO SOFT, INT or a gain".into(),
                        )));
                    }
                };
                if self.cal_on {
                    return Ok(Some(Err("a calibration run is on".into())));
                }
                // `startOnMeter` (`:1035-1037`): frames stop, then the baseline.
                self.cal_on = true;
                let a = ask(link, "SYST:CAL:STAT?", true)?;
                self.keep_cal("base", a.trim());
                self.keep_cal("SYST:CAL:STAT?", a.trim());
                self.cal_cmd = Some((now + CAL_DELAY, cmd));
                Ok(())
            }
            "scope_calibration_action" => match value.as_str() {
                Some("PROC") => super::set(link, "SYST:CAL:GAIN:PROC")?,
                Some("SAVE") => super::set(link, "SYST:CAL:GAIN:SAVE")?,
                // `sendAbort` (`:1069`); a start not yet sent is dropped (`stopRun`, `:1074-1076`).
                Some("ABOR") if self.cal_cmd.take().is_some() => Ok(()),
                Some("ABOR") => super::set(link, "SYST:CAL:ABOR")?,
                Some("END") => {
                    self.cal_on = false;
                    self.cal_cmd = None;
                    self.resume();
                    Ok(())
                }
                _ => Err("scope_calibration_action: PROC, SAVE, ABOR or END".into()),
            },
            "scope_calibration_take" if value == &serde_json::Value::Bool(true) => {
                self.take_due = true;
                Ok(())
            }
            "scope_interleave" => match value.as_str() {
                Some(v @ ("ON" | "OFF" | "AUTO")) => {
                    self.intl = Some((now + CAL_DELAY, v.to_owned()));
                    self.intl_resume = Some(now + INTL_RESUME);
                    Ok(())
                }
                _ => Err("scope_interleave: ON, OFF or AUTO".into()),
            },
            "scope_interleave_watch" => match value.as_bool() {
                Some(on) => {
                    self.intl_watch = on;
                    self.intl_at = now;
                    Ok(())
                }
                None => Err("scope_interleave_watch: true or false".into()),
            },
            "scope_output" => match value.as_bool() {
                Some(on) => super::set(link, if on { "OUTP ON" } else { "OUTP OFF" })?,
                None => Err("scope_output: true or false".into()),
            },
            _ => return Ok(None),
        }))
    }

    /// Step 9: the screenshot, the Bode setup, and `tick` (`analysispanel.cpp:476-486`).
    fn analysis_tick(
        &mut self,
        link: &mut (impl Read + Write + ?Sized),
        now: Instant,
    ) -> Result<(), String> {
        if std::mem::take(&mut self.shot_due) {
            // `DISP:DATA?` as zoyi_gui's request: raw, quiet (`framepump.cpp:451-458`).
            if let Some(b) = read_block(link, "DISP:DATA?", QUERY_TIMEOUT)? {
                hand_out(tagged("SHOT", &b).into());
            }
        }
        if std::mem::take(&mut self.setup_due) {
            self.load_setup(link)?;
        }
        if self.view == Analysis::Off || now < self.an_at {
            return Ok(());
        }
        self.an_at = now + AN_TICK;
        self.an_tick += 1;
        match self.view {
            Analysis::Fft if self.spec => {
                if let Some(b) = read_block(link, "WAV:SPEC?", QUERY_TIMEOUT)? {
                    hand_out(tagged("SPEC", &b).into());
                }
            }
            Analysis::Bode if self.bode && self.an_tick.is_multiple_of(2) => {
                // "STATE,points,measured,sweep" (`:562-594`).
                let a = ask(link, "BODE:STAT?", true)?;
                self.keep_an("BODE:STAT?", &a);
                let f: Vec<&str> = a.split(',').collect();
                if f.len() >= 4 {
                    let key = format!("{},{}", f[3], f[2]);
                    if f[3] != "0"
                        && key != self.bode_have
                        && let Some(b) = read_block(link, "BODE:DATA?", QUERY_TIMEOUT)?
                    {
                        self.bode_have = key;
                        hand_out(tagged("BODE", &b).into());
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// `loadSetup` and `setupReply`'s next pages (`:502-560`): each row's options, page by page
    /// (`"total,count,\"name\",..."`), then its value (`"index,\"name\""`).
    fn load_setup(&mut self, link: &mut (impl Read + Write + ?Sized)) -> Result<(), String> {
        if !self.bode_ctl {
            return Ok(());
        }
        for row in BODE_ROWS {
            let first = ask(link, &format!("BODE:CONT:OPT? {row}"), true)?;
            let mut all = first.trim().to_owned();
            let total: usize = all
                .split(',')
                .next()
                .and_then(|t| t.parse().ok())
                .unwrap_or(0);
            let mut have = all.matches('"').count() / 2;
            let mut last = all.clone();
            while have < total && last.matches('"').count() >= 2 && all != "NAN" {
                let page = ask(link, &format!("BODE:CONT:OPT? {row},{have}"), true)?;
                let page = page.trim().to_owned();
                // Each page's own quoted names follow the total and count (`:533-537`).
                let names: Vec<&str> = page.splitn(3, ',').collect();
                if names.len() == 3 {
                    all.push(',');
                    all.push_str(names[2]);
                }
                have += page.matches('"').count() / 2;
                last = page;
            }
            self.keep_an(&format!("BODE:CONT:OPT? {row}"), &all);
            let v = ask(link, &format!("BODE:CONT? {row}"), true)?;
            self.keep_an(&format!("BODE:CONT? {row}"), v.trim());
        }
        Ok(())
    }

    fn keep_an(&mut self, query: &str, answer: &str) {
        if self.analysis.get(query).map(String::as_str) != Some(answer) {
            self.analysis.insert(query.to_owned(), answer.to_owned());
            self.changed = true;
        }
    }

    fn disp(&mut self, link: &mut (impl Read + Write + ?Sized), quiet: bool) -> Result<(), String> {
        self.cycle_at = None;
        for (ch, on) in self.on.iter_mut().enumerate() {
            let a = ask(link, &format!("CHAN{}:DISP?", ch + 1), quiet)?;
            let v = a.starts_with('1') || a == "ON" || a == "on";
            // A channel turned on/off: refresh the strip (`:1906-1913`).
            if *on != v && self.running {
                self.ov_due = true;
            }
            *on = v;
        }
        self.setup(link)
    }

    fn setup(&mut self, link: &mut (impl Read + Write + ?Sized)) -> Result<(), String> {
        let Some(first) = (0..2).find(|&c| self.on[c]).map(|c| c + 1) else {
            self.setup_at = Some(Instant::now() + SETUP_RETRY);
            return Ok(());
        };
        let mut mask = 0;
        let a = ask(link, "TIM:SCAL?", true)?;
        self.keep("TIM:SCAL?", &a);
        let v: f64 = a.parse().unwrap_or(0.0);
        if v > 0.0 {
            self.scal = v;
            mask |= 1;
        }
        let a = ask(link, "TRIG:POS?", true)?;
        self.keep("TRIG:POS?", &a);
        let v: f64 = a.parse().unwrap_or(-1.0);
        if (0.0..=100.0).contains(&v) {
            self.pos = v;
            mask |= 2;
        }
        let a = ask(link, "TRIG:STAT?", true)?;
        self.status(link, &a)?;
        write(link, &format!("WAV:SOUR CHAN{first}"))?;
        self.sour = first;
        write(link, "WAV:MODE RAW")?;
        write(link, "WAV:FORM BYTE")?;
        if self.peak {
            write(link, "WAV:POIN:MODE PEAK")?;
        }
        write(link, "WAV:POIN 0")?;
        let pre = ask(link, "WAV:PRE?", true)?;
        let f: Vec<&str> = pre.split(',').collect();
        if f.len() >= 10 {
            let count: i64 = f[2].trim().parse().unwrap_or(0);
            let xinc: f64 = f[4].trim().parse().unwrap_or(0.0);
            if count > 0 && xinc > 0.0 {
                self.rec_n = count;
                self.base = xinc;
                mask |= 4;
            }
        }
        if mask & 7 == 7 {
            self.window();
            self.send_window(link)
        } else {
            self.setup_at = Some(Instant::now() + SETUP_RETRY);
            Ok(())
        }
    }

    /// `computeScreenWindow` (`:356-383`), with the running pan of step 7c (`:367-369`).
    fn window(&mut self) {
        let pos = (self.pos / 100.0).clamp(0.0, 1.0);
        let rec = self.rec_n.max(1);
        let screen = if self.base > 0.0 && self.scal > 0.0 {
            10.0 * self.scal / self.base
        } else {
            rec as f64
        };
        let n = screen.min(rec as f64).max(1.0).round() as i64;
        let mut start = 1 + (pos * (rec - n) as f64).round() as i64;
        if self.view_shift != 0.0 && self.base > 0.0 {
            start = (start + (self.view_shift / self.base).round() as i64)
                .clamp(1, (rec - n + 1).max(1));
        }
        let mut margin = n / 2;
        if n + 2 * margin > POINTS {
            margin = ((POINTS - n) / 2).max(16);
        }
        let first = (start - margin).min(rec).max(1);
        let last = (start + n - 1 + margin).min(rec).max(first);
        self.win_start = first;
        self.win_count = last - first + 1;
    }

    /// `sendWindow` with no record check; its `WAV:STAR?` answer kicks the cycle.
    fn send_window(&mut self, link: &mut (impl Read + Write + ?Sized)) -> Result<(), String> {
        write(link, &format!("WAV:STAR {}", self.win_start))?;
        write(
            link,
            &format!("WAV:STOP {}", self.win_start + self.win_count - 1),
        )?;
        self.win_poin = if self.win_count > POINTS { POINTS } else { 0 };
        write(link, &format!("WAV:POIN {}", self.win_poin))?;
        ask(link, "WAV:STAR?", true)?;
        if self.idle {
            return Ok(());
        }
        let now = Instant::now();
        self.cycle_at = Some(now);
        self.refresh_at = Some(now + REFRESH);
        Ok(())
    }

    /// `onStatus`, not as a barrier (the page's Run/Stop, step 7).
    fn status(
        &mut self,
        link: &mut (impl Read + Write + ?Sized),
        answer: &str,
    ) -> Result<(), String> {
        self.keep("TRIG:STAT?", answer);
        let run = !answer.trim().starts_with("STOP");
        if run != self.running {
            self.running = run;
            if run {
                self.deep_due = false;
                // RUN starts on the device screen (`:1607-1617`, `resumeFromIdle`, `:1637`).
                if self.idle || self.view_shift != 0.0 {
                    self.idle = false;
                    self.view_shift = 0.0;
                    self.window();
                    return self.send_window(link);
                }
            } else {
                self.deep_due = true;
            }
        }
        Ok(())
    }

    /// `refreshHoriz`, its answers as `RScal`, `RPos`, `RStat` (`:584-606`).
    fn refresh(&mut self, link: &mut (impl Read + Write + ?Sized)) -> Result<(), String> {
        let a = ask(link, "TIM:SCAL?", true)?;
        self.keep("TIM:SCAL?", &a);
        let v: f64 = a.parse().unwrap_or(0.0);
        if v > 0.0 {
            if self.scal > 0.0 && (v - self.scal).abs() > 1e-9 * v {
                self.rec_poll = true;
            }
            self.scal = v;
            self.refresh_mask |= 1;
        }
        let a = ask(link, "TRIG:POS?", true)?;
        self.keep("TRIG:POS?", &a);
        let v: f64 = a.parse().unwrap_or(-1.0);
        if (0.0..=100.0).contains(&v) {
            if (v - self.pos).abs() >= 0.05 {
                self.ov_pos = Some(Instant::now() + OV_POS); // moved on the meter (`:597-598`)
            }
            self.pos = v;
            self.refresh_mask |= 2;
        }
        let a = ask(link, "TRIG:STAT?", true)?;
        self.status(link, &a)
    }

    /// `rolling` (`:1008-1017`): ACQ:ROLL on (unknown counts as on), >= 200 ms/div, sweep AUTO.
    fn roll_now(&self) -> bool {
        let up = |q: &str| self.state.get(q).map(|a| a.trim().to_ascii_uppercase());
        let roll_on = !up("ACQ:ROLL?").is_some_and(|a| a.starts_with('0') || a.starts_with("OFF"));
        self.running
            && !self.idle
            && roll_on
            && self.scal >= 0.2 * (1.0 - 1e-6)
            && up("TRIG:SWE?").is_some_and(|a| a.starts_with("AUTO"))
    }

    fn cycle(&mut self, link: &mut (impl Read + Write + ?Sized)) -> Result<(), String> {
        if !self.frame {
            return Ok(());
        }
        // `kickCycle` (`:385-404`): roll on or off is decided here.
        let roll = self.roll_now();
        if roll != self.rolling {
            self.rolling = roll;
            if !roll && self.running {
                // Back to triggered frames: the record fresh, then the window (`SBase`, `:400-407`).
                self.ov_due = true;
                write(link, "WAV:POIN 0")?;
                let pre = ask(link, "WAV:PRE?", true)?;
                self.record(&pre);
                self.window();
                return self.send_window(link);
            }
        }
        if self.rolling {
            return self.roll_cycle(link);
        }
        let started = Instant::now();
        write(link, "WAV:SNAP")?;
        let Some(block) = read_block(link, "WAV:FRAM?", self.slow_wait())? else {
            self.nan_skips += 1;
            if started.elapsed() < FAST_NAN
                && (self.nan_skips == 1 || self.nan_skips.is_multiple_of(10))
            {
                return self.disp(link, true);
            }
            self.cycle_at = Some(Instant::now() + RETRY);
            return Ok(());
        };
        let waited = self.nan_skips > 0;
        self.nan_skips = 0;
        let (seq, heads) = frame_lines(&block);
        if seq != self.seq {
            // A new capture after a wait: refresh the strip (`:1199-1205`).
            if self.running && (waited || self.new_seq_at.is_some_and(|t| t.elapsed() >= NEW_SEQ)) {
                self.ov_due = true;
            }
            self.new_seq_at = Some(Instant::now());
        }
        self.seq = seq;
        self.heads = heads;
        self.thinned = thinned(&block);
        hand_out(block.into());
        self.frame_done(link, started)
    }

    /// Step 7d, one roll cycle: `WAV:SNAP`, `WAV:SEQ?` (`:428-431`), `WAV:POIN 0`, `WAV:PRE?`
    /// (`:838-842`), then the newest screen and `kRollMarginS` of it (`readRoll`, `:1019-1050`). The block
    /// to the viewers tagged `ROLL` (ours, step 7d).
    fn roll_cycle(&mut self, link: &mut (impl Read + Write + ?Sized)) -> Result<(), String> {
        let started = Instant::now();
        write(link, "WAV:SNAP")?;
        let seq = ask(link, "WAV:SEQ?", true)?;
        if seq.trim().parse::<i64>().is_err() {
            self.cycle_at = Some(Instant::now() + RETRY); // NAN: no frame yet (`:817-824`)
            return Ok(());
        }
        self.sour = 0;
        write(link, "WAV:POIN 0")?;
        self.win_poin = 0;
        let pre = ask(link, "WAV:PRE?", true)?;
        let f: Vec<&str> = pre.split(',').collect();
        let count: i64 = f.get(2).and_then(|v| v.trim().parse().ok()).unwrap_or(0);
        let xinc: f64 = f.get(4).and_then(|v| v.trim().parse().ok()).unwrap_or(0.0);
        if f.len() < 10 || count < 2 || xinc <= 0.0 {
            self.cycle_at = Some(Instant::now() + RETRY); // nothing rolled yet (`:1027-1030`)
            return Ok(());
        }
        self.base = xinc;
        self.rec_n = count;
        let screen = (((10.0 * self.scal + ROLL_MARGIN) / xinc).round() as i64).max(1);
        let n = count.min(screen);
        self.win_start = count - n + 1;
        self.win_count = n;
        self.win_poin = if n > POINTS { POINTS } else { 0 };
        write(link, &format!("WAV:STAR {}", self.win_start))?;
        write(link, &format!("WAV:STOP {count}"))?;
        write(link, &format!("WAV:POIN {}", self.win_poin))?;
        let Some(block) = read_block(link, "WAV:FRAM?", QUERY_TIMEOUT)? else {
            self.cycle_at = Some(Instant::now() + RETRY);
            return Ok(());
        };
        hand_out(tagged("ROLL", &block).into());
        // `frameDone` while rolling (`:1344-1350`, `:1433`): no record re-read, no strip; then the
        // status and the polls as any frame.
        self.rec_poll = false;
        self.ov_due = false;
        let now = Instant::now();
        if now >= self.stat_at {
            self.stat_at = now + STAT;
            let a = ask(link, "TRIG:STAT?", true)?;
            self.status(link, &a)?;
            if self.idle || self.cycle_at.is_some() {
                return Ok(());
            }
        }
        self.poll_tick(link)?;
        self.cycle_at = Some(started + ROLL_CYCLE.max(MIN_CYCLE));
        Ok(())
    }

    /// `taskTimeoutMs` for `WAV:FRAM?` and `WAV:ENV?` (`scpiclient.cpp:301-306`); none while rolling
    /// (`updateRecordWait`, `:117-126`).
    fn slow_wait(&self) -> Duration {
        QUERY_TIMEOUT
            + if self.running && !self.rolling && self.scal > 0.0 {
                record_wait(self.scal) + Duration::from_millis(2000)
            } else {
                Duration::ZERO
            }
    }

    fn frame_done(
        &mut self,
        link: &mut (impl Read + Write + ?Sized),
        started: Instant,
    ) -> Result<(), String> {
        if self.refresh_mask == 3 {
            self.refresh_mask = 0;
            if self.running {
                let old = (self.win_start, self.win_count);
                self.window();
                if (self.win_start, self.win_count) != old {
                    return self.send_window(link);
                }
            }
        }
        if !self.running && self.deep_due {
            return self.deep(link);
        }
        if self.running && std::mem::take(&mut self.ov_due) {
            // The frame already holds the record: it is the strip (`:1376-1386`).
            let edge = self.rec_n / 100;
            let covers = self.rec_n > 0
                && self.win_start <= 1 + edge
                && self.win_start + self.win_count > self.rec_n - edge;
            if !covers && self.rec_n > 0 && self.base > 0.0 {
                return self.overview(link);
            }
        }
        if self.rec_poll {
            self.rec_poll = false;
            write(link, "WAV:POIN 0")?;
            let pre = ask(link, "WAV:PRE?", true)?;
            if self.win_poin > 0 {
                write(link, &format!("WAV:POIN {}", self.win_poin))?;
            }
            if self.record(&pre) {
                return self.send_window(link);
            }
        }
        let now = Instant::now();
        if now >= self.stat_at {
            self.stat_at = now + STAT;
            let a = ask(link, "TRIG:STAT?", true)?;
            self.status(link, &a)?;
            if self.idle || self.cycle_at.is_some() {
                return Ok(());
            }
        }
        // `WAV:MEAS?` per shown channel whose frame was thinned (`:1408-1426`).
        if self.meas && now >= self.meas_at {
            let mut any = false;
            for c in 1..=2 {
                if !self.on[c - 1] || !self.thinned[c - 1] {
                    continue;
                }
                if !any {
                    self.meas_at = now + MEAS_GAP;
                    any = true;
                }
                if self.sour != c {
                    write(link, &format!("WAV:SOUR CHAN{c}"))?;
                    self.sour = c;
                }
                let a = ask(link, "WAV:MEAS?", true)?;
                let key = format!("CHAN{c}");
                if a.trim() != "NAN" && self.measurements.get(&key) != Some(&a) {
                    self.measurements.insert(key, a);
                    self.changed = true;
                }
            }
        }
        self.poll_tick(link)?;
        self.cycle_at = Some(started + MIN_CYCLE);
        Ok(())
    }

    /// `pollTick` (`:2114-2124`): one state query per frame gap.
    fn poll_tick(&mut self, link: &mut (impl Read + Write + ?Sized)) -> Result<(), String> {
        let now = Instant::now();
        if now < self.poll_at {
            return Ok(());
        }
        self.poll_at = now + POLL_GAP;
        for _ in 0..POLLS.len() {
            if self.served(POLLS[self.poll_idx]) {
                break;
            }
            self.poll_idx = (self.poll_idx + 1) % POLLS.len();
        }
        let q = POLLS[self.poll_idx];
        self.poll_idx = (self.poll_idx + 1) % POLLS.len();
        self.poll(link, q)
    }

    /// `pollServed` (`:2126-2134`).
    fn served(&self, q: &str) -> bool {
        match q {
            "TRIG:MODE?" => !self.no_trig_mode,
            "DISP:SWAP?" => self.swap || self.cont,
            "DISP:CONT? REDUCTION" => self.cont,
            _ => true,
        }
    }

    /// `submitPoll` (`:1840-1863`): the answer kept under its query.
    fn poll(&mut self, link: &mut (impl Read + Write + ?Sized), q: &str) -> Result<(), String> {
        let sent = if q == "DISP:SWAP?" && !self.swap {
            "SYST:SET? \"display.swap_channels\""
        } else {
            q
        };
        let a = ask(link, sent, true)?;
        if a.starts_with("NAN") && q == "TRIG:MODE?" {
            self.no_trig_mode = true;
        }
        self.keep(q, &a);
        Ok(())
    }

    /// A step 7 set from the page, as zoyi_gui sends it, then its read-back. `Ok(Err)` is the meter's
    /// refusal or a value zoyi_gui would not send; `Err` the link lost.
    pub(super) fn set(
        &mut self,
        link: &mut (impl Read + Write + ?Sized),
        key: &str,
        value: &serde_json::Value,
    ) -> Result<Result<(), String>, String> {
        match key {
            "scope_analysis_view" => {
                self.view = match value.as_str() {
                    Some("FFT") => Analysis::Fft,
                    Some("BODE") => Analysis::Bode,
                    Some("OFF") => Analysis::Off,
                    _ => return Ok(Err("scope_analysis_view: FFT, BODE or OFF".into())),
                };
                self.an_at = Instant::now();
                self.setup_due = self.view == Analysis::Bode;
                return Ok(Ok(()));
            }
            // Step 7c: the window only, no `TIM:OFFS`/`TRIG:POS`; ignored unless running (`:1540-1550`).
            "scope_shift" => {
                let Some(v) = value.as_f64().filter(|v| v.is_finite()) else {
                    return Ok(Err("scope_shift: seconds, a number".into()));
                };
                if self.running && !self.idle && !self.rolling {
                    self.view_shift = v;
                    self.window();
                    self.send_window(link)?;
                    self.ov_pos = Some(Instant::now() + OV_POS); // the strip once the pan ends (`:1549`)
                }
                return Ok(Ok(()));
            }
            "scope_screenshot" if value == &serde_json::Value::Bool(true) => {
                self.shot_due = true;
                return Ok(Ok(()));
            }
            _ => {}
        }
        if let Some(done) = self.cal_set(link, key, value)? {
            return Ok(done);
        }
        // Step 7d: a timebase step while rolling, or into roll: the scale and its read-back only, then
        // the next cycle decides (`stepTimeScale`, `:1513-1526`; `SRollScal`, `:798-811`).
        if key == "scope_timebase"
            && let Some(v) = value.as_f64()
            && (self.rolling
                || (self.running && !self.idle && v >= 0.2 * (1.0 - 1e-6) && {
                    let old = self.scal;
                    self.scal = v;
                    let r = self.roll_now();
                    self.scal = old;
                    r
                }))
        {
            let commands = match scope_commands(key, value, &self.on) {
                Ok(c) => c,
                Err(e) => return Ok(Err(e)),
            };
            let mut result = Ok(());
            for (command, _) in commands {
                result = result.and(super::set(link, &command)?);
            }
            let a = ask(link, "TIM:SCAL?", true)?;
            self.keep("TIM:SCAL?", &a);
            if let Ok(v) = a.trim().parse::<f64>()
                && v > 0.0
            {
                self.scal = v;
            }
            self.cycle_at = Some(Instant::now());
            return Ok(result);
        }
        let commands = match scope_commands(key, value, &self.on) {
            Ok(c) => c,
            Err(e) => return Ok(Err(e)),
        };
        let mut result = Ok(());
        for (command, back) in commands {
            let refused = super::set(link, &command)?;
            result = result.and(refused);
            for q in back {
                let a = ask(link, q, true)?;
                self.keep(q, &a);
                if q == "TRIG:STAT?" {
                    self.status(link, &a)?;
                }
            }
        }
        // `setChannelValue`, `setTriggerValue`: the strip 400 ms after the last (`:2195`, `:2359`).
        if matches!(key, "scope_channel" | "scope_trigger") && self.running && !self.idle {
            self.ov_pos = Some(Instant::now() + OV_POS);
        }
        // `SSet` (`:500-517`): the set released the frame lease: start the cycle over; a new
        // timebase or position: the window again (`stepTimeScale`, `setTimeOffset`).
        match key {
            "scope_timebase" | "scope_position" | "scope_center" => {
                let a = ask(link, "TIM:SCAL?", true)?;
                self.keep("TIM:SCAL?", &a);
                self.scal = a.parse().unwrap_or(self.scal);
                let a = ask(link, "TRIG:POS?", true)?;
                self.keep("TRIG:POS?", &a);
                self.pos = a.parse().unwrap_or(self.pos);
                self.rec_poll = true;
                if key == "scope_center" {
                    self.view_shift = 0.0; // `center`, `:1815`
                }
                if self.running && !self.idle {
                    // A wheel step's window settles on the read-back above (`m_ovAfterSettle`,
                    // `:1536-1537`, `:1368-1372`); a position or centre: 400 ms after the last.
                    if key == "scope_timebase" {
                        self.ov_due = true;
                    } else {
                        self.ov_pos = Some(Instant::now() + OV_POS);
                    }
                    self.window();
                    self.send_window(link)?;
                }
            }
            "scope_channel" if value["setting"] == "DISP" => self.disp(link, true)?,
            "scope_depth" => {}
            "scope_bode_setup" => self.setup_due = true,
            "scope_bode_action" => self.setup_due = value != "EXIT",
            // `SSet` while idle: the held record again, with the new vertical state (`:503-507`).
            "scope_channel" | "scope_trigger" if self.idle => {
                self.idle = false;
                self.deep_due = true;
                self.deep(link)?;
            }
            _ if !self.idle => self.cycle_at = Some(Instant::now()),
            _ => {}
        }
        Ok(result)
    }

    /// The stopped deep fetch (part 16 step 8): `startRecordFetch(true)` (`:1699-1706`), its `KSeq`
    /// chain (`:607-647`), then `finishRecord` (`:1771-1781`). The block to the viewers: `#9` and
    /// the length, `REC,<seq>,<channels>\n`, `CHANn,<PRE?>\n` per channel, then each channel's
    /// `WAV:DATA?` points (ours, step 8).
    fn deep(&mut self, link: &mut (impl Read + Write + ?Sized)) -> Result<(), String> {
        self.sour = 0; // the chain moves `WAV:SOUR`: the next cycle sets it again (`:1649`)
        write(link, "WAV:SNAP")?;
        let seq = ask(link, "WAV:SEQ?", true)?;
        if seq.trim().parse::<i64>().is_err() {
            // No finished frame to lease: the fetch stays due, after the next cycle (`:612-617`).
            self.cycle_at = Some(Instant::now());
            return Ok(());
        }
        let wait = QUERY_TIMEOUT;
        let mut heads = String::new();
        let mut points: Vec<u8> = Vec::new();
        let mut channels = 0;
        for c in 1..=2 {
            if !self.on[c - 1] {
                continue;
            }
            write(link, &format!("WAV:SOUR CHAN{c}"))?;
            write(link, "WAV:STAR 1")?;
            write(link, &format!("WAV:STOP {}", self.rec_n))?;
            write(link, "WAV:POIN 0")?;
            let pre = ask(link, "WAV:PRE?", true)?;
            let Some(block) = read_block(link, "WAV:DATA?", wait)? else {
                continue;
            };
            // The points: past `#`, the digits and the length, without the closing LF.
            let digits = (block[1] - b'0') as usize;
            heads += &format!("CHAN{c},{}\n", pre.trim());
            points.extend_from_slice(&block[2 + digits..block.len() - 1]);
            channels += 1;
        }
        self.deep_due = false;
        if channels == 0 {
            // `! stopped: whole-record fetch returned no data`: the stopped path goes on (`:1767-1770`).
            self.cycle_at = Some(Instant::now());
            return Ok(());
        }
        let body = format!("REC,{},{channels}\n{heads}", seq.trim());
        let mut out = format!("#9{:09}", body.len() + points.len()).into_bytes();
        out.extend_from_slice(body.as_bytes());
        out.extend_from_slice(&points);
        out.push(b'\n');
        hand_out(out.into());
        self.idle = true;
        self.idle_poll_at = Instant::now() + IDLE_POLL;
        Ok(())
    }

    /// The running overview (part 16 step 7b): `startRecordFetch(false)` (`:1651-1697`), then
    /// `handleEnvBlock` (`:1235-1266`) or `finishRecord` (`:1787`). Without `ENV`, the record from the
    /// frame already leased: no `WAV:SNAP`, no `WAV:PRE?` (`:1658-1662`). To the viewers: `ENV` as
    /// step 9's tagged block, or `OV,<seq>,<channels>\n`, the frame's `CHANn,…` line per channel, then
    /// each channel's `WAV:DATA?` points (ours).
    fn overview(&mut self, link: &mut (impl Read + Write + ?Sized)) -> Result<(), String> {
        self.sour = 0; // the chain moves `WAV:SOUR`: the next cycle sets it again (`:1649`)
        if self.env {
            let Some(b) = read_block(link, "WAV:ENV? 400", self.slow_wait())?.filter(|b| env_ok(b))
            else {
                // Empty or a bad header: due again, and the cycle goes on (`:1239-1254`).
                self.ov_due = true;
                self.cycle_at = Some(Instant::now());
                return Ok(());
            };
            hand_out(tagged("ENV", &b).into());
            return self.send_window(link);
        }
        let mut heads = String::new();
        let mut points: Vec<u8> = Vec::new();
        let (mut asked, mut channels) = (0, 0);
        for c in 1..=2 {
            let Some(head) = self.heads[c - 1].clone().filter(|_| self.on[c - 1]) else {
                continue;
            };
            write(link, &format!("WAV:SOUR CHAN{c}"))?;
            write(link, "WAV:STAR 1")?;
            write(link, &format!("WAV:STOP {}", self.rec_n))?;
            write(link, "WAV:POIN 0")?;
            asked += 1;
            let Some(block) = read_block(link, "WAV:DATA?", QUERY_TIMEOUT)? else {
                continue;
            };
            let digits = (block[1] - b'0') as usize;
            let data = &block[2 + digits..block.len() - 1];
            // As `rf` (`:1666-1676`): the frame's line (laid out as `PRE?` after `CHANn`), type 0,
            // count the points read, `xinc` the record's, `xorig` the record's start (`m_recT0`,
            // `:904`, `:913`; `recordStart` is the page's, as for `REC`).
            let mut f: Vec<String> = head.split(',').map(str::to_owned).collect();
            if f.len() >= 11 {
                // `POIN 0`: the frame's `xorig` is the record's start already (`:903-904`).
                let x: f64 = f[6].parse().unwrap_or(0.0);
                let t0 = if self.win_poin == 0 {
                    x
                } else {
                    x - (self.win_start - 1) as f64 * self.base
                };
                (f[2], f[3], f[5], f[6]) = (
                    "0".into(),
                    data.len().to_string(),
                    self.base.to_string(),
                    t0.to_string(),
                );
            }
            heads += &format!("{}\n", f.join(","));
            points.extend_from_slice(data);
            channels += 1;
        }
        if asked == 0 {
            self.cycle_at = Some(Instant::now()); // `m_recPending == 0`: `kickCycle()` (`:1689-1693`)
            return Ok(());
        }
        if channels > 0 {
            let body = format!("OV,{},{channels}\n{heads}", self.seq);
            let mut out = format!("#9{:09}", body.len() + points.len()).into_bytes();
            out.extend_from_slice(body.as_bytes());
            out.extend_from_slice(&points);
            out.push(b'\n');
            hand_out(out.into());
        }
        self.send_window(link)
    }

    /// `RRec` (`:709-741`): true when the window has to be sent again.
    fn record(&mut self, pre: &str) -> bool {
        let f: Vec<&str> = pre.split(',').collect();
        if f.len() < 10 {
            return false;
        }
        let count: i64 = f[2].trim().parse().unwrap_or(0);
        let xinc: f64 = f[4].trim().parse().unwrap_or(0.0);
        let same_rate = (xinc - self.base).abs() <= 1e-6 * xinc;
        if same_rate && self.scal >= 0.2 * (1.0 - 1e-6) {
            if count > 0 {
                self.rec_n = count;
            }
            false
        } else if count > 0 && xinc > 0.0 && (count != self.rec_n || !same_rate) {
            self.rec_n = count;
            self.base = xinc;
            if self.running {
                self.ov_due = true; // the strip shows the old record: refetch (`:733`)
                self.window();
                return true;
            }
            false
        } else {
            false
        }
    }
}

/// A `WAV:FRAM?` block's `seq` and each channel's header line (`parseBlock`, `:1069-1118`).
fn frame_lines(block: &[u8]) -> (String, [Option<String>; 2]) {
    let mut heads = [None, None];
    let digits = block.get(1).map_or(0, |d| d.wrapping_sub(b'0') as usize);
    let Some(body) = block.get(2 + digits..) else {
        return (String::new(), heads);
    };
    let mut lines = body.split(|&b| b == b'\n');
    let first = String::from_utf8_lossy(lines.next().unwrap_or_default());
    let seq = first
        .split(',')
        .next()
        .unwrap_or_default()
        .trim()
        .to_owned();
    for line in lines.take(2) {
        let text = String::from_utf8_lossy(line).trim().to_owned();
        match text.split(',').next().and_then(|f| f.strip_prefix("CHAN")) {
            Some("1") => heads[0] = Some(text),
            Some("2") => heads[1] = Some(text),
            _ => break,
        }
    }
    (seq, heads)
}

/// `parseBlock`'s header test: `seq,nch` with `nch` 1 or 2 (`:1077-1085`), on a non-empty block.
fn env_ok(block: &[u8]) -> bool {
    let digits = block.get(1).map_or(0, |d| d.wrapping_sub(b'0') as usize);
    let body = block
        .get(2 + digits..block.len().saturating_sub(1))
        .unwrap_or_default();
    let head = body.split(|&b| b == b'\n').next().unwrap_or_default();
    let f: Vec<&str> = std::str::from_utf8(head)
        .unwrap_or("")
        .trim()
        .split(',')
        .collect();
    f.len() >= 2 && f[0].parse::<i64>().is_ok() && matches!(f[1].parse::<i64>(), Ok(1 | 2))
}

/// Whether each channel's frame in a `WAV:FRAM?` block was thinned: its `xinc` above the record's
/// (the preamble's `points` below the record is the same thing; zoyi_gui's `stride > 1`, `:1411`). The
/// header is `seq,nch` then `CHANn,0,type,points,1,xinc,…` per channel (`handleFrameBlock`).
/// A binary answer for the hub (step 9): `#9`, the length, `<tag>\n`, the meter's whole block.
fn tagged(tag: &str, block: &[u8]) -> Vec<u8> {
    let mut out = format!("#9{:09}{tag}\n", tag.len() + 1 + block.len()).into_bytes();
    out.extend_from_slice(block);
    out.push(b'\n');
    out
}

fn thinned(block: &[u8]) -> [bool; 2] {
    let mut out = [false; 2];
    let digits = block.get(1).map_or(0, |d| d.wrapping_sub(b'0') as usize);
    let Some(body) = block.get(2 + digits..) else {
        return out;
    };
    for line in body.split(|&b| b == b'\n').skip(1).take(2) {
        let text = String::from_utf8_lossy(line);
        let f: Vec<&str> = text.split(',').collect();
        if f.len() < 11 {
            break;
        }
        let Some(c) = f[0]
            .strip_prefix("CHAN")
            .and_then(|n| n.parse::<usize>().ok())
        else {
            break;
        };
        // POIN n: sent fewer points than the window holds (`type` 1 is a peak pair per point).
        let thin = f[2] == "1" || f[3].parse::<u64>().unwrap_or(0) >= POINTS as u64;
        if (1..=2).contains(&c) {
            out[c - 1] = thin;
        }
    }
    out
}

/// Qt's `arg(v, 0, 'e', 2)`: two decimals, the exponent signed with at least two digits (`1.00e-03`).
fn qt_e2(v: f64) -> String {
    let s = format!("{v:.2e}");
    let (m, e) = s.split_once('e').unwrap();
    let e: i32 = e.parse().unwrap();
    format!("{m}e{}{:02}", if e < 0 { '-' } else { '+' }, e.abs())
}

/// A step 7 kwarg as zoyi_gui's command(s), each with the queries read back after it.
fn scope_commands(
    key: &str,
    value: &serde_json::Value,
    on: &[bool; 2],
) -> Result<Vec<(String, Vec<&'static str>)>, String> {
    let num = |v: &serde_json::Value| v.as_f64().filter(|n| n.is_finite());
    let g6 = |n: f64| {
        // Qt's `QString::number(v, 'g', 6)`: six significant digits, no trailing zeros.
        let s = format!("{:.*e}", 5, n);
        let (m, e) = s.split_once('e').unwrap();
        let e: i32 = e.parse().unwrap();
        if (-4..6).contains(&e) {
            let t = format!("{:.*}", (5 - e).max(0) as usize, n);
            if t.contains('.') {
                t.trim_end_matches('0').trim_end_matches('.').to_owned()
            } else {
                t
            }
        } else {
            let m = m.trim_end_matches('0').trim_end_matches('.');
            format!("{m}e{}{:02}", if e < 0 { '-' } else { '+' }, e.abs())
        }
    };
    Ok(match key {
        "scope_channel" => {
            let c = value["channel"]
                .as_u64()
                .filter(|c| (1..=2).contains(c))
                .ok_or("'channel' is 1 or 2")?;
            let setting = value["setting"].as_str().unwrap_or("");
            let v = &value["value"];
            let arg = match setting {
                "DISP" => {
                    if v.as_bool().ok_or("DISP is true or false")? {
                        "1".into()
                    } else {
                        "0".into()
                    }
                }
                "COUP" => match v.as_str() {
                    Some(w @ ("AC" | "DC")) => w.to_owned(),
                    _ => return Err("COUP is AC or DC".into()),
                },
                "SCAL" | "OFFS" | "PROB" => g6(num(v).ok_or(format!("{setting} is a number"))?),
                _ => return Err("'setting' is DISP, SCAL, OFFS, COUP or PROB".into()),
            };
            let mut back: Vec<&'static str> = Vec::new();
            let q = |f: &str| -> &'static str {
                POLLS
                    .iter()
                    .find(|p| **p == format!("CHAN{c}:{f}?"))
                    .copied()
                    .unwrap()
            };
            if setting == "SCAL" || setting == "PROB" {
                back.push(q("OFFS"));
                back.push("TRIG:EDGE:LEV?");
            }
            back.push(q(setting));
            vec![(format!("CHAN{c}:{setting} {arg}"), back)]
        }
        "scope_trigger" => {
            let setting = value["setting"].as_str().unwrap_or("");
            let v = &value["value"];
            let word = |allowed: &[&str]| {
                v.as_str()
                    .filter(|w| allowed.contains(w))
                    .map(str::to_owned)
                    .ok_or(format!("{setting} is one of {}", allowed.join(", ")))
            };
            let arg = match setting {
                "EDGE:SOUR" => {
                    let w = word(&["CHAN1", "CHAN2"])?;
                    // The meter refuses (-221) a source not shown; zoyi_gui does not send it.
                    if !on[if w == "CHAN1" { 0 } else { 1 }] {
                        return Err(format!("{w} is off"));
                    }
                    w
                }
                "EDGE:SLOP" => word(&["POS", "NEG"])?,
                "EDGE:LEV" => g6(num(v).ok_or("EDGE:LEV is a number")?),
                "SWE" => word(&["AUTO", "NORM", "SING"])?,
                "EDGE:NREJ" => {
                    if v.as_bool().ok_or("EDGE:NREJ is true or false")? {
                        "1".into()
                    } else {
                        "0".into()
                    }
                }
                "MODE" => word(&["EDGE", "PULS", "RUNT", "SLOP", "VID"])?,
                _ => {
                    return Err(
                        "'setting' is EDGE:SOUR, EDGE:SLOP, EDGE:LEV, SWE, EDGE:NREJ or MODE"
                            .into(),
                    );
                }
            };
            let q = POLLS
                .iter()
                .find(|p| **p == format!("TRIG:{setting}?"))
                .copied()
                .unwrap();
            let mut back = vec![q];
            if setting == "EDGE:SOUR" {
                back.push("TRIG:EDGE:LEV?");
            }
            vec![(format!("TRIG:{setting} {arg}"), back)]
        }
        "scope_timebase" => {
            let s = num(value)
                .filter(|s| (LADDER_MIN..=LADDER_MAX).contains(s))
                .ok_or("the timebase is 10 ns to 20 s per division")?;
            vec![(format!("TIM:SCAL {}", qt_e2(s)), vec![])]
        }
        "scope_position" => {
            let p = num(value)
                .filter(|p| (0.0..=100.0).contains(p))
                .ok_or("the position is 0 to 100 %")?;
            vec![(format!("TRIG:POS {}", g6(p)), vec![])]
        }
        "scope_run" => vec![(
            if value.as_bool().ok_or("true or false")? {
                "RUN"
            } else {
                "STOP"
            }
            .into(),
            vec!["TRIG:STAT?"],
        )],
        "scope_single" if value == &serde_json::Value::Bool(true) => {
            vec![("SING".into(), vec!["TRIG:STAT?"])]
        }
        "scope_force" if value == &serde_json::Value::Bool(true) => vec![("TFOR".into(), vec![])],
        "scope_auto" if value == &serde_json::Value::Bool(true) => vec![("AUT".into(), vec![])],
        "scope_center" if value == &serde_json::Value::Bool(true) => {
            vec![("TIM:OFFS 0".into(), vec![])]
        }
        // `BODE:CONT <row>,<index>` (`analysispanel.cpp:350`), sent as `wantSet`.
        "scope_bode_setup" => {
            let row = value["row"].as_str().filter(|r| BODE_ROWS.contains(r));
            match (row, value["index"].as_u64()) {
                (Some(r), Some(i)) => vec![(format!("BODE:CONT {r},{i}"), vec![])],
                _ => return Err("scope_bode_setup: {\"row\": START..DRIVE, \"index\": n}".into()),
            }
        }
        // `BODE:ACT <action>` (`:492`).
        "scope_bode_action" => match value.as_str() {
            Some(a @ ("OPEN" | "RUN" | "STOP" | "EXIT")) => vec![(format!("BODE:ACT {a}"), vec![])],
            _ => return Err("scope_bode_action: OPEN, RUN, STOP or EXIT".into()),
        },
        // `ACQ:MDEP <n>` (`decoderpanel.cpp:393-398`), the depths its box offers (`:290-291`).
        "scope_depth" => match value.as_i64() {
            Some(n @ (32768 | 65536 | 131072 | 262144 | 524288)) => {
                vec![(format!("ACQ:MDEP {n}"), vec!["ACQ:MDEP?"])]
            }
            _ => return Err("scope_depth: 32768, 65536, 131072, 262144 or 524288".into()),
        },
        _ => return Err(format!("'{key}' has no command")),
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::fake;
    use super::*;

    /// One test at a time on the shared `VIEWERS`.
    static VIEWERS_TEST: Mutex<()> = Mutex::new(());
    const CAP: &str = "MODEL=ZT703S,FW=VERSION,CHAN=2,REC=524288,GEN=DAC,DMM=25000,INTL=SEL,PAR=1,UPL=1,INST=1,DATA=WAVE;ENV;VIEW;MEAS;SPEC;BODE;DEC;CONT;MENU;LOOKS;BODECTL,CAL=ZERO;GAIN;INT";
    // `preamble`'s format (OpenOSC `waveform.cpp:276-277`): count 524288, 20 ns a sample.
    const PRE: &str = "0,1,524288,1,2e-8,-2.62144e-3,0,4e-3,0,128";

    #[test]
    fn start_setup_window_then_the_first_frame() {
        // The firmware's own answers (expected.json, ZT703S) for DISP, SCAL, POS, STAT and STAR.
        let block = "#9000000010x\n12345678\n";
        let env = "#147,1\n\n";
        let mut link = fake(&format!(
            "0\n1\n1\n1e-3\n2.5e+1\nAUTO\n{PRE}\n6057\n{block}{env}6057\n"
        ));
        let _one = VIEWERS_TEST.lock().unwrap();
        let mut s = Scope::new(CAP);
        s.start(&mut link).unwrap();
        let (tx, rx) = std::sync::mpsc::sync_channel(2);
        VIEWERS.lock().unwrap().push(tx);
        s.tick(&mut link).unwrap();
        // 10 ms a screen of 20 ns samples is 500000; the trigger at 25 %; 16 samples either side
        // since the window is over 4000 points; so 4000 points sent.
        assert_eq!(
            String::from_utf8(link.sent).unwrap(),
            "*CLS\nSYST:SET? \"display.swap_channels\"\nCHAN1:DISP?\nCHAN2:DISP?\nTIM:SCAL?\nTRIG:POS?\nTRIG:STAT?\nWAV:SOUR CHAN1\n\
             WAV:MODE RAW\nWAV:FORM BYTE\nWAV:POIN:MODE PEAK\nWAV:POIN 0\nWAV:PRE?\n\
             WAV:STAR 6057\nWAV:STOP 506088\nWAV:POIN 4000\nWAV:STAR?\nWAV:SNAP\nWAV:FRAM?\n\
             WAV:ENV? 400\nWAV:STAR 6057\nWAV:STOP 506088\nWAV:POIN 4000\nWAV:STAR?\n"
        );
        assert_eq!(&*rx.try_recv().unwrap(), block.as_bytes());
        // The one overview at connect: the window is not the record, so `WAV:ENV? 400` (`:170`, `:1651`).
        assert_eq!(
            &*rx.try_recv().unwrap(),
            tagged("ENV", env.as_bytes()).as_slice()
        );
        VIEWERS.lock().unwrap().clear();
        assert!(s.cycle_at.is_some());
    }

    #[test]
    fn stopped_the_whole_record_per_channel_then_idle() {
        // `WAV:SEQ?` 7, then CH1's PRE? and its 8-point DATA? block; CH2 off.
        let pre = "0,1,8,1,2e-8,0,0,4e-3,0,128";
        let mut link = fake(&format!("7\n{pre}\n#18ABCDEFGH\n"));
        let mut s = Scope::new(CAP);
        s.on = [true, false];
        s.rec_n = 8;
        s.deep_due = true;
        let _one = VIEWERS_TEST.lock().unwrap();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        VIEWERS.lock().unwrap().push(tx);
        s.deep(&mut link).unwrap();
        assert_eq!(
            String::from_utf8(link.sent).unwrap(),
            "WAV:SNAP\nWAV:SEQ?\nWAV:SOUR CHAN1\nWAV:STAR 1\nWAV:STOP 8\nWAV:POIN 0\nWAV:PRE?\nWAV:DATA?\n"
        );
        let body = format!("REC,7,1\nCHAN1,{pre}\nABCDEFGH");
        let want = format!("#9{:09}{body}\n", body.len());
        assert_eq!(&*rx.try_recv().unwrap(), want.as_bytes());
        VIEWERS.lock().unwrap().clear();
        assert!(s.idle && !s.deep_due);
    }

    #[test]
    fn no_sequence_number_keeps_the_fetch_due() {
        let mut link = fake("NAN\nSYST:ERR?\n");
        let mut s = Scope::new(CAP);
        s.on = [true, false];
        s.deep_due = true;
        let _ = s.deep(&mut link);
        assert!(s.deep_due && !s.idle);
    }

    #[test]
    fn no_channel_shown_waits_for_the_setup_retry() {
        // `CONT` without `SWAP`: the swap as the setting first (`:446-448`, `:1849-1853`).
        let mut link = fake("false\n0\n0\n");
        let mut s = Scope::new(CAP);
        s.start(&mut link).unwrap();
        assert_eq!(
            String::from_utf8(link.sent).unwrap(),
            "*CLS\nSYST:SET? \"display.swap_channels\"\nCHAN1:DISP?\nCHAN2:DISP?\n"
        );
        assert_eq!(s.state["DISP:SWAP?"], "false");
        assert!(s.setup_at.is_some() && s.cycle_at.is_none());
    }

    #[test]
    fn a_fast_nan_redoes_the_setup_and_drains_the_error() {
        let mut link = fake("NAN\n-222,\"Data out of range\"\n0,\"No error\"\n0\n0\n");
        let mut s = Scope::new(CAP);
        s.cycle(&mut link).unwrap();
        assert_eq!(
            String::from_utf8(link.sent).unwrap(),
            "WAV:SNAP\nWAV:FRAM?\nSYST:ERR?\nSYST:ERR?\nCHAN1:DISP?\nCHAN2:DISP?\n"
        );
    }

    #[test]
    fn a_trigger_source_set_then_its_read_back_and_the_level() {
        let mut link = fake("0,\"No error\"\nCHAN2\n0.5\n");
        let mut s = Scope::new(CAP);
        s.on = [true, true];
        let r = s
            .set(
                &mut link,
                "scope_trigger",
                &serde_json::json!({"setting": "EDGE:SOUR", "value": "CHAN2"}),
            )
            .unwrap();
        assert_eq!(r, Ok(()));
        assert_eq!(
            String::from_utf8(link.sent).unwrap(),
            "TRIG:EDGE:SOUR CHAN2\nSYST:ERR?\nTRIG:EDGE:SOUR?\nTRIG:EDGE:LEV?\n"
        );
        assert_eq!(s.state["TRIG:EDGE:LEV?"], "0.5");
    }

    #[test]
    fn a_source_that_is_off_is_not_sent() {
        let mut link = fake("");
        let mut s = Scope::new(CAP);
        s.on = [true, false];
        let r = s
            .set(
                &mut link,
                "scope_trigger",
                &serde_json::json!({"setting": "EDGE:SOUR", "value": "CHAN2"}),
            )
            .unwrap();
        assert_eq!(r, Err("CHAN2 is off".into()));
        assert!(link.sent.is_empty());
    }

    #[test]
    fn numbers_as_qt_writes_them() {
        assert_eq!(qt_e2(1e-3), "1.00e-03");
        assert_eq!(qt_e2(20.0), "2.00e+01");
        let c = |k: &str, v: serde_json::Value| {
            scope_commands(k, &v, &[true, true]).unwrap()[0].0.clone()
        };
        assert_eq!(
            c("scope_timebase", serde_json::json!(0.0005)),
            "TIM:SCAL 5.00e-04"
        );
        assert_eq!(
            c(
                "scope_channel",
                serde_json::json!({"channel": 1, "setting": "OFFS", "value": 0.4})
            ),
            "CHAN1:OFFS 0.4"
        );
        assert_eq!(
            c(
                "scope_channel",
                serde_json::json!({"channel": 2, "setting": "SCAL", "value": 2.5})
            ),
            "CHAN2:SCAL 2.5"
        );
        assert_eq!(c("scope_position", serde_json::json!(25.0)), "TRIG:POS 25");
    }

    #[test]
    fn a_thinned_frame_is_seen_in_its_preamble() {
        let b = b"#90000000997,2\nCHAN1,0,1,4000,1,2e-7,-1e-3,0,4e-3,0,128\nCHAN2,0,0,1200,1,2e-8,-1e-4,0,4e-3,0,128\n";
        assert_eq!(thinned(b), [true, false]);
    }

    #[test]
    fn fft_view_asks_the_spectrum_and_hands_it_out() {
        let block = "#15SPECX\n";
        let mut link = fake(block);
        let _one = VIEWERS_TEST.lock().unwrap();
        let mut s = Scope::new(CAP);
        assert_eq!(
            s.set(&mut link, "scope_analysis_view", &serde_json::json!("FFT"))
                .unwrap(),
            Ok(())
        );
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        VIEWERS.lock().unwrap().push(tx);
        s.analysis_tick(&mut link, Instant::now()).unwrap();
        VIEWERS.lock().unwrap().clear();
        assert_eq!(String::from_utf8(link.sent).unwrap(), "WAV:SPEC?\n");
        assert_eq!(
            &*rx.try_recv().unwrap(),
            tagged("SPEC", block.as_bytes()).as_slice()
        );
    }

    #[test]
    fn bode_data_only_when_the_sweep_moved() {
        let block = "#14ABCD\n";
        let stat = "RUN,10,4,1";
        let mut link = fake(&format!("{stat}\n{block}{stat}\n"));
        let _one = VIEWERS_TEST.lock().unwrap();
        let mut s = Scope::new(CAP);
        s.view = Analysis::Bode;
        s.an_tick = 1;
        let (tx, rx) = std::sync::mpsc::sync_channel(2);
        VIEWERS.lock().unwrap().push(tx);
        s.analysis_tick(&mut link, Instant::now()).unwrap();
        s.an_tick = 1;
        s.analysis_tick(&mut link, Instant::now() + AN_TICK)
            .unwrap();
        VIEWERS.lock().unwrap().clear();
        assert_eq!(
            String::from_utf8(link.sent).unwrap(),
            "BODE:STAT?\nBODE:DATA?\nBODE:STAT?\n"
        );
        assert_eq!(
            &*rx.try_recv().unwrap(),
            tagged("BODE", block.as_bytes()).as_slice()
        );
        assert!(rx.try_recv().is_err());
        assert_eq!(s.analysis["BODE:STAT?"], stat);
    }

    #[test]
    fn bode_setup_options_page_by_page() {
        let mut answers = String::from("3,2,\"a\",\"b\"\n3,1,\"c\"\n0,\"a\"\n");
        for _ in 1..BODE_ROWS.len() {
            answers.push_str("1,1,\"x\"\n0,\"x\"\n");
        }
        let mut link = fake(&answers);
        let mut s = Scope::new(CAP);
        s.load_setup(&mut link).unwrap();
        let sent = String::from_utf8(link.sent).unwrap();
        assert!(sent.starts_with(
            "BODE:CONT:OPT? START\nBODE:CONT:OPT? START,2\nBODE:CONT? START\nBODE:CONT:OPT? STOP\n"
        ));
        assert_eq!(s.analysis["BODE:CONT:OPT? START"], "3,2,\"a\",\"b\",\"c\"");
        assert_eq!(s.analysis["BODE:CONT? START"], "0,\"a\"");
        assert_eq!(s.analysis["BODE:CONT? DRIVE"], "0,\"x\"");
    }

    #[test]
    fn bode_commands_as_zoyi_gui() {
        let c = |k: &str, v: serde_json::Value| scope_commands(k, &v, &[true, true]);
        assert_eq!(
            c(
                "scope_bode_setup",
                serde_json::json!({"row": "DENSITY", "index": 3})
            )
            .unwrap()[0]
                .0,
            "BODE:CONT DENSITY,3"
        );
        assert_eq!(
            c("scope_bode_action", serde_json::json!("RUN")).unwrap()[0].0,
            "BODE:ACT RUN"
        );
        assert!(
            c(
                "scope_bode_setup",
                serde_json::json!({"row": "NOPE", "index": 0})
            )
            .is_err()
        );
        assert!(c("scope_bode_action", serde_json::json!("GO")).is_err());
    }

    #[test]
    fn a_screenshot_is_the_display_block() {
        let block = "#13BMP\n";
        let mut link = fake(block);
        let _one = VIEWERS_TEST.lock().unwrap();
        let mut s = Scope::new(CAP);
        s.set(&mut link, "scope_screenshot", &serde_json::json!(true))
            .unwrap()
            .unwrap();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        VIEWERS.lock().unwrap().push(tx);
        s.analysis_tick(&mut link, Instant::now()).unwrap();
        VIEWERS.lock().unwrap().clear();
        assert_eq!(String::from_utf8(link.sent).unwrap(), "DISP:DATA?\n");
        assert_eq!(
            &*rx.try_recv().unwrap(),
            tagged("SHOT", block.as_bytes()).as_slice()
        );
    }

    #[test]
    fn a_gain_run_baseline_then_snap_and_the_command_then_polls() {
        let base = "NONE,IDLE,COMPLETE,0,3";
        let run = "GAIN,RUN,RUN,10,4";
        let mut link = fake(&format!("{base}\n0,\"No error\"\n0,\"No error\"\n{run}\n"));
        let mut s = Scope::new(CAP);
        let gain = serde_json::json!({"channel": 1, "vdiv": 1.0, "reference": 3.3});
        assert_eq!(
            s.set(&mut link, "scope_calibration_start", &gain).unwrap(),
            Ok(())
        );
        assert!(s.paused());
        let at = s.cal_cmd.as_ref().unwrap().0;
        s.cal_tick(&mut link, at).unwrap();
        s.cal_tick(&mut link, at).unwrap();
        assert_eq!(
            String::from_utf8(link.sent).unwrap(),
            "SYST:CAL:STAT?\nWAV:SNAP\nSYST:ERR?\nSYST:CAL:GAIN 1,1,3.3000\nSYST:ERR?\nSYST:CAL:STAT?\n"
        );
        assert_eq!(s.calibration["base"], base);
        assert_eq!(s.calibration["SYST:CAL:STAT?"], run);
        let mut link = fake("");
        assert_eq!(
            s.set(
                &mut link,
                "scope_calibration_action",
                &serde_json::json!("END")
            )
            .unwrap(),
            Ok(())
        );
        assert!(!s.paused() && s.setup_at.is_some());
    }

    #[test]
    fn calibration_commands_as_zoyi_gui() {
        let mut s = Scope::new(CAP);
        for (v, want) in [
            (serde_json::json!("ZERO HARD"), "SYST:CAL:ZERO HARD"),
            (serde_json::json!("INT"), "SYST:CAL:INT"),
            (
                serde_json::json!({"channel": 2, "vdiv": 0.02, "reference": -1.5}),
                "SYST:CAL:GAIN 2,0.02,-1.5000",
            ),
        ] {
            let mut link = fake("NONE,IDLE,COMPLETE,0,0\n");
            s.cal_on = false;
            s.set(&mut link, "scope_calibration_start", &v)
                .unwrap()
                .unwrap();
            assert_eq!(s.cal_cmd.as_ref().unwrap().1, want);
        }
        let mut link = fake("");
        assert!(
            s.set(
                &mut link,
                "scope_calibration_start",
                &serde_json::json!({"channel": 1, "vdiv": 0.3, "reference": 1})
            )
            .unwrap()
            .is_err()
        );
        // An abort before the command went drops it, nothing sent.
        assert_eq!(
            s.set(
                &mut link,
                "scope_calibration_action",
                &serde_json::json!("ABOR")
            )
            .unwrap(),
            Ok(())
        );
        assert!(link.sent.is_empty() && s.cal_cmd.is_none());
        let mut link = fake("0,\"No error\"\n0,\"No error\"\n");
        s.set(
            &mut link,
            "scope_calibration_action",
            &serde_json::json!("ABOR"),
        )
        .unwrap()
        .unwrap();
        s.set(&mut link, "scope_output", &serde_json::json!(false))
            .unwrap()
            .unwrap();
        assert_eq!(
            String::from_utf8(link.sent).unwrap(),
            "SYST:CAL:ABOR\nSYST:ERR?\nOUTP OFF\nSYST:ERR?\n"
        );
    }

    #[test]
    fn interleave_snap_then_set_and_frames_again() {
        let mut link = fake("0,\"No error\"\n0,\"No error\"\n1,0\n");
        let mut s = Scope::new(CAP);
        s.set(&mut link, "scope_interleave", &serde_json::json!("ON"))
            .unwrap()
            .unwrap();
        s.set(
            &mut link,
            "scope_interleave_watch",
            &serde_json::json!(true),
        )
        .unwrap()
        .unwrap();
        assert!(s.paused());
        let resume = s.intl_resume.unwrap();
        s.cal_tick(&mut link, resume).unwrap();
        assert_eq!(
            String::from_utf8(link.sent).unwrap(),
            "WAV:SNAP\nSYST:ERR?\nACQ:INT ON\nSYST:ERR?\nACQ:INT:STAT?\n"
        );
        assert!(!s.paused() && s.setup_at.is_some());
        assert_eq!(s.calibration["ACQ:INT:STAT?"], "1,0");
    }

    #[test]
    fn overview_without_env_reads_the_leased_record_per_channel() {
        // CH1 shown, 8-point record, the window on 3..6; no `ENV` in `DATA`.
        let mut link = fake("#14ABCD\n3\n");
        let _one = VIEWERS_TEST.lock().unwrap();
        let mut s = Scope::new("MODEL=ZT703S,CHAN=2,DATA=WAVE;MEAS");
        s.on = [true, false];
        (s.rec_n, s.base, s.win_start, s.win_count, s.win_poin) = (8, 2e-8, 3, 4, 2);
        s.seq = "9".into();
        s.heads[0] = Some("CHAN1,0,0,4,1,2e-8,0,0,4e-3,0,128".into());
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        VIEWERS.lock().unwrap().push(tx);
        s.frame_done(&mut link, Instant::now()).unwrap();
        VIEWERS.lock().unwrap().clear();
        assert_eq!(
            String::from_utf8(link.sent).unwrap(),
            "WAV:SOUR CHAN1\nWAV:STAR 1\nWAV:STOP 8\nWAV:POIN 0\nWAV:DATA?\n\
             WAV:STAR 3\nWAV:STOP 6\nWAV:POIN 0\nWAV:STAR?\n"
        );
        let body = "OV,9,1\nCHAN1,0,0,4,1,0.00000002,-0.00000004,0,4e-3,0,128\nABCD";
        let want = format!("#9{:09}{body}\n", body.len());
        assert_eq!(&*rx.try_recv().unwrap(), want.as_bytes());
        assert!(!s.ov_due);
    }

    #[test]
    fn overview_not_fetched_when_the_window_holds_the_record() {
        let mut link = fake("");
        let mut s = Scope::new(CAP);
        s.on = [true, false];
        // 1000 points, window 5..998: within 1 % (10) at each end.
        (s.rec_n, s.base, s.win_start, s.win_count) = (1000, 2e-8, 5, 994);
        s.poll_at = Instant::now() + POLL_GAP;
        s.meas = false;
        s.frame_done(&mut link, Instant::now()).unwrap();
        assert_eq!(String::from_utf8(link.sent).unwrap(), "");
        assert!(!s.ov_due);
    }

    #[test]
    fn a_bad_env_block_keeps_the_overview_due() {
        let mut link = fake("#143,7\n\n");
        let mut s = Scope::new(CAP);
        s.on = [true, false];
        (s.rec_n, s.base, s.win_start, s.win_count) = (8, 2e-8, 3, 4);
        s.frame_done(&mut link, Instant::now()).unwrap();
        assert_eq!(String::from_utf8(link.sent).unwrap(), "WAV:ENV? 400\n");
        assert!(s.ov_due && s.cycle_at.is_some());
    }

    #[test]
    fn a_new_capture_after_500_ms_fetches_the_overview() {
        let _one = VIEWERS_TEST.lock().unwrap();
        for (gap, want) in [
            (NEW_SEQ, "WAV:SNAP\nWAV:FRAM?\nWAV:ENV? 400\n"),
            (Duration::ZERO, "WAV:SNAP\nWAV:FRAM?\n"),
        ] {
            let mut s = Scope::new(CAP);
            s.on = [true, false];
            (s.rec_n, s.base, s.win_start, s.win_count) = (8, 2e-8, 3, 4);
            (s.ov_due, s.meas, s.seq) = (false, false, "0".into());
            s.new_seq_at = Some(Instant::now() - gap);
            s.poll_at = Instant::now() + POLL_GAP;
            s.stat_at = Instant::now() + STAT;
            let mut link = fake("#90000000041,0\n\n");
            let _ = s.cycle(&mut link);
            assert!(String::from_utf8(link.sent).unwrap().starts_with(want));
            assert_eq!(s.seq, "1");
        }
    }

    #[test]
    fn a_shift_moves_only_the_window_inside_the_record() {
        let mut link = fake("101\n");
        let mut s = Scope::new(CAP);
        s.on = [true, false];
        // 20 ns samples, 1 µs/div: a 500-sample screen in a 10000-sample record, trigger at 50 %.
        (s.rec_n, s.base, s.scal, s.pos) = (10000, 2e-8, 1e-6, 50.0);
        assert_eq!(
            s.set(&mut link, "scope_shift", &serde_json::json!(-1e-4))
                .unwrap(),
            Ok(())
        );
        // -5000 samples from 4751 clamps to 1; margin 250 either side, the first at 1.
        assert_eq!(
            String::from_utf8(link.sent).unwrap(),
            "WAV:STAR 1\nWAV:STOP 750\nWAV:POIN 0\nWAV:STAR?\n"
        );
        assert!(s.ov_pos.is_some());
        s.running = false;
        let mut link = fake("");
        s.set(&mut link, "scope_shift", &serde_json::json!(0.0))
            .unwrap()
            .unwrap();
        assert!(link.sent.is_empty() && s.view_shift == -1e-4);
        assert!(
            s.set(&mut link, "scope_shift", &serde_json::json!("x"))
                .unwrap()
                .is_err()
        );
    }

    #[test]
    fn run_after_a_stop_starts_on_the_device_screen() {
        let mut link = fake("101\n");
        let mut s = Scope::new(CAP);
        (s.rec_n, s.base, s.scal, s.pos) = (10000, 2e-8, 1e-6, 50.0);
        (s.running, s.view_shift) = (false, 1e-6);
        s.status(&mut link, "TD").unwrap();
        assert_eq!(s.view_shift, 0.0);
        assert_eq!(
            String::from_utf8(link.sent).unwrap(),
            "WAV:STAR 4501\nWAV:STOP 5500\nWAV:POIN 0\nWAV:STAR?\n"
        );
    }

    #[test]
    fn rolling_fetches_the_newest_screen_tagged() {
        // 200 ms/div, sweep AUTO, ACQ:ROLL? unknown: rolling. 1000 samples of 1 ms so far.
        let block = "#90000000041,0\n\n";
        let mut link = fake(&format!("5\n0,1,1000,1,1e-3,0,0,4e-3,0,128\n{block}"));
        let _one = VIEWERS_TEST.lock().unwrap();
        let mut s = Scope::new(CAP);
        s.on = [true, false];
        s.scal = 0.2;
        s.state.insert("TRIG:SWE?".into(), "AUTO".into());
        (s.poll_at, s.stat_at) = (Instant::now() + POLL_GAP, Instant::now() + STAT);
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        VIEWERS.lock().unwrap().push(tx);
        s.cycle(&mut link).unwrap();
        VIEWERS.lock().unwrap().clear();
        // (10 × 0.2 s + 0.4 s) / 1 ms = 2400, at most the 1000 there are.
        assert_eq!(
            String::from_utf8(link.sent).unwrap(),
            "WAV:SNAP\nWAV:SEQ?\nWAV:POIN 0\nWAV:PRE?\nWAV:STAR 1\nWAV:STOP 1000\nWAV:POIN 0\nWAV:FRAM?\n"
        );
        assert_eq!(
            &*rx.try_recv().unwrap(),
            tagged("ROLL", block.as_bytes()).as_slice()
        );
        assert!(s.rolling);
        // ACQ:ROLL? 0: triggered frames again, the record fresh and the window.
        s.state.insert("ACQ:ROLL?".into(), "0".into());
        let mut link = fake(&format!("{PRE}\n1\n"));
        s.cycle(&mut link).unwrap();
        assert!(!s.rolling && s.ov_due);
        assert!(
            String::from_utf8(link.sent)
                .unwrap()
                .starts_with("WAV:POIN 0\nWAV:PRE?\nWAV:STAR ")
        );
    }

    #[test]
    fn a_timebase_step_into_roll_is_the_scale_and_its_read_back() {
        let mut link = fake("0,\"No error\"\n2.00e-01\n");
        let mut s = Scope::new(CAP);
        s.scal = 0.1;
        s.state.insert("TRIG:SWE?".into(), "AUTO".into());
        s.set(&mut link, "scope_timebase", &serde_json::json!(0.2))
            .unwrap()
            .unwrap();
        // Unquiet as every set (`SYST:ERR?`), then only `TIM:SCAL?`: no window.
        let sent = String::from_utf8(link.sent).unwrap();
        assert!(
            sent.starts_with("TIM:SCAL 2.00e-01\n") && sent.ends_with("TIM:SCAL?\n"),
            "{sent}"
        );
        assert!(!sent.contains("WAV:"));
        assert_eq!(s.scal, 0.2);
    }

    #[test]
    fn swap_and_reduction_polled_only_where_served() {
        let mut s = Scope::new("MODEL=ZT703S,DATA=WAVE;SWAP");
        assert!(s.served("DISP:SWAP?") && !s.served("DISP:CONT? REDUCTION"));
        s.poll_idx = POLLS.len() - 2;
        s.poll_at = Instant::now();
        let mut link = fake("1\n");
        s.poll_tick(&mut link).unwrap();
        assert_eq!(String::from_utf8(link.sent).unwrap(), "DISP:SWAP?\n");
        // `DISP:CONT? REDUCTION` not served: skipped to the first poll.
        s.poll_at = Instant::now();
        let mut link = fake("1\n");
        s.poll_tick(&mut link).unwrap();
        assert_eq!(String::from_utf8(link.sent).unwrap(), "CHAN1:DISP?\n");
        let s = Scope::new("MODEL=ZT703S,DATA=WAVE");
        assert!(!s.served("DISP:SWAP?") && !s.served("DISP:CONT? REDUCTION"));
    }

    #[test]
    fn record_wait_as_zoyi_gui() {
        // 1 ms/div: 10 ms record, 1000 + ceil(10 + 1000).
        assert_eq!(record_wait(1e-3), Duration::from_millis(2010));
        // 20 s/div: capped at 200 s, 1000 + 200000 + 50000.
        assert_eq!(record_wait(20.0), Duration::from_millis(251_000));
    }
}
