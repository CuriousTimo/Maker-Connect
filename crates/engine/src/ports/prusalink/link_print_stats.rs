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

use std::io::{BufRead, BufReader, Read};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};

use maker_connect_gcode_metadata::py::PyErr;

use super::consts::TAIL_COMMANDS;
use super::heap::Shared;
use super::model::Model;
use super::module_data_classes::PrintStatsData;
use super::util::{get_gcode, time};

/// `time()` (difference 2)
pub type Clock = Arc<dyn Fn() -> f64 + Send + Sync>;

/// CPython's `TextIOWrapper._CHUNK_SIZE`: the bytes a text file decodes at a time.
const CHUNK_SIZE: usize = 8192;

/// Python's text file iteration (`for line in gcode_file`, CPython 3.9's `TextIOWrapper` with
/// `encoding='utf-8'`, `newline=None`): the file is read and decoded `CHUNK_SIZE` bytes at a time
/// (an undecodable byte raises `UnicodeDecodeError` when its chunk is read, before the lines in
/// front of it in that chunk are returned); `\r\n` and `\r` become `\n` (a `\r` at a chunk's end
/// waits for the next chunk). `read` counts the bytes of the lines returned.
pub struct UniversalLines<R: BufRead> {
    reader: R,
    /// decoded characters not yet returned, each with the bytes it stands for
    decoded: std::collections::VecDeque<(char, u8)>,
    /// the start of a UTF-8 sequence the chunk ended in
    pending_bytes: Vec<u8>,
    pending_cr: bool,
    eof: bool,
    pub read: u64,
}

impl<R: BufRead> UniversalLines<R> {
    pub fn new(reader: R) -> Self {
        UniversalLines {
            reader,
            decoded: Default::default(),
            pending_bytes: vec![],
            pending_cr: false,
            eof: false,
            read: 0,
        }
    }

    /// `file.readline()`: `""` at the end of the file; a line keeps its end as `\n`.
    pub fn readline(&mut self) -> Result<String, PyErr> {
        loop {
            let end = self.decoded.iter().position(|(c, _)| *c == '\n');
            if end.is_some() || self.eof {
                let take = end.map_or(self.decoded.len(), |i| i + 1);
                let mut line = String::new();
                for (c, width) in self.decoded.drain(..take) {
                    line.push(c);
                    self.read += u64::from(width);
                }
                return Ok(line);
            }
            self.read_chunk()?;
        }
    }

    /// `_read_chunk()`: `decoder.decode(input_chunk, eof)` of the next `CHUNK_SIZE` bytes.
    fn read_chunk(&mut self) -> Result<(), PyErr> {
        let mut chunk = vec![];
        (&mut self.reader)
            .take(CHUNK_SIZE as u64)
            .read_to_end(&mut chunk)
            .map_err(os_error)?;
        let fin = chunk.is_empty();
        self.eof = fin;
        // the UTF-8 decoder (`codecs.BufferedIncrementalDecoder`: `self.buffer + input`)
        let mut data = std::mem::take(&mut self.pending_bytes);
        data.extend_from_slice(&chunk);
        let text = match std::str::from_utf8(&data) {
            Ok(text) => text,
            Err(error) if error.error_len().is_none() && !fin => {
                let start = error.valid_up_to();
                self.pending_bytes = data[start..].to_vec();
                std::str::from_utf8(&data[..start]).unwrap()
            }
            Err(error) => return Err(unicode_decode_error(&data, error)),
        };
        // `IncrementalNewlineDecoder.decode(output, final)`
        let mut chars: Vec<(char, u8)> = vec![];
        if self.pending_cr && (!text.is_empty() || fin) {
            chars.push(('\r', 1));
            self.pending_cr = false;
        }
        chars.extend(text.chars().map(|c| (c, c.len_utf8() as u8)));
        if !fin && chars.last().is_some_and(|(c, _)| *c == '\r') {
            chars.pop();
            self.pending_cr = true;
        }
        let mut chars = chars.into_iter().peekable();
        while let Some((c, width)) = chars.next() {
            if c == '\r' {
                if chars.peek().is_some_and(|(next, _)| *next == '\n') {
                    chars.next();
                    self.decoded.push_back(('\n', 2));
                } else {
                    self.decoded.push_back(('\n', 1));
                }
            } else {
                self.decoded.push_back((c, width));
            }
        }
        Ok(())
    }
}

/// `bytes.decode()` (UTF-8, strict): CPython's `UnicodeDecodeError` with its message.
pub fn utf8_decode(data: &[u8]) -> Result<String, PyErr> {
    std::str::from_utf8(data)
        .map(str::to_owned)
        .map_err(|error| unicode_decode_error(data, error))
}

/// The `UnicodeDecodeError` CPython's UTF-8 decoder raises at the end of the data.
fn unicode_decode_error(data: &[u8], error: std::str::Utf8Error) -> PyErr {
    let start = error.valid_up_to();
    let (end, reason) = match error.error_len() {
        None => (data.len(), "unexpected end of data"),
        Some(len) => {
            let first = data[start];
            let reason = if (0x80..=0xC1).contains(&first) || first >= 0xF5 {
                "invalid start byte"
            } else {
                "invalid continuation byte"
            };
            (start + len, reason)
        }
    };
    let message = if end - start == 1 {
        format!(
            "'utf-8' codec can't decode byte 0x{:02x} in position {start}: {reason}",
            data[start]
        )
    } else {
        format!(
            "'utf-8' codec can't decode bytes in position {start}-{}: {reason}",
            end - 1
        )
    };
    PyErr::Other("UnicodeDecodeError", message)
}

fn os_error(error: std::io::Error) -> PyErr {
    PyErr::Other("OSError", error.to_string())
}

/// The `OSError` of `open(path)` or `os.stat(path)`: its subclass by the errno, and
/// `[Errno N] strerror: 'path'`.
/// ponytail: the path as `'path'`, not `repr()` (a path with a quote or an escape); add when a
/// case needs it.
pub fn path_error(error: std::io::Error, path: &str) -> PyErr {
    let Some(errno) = error.raw_os_error() else {
        return os_error(error);
    };
    let class = match error.kind() {
        std::io::ErrorKind::NotFound => "FileNotFoundError",
        std::io::ErrorKind::PermissionDenied => "PermissionError",
        std::io::ErrorKind::IsADirectory => "IsADirectoryError",
        std::io::ErrorKind::NotADirectory => "NotADirectoryError",
        _ => "OSError",
    };
    let text = error.to_string();
    let strerror = text
        .strip_suffix(&format!(" (os error {errno})"))
        .unwrap_or(&text);
    PyErr::Other(class, format!("[Errno {errno}] {strerror}: '{path}'"))
}

/// `PrintStats` (`:13-106`): For serial prints without inbuilt progress and estimated time left
/// reporting, this component tries to estimate those values
pub struct LinkPrintStats {
    pub model: Shared<Model>,
    pub data: Shared<PrintStatsData>,
    time: Clock,
    /// `print_time` is Python's int `0` (`reset_stats`) rather than a float (the model's coerced
    /// `0.0`, or a sum with `time()`): `0 / 0` says "division by zero", `0.0 / 0` "float division
    /// by zero".
    print_time_is_int: std::sync::atomic::AtomicBool,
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
        LinkPrintStats {
            model,
            data,
            time,
            print_time_is_int: false.into(),
        }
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
        let file = std::fs::File::open(file_path).map_err(|e| path_error(e, file_path))?;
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
        self.print_time_is_int.store(true, Relaxed);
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
            self.print_time_is_int.store(false, Relaxed);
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
            if !self.print_time_is_int.load(Relaxed) {
                return Err(PyErr::Other(
                    "ZeroDivisionError",
                    "float division by zero".to_owned(),
                ));
            }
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
        let print_time = self.data().print_time;
        // `time()` runs before `- self.data.segment_start` raises on `None`
        let now = (self.time)();
        let Some(segment_start) = self.data().segment_start else {
            return Err(PyErr::TypeError(
                "unsupported operand type(s) for -: 'float' and 'NoneType'".to_owned(),
            ));
        };
        Ok(print_time + (now - segment_start))
    }
}

#[cfg(test)]
mod tests;
