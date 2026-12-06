//! PrusaLink's `printer_adapter/file_printer.py` (`reference/Prusa-Link`, `3eb1917`): Contains
//! implementation of the FilePrinter class (#255, section H2).
//!
//! **Differences:**
//! 1. `metaclass=MCSingleton` (`:39`): one file printer per printer module (section A).
//! 2. The collaborators PrusaLink's tests patch are traits: the serial queue
//!    ([`FilePrinterQueue`]), `PrintStats` ([`PrintStatsOps`], [`LinkPrintStats`] implements it),
//!    `Thread` and `sleep` ([`FilePrinterEnv`]).
//! 3. A signal's receiver gets the keyword arguments: `byte_position_signal` `(current,
//!    total)`, `time_printing_signal` the `time_printing`, the others `()`.
//! 4. The file is read as Python reads a text file: UTF-8, universal newlines
//!    ([`UniversalLines`]); `file.tell()` is the bytes read so far, which is what CPython's
//!    `tell()` gives for a UTF-8 file at the end of a `\n` or `\r\n` line. After a lone `\r`
//!    line end CPython gives its `textiowrapper_tell` cookie instead (the decoder's pending `\r`
//!    packed in above bit 64), which does not fit `printing_file_byte`'s `i64`; it goes only to
//!    `job.py`'s `printing_file_byte`, shown on PrusaLink's own info page.
//! 5. An exception in the print thread (the file's `OSError`, `UnicodeDecodeError`, pydantic's
//!    `ValidationError` of a `PPData` without a `connect_path`) is the `Err` `_print` returns;
//!    the thread ends, as Python's does.
//! 6. The model is the printer module's [`Shared`] [`Model`] (`job.rs`, difference 4); the
//!    handlers hold the file printer weakly (`state_manager.rs`, difference 7).
//!
//! **Not covered:** logging (`log.debug`, `log.warning`): kept as comments; `prctl_name()`.

use std::collections::VecDeque;
use std::io::BufReader;
use std::sync::{Arc, Mutex, Weak};

use maker_connect_gcode_metadata::py::PyErr;
use maker_connect_sdk::util::py_json_dumps;
use serde_json::{Map, Value, json};

use super::blinker::Signal;
use super::command::FilePrinterOps;
use super::config::Config;
use super::consts::{HISTORY_LENGTH, PRINT_QUEUE_SIZE, QUIT_INTERVAL, STATS_EVERY, TAIL_COMMANDS};
use super::heap::Shared;
use super::helpers::{SerialQueue, enqueue_instruction, wait_for_instruction};
use super::instruction::Instruction;
use super::link_print_stats::{LinkPrintStats, UniversalLines, path_error};
use super::model::Model;
use super::module_data_classes::FilePrinterData;
use super::regular_expressions::{CANCEL_REGEX, RESUMED_REGEX};
use super::serial_parser::{Fired, Handler};
use super::state_manager::Parser;
use super::util::{get_clean_path, get_gcode, get_print_stats_gcode};
use crate::ports::python::py_threading::{RLock, RuntimeError, Thread, time_sleep};

/// What the file printer uses of `SerialQueue` (difference 2).
pub trait FilePrinterQueue: SerialQueue + Send + Sync {
    /// `reset_message_number()`
    fn reset_message_number(&self);
    /// `replenish_history(messages)`
    fn replenish_history(&self, messages: &[&str]) -> Result<(), PyErr>;
    /// `flush_print_queue()`
    fn flush_print_queue(&self) -> Result<(), PyErr>;
}

impl FilePrinterQueue for super::serial_queue::SerialQueue {
    fn reset_message_number(&self) {
        super::serial_queue::SerialQueue::reset_message_number(self)
    }
    fn replenish_history(&self, messages: &[&str]) -> Result<(), PyErr> {
        super::serial_queue::SerialQueue::replenish_history(self, messages)
    }
    fn flush_print_queue(&self) -> Result<(), PyErr> {
        super::serial_queue::SerialQueue::flush_print_queue(self)
    }
}

/// What the file printer uses of `PrintStats` (difference 2).
pub trait PrintStatsOps: Send + Sync {
    fn track_new_print(&self, file_path: &str, from_gcode_number: Option<i64>)
    -> Result<(), PyErr>;
    fn reset_stats(&self);
    fn end_time_segment(&self);
    fn start_time_segment(&self);
    fn get_stats(&self, gcode_number: i64) -> Result<(i64, i64), PyErr>;
    fn get_time_printing(&self) -> Result<f64, PyErr>;
}

impl PrintStatsOps for LinkPrintStats {
    fn track_new_print(
        &self,
        file_path: &str,
        from_gcode_number: Option<i64>,
    ) -> Result<(), PyErr> {
        LinkPrintStats::track_new_print(self, file_path, from_gcode_number)
    }
    fn reset_stats(&self) {
        LinkPrintStats::reset_stats(self)
    }
    fn end_time_segment(&self) {
        LinkPrintStats::end_time_segment(self)
    }
    fn start_time_segment(&self) {
        LinkPrintStats::start_time_segment(self)
    }
    fn get_stats(&self, gcode_number: i64) -> Result<(i64, i64), PyErr> {
        LinkPrintStats::get_stats(self, gcode_number)
    }
    fn get_time_printing(&self) -> Result<f64, PyErr> {
        LinkPrintStats::get_time_printing(self)
    }
}

/// A print thread: `Thread(target=self._print, name="file_print", args=..., daemon=True)`.
pub trait PrintThread: Send + Sync {
    fn start(&self) -> Result<(), RuntimeError>;
    fn is_alive(&self) -> bool;
    fn join(&self) -> Result<(), RuntimeError>;
}

/// The thread's target.
pub type Target = Box<dyn FnOnce() + Send>;

/// `Thread` and `sleep` of the module (difference 2).
pub trait FilePrinterEnv: Send + Sync {
    /// `Thread(target=..., args=(from_gcode_number,), ...)`; `args` is what the target gets.
    fn thread(&self, target: Target, from_gcode_number: Option<i64>) -> Box<dyn PrintThread>;
    /// `sleep(seconds)`
    fn sleep(&self, seconds: f64);
}

/// The real thread and sleep.
pub struct Real;

struct RealThread {
    thread: Thread,
    target: Mutex<Option<Target>>,
}

impl PrintThread for RealThread {
    fn start(&self) -> Result<(), RuntimeError> {
        let target = self.target.lock().unwrap().take();
        self.thread.start(move || {
            if let Some(target) = target {
                target();
            }
        })
    }
    fn is_alive(&self) -> bool {
        self.thread.is_alive()
    }
    fn join(&self) -> Result<(), RuntimeError> {
        self.thread.join(None)
    }
}

impl FilePrinterEnv for Real {
    fn thread(&self, target: Target, _: Option<i64>) -> Box<dyn PrintThread> {
        Box::new(RealThread {
            thread: Thread::new(true),
            target: Mutex::new(Some(target)),
        })
    }
    fn sleep(&self, seconds: f64) {
        time_sleep(seconds);
    }
}

/// `FilePrinter` (`:39-431`): Facilitates serial printing, its pausing, resuming and stopping as
/// well, controls print_stats, which provide info about progress and time left for gcodes
/// without said info
pub struct FilePrinter {
    pub print_stats: Arc<dyn PrintStatsOps>,
    pub serial_queue: Arc<dyn FilePrinterQueue>,
    pub model: Shared<Model>,
    env: Arc<dyn FilePrinterEnv>,

    pub new_print_started_signal: Signal<()>,
    pub print_stopped_signal: Signal<()>,
    pub print_finished_signal: Signal<()>,
    pub time_printing_signal: Signal<i64>,
    pub byte_position_signal: Signal<(i64, i64)>, // kwargs: current: int, total: int
    pub layer_trigger_signal: Signal<()>,
    pub recovery_done_signal: Signal<()>,

    pub lock: RLock,
    pub data: Shared<FilePrinterData>,
    pub thread: Mutex<Option<Arc<dyn PrintThread>>>,
    me: Weak<FilePrinter>,
}

impl FilePrinter {
    /// `__init__(serial_queue, serial_parser, model, cfg)` (`:47-84`); `print_stats` is the
    /// `PrintStats(model)` it makes ([`FilePrinter::new_with`] takes another).
    pub fn new(
        serial_queue: Arc<dyn FilePrinterQueue>,
        serial_parser: &dyn Parser,
        model: Shared<Model>,
        cfg: &Config,
    ) -> Result<Arc<FilePrinter>, PyErr> {
        let print_stats = Arc::new(LinkPrintStats::new(model.clone()));
        let power_panic_file = match cfg.daemon.attr("power_panic_file") {
            Ok(super::config::Value::Str(path)) => path.clone(),
            Ok(_) => {
                return Err(PyErr::TypeError(
                    "expected str, bytes or os.PathLike object".to_owned(),
                ));
            }
            Err(err) => return Err(PyErr::AttributeError(format!("{err:?}"))),
        };
        FilePrinter::new_with(
            print_stats,
            serial_queue,
            serial_parser,
            model,
            &power_panic_file,
            Arc::new(Real),
        )
    }

    /// [`FilePrinter::new`] with its collaborators (difference 2).
    pub fn new_with(
        print_stats: Arc<dyn PrintStatsOps>,
        serial_queue: Arc<dyn FilePrinterQueue>,
        serial_parser: &dyn Parser,
        model: Shared<Model>,
        power_panic_file: &str,
        env: Arc<dyn FilePrinterEnv>,
    ) -> Result<Arc<FilePrinter>, PyErr> {
        let data = Arc::new(Mutex::new(FilePrinterData {
            printing: false,
            paused: false,
            recovering: false,
            was_stopped: false,
            power_panic: false,
            recovery_ready: false,
            file_path: String::new(),
            pp_file_path: get_clean_path(power_panic_file),
            enqueued: VecDeque::new(),
            gcode_number: 0,
        }));
        model.lock().unwrap().file_printer = Some(data.clone());

        let file_printer = Arc::new_cyclic(|me| FilePrinter {
            print_stats,
            serial_queue,
            model,
            env,
            new_print_started_signal: Signal::new(),
            print_stopped_signal: Signal::new(),
            print_finished_signal: Signal::new(),
            time_printing_signal: Signal::new(),
            byte_position_signal: Signal::new(),
            layer_trigger_signal: Signal::new(),
            recovery_done_signal: Signal::new(),
            lock: RLock::new(),
            data,
            thread: Mutex::new(None),
            me: me.clone(),
        });

        let me = Arc::downgrade(&file_printer);
        let stop: Handler = Arc::new(move |_: &Fired| {
            if let Some(file_printer) = me.upgrade() {
                file_printer.stop_print();
            }
        });
        serial_parser.add_decoupled_handler(&CANCEL_REGEX, &stop)?;
        let me = Arc::downgrade(&file_printer);
        let resume: Handler = Arc::new(move |_: &Fired| {
            if let Some(file_printer) = me.upgrade() {
                file_printer.resume();
            }
        });
        serial_parser.add_decoupled_handler(&RESUMED_REGEX, &resume)?;

        Ok(file_printer)
    }

    fn data(&self) -> std::sync::MutexGuard<'_, FilePrinterData> {
        self.data.lock().unwrap()
    }

    fn printing(&self) -> bool {
        self.data().printing
    }

    /// `start()` (`:86-88`): Power panic is not yet implemented, sso this does nothing
    pub fn start(&self) {
        // self.check_failed_print()
    }

    /// `stop()` (`:90-93`): Indicate to the printing thread to stop
    pub fn stop(&self) {
        if self.printing() {
            self.stop_print();
        }
    }

    /// `wait_stopped()` (`:95-98`): Wait for the printing thread to stop
    pub fn wait_stopped(&self) -> Result<(), RuntimeError> {
        let thread = self.thread.lock().unwrap().clone();
        if let Some(thread) = thread.filter(|thread| thread.is_alive()) {
            thread.join()?;
        }
        Ok(())
    }

    /// `pp_exists` (`:100-103`): Checks whether a file created on power panic exists
    pub fn pp_exists(&self) -> bool {
        std::path::Path::new(&self.data().pp_file_path).exists()
    }

    /// `_remove_pp_file` (`:105-114`): Removes the power panic file, a missing one is fine and one
    /// that cannot be removed must not stop the print
    fn remove_pp_file(&self) {
        let pp_file_path = self.data().pp_file_path.clone();
        // except FileNotFoundError: pass; except OSError: log.warning("Cannot remove the power
        // panic file %s: %s", ...)
        let _ = std::fs::remove_file(&pp_file_path);
    }

    /// `print(os_path, from_gcode_number=None)` (`:116-139`): Starts a file print for the
    /// supplied path
    pub fn print(&self, os_path: &str, from_gcode_number: Option<i64>) -> Result<(), PyErr> {
        if self.printing() {
            return Err(PyErr::Other(
                "RuntimeError",
                "Cannot print two things at once".to_owned(),
            ));
        }

        if from_gcode_number.is_none() {
            self.remove_pp_file();
        }

        self.data().file_path = os_path.to_owned();
        let me = self.me.clone();
        let thread: Arc<dyn PrintThread> = Arc::from(self.env.thread(
            Box::new(move || {
                if let Some(file_printer) = me.upgrade() {
                    let _ = file_printer.print_file(from_gcode_number);
                }
            }),
            from_gcode_number,
        ));
        *self.thread.lock().unwrap() = Some(thread.clone());
        {
            let mut data = self.data();
            data.printing = true;
            data.recovering = from_gcode_number.is_some();
            data.was_stopped = false;
            data.power_panic = false;
            data.paused = false;
            data.enqueued.clear();
        }
        self.print_stats.start_time_segment();
        self.new_print_started_signal.send(&());
        let file_path = self.data().file_path.clone();
        self.print_stats
            .track_new_print(&file_path, from_gcode_number)?;
        thread
            .start()
            .map_err(|err| PyErr::Other("RuntimeError", err.0.to_owned()))
    }

    /// `power_panic()` (`:141-147`): Handle the printer sending us a power panic signal. This
    /// means halt the serial print, do not send any more instructions. Do not delete the power
    /// panic file
    pub fn power_panic(&self) {
        let mut data = self.data();
        data.power_panic = true;
        data.printing = false;
        // log.warning("Power panic!")
    }

    /// `_print(from_gcode_number=None)` (`:149-218`): Parses and sends the gcode commands from
    /// the file to serial. Supports pausing, resuming and stopping.
    ///
    /// param from_gcode_number: the gcode number to start from. Implies power panic recovery -
    /// goes into pause when the correct gcode number is reached
    pub fn print_file(&self, from_gcode_number: Option<i64>) -> Result<(), PyErr> {
        let mut history_accumulator: Vec<String> = vec![];

        let file_path = self.data().file_path.clone();
        let total_size = std::fs::metadata(&file_path)
            .map_err(|err| path_error(err, &file_path))?
            .len() as i64;
        let file = std::fs::File::open(&file_path).map_err(|err| path_error(err, &file_path))?;
        let mut file = UniversalLines::new(BufReader::new(file));
        {
            let mut data = self.data();
            data.gcode_number = 0;
            data.enqueued.clear();
        }

        if !self.data().recovering {
            // Reset the line counter, printing a new file
            self.serial_queue.reset_message_number();
            self.do_instruction("M75")?; // start printer's print timer
        }

        loop {
            let line = file.readline()?;

            // Recognise the end of the file
            if line.is_empty() || !self.printing() {
                break;
            }

            let gcode = get_gcode(&line);
            // Skip to the part we need to recover from
            let (recovering, gcode_number) = {
                let data = self.data();
                (data.recovering, data.gcode_number)
            };
            if recovering {
                let from_gcode_number = from_gcode_number.ok_or_else(|| {
                    PyErr::TypeError(
                        "'>' not supported between instances of 'NoneType' and 'int'".to_owned(),
                    )
                })?;
                if from_gcode_number > gcode_number {
                    if !gcode.is_empty() {
                        let history_from = from_gcode_number - HISTORY_LENGTH;
                        if gcode_number >= history_from {
                            history_accumulator.push(gcode.clone());
                        }
                        self.data().gcode_number += 1;
                    }
                    continue;
                }
            }

            // Skip finished, pause here, remove the recovering flag
            if self.data().recovering {
                history_accumulator.push(gcode.clone());
                let history: Vec<&str> = history_accumulator.iter().map(String::as_str).collect();
                self.serial_queue.replenish_history(&history)?;
                self.pause();
            }

            // This will make it PRINT_QUEUE_SIZE lines in front of what
            // is being sent to the printer, which is another as much as
            // 16 gcode commands in front of what's actually being printed.
            let current_byte = file.read as i64;
            self.byte_position_signal.send(&(current_byte, total_size));

            if self.data().paused {
                self.print_pause()?;
                if !self.printing() {
                    break;
                }
            }

            // Trigger cameras on layer change
            if line.contains(";LAYER_CHANGE") {
                self.layer_trigger_signal.send(&());
            }

            if !gcode.is_empty() {
                self.print_gcode(&gcode)?;
                self.wait_for_queue();
                self.react_to_gcode(&gcode);
            }
        }

        // Print ended
        self.print_end()
    }

    /// `_print_pause()` (`:220-239`): Handles the specific of a paused flie print
    fn print_pause(&self) -> Result<(), PyErr> {
        // log.debug("Pausing USB print")
        if self.data().recovering {
            self.data().recovery_ready = true;
        } else {
            // pause printer's print timer
            self.do_instruction("M76")?;
        }
        while self.data().paused {
            self.env.sleep(QUIT_INTERVAL);
        }

        if self.data().recovering {
            {
                let mut data = self.data();
                data.recovering = false;
                data.recovery_ready = false;
            }
            self.recovery_done_signal.send(&());
        }

        // If we ended the pause by a print stop, do not unpause the timer
        if self.printing() {
            // log.debug("Resuming USB print")
            self.do_instruction("M75")?; // resume printer's print timer
        }
        Ok(())
    }

    /// `_print_end()` (`:241-261`): Handles the end of a file print
    fn print_end(&self) -> Result<(), PyErr> {
        self.data().enqueued.clear();
        self.print_stats.reset_stats();
        // log.debug("Print ended")

        if self.data().power_panic {
            return Ok(());
        }

        self.remove_pp_file();
        self.do_instruction("M77")?; // stop printer's print timer

        self.data().printing = false;

        if self.data().was_stopped {
            self.serial_queue.flush_print_queue()?;
            // Prevents the print head from stopping in the print
            enqueue_instruction(self.serial_queue.as_ref(), "M603", true, false)?;
            self.print_stopped_signal.send(&());
        } else {
            self.print_finished_signal.send(&());
        }
        Ok(())
    }

    /// `do_instruction(message)` (`:263-270`): Shorthand for enqueueing and waiting for an
    /// instruction. Enqueues everything to front as commands have a higher priority
    pub fn do_instruction(&self, message: &str) -> Result<Arc<Instruction>, PyErr> {
        let instruction = enqueue_instruction(self.serial_queue.as_ref(), message, true, false)?;
        wait_for_instruction(instruction.as_ref(), &|| self.printing(), None, None);
        Ok(instruction)
    }

    /// `print_gcode(gcode)` (`:272-293`): Sends a gcode to print, keeps a small buffer of gcodes
    /// and inlines print stats for files without them (estimated time left and progress)
    pub fn print_gcode(&self, gcode: &str) -> Result<(), PyErr> {
        let _lock = self.lock.lock();
        let gcode_number = {
            let mut data = self.data();
            data.gcode_number += 1;
            data.gcode_number
        };

        let divisible = gcode_number % STATS_EVERY == 0;
        if divisible {
            let time_printing = self.print_stats.get_time_printing()? as i64;
            self.time_printing_signal.send(&time_printing);
        }

        if self.to_print_stats(gcode_number)? {
            self.send_print_stats()?;
        }

        // log.debug("USB enqueuing gcode: %s", gcode)
        let instruction = enqueue_instruction(self.serial_queue.as_ref(), gcode, true, true)?;
        self.data().enqueued.push_back(instruction);
        Ok(())
    }

    /// `wait_for_queue()` (`:295-311`): Gets rid of already confirmed messages and waits for any
    /// unconfirmed surplus
    pub fn wait_for_queue(&self) {
        // Pop all already confirmed instructions from the queue
        loop {
            let mut data = self.data();
            // ensure there is at least one item
            let Some(instruction) = data.enqueued.pop_front() else {
                break;
            };
            if !instruction.is_confirmed() {
                data.enqueued.push_front(instruction);
                break;
            }
            // log.debug("Throwing out trash %s", instruction.message)
        }
        // If there are more than allowed and yet unconfirmed messages
        // Wait for the surplus ones
        while self.data().enqueued.len() as i64 >= PRINT_QUEUE_SIZE {
            let Some(wait_for) = self.data().enqueued.pop_front() else {
                break;
            };
            wait_for_instruction(wait_for.as_ref(), &|| self.printing(), None, None);

            // log.debug("%s confirmed", wait_for.message)
        }
    }

    /// `react_to_gcode(gcode)` (`:313-323`): Some gcodes need to be reacted to right after they
    /// get enqueued in order to compensate for the file_printer gcode buffer
    ///
    /// For example M601 - Pause needs to pause the file read process as soon as it's sent
    pub fn react_to_gcode(&self, gcode: &str) {
        if gcode.starts_with("M601") || gcode.starts_with("M25") {
            self.pause();
        }
    }

    /// `send_print_stats()` (`:325-342`): Sends a gcode to the printer, which tells it the
    /// progress percentage and estimated time left, the printer is expected to send back its
    /// standard print stats output for parsing in telemetry
    pub fn send_print_stats(&self) -> Result<(), PyErr> {
        let gcode_number = self.data().gcode_number;
        let (percent_done, time_remaining) = self.print_stats.get_stats(gcode_number)?;

        // Idk what to do here, idk what would have happened if we used
        // the other mode, so let's report both modes the same
        // get_print_stats_gcode's change_in defaults are -1
        let stat_command = get_print_stats_gcode(
            percent_done,
            time_remaining,
            -1,
            percent_done,
            time_remaining,
            -1,
        );
        let instruction =
            enqueue_instruction(self.serial_queue.as_ref(), &stat_command, true, false)?;
        self.data().enqueued.push_back(instruction);
        Ok(())
    }

    /// `to_print_stats(gcode_number)` (`:344-355`): Decides whether to calculate and send print
    /// stats based on the file being printed having stats or not,v the gcode number
    /// divisibility, or just before the end of a file print
    pub fn to_print_stats(&self, gcode_number: i64) -> Result<bool, PyErr> {
        let divisible = gcode_number % STATS_EVERY == 0;
        let print_stats = {
            let model = self.model.lock().unwrap();
            Model::get(&model.print_stats, "print_stats")?.clone()
        };
        let (has_inbuilt_stats, total_gcode_count) = {
            let data = print_stats.lock().unwrap();
            (data.has_inbuilt_stats, data.total_gcode_count)
        };
        let do_stats = !has_inbuilt_stats;
        let print_ending = gcode_number == total_gcode_count - TAIL_COMMANDS;
        Ok(do_stats && (divisible || print_ending))
    }

    /// `pause()` (`:357-362`): Pauses the print by flipping a flag, pauses print timer
    pub fn pause(&self) {
        {
            let mut data = self.data();
            if data.paused {
                return;
            }
            data.paused = true;
        }
        self.print_stats.end_time_segment();
    }

    /// `resume()` (`:364-375`): If paused, resumes the print by flipping a flag, resumes print
    /// timer
    pub fn resume(&self) {
        // TODO: wrong, needs to be in line with the rest of commands
        {
            let mut data = self.data();
            if !data.printing {
                return;
            }
            if !data.paused {
                return;
            }
            data.paused = false;
        }
        self.print_stats.start_time_segment();
    }

    /// `stop_print()` (`:377-384`): If printing, stops the print and indicates by a flag, that
    /// the print has been stopped and did not finish on its own
    pub fn stop_print(&self) {
        // TODO: wrong, needs to be in line with the rest of commands
        let mut data = self.data();
        if data.printing {
            data.was_stopped = true;
            data.printing = false;
            data.paused = false;
        }
    }

    /// `write_file_stats(file_path, message_number, gcode_number)` (`:386-402`): Writes the data
    /// needed for power panic recovery
    pub fn write_file_stats(
        &self,
        file_path: &str,
        message_number: i64,
        gcode_number: i64,
    ) -> Result<(), PyErr> {
        let (connect_path, using_rip_port) = {
            let model = self.model.lock().unwrap();
            let job = Model::get(&model.job, "job")?.clone();
            let serial_adapter = Model::get(&model.serial_adapter, "serial_adapter")?.clone();
            drop(model);
            let connect_path = job.lock().unwrap().selected_file_path.clone();
            let using_port = serial_adapter.lock().unwrap().using_port.clone();
            let Some(using_port) = using_port else {
                return Err(PyErr::AttributeError(
                    "'NoneType' object has no attribute 'is_rpi_port'".to_owned(),
                ));
            };
            let is_rpi_port = using_port.lock().unwrap().is_rpi_port;
            (connect_path, is_rpi_port)
        };
        // PPData(connect_path=...) is a `str`: pydantic refuses `None`
        let Some(connect_path) = connect_path else {
            return Err(PyErr::Other(
                "ValidationError",
                "1 validation error for PPData\nconnect_path\n  none is not an allowed value"
                    .to_owned(),
            ));
        };
        // data.dict(), in PPData's field order
        let mut data = Map::new();
        data.insert("file_path".to_owned(), json!(file_path));
        data.insert("connect_path".to_owned(), json!(connect_path));
        data.insert("message_number".to_owned(), json!(message_number));
        data.insert("gcode_number".to_owned(), json!(gcode_number));
        data.insert("using_rip_port".to_owned(), json!(using_rip_port));

        let pp_file_path = self.data().pp_file_path.clone();
        // Write a new file and replace the old one with it, so a power loss
        // during the write cannot leave an empty or half written file
        let tmp_path = format!("{pp_file_path}.tmp");
        let write = || -> std::io::Result<()> {
            use std::io::Write;
            let mut pp_file = std::fs::File::create(&tmp_path)?;
            pp_file.write_all(py_json_dumps(&Value::Object(data.clone())).as_bytes())?;
            pp_file.flush()?;
            pp_file.sync_all()?; // make sure this gets written to storage
            drop(pp_file);
            std::fs::rename(&tmp_path, &pp_file_path) // os.replace
        };
        write().map_err(|err| PyErr::Other("OSError", err.to_string()))
    }

    /// `serial_message_number_changed(message_number)` (`:404-431`): Updates the pairing of the
    /// FW message number to gcode line number
    ///
    /// If all the instructions in the buffer are sent The message number belongs to the next
    /// instruction that will be sent
    pub fn serial_message_number_changed(&self, message_number: i64) -> Result<(), PyErr> {
        let (file_path, instruction_gcode_number) = {
            let _lock = self.lock.lock();
            let data = self.data();
            let mut instruction_gcode_number = data.gcode_number + 1;
            for instruction in &data.enqueued {
                if instruction.is_sent() {
                    break;
                }
                instruction_gcode_number -= 1;
            }
            (data.file_path.clone(), instruction_gcode_number)
        };
        self.write_file_stats(&file_path, message_number, instruction_gcode_number)
    }
}

/// What the commands use of the file printer (`command.rs`, difference 2).
impl FilePrinterOps for FilePrinter {
    fn stop_print(&self) {
        FilePrinter::stop_print(self)
    }
    fn pause(&self) {
        FilePrinter::pause(self)
    }
    fn print(&self, os_path: &str, from_gcode_number: Option<i64>) -> Result<(), PyErr> {
        FilePrinter::print(self, os_path, from_gcode_number)
    }
    fn pp_exists(&self) -> bool {
        FilePrinter::pp_exists(self)
    }
}

#[cfg(test)]
mod tests;
