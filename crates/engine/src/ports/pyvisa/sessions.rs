//! pyvisa-py `sessions.py` `Session`: what the two sessions here share. The timeout as
//! `Session.__init__` sets it (`set_attribute(VI_ATTR_TMO_VALUE, 2000)` through `_set_timeout`), and
//! `_read`, the read loop of the serial session. (`_get_timeout` is not ported: nothing reads the
//! timeout back.)

use super::Error;
use super::constants::{
    VI_ERROR_TMO, VI_SUCCESS, VI_SUCCESS_MAX_CNT, VI_SUCCESS_TERM_CHAR, VI_TMO_IMMEDIATE,
    VI_TMO_INFINITE,
};

/// `time.time()`: seconds since the epoch, as a float.
pub fn time() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

/// `_set_timeout(attribute, value)`: "In Python we store it as either None (VI_TMO_INFINITE), 0
/// (VI_TMO_IMMEDIATE) or as a floating point number in seconds."
pub fn timeout_from_visa(value: u32) -> Option<f64> {
    if value == VI_TMO_INFINITE {
        None
    } else if value == VI_TMO_IMMEDIATE {
        Some(0.0)
    } else {
        Some(f64::from(value) / 1000.0)
    }
}

/// What `_read`'s `reader` gives: one or more bytes, nothing, or pyvisa-py's `timeout_exception`.
pub enum Chunk {
    Bytes(Vec<u8>),
    Timeout,
}

/// `Session._read(reader, count, end_indicator_checker, suppress_end_en, termination_char,
/// termination_char_en, timeout_exception)`: "Reads data from device or interface synchronously."
/// An exception the reader raises that is not the timeout's is `Err`.
pub fn read(
    timeout: Option<f64>,
    reader: &mut dyn FnMut() -> Result<Chunk, Error>,
    count: usize,
    end_indicator_checker: &dyn Fn(&[u8]) -> bool,
    suppress_end_en: bool,
    termination_char: Option<u8>,
    termination_char_en: bool,
) -> Result<(Vec<u8>, i32), Error> {
    // "Turn the termination_char store as an int in VISA attribute in a byte"
    let term_char: Vec<u8> = termination_char.map(|c| vec![c]).unwrap_or_default();

    let finish_time = timeout.map(|t| time() + t);
    let mut out: Vec<u8> = Vec::new();
    loop {
        let current = match reader()? {
            Chunk::Bytes(b) => b,
            Chunk::Timeout => return Ok((out, VI_ERROR_TMO)),
        };

        if !current.is_empty() {
            out.extend_from_slice(&current);
            let end_indicator_received = end_indicator_checker(&current);
            if end_indicator_received && !suppress_end_en {
                // RULE 6.1.1
                return Ok((out, VI_SUCCESS));
            } else if termination_char_en && contains(&current, &term_char) {
                // RULE 6.1.2
                // "Return everything up to and including the termination character"
                let index = find(&out, &term_char).unwrap();
                out.truncate(index + 1);
                return Ok((out, VI_SUCCESS_TERM_CHAR));
            } else if out.len() >= count {
                // RULE 6.1.3
                // "Return at most the number of bytes requested"
                out.truncate(count);
                return Ok((out, VI_SUCCESS_MAX_CNT));
            }
        }

        // `if finish_time and time.time() > finish_time`
        if let Some(finish) = finish_time
            && finish != 0.0
            && time() > finish
        {
            return Ok((out, VI_ERROR_TMO));
        }
    }
}

/// Python's `needle in haystack` for bytes (`b"" in x` is True).
pub fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    find(haystack, needle).is_some()
}

/// Python's `bytes.index(needle)`, `None` for its `ValueError`.
pub fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}
