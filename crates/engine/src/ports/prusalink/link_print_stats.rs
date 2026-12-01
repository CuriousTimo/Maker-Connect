//! PrusaLink's `printer_adapter/print_stats.py` (`reference/Prusa-Link`, `171148ce`): Contains
//! implementation of the PrintStats class (#255, section H2), ported to the letter for the MK3
//! port's file printer.
//!
//! `print_stats.rs` is another port of the same file, for the OctoPrint port's Marlin printers,
//! with the owner's differences of #187 (OctoPrint's estimate in place of `get_stats`); it stays
//! as it is. This module is the class itself.
//!
//! **Differences:**
//! 1. The model is the printer module's [`Shared`] [`Model`] (`job.rs`, difference 4).
//! 2. `time()` is a [`Clock`]; PrusaLink's tests patch the module's `time`.
//! 3. An exception (`ZeroDivisionError` of `get_stats`, the file's `OSError` or
//!    `UnicodeDecodeError`) is the `Err` the method returns.
//!
//! **Not covered:** logging (`log.info`, `log.debug`): kept as comments.

use std::io::{BufRead, BufReader};
use std::sync::{Arc, Mutex};

use maker_connect_gcode_metadata::py::PyErr;

use super::consts::TAIL_COMMANDS;
use super::heap::Shared;
use super::model::Model;
use super::module_data_classes::PrintStatsData;
use super::util::{get_gcode, time};

/// `time()` (difference 2)
pub type Clock = Arc<dyn Fn() -> f64 + Send + Sync>;

/// Python's text file iteration (`for line in gcode_file`): lines end at `\n`, `\r\n` or `\r`
/// (universal newlines), each decoded as UTF-8; `read` counts the bytes consumed.
pub struct UniversalLines<R: BufRead> {
    reader: R,
    pending_cr: bool,
    pub read: u64,
}

impl<R: BufRead> UniversalLines<R> {
    pub fn new(reader: R) -> Self {
        UniversalLines {
            reader,
            pending_cr: false,
            read: 0,
        }
    }

    /// `file.readline()`: `""` at the end of the file; a line keeps its end as `\n`.
    pub fn readline(&mut self) -> Result<String, PyErr> {
        let mut bytes: Vec<u8> = vec![];
        loop {
            let buffer = self.reader.fill_buf().map_err(os_error)?;
            if buffer.is_empty() {
                break;
            }
            let byte = buffer[0];
            if self.pending_cr {
                self.pending_cr = false;
                if byte == b'\n' {
                    // the `\n` of a `\r\n` already ended the line
                    self.reader.consume(1);
                    self.read += 1;
                    continue;
                }
            }
            self.reader.consume(1);
            self.read += 1;
            match byte {
                b'\n' => {
                    bytes.push(b'\n');
                    break;
                }
                b'\r' => {
                    bytes.push(b'\n');
                    self.pending_cr = true;
                    break;
                }
                other => bytes.push(other),
            }
        }
        String::from_utf8(bytes).map_err(|_| {
            PyErr::Other(
                "UnicodeDecodeError",
                "'utf-8' codec can't decode bytes".to_owned(),
            )
        })
    }
}

fn os_error(error: std::io::Error) -> PyErr {
    PyErr::Other("OSError", error.to_string())
}

/// `PrintStats` (`:13-106`): For serial prints without inbuilt progress and estimated time left
/// reporting, this component tries to estimate those values
pub struct LinkPrintStats {
    pub model: Shared<Model>,
    pub data: Shared<PrintStatsData>,
    time: Clock,
}

impl LinkPrintStats {
    /// `__init__(model)` (`:19-28`)
    pub fn new(model: Shared<Model>) -> LinkPrintStats {
        LinkPrintStats::with_clock(model, Arc::new(time))
    }

    /// [`LinkPrintStats::new`] with its `time()` (difference 2).
    pub fn with_clock(model: Shared<Model>, time: Clock) -> LinkPrintStats {
        let data = Arc::new(Mutex::new(PrintStatsData {
            print_time: 0.0,
            segment_start: Some(time()),
            has_inbuilt_stats: false,
            total_gcode_count: 0,
            ..PrintStatsData::default()
        }));
        model.lock().unwrap().print_stats = Some(data.clone());
        LinkPrintStats { model, data, time }
    }

    fn data(&self) -> std::sync::MutexGuard<'_, PrintStatsData> {
        self.data.lock().unwrap()
    }

    /// `track_new_print(file_path, from_gcode_number=None)` (`:30-51`): Analyzes the file, to
    /// determine whether it contains progress and time reporting
    /// :param file_path: path of the file to analyze
    /// :param from_gcode_number: the number of gcode already printed to account for pp
    /// recoveries
    pub fn track_new_print(
        &self,
        file_path: &str,
        from_gcode_number: Option<i64>,
    ) -> Result<(), PyErr> {
        self.reset_stats();
        // `from_gcode_number or 0`
        self.data().start_gcode_number = from_gcode_number.unwrap_or(0);
        let file = std::fs::File::open(file_path).map_err(os_error)?;
        let mut lines = UniversalLines::new(BufReader::new(file));
        loop {
            let line = lines.readline()?;
            if line.is_empty() {
                break;
            }
            let gcode = get_gcode(&line);
            let mut data = self.data();
            if !gcode.is_empty() {
                data.total_gcode_count += 1;
            }
            if gcode.contains("M73") {
                data.has_inbuilt_stats = true;
                break;
            }
        }

        // log.info("New file analyzed. It %s inbuilt percent and time reporting.", ...)
        Ok(())
    }

    /// `reset_stats()` (`:53-57`): resets the tracked print stats
    pub fn reset_stats(&self) {
        let mut data = self.data();
        data.total_gcode_count = 0;
        data.print_time = 0.0;
        data.has_inbuilt_stats = false;
    }

    /// `end_time_segment()` (`:59-66`): Ends the current time segment and adds its length to the
    /// print time
    pub fn end_time_segment(&self) {
        let now = {
            let data = self.data();
            if data.segment_start.is_none() {
                return;
            }
            drop(data);
            (self.time)()
        };
        let mut data = self.data();
        if let Some(segment_start) = data.segment_start {
            data.print_time += now - segment_start;
        }
        data.segment_start = None;
    }

    /// `start_time_segment()` (`:68-72`): Starts a new time segment for the print time measuring
    pub fn start_time_segment(&self) {
        let now = (self.time)();
        self.data().segment_start = Some(now);
    }

    /// `get_stats(gcode_number)` (`:74-102`): Based on which gcode are we now processing and how
    /// long is the print running, estimates the progress and time left
    ///
    /// :param gcode_number: the gcode number being printed
    /// :return tuple containing the percentage and the estimated minutes remaining
    pub fn get_stats(&self, gcode_number: i64) -> Result<(i64, i64), PyErr> {
        self.end_time_segment();
        self.start_time_segment();

        let data = self.data().clone();
        let zero_division = || PyErr::Other("ZeroDivisionError", "division by zero".to_owned());
        let gcode_number_after_pp = gcode_number - data.start_gcode_number;
        if gcode_number_after_pp == 0 {
            return Err(zero_division());
        }
        let time_per_command = data.print_time / gcode_number_after_pp as f64;
        let total_gcodes_after_pp = data.total_gcode_count - data.start_gcode_number;
        let total_time = time_per_command * total_gcodes_after_pp as f64;
        let sec_remaining = total_time - data.print_time;
        let min_remaining = (sec_remaining / 60.0).round_ties_even() as i64;
        // log.debug("sec: %s, min: %s}, print_time: %s", ...)
        if data.total_gcode_count == 0 {
            return Err(zero_division());
        }
        let fraction_done = gcode_number as f64 / data.total_gcode_count as f64;
        let percent_done = (fraction_done * 100.0).round_ties_even() as i64;

        // log.debug("Print stats: %s%% done,  %s", percent_done, min_remaining)

        if gcode_number == data.total_gcode_count - TAIL_COMMANDS {
            return Ok((100, min_remaining));
        }
        Ok((percent_done, min_remaining))
    }

    /// `get_time_printing()` (`:104-106`): Returns for how long was the print running
    pub fn get_time_printing(&self) -> Result<f64, PyErr> {
        let (print_time, segment_start) = {
            let data = self.data();
            (data.print_time, data.segment_start)
        };
        let Some(segment_start) = segment_start else {
            return Err(PyErr::TypeError(
                "unsupported operand type(s) for -: 'float' and 'NoneType'".to_owned(),
            ));
        };
        Ok(print_time + ((self.time)() - segment_start))
    }
}

#[cfg(test)]
mod tests;
