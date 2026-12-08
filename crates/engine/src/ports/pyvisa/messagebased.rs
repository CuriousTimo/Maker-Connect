//! pyvisa `resources/messagebased.py` `MessageBasedResource` ("Base class for resources that use
//! message based communication") over a pyvisa-py session, opened as `highlevel.py`
//! `ResourceManager.open_resource` opens one: `write`, `write_raw`, `read`, `_read_raw`, `query`
//! and the `read_termination` property.

use super::constants::{
    CHUNK_SIZE, LF, OPEN_TIMEOUT, QUERY_DELAY, READ_TERMINATION, VI_ERROR_NSUP_ATTR_STATE,
    VI_SUCCESS_MAX_CNT, WRITE_TERMINATION,
};
use super::rname::{self, ResourceName};
use super::serial::SerialSession;
use super::tcpip::TcpipSocketSession;
use super::{Error, handle_return_value};

/// The session under the resource (`Session.get_session_class` by the parsed name).
pub enum Session {
    TcpipSocket(TcpipSocketSession),
    Serial(SerialSession),
}

impl Session {
    /// `visalib.read(session, count)`.
    fn read(&mut self, count: usize) -> Result<(Vec<u8>, i32), Error> {
        let (data, status) = match self {
            Session::TcpipSocket(s) => s.read(count)?,
            Session::Serial(s) => s.read(count)?,
        };
        Ok((data, handle_return_value(status)?))
    }

    /// `visalib.write(session, data)`.
    fn write(&mut self, data: &[u8]) -> Result<usize, Error> {
        let (count, status) = match self {
            Session::TcpipSocket(s) => s.write(data)?,
            Session::Serial(s) => s.write(data)?,
        };
        handle_return_value(status)?;
        Ok(count)
    }

    /// `set_visa_attribute(VI_ATTR_TERMCHAR, value)` and `(VI_ATTR_TERMCHAR_EN, enabled)`: a value
    /// beyond a `ViUInt8` is `VI_ERROR_NSUP_ATTR_STATE` (`sessions.py` `_integer_attribute_ranges`).
    fn set_termchar(&mut self, value: u32, enabled: bool) -> Result<(), Error> {
        let value = u8::try_from(value).map_err(|_| Error::Visa(VI_ERROR_NSUP_ATTR_STATE))?;
        match self {
            Session::TcpipSocket(s) => (s.termchar, s.termchar_en) = (value, enabled),
            Session::Serial(s) => (s.termchar, s.termchar_en) = (value, enabled),
        }
        Ok(())
    }

    fn close(&mut self) {
        match self {
            Session::TcpipSocket(s) => s.close(),
            Session::Serial(s) => s.close(),
        }
    }
}

/// A message-based resource as `open_resource` returns it, with pyvisa's defaults.
pub struct MessageBasedResource {
    pub session: Session,
    /// `_read_termination`
    read_termination: Option<String>,
    /// `_write_termination`
    write_termination: String,
    /// `chunk_size`
    pub chunk_size: usize,
    /// `query_delay`, seconds
    pub query_delay: f64,
}

/// `ResourceManager.open_resource(resource_name)` with its defaults (`access_mode` no lock,
/// `open_timeout = VI_TMO_IMMEDIATE`, no kwargs): the name parsed, the session opened.
pub fn open_resource(resource_name: &str) -> Result<MessageBasedResource, Error> {
    let session = match rname::from_string(resource_name)? {
        ResourceName::TcpipSocket {
            host_address, port, ..
        } => {
            // `int(self.parsed.port)`: checked 0..=65535 by the parse
            let port = rname::py_int(&port)
                .and_then(|p| u16::try_from(p).ok())
                .unwrap_or(0);
            Session::TcpipSocket(TcpipSocketSession::open(
                &host_address,
                port,
                Some(OPEN_TIMEOUT),
            )?)
        }
        ResourceName::AsrlInstr { board } => Session::Serial(SerialSession::open(&board)?),
    };
    Ok(MessageBasedResource::with_session(session))
}

impl MessageBasedResource {
    /// The resource with pyvisa's defaults over an open session.
    pub fn with_session(session: Session) -> Self {
        MessageBasedResource {
            session,
            read_termination: READ_TERMINATION.map(str::to_owned),
            write_termination: WRITE_TERMINATION.to_owned(),
            chunk_size: CHUNK_SIZE,
            query_delay: QUERY_DELAY,
        }
    }

    /// `read_termination`.
    pub fn read_termination(&self) -> Option<&str> {
        self.read_termination.as_deref()
    }

    /// `read_termination = value`: its last character is the session's termination character
    /// ("the rest is just used for verification after each read operation"); none (or empty)
    /// gives the termination character back its default, LF, and turns it off.
    pub fn set_read_termination(&mut self, value: Option<&str>) -> Result<(), Error> {
        match value.filter(|v| !v.is_empty()) {
            Some(v) => {
                let last_char = v.chars().last().unwrap();
                let rest = &v[..v.len() - last_char.len_utf8()];
                if rest.contains(last_char) {
                    return Err(Error::Value(
                        "ambiguous ending in termination characters".to_owned(),
                    ));
                }
                self.session.set_termchar(u32::from(last_char), true)?;
            }
            // "The termchar is also used in VI_ATTR_ASRL_END_IN (for serial termination) so
            // return it to its default."
            None => self
                .session
                .set_termchar(u32::from(LF.chars().next().unwrap()), false)?,
        }
        self.read_termination = value.map(str::to_owned);
        Ok(())
    }

    /// `write_termination`.
    pub fn write_termination(&self) -> &str {
        &self.write_termination
    }

    /// `write_termination = value`.
    pub fn set_write_termination(&mut self, value: &str) {
        self.write_termination = value.to_owned();
    }

    /// `write_raw(message)`: "Write a byte message to the device."
    pub fn write_raw(&mut self, message: &[u8]) -> Result<usize, Error> {
        self.session.write(message)
    }

    /// `write(message)`: "The write_termination is always appended to it." Encoded `ascii`.
    pub fn write(&mut self, message: &str) -> Result<usize, Error> {
        let term = self.write_termination.clone();
        let mut message = message.to_owned();
        if !term.is_empty() {
            // `warnings.warn("write message already ends with termination characters")`: not
            // passed on
            message += &term;
        }
        let bytes = encode_ascii(&message)?;
        self.write_raw(&bytes)
    }

    /// `_read_raw(size)`: reads of `chunk_size` while the session answers `VI_SUCCESS_MAX_CNT`.
    pub fn read_raw(&mut self, size: Option<usize>) -> Result<Vec<u8>, Error> {
        let size = size.unwrap_or(self.chunk_size);
        let loop_status = VI_SUCCESS_MAX_CNT;
        let mut ret = Vec::new();
        let mut status = loop_status;
        while status == loop_status {
            // `logger.debug(...)` before and on an exception: not passed on
            let (chunk, s) = self.session.read(size)?;
            status = s;
            ret.extend_from_slice(&chunk);
        }
        Ok(ret)
    }

    /// `read()`: "Read a string from the device." Decoded `ascii`; the read termination taken off
    /// when the message ends with it, else the message as it is (with a warning).
    pub fn read(&mut self) -> Result<String, Error> {
        let message = decode_ascii(&self.read_raw(None)?)?;
        let Some(termination) = self.read_termination.as_deref().filter(|t| !t.is_empty()) else {
            return Ok(message);
        };
        if !message.ends_with(termination) {
            // `warnings.warn("read string doesn't end with termination characters")`: not passed on
            return Ok(message);
        }
        Ok(message[..message.len() - termination.len()].to_owned())
    }

    /// `query(message)`: "A combination of write(message) and read()", with `query_delay` between.
    pub fn query(&mut self, message: &str) -> Result<String, Error> {
        self.write(message)?;
        let delay = self.query_delay;
        if delay > 0.0 {
            std::thread::sleep(std::time::Duration::from_secs_f64(delay));
        }
        self.read()
    }

    /// `close()`.
    pub fn close(&mut self) {
        self.session.close();
    }
}

/// `'\xe9'`, `'€'`, `'\U0001f600'`: a character as Python's `UnicodeEncodeError` names it.
fn py_char(c: char) -> String {
    let n = u32::from(c);
    if n < 0x100 {
        format!("\\x{n:02x}")
    } else if n < 0x10000 {
        format!("\\u{n:04x}")
    } else {
        format!("\\U{n:08x}")
    }
}

/// `str.encode("ascii")`, or Python's `UnicodeEncodeError` message: a run of characters it cannot
/// encode is named as one.
pub fn encode_ascii(s: &str) -> Result<Vec<u8>, Error> {
    let chars: Vec<char> = s.chars().collect();
    if let Some(start) = chars.iter().position(|c| !c.is_ascii()) {
        let end = chars[start..]
            .iter()
            .position(char::is_ascii)
            .map_or(chars.len(), |n| start + n);
        let message = if end - start == 1 {
            format!(
                "'ascii' codec can't encode character '{}' in position {start}: ordinal not in range(128)",
                py_char(chars[start])
            )
        } else {
            format!(
                "'ascii' codec can't encode characters in position {start}-{}: ordinal not in range(128)",
                end - 1
            )
        };
        return Err(Error::Unicode(message));
    }
    Ok(s.as_bytes().to_vec())
}

/// `bytes.decode("ascii")`, or Python's `UnicodeDecodeError` message for the first byte it
/// cannot decode.
pub fn decode_ascii(b: &[u8]) -> Result<String, Error> {
    if let Some(position) = b.iter().position(|c| !c.is_ascii()) {
        return Err(Error::Unicode(format!(
            "'ascii' codec can't decode byte 0x{:02x} in position {position}: ordinal not in range(128)",
            b[position]
        )));
    }
    Ok(String::from_utf8_lossy(b).into_owned())
}
