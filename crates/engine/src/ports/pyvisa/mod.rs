//! The general SCPI framework (#319; `docs/design/prusa-sdk-extension.md`, part 14): a port of
//! **pyvisa-py** (github.com/pyvisa/pyvisa-py, commit `4a241ee55fedf4fad3c089ae39c6174f2c34c208`, in
//! `reference/pyvisa-py`; MIT, "Copyright (c) 2014 PyVISA-py Authors and contributors") and, where
//! pyvisa-py stands on it, of **pyvisa** (github.com/pyvisa/pyvisa, commit
//! `a2997728d484764fbd13c0157e4a98a74ceba103`, in `reference/pyvisa`; MIT, "Copyright (c) 2005-2024
//! PyVISA Authors and contributors"): the resource's defaults, `write`, `read` and `query`. The owner
//! chose pyvisa-py (2026-12-08). Audit: `docs/audits/scpi.md`, `scripts/scpi-audit-check.py`.
//!
//! | reference | here |
//! |---|---|
//! | pyvisa `constants.py` (`VI_SUCCESS_TERM_CHAR`, `VI_SUCCESS_MAX_CNT`, `VI_ERROR_*`, `VI_TMO_*`), `errors.py` `VisaIOError` | [`constants`] |
//! | pyvisa `attributes.py` defaults (`VI_ATTR_TMO_VALUE` 2000, `VI_ATTR_TERMCHAR` 0x0A, `VI_ATTR_TERMCHAR_EN` False, `VI_ATTR_SUPPRESS_END_EN` False, `VI_ATTR_SEND_END_EN` True, `VI_ATTR_ASRL_END_IN`, `VI_ATTR_ASRL_END_OUT`) | [`constants`] |
//! | pyvisa `rname.py` `from_string`, `from_parts`, `ASRLInstr`, `TCPIPSocket`, `InvalidResourceName` | [`rname`] |
//! | pyvisa-py `sessions.py` `Session.__init__` (the timeout), `_read`, `_set_timeout` | [`sessions`] |
//! | pyvisa-py `tcpip.py` `TCPIPSocketSession` (`after_parsing`, `_connect`, `read`, `write`, `close`), `common.py` `connect_timeout` | [`tcpip`] |
//! | pyvisa-py `serial.py` `SerialSession` (`after_parsing`, `read`, `write`, `close`, `VI_ATTR_ASRL_BAUD`) | [`serial`] |
//! | pyvisa `resources/messagebased.py` `MessageBasedResource` (`write`, `write_raw`, `read`, `_read_raw`, `query`, `read_termination`), `highlevel.py` `open_resource` | [`messagebased`] |
//!
//! Where ours differs (each in the audit):
//! - pyserial 3.5 is stood for by the port in `ports/octoprint` (`serialposix.rs`, `serialwin32.rs`,
//!   owner's approval M5) with its own listed differences.
//! - `select.select` is `poll(2)` on Unix (as `serialposix.rs` difference 3) and WinSock's `select`
//!   on Windows; a host name is resolved by the OS's resolver through Rust's `ToSocketAddrs`, its
//!   first IPv4 address taken (CPython's `AF_INET` socket asks `getaddrinfo` for IPv4 only).
//! - A Python exception that pyvisa-py does not catch (an OS error of `send`/`recv`, pyserial's
//!   `SerialException`, `UnicodeDecodeError`) is [`Error::Os`] or [`Error::Unicode`] with the text;
//!   the OS's texts are Rust's, not Python's.
//! - `warnings.warn` and pyvisa's `logger.debug` are not passed on (the engine has no log).
//!
//! Not covered (USBTMC, VXI-11, HiSLIP, VICP, GPIB, Prologix, `TCPIP::…::INSTR`, pyserial's URLs,
//! events, locks, `clear`, `flush`, `read_stb`, `assert_trigger`, binary and ASCII value transfers):
//! the audit's list. Nothing here is model-specific: profiles per model come later, each from its
//! maker's manual.

pub mod constants;
pub mod messagebased;
pub mod port;
pub mod rname;
pub mod serial;
pub mod sessions;
pub mod tcpip;
#[cfg(test)]
mod tests;

pub use port::Scpi;

/// What a call can end in: pyvisa's exceptions, by the class pyvisa raises.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// `VisaIOError(error_code)`: a negative status code (`highlevel.py` `handle_return_value`).
    Visa(i32),
    /// `rname.InvalidResourceName`, its message.
    InvalidResourceName(String),
    /// `ValueError` with its message (`read_termination`'s "ambiguous ending").
    Value(String),
    /// `UnicodeEncodeError` / `UnicodeDecodeError` of the `ascii` codec, Python's message.
    Unicode(String),
    /// An exception pyvisa-py lets through (an OS error, pyserial's `SerialException`): its text.
    Os(String),
    /// A resource or a call this port does not cover (the audit's list).
    NotCovered(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Visa(code) => f.write_str(&constants::visa_io_error(*code)),
            Error::InvalidResourceName(m)
            | Error::Value(m)
            | Error::Unicode(m)
            | Error::Os(m)
            | Error::NotCovered(m) => f.write_str(m),
        }
    }
}

/// pyvisa-py's `handle_return_value`: a negative status raises `VisaIOError`, any other is
/// returned (the warnings it may log are not kept).
pub fn handle_return_value(status: i32) -> Result<i32, Error> {
    if status < 0 {
        Err(Error::Visa(status))
    } else {
        Ok(status)
    }
}
