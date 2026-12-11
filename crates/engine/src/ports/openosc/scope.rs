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
//! Not here, with step 7 (the scope page): the state polls (`pollTick`), the measurements, the
//! overview and the deep record fetch on a stop (`startRecordFetch`), rolling (it needs `ACQ:ROLL?` and
//! `TRIG:SWE?`, `rolling()`, `:1008-1017`), and what the page sets. A meter without `WAVE` (none of the
//! three) gets no cycles: `WAV:SEQ?` per channel is not here.

use super::{QUERY_TIMEOUT, drain, query};
use std::io::{Read, Write};
use std::sync::mpsc::{SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// `m_points` (`framepump.h:238`): the most points a channel sends on a USB link (`effectivePoints`).
const POINTS: i64 = 4000;
/// `m_minCycleMs` (`framepump.h:286`).
const MIN_CYCLE: Duration = Duration::from_millis(33);
const RETRY: Duration = Duration::from_millis(30);
const SETUP_RETRY: Duration = Duration::from_millis(2000);
const REFRESH: Duration = Duration::from_millis(1500);
const STAT: Duration = Duration::from_millis(500);
const IDLE_POLL: Duration = Duration::from_millis(300);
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

/// One `WAV:FRAM?` answer: the whole block as read (`#`, digits, length, data, LF), or `None` for
/// `NAN`. The wait starts again on every byte that comes (`scpiclient.cpp:1243-1246`). Nothing past
/// the answer is read.
fn read_block(
    link: &mut (impl Read + Write + ?Sized),
    wait: Duration,
) -> Result<Option<Vec<u8>>, String> {
    const Q: &str = "WAV:FRAM?";
    write(link, Q)?;
    let mut got: Vec<u8> = Vec::new();
    let mut deadline = Instant::now() + wait;
    loop {
        // What is still owed: one byte while the header is not known, else the rest of the block.
        let want = match got.first() {
            Some(b'#') if got.len() >= 2 => {
                let digits = got[1].wrapping_sub(b'0') as usize;
                if !(1..=9).contains(&digits) {
                    return Err(format!("{Q}: bad block digit count"));
                }
                if got.len() < 2 + digits {
                    1
                } else {
                    let len: usize = std::str::from_utf8(&got[2..2 + digits])
                        .ok()
                        .and_then(|t| t.parse().ok())
                        .filter(|&n| n <= 4_000_000) // `kMaxBlock` (`scpiclient.cpp:186`)
                        .ok_or_else(|| format!("{Q}: bad block length"))?;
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
                        return Err(format!("{Q}: text for a block query: {line}"));
                    }
                    drain(link)?;
                    return Ok(None);
                }
                1
            }
        };
        if Instant::now() >= deadline {
            return Err(format!("{Q}: no answer"));
        }
        let at = got.len();
        got.resize(at + want, 0);
        match link.read(&mut got[at..]) {
            Ok(0) => return Err(format!("{Q}: closed")),
            Ok(n) => {
                got.truncate(at + n);
                deadline = Instant::now() + wait;
            }
            Err(e) if e.kind() == std::io::ErrorKind::TimedOut => got.truncate(at),
            Err(e) => return Err(format!("{Q}: {e}")),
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
}

impl Scope {
    pub(super) fn new(capabilities: &str) -> Scope {
        let wave = capabilities
            .split(',')
            .find_map(|f| f.strip_prefix("DATA="))
            .is_some_and(|d| d.split(';').any(|w| w == "WAVE"));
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
        }
    }

    /// `start`'s `*CLS` and the channels' `DISP?`.
    pub(super) fn start(&mut self, link: &mut (impl Read + Write + ?Sized)) -> Result<(), String> {
        write(link, "*CLS")?;
        self.disp(link, false)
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
        t
    }

    /// What is due now.
    pub(super) fn tick(&mut self, link: &mut (impl Read + Write + ?Sized)) -> Result<(), String> {
        let now = Instant::now();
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
        Ok(())
    }

    fn disp(&mut self, link: &mut (impl Read + Write + ?Sized), quiet: bool) -> Result<(), String> {
        self.cycle_at = None;
        for (ch, on) in self.on.iter_mut().enumerate() {
            let a = ask(link, &format!("CHAN{}:DISP?", ch + 1), quiet)?;
            *on = a.starts_with('1') || a == "ON" || a == "on";
        }
        self.setup(link)
    }

    fn setup(&mut self, link: &mut (impl Read + Write + ?Sized)) -> Result<(), String> {
        let Some(first) = (0..2).find(|&c| self.on[c]).map(|c| c + 1) else {
            self.setup_at = Some(Instant::now() + SETUP_RETRY);
            return Ok(());
        };
        let mut mask = 0;
        let v: f64 = ask(link, "TIM:SCAL?", true)?.parse().unwrap_or(0.0);
        if v > 0.0 {
            self.scal = v;
            mask |= 1;
        }
        let v: f64 = ask(link, "TRIG:POS?", true)?.parse().unwrap_or(-1.0);
        if (0.0..=100.0).contains(&v) {
            self.pos = v;
            mask |= 2;
        }
        let a = ask(link, "TRIG:STAT?", true)?;
        self.status(link, &a)?;
        write(link, &format!("WAV:SOUR CHAN{first}"))?;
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

    /// `computeScreenWindow`, with no pan (the page's, step 7).
    fn window(&mut self) {
        let pos = (self.pos / 100.0).clamp(0.0, 1.0);
        let rec = self.rec_n.max(1);
        let screen = if self.base > 0.0 && self.scal > 0.0 {
            10.0 * self.scal / self.base
        } else {
            rec as f64
        };
        let n = screen.min(rec as f64).max(1.0).round() as i64;
        let start = 1 + (pos * (rec - n) as f64).round() as i64;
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
        let run = !answer.trim().starts_with("STOP");
        if run != self.running {
            self.running = run;
            if run {
                self.deep_due = false;
                if self.idle {
                    self.idle = false;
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
        let v: f64 = ask(link, "TIM:SCAL?", true)?.parse().unwrap_or(0.0);
        if v > 0.0 {
            if self.scal > 0.0 && (v - self.scal).abs() > 1e-9 * v {
                self.rec_poll = true;
            }
            self.scal = v;
            self.refresh_mask |= 1;
        }
        let v: f64 = ask(link, "TRIG:POS?", true)?.parse().unwrap_or(-1.0);
        if (0.0..=100.0).contains(&v) {
            self.pos = v;
            self.refresh_mask |= 2;
        }
        let a = ask(link, "TRIG:STAT?", true)?;
        self.status(link, &a)
    }

    fn cycle(&mut self, link: &mut (impl Read + Write + ?Sized)) -> Result<(), String> {
        if !self.frame {
            return Ok(());
        }
        let started = Instant::now();
        write(link, "WAV:SNAP")?;
        let wait = QUERY_TIMEOUT
            + if self.running && self.scal > 0.0 {
                record_wait(self.scal) + Duration::from_millis(2000)
            } else {
                Duration::ZERO
            };
        let Some(block) = read_block(link, wait)? else {
            self.nan_skips += 1;
            if started.elapsed() < FAST_NAN
                && (self.nan_skips == 1 || self.nan_skips.is_multiple_of(10))
            {
                return self.disp(link, true);
            }
            self.cycle_at = Some(Instant::now() + RETRY);
            return Ok(());
        };
        self.nan_skips = 0;
        hand_out(block.into());
        self.frame_done(link, started)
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
            // The deep record fetch comes with step 7; then idle as after it (`:1776`).
            self.deep_due = false;
            self.idle = true;
            self.idle_poll_at = Instant::now() + IDLE_POLL;
            return Ok(());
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
        self.cycle_at = Some(started + MIN_CYCLE);
        Ok(())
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
                self.window();
                return true;
            }
            false
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::fake;
    use super::*;

    const CAP: &str = "MODEL=ZT703S,FW=VERSION,CHAN=2,REC=524288,GEN=DAC,DMM=25000,INTL=SEL,PAR=1,UPL=1,INST=1,DATA=WAVE;ENV;VIEW;MEAS;SPEC;BODE;DEC;CONT;MENU;LOOKS;BODECTL,CAL=ZERO;GAIN;INT";
    // `preamble`'s format (OpenOSC `waveform.cpp:276-277`): count 524288, 20 ns a sample.
    const PRE: &str = "0,1,524288,1,2e-8,-2.62144e-3,0,4e-3,0,128";

    #[test]
    fn start_setup_window_then_the_first_frame() {
        // The firmware's own answers (expected.json, ZT703S) for DISP, SCAL, POS, STAT and STAR.
        let block = "#9000000010x\n12345678\n";
        let mut link = fake(&format!("1\n1\n1e-3\n2.5e+1\nAUTO\n{PRE}\n6057\n{block}"));
        let mut s = Scope::new(CAP);
        s.start(&mut link).unwrap();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        VIEWERS.lock().unwrap().push(tx);
        s.tick(&mut link).unwrap();
        // 10 ms a screen of 20 ns samples is 500000; the trigger at 25 %; 16 samples either side
        // since the window is over 4000 points; so 4000 points sent.
        assert_eq!(
            String::from_utf8(link.sent).unwrap(),
            "*CLS\nCHAN1:DISP?\nCHAN2:DISP?\nTIM:SCAL?\nTRIG:POS?\nTRIG:STAT?\nWAV:SOUR CHAN1\n\
             WAV:MODE RAW\nWAV:FORM BYTE\nWAV:POIN:MODE PEAK\nWAV:POIN 0\nWAV:PRE?\n\
             WAV:STAR 6057\nWAV:STOP 506088\nWAV:POIN 4000\nWAV:STAR?\nWAV:SNAP\nWAV:FRAM?\n"
        );
        assert_eq!(&*rx.try_recv().unwrap(), block.as_bytes());
        VIEWERS.lock().unwrap().clear();
        assert!(s.cycle_at.is_some());
    }

    #[test]
    fn no_channel_shown_waits_for_the_setup_retry() {
        let mut link = fake("0\n0\n");
        let mut s = Scope::new(CAP);
        s.start(&mut link).unwrap();
        assert_eq!(
            String::from_utf8(link.sent).unwrap(),
            "*CLS\nCHAN1:DISP?\nCHAN2:DISP?\n"
        );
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
    fn record_wait_as_zoyi_gui() {
        // 1 ms/div: 10 ms record, 1000 + ceil(10 + 1000).
        assert_eq!(record_wait(1e-3), Duration::from_millis(2010));
        // 20 s/div: capped at 200 s, 1000 + 200000 + 50000.
        assert_eq!(record_wait(20.0), Duration::from_millis(251_000));
    }
}
