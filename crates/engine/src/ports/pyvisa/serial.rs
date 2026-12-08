//! pyvisa-py `serial.py` `SerialSession` ("A serial Session that uses PySerial to do the low level
//! communication"): `after_parsing`, `read`, `write`, `close` and the baud rate attribute. PySerial
//! 3.5 is the port in `ports/octoprint` (`serialposix.rs`, `serialwin32.rs`).

use super::Error;
use super::constants::{
    PYSERIAL_BAUDRATE, SerialTermination, VI_ATTR_ASRL_END_IN_DEFAULT,
    VI_ATTR_ASRL_END_OUT_DEFAULT, VI_ATTR_SEND_END_EN_DEFAULT, VI_ATTR_SUPPRESS_END_EN_DEFAULT,
    VI_ATTR_TERMCHAR_DEFAULT, VI_ATTR_TERMCHAR_EN_DEFAULT, VI_ATTR_TMO_VALUE_DEFAULT, VI_ERROR_TMO,
    VI_SUCCESS,
};
use super::sessions::{self, Chunk};
pub use crate::ports::octoprint::comm::SerialError;
use crate::ports::octoprint::serial::Serial;

/// pyserial's exception as pyvisa-py lets it through: its type and text.
fn os(e: SerialError) -> Error {
    Error::Os(format!("{}: {}", e.type_name, e.message))
}

/// `end_indicator_checker`: whether a piece read ends the message.
type Checker = Box<dyn Fn(&[u8]) -> bool>;

/// What the session calls on its pyserial port: `read(size)`, `write(data)`, the `baudrate`
/// setter and `close()`. The agent's is pyserial's stand-in ([`Serial`]); the audit's scenarios
/// run over a test one (a raw pseudo terminal), which that stand-in cannot open.
pub trait PySerial {
    fn read(&self, size: usize) -> Result<Vec<u8>, SerialError>;
    fn write(&self, data: &[u8]) -> Result<usize, SerialError>;
    fn set_baudrate(&self, baudrate: i64) -> Result<(), SerialError>;
    fn close(&self);
}

impl PySerial for Serial {
    fn read(&self, size: usize) -> Result<Vec<u8>, SerialError> {
        Serial::read(self, size)
    }
    fn write(&self, data: &[u8]) -> Result<usize, SerialError> {
        Serial::write(self, data)
    }
    fn set_baudrate(&self, baudrate: i64) -> Result<(), SerialError> {
        Serial::set_baudrate(self, baudrate)
    }
    fn close(&self) {
        Serial::close(self)
    }
}

/// The session: its pyserial port (`self.interface`) and the attributes `after_parsing` sets.
pub struct SerialSession {
    interface: Box<dyn PySerial>,
    /// `self.timeout`, seconds or `None`.
    pub timeout: Option<f64>,
    pub asrl_end_in: SerialTermination,
    pub asrl_end_out: SerialTermination,
    pub send_end_en: bool,
    pub termchar: u8,
    pub termchar_en: bool,
    pub suppress_end_en: bool,
}

impl SerialSession {
    /// `Session.__init__` (the timeout first, while there is no `interface`) then `after_parsing`:
    /// `serial.serial_for_url(port, timeout=self.timeout, write_timeout=self.timeout)`. On Windows a
    /// board without `://` is `"COM" + port`. pyserial's URLs (`loop://`, `socket://`, …) are not
    /// covered.
    pub fn open(board: &str) -> Result<Self, Error> {
        let timeout = sessions::timeout_from_visa(VI_ATTR_TMO_VALUE_DEFAULT);
        if board.contains("://") {
            return Err(Error::NotCovered(format!(
                "pyserial's URL {board} is not covered by this port"
            )));
        }
        let port = if cfg!(windows) {
            format!("COM{board}")
        } else {
            board.to_owned()
        };
        // `serial_for_url(url, ...)` with no `://`: `Serial(url, **kwargs)`, which opens at once
        let interface = Serial::new(PYSERIAL_BAUDRATE, timeout, timeout, None).map_err(os)?;
        interface.set_port(&port);
        interface.open().map_err(os)?;
        Ok(SerialSession::with_interface(Box::new(interface), timeout))
    }

    /// The attributes `after_parsing` sets, over a pyserial port already open with `timeout`.
    pub fn with_interface(interface: Box<dyn PySerial>, timeout: Option<f64>) -> Self {
        SerialSession {
            interface,
            timeout,
            asrl_end_in: VI_ATTR_ASRL_END_IN_DEFAULT,
            asrl_end_out: VI_ATTR_ASRL_END_OUT_DEFAULT,
            send_end_en: VI_ATTR_SEND_END_EN_DEFAULT,
            termchar: VI_ATTR_TERMCHAR_DEFAULT,
            termchar_en: VI_ATTR_TERMCHAR_EN_DEFAULT,
            suppress_end_en: VI_ATTR_SUPPRESS_END_EN_DEFAULT,
        }
    }

    /// `_set_attribute(VI_ATTR_ASRL_BAUD, value)`: `self.interface.baudrate = attribute_state`.
    pub fn set_baud_rate(&mut self, baud_rate: u32) -> Result<(), Error> {
        self.interface
            .set_baudrate(i64::from(baud_rate))
            .map_err(os)
    }

    /// `close()`.
    pub fn close(&mut self) {
        self.interface.close();
    }

    /// `read(count)`: one byte at a time (`self.interface.read(1)`), ended as `VI_ATTR_ASRL_END_IN`
    /// says, through `Session._read`.
    pub fn read(&mut self, count: usize) -> Result<(Vec<u8>, i32), Error> {
        let end_in = self.asrl_end_in;
        let suppress_end_en = self.suppress_end_en;
        let end_char = self.termchar;
        let checker: Checker = match end_in {
            SerialTermination::None => Box::new(|_| false),
            SerialTermination::TerminationChar => {
                Box::new(move |current: &[u8]| current.last() == Some(&end_char))
            }
            other => {
                return Err(Error::NotCovered(format!(
                    "VI_ATTR_ASRL_END_IN {other:?} is not covered by this port"
                )));
            }
        };
        let interface = self.interface.as_ref();
        // pyserial's `read` returns what came before its timeout, empty when nothing did; the
        // `SerialTimeoutException` pyvisa-py catches is never raised by it
        let mut reader = || interface.read(1).map(Chunk::Bytes).map_err(os);
        sessions::read(
            self.timeout,
            &mut reader,
            count,
            checker.as_ref(),
            suppress_end_en,
            None,
            false,
        )
    }

    /// `write(data)`: `VI_ATTR_ASRL_END_OUT` `none` sends the data as it is; pyserial's write
    /// timeout is `VI_ERROR_TMO`.
    pub fn write(&mut self, data: &[u8]) -> Result<(usize, i32), Error> {
        if self.asrl_end_out != SerialTermination::None {
            return Err(Error::NotCovered(format!(
                "VI_ATTR_ASRL_END_OUT {:?} is not covered by this port",
                self.asrl_end_out
            )));
        }
        match self.interface.write(data) {
            Ok(count) => Ok((count, VI_SUCCESS)),
            Err(e) if e.type_name == "SerialTimeoutException" => Ok((0, VI_ERROR_TMO)),
            Err(e) => Err(os(e)),
        }
    }
}
