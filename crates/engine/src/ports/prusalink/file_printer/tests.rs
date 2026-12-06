//! PrusaLink's `tests/test_file_printer.py` (`3eb1917`), test by test, the print run in the
//! test's own thread. `PrintStats`, `Thread`, `sleep` and the queue are fakes (difference 2);
//! the queue sends and confirms each instruction at once, as the source's `enqueued` fixture.
//!
//! **Not covered:** `test_registers_handlers`' call of the registered handler (the parser fake
//! keeps only the patterns; `stop_print` is tested on its own).

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use fancy_regex::Regex;
use maker_connect_sdk::consts::State;

use super::*;
use crate::ports::prusalink::blinker::Receiver;
use crate::ports::prusalink::model_classes::JobState;
use crate::ports::prusalink::module_data_classes::{
    JobData, Port, PrintStatsData, SerialAdapterData,
};

type Hook = Box<dyn Fn(&str) + Send + Sync>;

/// The serial queue: `(message, to_front, to_checksum)` of each instruction.
#[derive(Default)]
struct Queue {
    sent: Mutex<Vec<(String, bool, bool)>>,
    resets: AtomicUsize,
    history: Mutex<Vec<Vec<String>>>,
    flushes: AtomicUsize,
    on_enqueue: Mutex<Option<Hook>>,
}

impl SerialQueue for Queue {
    fn enqueue_one(&self, instruction: Arc<Instruction>, to_front: bool) {
        instruction.sent();
        instruction.confirm(false);
        let message = instruction.message();
        self.sent
            .lock()
            .unwrap()
            .push((message.clone(), to_front, instruction.to_checksum));
        if let Some(hook) = self.on_enqueue.lock().unwrap().as_ref() {
            hook(&message);
        }
    }
    fn enqueue_list(&self, instruction_list: Vec<Arc<Instruction>>, to_front: bool) {
        for instruction in instruction_list {
            self.enqueue_one(instruction, to_front);
        }
    }
}

impl FilePrinterQueue for Queue {
    fn reset_message_number(&self) {
        self.resets.fetch_add(1, Ordering::SeqCst);
    }
    fn replenish_history(&self, messages: &[&str]) -> Result<(), PyErr> {
        self.history
            .lock()
            .unwrap()
            .push(messages.iter().map(|m| (*m).to_owned()).collect());
        Ok(())
    }
    fn flush_print_queue(&self) -> Result<(), PyErr> {
        self.flushes.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

/// `PrintStats`, a `MagicMock`: records its calls, answers `get_stats`/`get_time_printing`.
#[derive(Default)]
struct Stats {
    tracked: Mutex<Vec<(String, Option<i64>)>>,
    resets: AtomicUsize,
    ends: AtomicUsize,
    starts: AtomicUsize,
    stats: Mutex<(i64, i64)>,
    time_printing: Mutex<f64>,
}

impl PrintStatsOps for Stats {
    fn track_new_print(&self, file_path: &str, from: Option<i64>) -> Result<(), PyErr> {
        self.tracked
            .lock()
            .unwrap()
            .push((file_path.to_owned(), from));
        Ok(())
    }
    fn reset_stats(&self) {
        self.resets.fetch_add(1, Ordering::SeqCst);
    }
    fn end_time_segment(&self) {
        self.ends.fetch_add(1, Ordering::SeqCst);
    }
    fn start_time_segment(&self) {
        self.starts.fetch_add(1, Ordering::SeqCst);
    }
    fn get_stats(&self, _: i64) -> Result<(i64, i64), PyErr> {
        Ok(*self.stats.lock().unwrap())
    }
    fn get_time_printing(&self) -> Result<f64, PyErr> {
        Ok(*self.time_printing.lock().unwrap())
    }
}

/// A thread that is a `MagicMock` (not started on its own).
#[derive(Default)]
struct FakeThread {
    starts: AtomicUsize,
    joins: AtomicUsize,
    alive: AtomicBool,
}

impl PrintThread for Arc<FakeThread> {
    fn start(&self) -> Result<(), RuntimeError> {
        self.starts.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }
    fn join(&self) -> Result<(), RuntimeError> {
        self.joins.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

type SleepHook = Box<dyn Fn() + Send + Sync>;

/// `Thread` records its `args`; `sleep` runs a test's hook.
#[derive(Default)]
struct Env {
    thread_args: Mutex<Vec<Option<i64>>>,
    threads: Mutex<Vec<Arc<FakeThread>>>,
    sleeps: AtomicUsize,
    on_sleep: Mutex<Option<SleepHook>>,
}

impl FilePrinterEnv for Env {
    fn thread(&self, _: Target, from: Option<i64>) -> Box<dyn PrintThread> {
        self.thread_args.lock().unwrap().push(from);
        let thread = Arc::new(FakeThread::default());
        self.threads.lock().unwrap().push(thread.clone());
        Box::new(thread)
    }
    fn sleep(&self, _: f64) {
        self.sleeps.fetch_add(1, Ordering::SeqCst);
        if let Some(hook) = self.on_sleep.lock().unwrap().as_ref() {
            hook();
        }
    }
}

#[derive(Default)]
struct FakeParser {
    added: Mutex<Vec<String>>,
}

impl Parser for FakeParser {
    fn add_decoupled_handler(&self, regexp: &Regex, _: &Handler) -> Result<(), PyErr> {
        self.added.lock().unwrap().push(regexp.as_str().to_owned());
        Ok(())
    }
    fn remove_handler(&self, _: &Regex, _: &Handler) -> Result<(), PyErr> {
        Ok(())
    }
}

struct Fixture {
    printer: Arc<FilePrinter>,
    queue: Arc<Queue>,
    stats: Arc<Stats>,
    env: Arc<Env>,
    parser: FakeParser,
    dir: std::path::PathBuf,
}

/// The `printer` fixture (`:15-39`): `has_inbuilt_stats` true, no thread starts on its own
fn printer(name: &str) -> Fixture {
    let dir = std::env::temp_dir().join(format!("file-printer-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut model = Model::new();
    model.print_stats = Some(Arc::new(Mutex::new(PrintStatsData {
        has_inbuilt_stats: true,
        ..PrintStatsData::default()
    })));
    let model = Arc::new(Mutex::new(model));
    let queue = Arc::new(Queue::default());
    let stats = Arc::new(Stats::default());
    let env = Arc::new(Env::default());
    let parser = FakeParser::default();
    let printer = FilePrinter::new_with(
        stats.clone(),
        queue.clone(),
        &parser,
        model,
        dir.join("power_panic").to_str().unwrap(),
        env.clone(),
    )
    .unwrap();
    Fixture {
        printer,
        queue,
        stats,
        env,
        parser,
        dir,
    }
}

impl Fixture {
    /// `gcode_file(tmp_path, content)` (`:59-63`)
    fn gcode_file(&self, content: &str) -> String {
        let path = self.dir.join("a.gcode");
        std::fs::write(&path, content).unwrap();
        path.to_string_lossy().into_owned()
    }

    /// `start(printer, path, from_gcode_number)` (`:66-69`): the thread's `args`
    fn start(&self, path: &str, from: Option<i64>) -> Option<i64> {
        self.printer.print(path, from).unwrap();
        *self.env.thread_args.lock().unwrap().last().unwrap()
    }

    /// `pp_file(printer)` (`:72-76`): Makes the power panic file
    fn pp_file(&self) {
        let path = self.printer.data().pp_file_path.clone();
        std::fs::write(path, "{}").unwrap();
    }

    /// `run_print(printer, tmp_path, content, from_gcode_number)` (`:119-125`)
    fn run_print(&self, content: &str, from: Option<i64>) {
        let path = self.gcode_file(content);
        self.pp_file();
        self.start(&path, from);
        self.pp_file(); // written by the message number changes during print
        self.printer.print_file(from).unwrap();
    }

    fn sent(&self) -> Vec<String> {
        self.queue
            .sent
            .lock()
            .unwrap()
            .iter()
            .map(|(m, _, _)| m.clone())
            .collect()
    }

    fn checksummed(&self) -> Vec<String> {
        self.queue
            .sent
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, _, checksum)| *checksum)
            .map(|(m, _, _)| m.clone())
            .collect()
    }

    fn thread(&self) -> Arc<FakeThread> {
        self.env.threads.lock().unwrap().last().unwrap().clone()
    }
}

fn counter<A: 'static>(signal: &Signal<A>) -> (Arc<AtomicUsize>, Arc<Receiver<A>>) {
    let count = Arc::new(AtomicUsize::new(0));
    let into = count.clone();
    let receiver: Arc<Receiver<A>> = Arc::new(move |_: &A| {
        into.fetch_add(1, Ordering::SeqCst);
    });
    signal.connect(&receiver, false);
    (count, receiver)
}

// --- start ---

/// Nothing is printed (`:80-86`)
#[test]
fn test_initial_state() {
    let f = printer("initial");
    assert!(!f.printer.data().printing);
    assert!(!f.printer.pp_exists());
    assert_eq!(
        f.printer.data().pp_file_path,
        f.dir.join("power_panic").to_string_lossy()
    );
    f.printer.start();
    f.printer.wait_stopped().unwrap();
}

/// Cancel and resume lines are listened to (`:89-96`)
#[test]
fn test_registers_handlers() {
    let f = printer("handlers");
    assert_eq!(
        *f.parser.added.lock().unwrap(),
        vec![
            CANCEL_REGEX.as_str().to_owned(),
            RESUMED_REGEX.as_str().to_owned()
        ]
    );
}

/// The flags are set and the thread started (`:99-113`)
#[test]
fn test_print_starts_the_thread() {
    let f = printer("starts");
    let path = f.gcode_file("G28\n");
    let (started, _r) = counter(&f.printer.new_print_started_signal);
    f.pp_file();
    assert_eq!(f.start(&path, None), None);
    assert!(f.printer.data().printing);
    assert!(!f.printer.data().recovering);
    assert_eq!(f.printer.data().file_path, path);
    assert!(!f.printer.pp_exists()); // an old power panic file is removed
    assert_eq!(f.thread().starts.load(Ordering::SeqCst), 1);
    assert_eq!(started.load(Ordering::SeqCst), 1);
    assert_eq!(*f.stats.tracked.lock().unwrap(), vec![(path, None)]);
}

/// The recovery needs the file (`:116-121`)
#[test]
fn test_print_for_recovery_keeps_the_pp_file() {
    let f = printer("recovery-keeps");
    f.pp_file();
    let path = f.gcode_file("G28\n");
    f.start(&path, Some(5));
    assert!(f.printer.data().recovering);
    assert!(f.printer.pp_exists());
}

/// One print at a time (`:124-128`)
#[test]
fn test_cannot_print_two_things() {
    let f = printer("two");
    let path = f.gcode_file("G28\n");
    f.start(&path, None);
    let error = f.printer.print("other", None).unwrap_err();
    assert_eq!(error.class_name(), "RuntimeError");
}

/// Stopping a running print (`:131-140`)
#[test]
fn test_stop_and_wait() {
    let f = printer("stop");
    let path = f.gcode_file("G28\n");
    f.start(&path, None);
    f.thread().alive.store(true, Ordering::SeqCst);
    f.printer.stop();
    assert!(!f.printer.data().printing);
    assert!(f.printer.data().was_stopped);
    f.printer.wait_stopped().unwrap();
    assert_eq!(f.thread().joins.load(Ordering::SeqCst), 1);
    f.printer.stop(); // nothing printing, nothing happens
}

/// The print halts, the pp file stays (`:143-147`)
#[test]
fn test_power_panic() {
    let f = printer("pp");
    f.printer.data().printing = true;
    f.printer.power_panic();
    let data = f.printer.data();
    assert_eq!((data.printing, data.power_panic), (false, true));
}

// --- the print itself ---

/// Every gcode is sent numbered, the printer timer is controlled (`:128-161`)
#[test]
fn test_normal_print() {
    let f = printer("normal");
    let (finished, _r1) = counter(&f.printer.print_finished_signal);
    let (layers, _r2) = counter(&f.printer.layer_trigger_signal);
    let positions = Arc::new(Mutex::new(vec![]));
    let into = positions.clone();
    let receiver: Arc<Receiver<(i64, i64)>> =
        Arc::new(move |position: &(i64, i64)| into.lock().unwrap().push(*position));
    f.printer.byte_position_signal.connect(&receiver, false);
    let content = "G28 ; home\n\n; comment\nG1 X1\n;LAYER_CHANGE\nG1 X2\n";
    f.run_print(content, None);
    let sent = f.sent();
    assert_eq!(sent.first().map(String::as_str), Some("M75"));
    assert_eq!(f.checksummed(), vec!["G28", "G1 X1", "G1 X2"]);
    assert_eq!(sent.last().map(String::as_str), Some("M77"));
    assert_eq!(f.queue.resets.load(Ordering::SeqCst), 1);
    assert_eq!(layers.load(Ordering::SeqCst), 1);
    assert_eq!(finished.load(Ordering::SeqCst), 1);
    assert_eq!(
        positions.lock().unwrap().last().unwrap().1,
        content.len() as i64
    );
    assert!(!f.printer.data().printing);
    assert!(f.printer.data().enqueued.is_empty());
    assert_eq!(f.stats.resets.load(Ordering::SeqCst), 1);
    assert!(!f.printer.pp_exists());
}

/// A pp file deleted during the print does not break its end (`:188-194`)
#[test]
fn test_print_ends_without_pp_file() {
    let f = printer("ends-without-pp");
    let path = f.gcode_file("G28\n");
    f.start(&path, None);
    f.printer.print_file(None).unwrap(); // no pp file written during the print
    assert_eq!(f.sent().last().map(String::as_str), Some("M77"));
    assert!(!f.printer.data().printing);
}

/// A pp path that cannot be removed does not stop a new print (`:197-202`); the log line
/// (`caplog`) is not covered, logging is not ported
#[test]
fn test_print_with_unremovable_pp_file() {
    let f = printer("unremovable-pp");
    std::fs::create_dir(&f.printer.data().pp_file_path).unwrap();
    let path = f.gcode_file("G28\n");
    f.start(&path, None);
    assert!(f.printer.data().printing);
}

/// The stopped print flushes the queue and stops the head (`:164-180`)
#[test]
fn test_stopped_print() {
    let f = printer("stopped");
    let (stopped, _r) = counter(&f.printer.print_stopped_signal);
    let me = Arc::downgrade(&f.printer);
    *f.queue.on_enqueue.lock().unwrap() = Some(Box::new(move |message| {
        if message == "G1 X1" {
            if let Some(printer) = me.upgrade() {
                printer.stop_print();
            }
        }
    }));
    f.run_print("G28\nG1 X1\nG1 X2\n", None);
    let sent = f.sent();
    assert!(!sent.contains(&"G1 X2".to_owned()));
    assert_eq!(f.queue.flushes.load(Ordering::SeqCst), 1);
    assert_eq!(sent.last().map(String::as_str), Some("M603"));
    assert_eq!(stopped.load(Ordering::SeqCst), 1);
}

/// After a power panic nothing is cleaned up (`:183-211`)
#[test]
fn test_power_panic_print_keeps_the_pp_file() {
    let f = printer("pp-keeps");
    let me = Arc::downgrade(&f.printer);
    *f.queue.on_enqueue.lock().unwrap() = Some(Box::new(move |message| {
        if message.starts_with('G') {
            if let Some(printer) = me.upgrade() {
                printer.power_panic();
            }
        }
    }));
    f.run_print("G28\nG1 X1\n", None);
    assert!(f.printer.pp_exists());
    assert!(!f.sent().contains(&"M77".to_owned()));
}

/// M601 pauses the reading of the file until resumed (`:214-226`)
#[test]
fn test_pause_gcode_pauses_the_print() {
    let f = printer("pause");
    let me = Arc::downgrade(&f.printer);
    *f.env.on_sleep.lock().unwrap() = Some(Box::new(move || {
        if let Some(printer) = me.upgrade() {
            printer.resume();
        }
    }));
    f.run_print("G28\nM601\nG1 X1\n", None);
    let sent = f.sent();
    let position = |message: &str| sent.iter().position(|m| m == message).unwrap();
    assert!(position("M76") < position("G1 X1"));
    assert_eq!(sent.iter().filter(|m| *m == "M75").count(), 2); // started and resumed
    assert!(f.env.sleeps.load(Ordering::SeqCst) > 0);
}

/// Stopping a paused print does not restart the timer (`:229-235`)
#[test]
fn test_stop_during_pause_ends_the_print() {
    let f = printer("stop-pause");
    let me = Arc::downgrade(&f.printer);
    *f.env.on_sleep.lock().unwrap() = Some(Box::new(move || {
        if let Some(printer) = me.upgrade() {
            printer.stop_print();
        }
    }));
    f.run_print("G28\nM25\nG1 X1\n", None);
    let sent = f.sent();
    assert_eq!(sent.iter().filter(|m| *m == "M75").count(), 1);
    assert!(!sent.contains(&"G1 X1".to_owned()));
}

/// The print skips the lines which were done and pauses for the user (`:238-255`)
#[test]
fn test_recovery_print() {
    let f = printer("recovery");
    let (recovered, _r) = counter(&f.printer.recovery_done_signal);
    let me = Arc::downgrade(&f.printer);
    *f.env.on_sleep.lock().unwrap() = Some(Box::new(move || {
        if let Some(printer) = me.upgrade() {
            assert!(printer.data().recovery_ready);
            printer.resume();
        }
    }));
    f.run_print("G1 X1\nG1 X2\nG1 X3\nG1 X4\n", Some(2));
    assert_eq!(f.checksummed(), vec!["G1 X3", "G1 X4"]);
    assert_eq!(
        *f.queue.history.lock().unwrap(),
        vec![vec![
            "G1 X1".to_owned(),
            "G1 X2".to_owned(),
            "G1 X3".to_owned()
        ]]
    );
    assert_eq!(f.queue.resets.load(Ordering::SeqCst), 0);
    assert!(!f.printer.data().recovering);
    assert_eq!(recovered.load(Ordering::SeqCst), 1);
}

// --- details ---

/// Confirmed instructions are dropped, a surplus is awaited (`:260-272`): the surplus is popped
/// and waited for while nothing prints, so the wait ends at once.
#[test]
fn test_wait_for_queue() {
    let f = printer("wait");
    let done = Arc::new(Instruction::new("G1", false, None, None).unwrap());
    done.sent();
    done.confirm(false);
    let pending: Vec<Arc<Instruction>> = (0..PRINT_QUEUE_SIZE)
        .map(|i| Arc::new(Instruction::new(&format!("G{i}"), false, None, None).unwrap()))
        .collect();
    {
        let mut data = f.printer.data();
        data.enqueued.push_back(done.clone());
        data.enqueued.extend(pending);
    }
    f.printer.wait_for_queue();
    let data = f.printer.data();
    assert_eq!(data.enqueued.len() as i64, PRINT_QUEUE_SIZE - 1);
    assert!(!data.enqueued.iter().any(|i| Arc::ptr_eq(i, &done)));
}

fn print_stats_data(f: &Fixture) -> Shared<PrintStatsData> {
    f.printer.model.lock().unwrap().print_stats.clone().unwrap()
}

/// Files without own stats get them inlined (`:275-290`)
#[test]
fn test_print_stats_every_n_lines() {
    let f = printer("stats");
    {
        let data = print_stats_data(&f);
        let mut data = data.lock().unwrap();
        data.has_inbuilt_stats = false;
        data.total_gcode_count = 1000;
    }
    *f.stats.stats.lock().unwrap() = (50, 12);
    *f.stats.time_printing.lock().unwrap() = 7.5;
    let times = Arc::new(Mutex::new(vec![]));
    let into = times.clone();
    let receiver: Arc<Receiver<i64>> = Arc::new(move |t: &i64| into.lock().unwrap().push(*t));
    f.printer.time_printing_signal.connect(&receiver, false);
    f.printer.data().gcode_number = STATS_EVERY - 1;
    f.printer.print_gcode("G1 X1").unwrap();
    assert_eq!(f.sent(), vec!["M73 Q50 S12 C-1 P50 R12 D-1", "G1 X1"]);
    assert_eq!(*times.lock().unwrap(), vec![7]);
    assert_eq!(f.printer.data().enqueued.len(), 2);
}

/// Stats are sent regularly and before the end, if not inbuilt (`:293-304`)
#[test]
fn test_to_print_stats() {
    for (number, inbuilt, expected) in [
        (STATS_EVERY, false, true),
        (STATS_EVERY + 1, false, false),
        (1000 - TAIL_COMMANDS, false, true), // just before the end
        (STATS_EVERY, true, false),
    ] {
        let f = printer("to-stats");
        {
            let data = print_stats_data(&f);
            let mut data = data.lock().unwrap();
            data.has_inbuilt_stats = inbuilt;
            data.total_gcode_count = 1000;
        }
        assert_eq!(f.printer.to_print_stats(number).unwrap(), expected);
    }
}

/// Pause gcodes pause the reading (`:307-314`)
#[test]
fn test_react_pauses() {
    for gcode in ["M601", "M25", "M601 X"] {
        let f = printer("react");
        f.printer.react_to_gcode(gcode);
        assert!(f.printer.data().paused);
        assert_eq!(f.stats.ends.load(Ordering::SeqCst), 1);
        f.printer.react_to_gcode(gcode); // already paused
        assert_eq!(f.stats.ends.load(Ordering::SeqCst), 1);
    }
}

/// Other gcodes do nothing (`:317-320`)
#[test]
fn test_react_ignores_other_gcodes() {
    let f = printer("react-other");
    f.printer.react_to_gcode("G1 X1");
    assert!(!f.printer.data().paused);
}

/// Only a paused print can be resumed (`:323-332`)
#[test]
fn test_resume() {
    let f = printer("resume");
    f.printer.resume();
    f.printer.data().printing = true;
    f.printer.resume();
    assert_eq!(f.stats.starts.load(Ordering::SeqCst), 0);
    f.printer.data().paused = true;
    f.printer.resume();
    assert!(!f.printer.data().paused);
    assert_eq!(f.stats.starts.load(Ordering::SeqCst), 1);
}

/// Nothing happens when nothing prints (`:335-343`)
#[test]
fn test_stop_print() {
    let f = printer("stop-print");
    f.printer.stop_print();
    assert!(!f.printer.data().was_stopped);
    {
        let mut data = f.printer.data();
        data.printing = true;
        data.paused = true;
    }
    f.printer.stop_print();
    assert!(f.printer.data().was_stopped);
    assert!(!f.printer.data().paused);
}

/// The data for the power panic recovery are written (`:346-358`)
#[test]
fn test_write_file_stats() {
    let f = printer("write");
    {
        let mut model = f.printer.model.lock().unwrap();
        model.job = Some(Arc::new(Mutex::new(JobData {
            job_id: None,
            job_id_offset: 0,
            already_sent: None,
            job_start_cmd_id: None,
            selected_file_path: Some("/local/a.gcode".to_owned()),
            selected_file_m_timestamp: None,
            selected_file_size: None,
            printing_file_byte: None,
            path_incomplete: None,
            from_sd: None,
            inbuilt_reporting: None,
            last_job_path: None,
            job_state: JobState::Idle,
        })));
        model.serial_adapter = Some(Arc::new(Mutex::new(SerialAdapterData {
            using_port: Some(Arc::new(Mutex::new(Port {
                is_rpi_port: true,
                ..Port::default()
            }))),
            ..SerialAdapterData::default()
        })));
    }
    f.printer
        .write_file_stats("/home/a.gcode", 100, 25)
        .unwrap();
    let text = std::fs::read_to_string(&f.printer.data().pp_file_path).unwrap();
    let data: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        data,
        json!({"file_path": "/home/a.gcode",
               "connect_path": "/local/a.gcode",
               "message_number": 100, "gcode_number": 25,
               "using_rip_port": true})
    );
    let _ = State::Idle;
}

/// The old data stay whole until the new ones are written (`:383-397`): the source patches
/// `os.fsync` and `os.replace` to see the `.tmp` file; here the end is checked, the file
/// replaced and no `.tmp` left
#[test]
fn test_write_file_stats_replaces_the_file() {
    let f = printer("write-replaces");
    {
        let mut model = f.printer.model.lock().unwrap();
        model.job = Some(Arc::new(Mutex::new(JobData {
            job_id: None,
            job_id_offset: 0,
            already_sent: None,
            job_start_cmd_id: None,
            selected_file_path: Some("/local/a.gcode".to_owned()),
            selected_file_m_timestamp: None,
            selected_file_size: None,
            printing_file_byte: None,
            path_incomplete: None,
            from_sd: None,
            inbuilt_reporting: None,
            last_job_path: None,
            job_state: JobState::Idle,
        })));
        model.serial_adapter = Some(Arc::new(Mutex::new(SerialAdapterData {
            using_port: Some(Arc::new(Mutex::new(Port {
                is_rpi_port: false,
                ..Port::default()
            }))),
            ..SerialAdapterData::default()
        })));
    }
    f.pp_file();
    f.printer
        .write_file_stats("/home/a.gcode", 100, 25)
        .unwrap();
    let pp_file_path = f.printer.data().pp_file_path.clone();
    let text = std::fs::read_to_string(&pp_file_path).unwrap();
    let data: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(data["gcode_number"], 25);
    assert!(!std::path::Path::new(&format!("{pp_file_path}.tmp")).exists());
}

/// The gcode number is counted back over the unsent instructions (`:361-371`): what is written
/// is read back.
#[test]
fn test_message_number_changed() {
    let f = printer("message-number");
    let sent = Arc::new(Instruction::new("G1", false, None, None).unwrap());
    sent.sent();
    let pending: Vec<Arc<Instruction>> = ["G2", "G3"]
        .iter()
        .map(|m| Arc::new(Instruction::new(m, false, None, None).unwrap()))
        .collect();
    {
        let mut data = f.printer.data();
        data.gcode_number = 25;
        data.file_path = "/home/a.gcode".to_owned();
        data.enqueued.extend(pending);
        data.enqueued.push_back(sent);
    }
    {
        let mut model = f.printer.model.lock().unwrap();
        model.job = Some(Arc::new(Mutex::new(JobData {
            job_id: None,
            job_id_offset: 0,
            already_sent: None,
            job_start_cmd_id: None,
            selected_file_path: Some("/local/a.gcode".to_owned()),
            selected_file_m_timestamp: None,
            selected_file_size: None,
            printing_file_byte: None,
            path_incomplete: None,
            from_sd: None,
            inbuilt_reporting: None,
            last_job_path: None,
            job_state: JobState::Idle,
        })));
        model.serial_adapter = Some(Arc::new(Mutex::new(SerialAdapterData {
            using_port: Some(Arc::new(Mutex::new(Port::default()))),
            ..SerialAdapterData::default()
        })));
    }
    f.printer.serial_message_number_changed(100).unwrap();
    let text = std::fs::read_to_string(&f.printer.data().pp_file_path).unwrap();
    let data: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(data["file_path"], "/home/a.gcode");
    assert_eq!(data["message_number"], 100);
    assert_eq!(data["gcode_number"], 24);
}
