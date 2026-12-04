//! `brother_ql/backends/network.py` (brother_ql 0dee94b): `BrotherQLBackendNetwork`, raw TCP
//! (port 9100 unless given).
//!
//! brother_ql: Copyright (c) Philipp Klaus, GPL-3.0-or-later (`reference/brother_ql/LICENSE`).
//!
//! Python's `socket` stands on the OS's sockets; here `std::net` does. Not ported:
//! `list_available_devices` (`network.py:15`: `raise NotImplementedError()`), the strategies
//! `try_twice` and `select` (`self.strategy = 'socket_timeout'` is fixed, `network.py:41`), and an
//! `os.open()` handle as the device (`network.py:63`).

use super::generic::BrotherQLBackend;
use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

/// The Python exception an OS error is (`OSError` subclasses by errno), as `Type: message`:
/// `[Errno n] strerror`, the text Rust's `io::Error` gives before ` (os error n)`.
pub(crate) fn oserror(e: std::io::Error) -> String {
    let name = match e.kind() {
        ErrorKind::ConnectionRefused => "ConnectionRefusedError",
        ErrorKind::ConnectionReset => "ConnectionResetError",
        ErrorKind::BrokenPipe => "BrokenPipeError",
        ErrorKind::TimedOut | ErrorKind::WouldBlock => "TimeoutError",
        _ => "OSError",
    };
    match e.raw_os_error() {
        Some(n) => {
            let text = e.to_string();
            let text = text
                .strip_suffix(&format!(" (os error {n})"))
                .unwrap_or(&text)
                .to_owned();
            format!("{name}: [Errno {n}] {text}")
        }
        None => format!("{name}: {e}"),
    }
}

/// `BrotherQLBackendNetwork` (`network.py:28`).
pub struct BrotherQLBackendNetwork {
    s: TcpStream,
    /// `self.read_timeout = 0.01` (`network.py:39`), seconds.
    read_timeout: Duration,
}

impl BrotherQLBackendNetwork {
    /// `__init__(device_specifier)` with a string (`network.py:33-61`).
    pub fn new(device_specifier: &str) -> Result<Self, String> {
        let spec = device_specifier
            .strip_prefix("tcp://")
            .unwrap_or(device_specifier);
        let (host, port) = match spec.split_once(':') {
            Some((host, port)) => (
                host,
                // int(port): Python's message for a value that is not an int.
                port.parse::<u16>().map_err(|_| {
                    format!("ValueError: invalid literal for int() with base 10: '{port}'")
                })?,
            ),
            None => (spec, 9100),
        };
        // socket.socket(AF_INET, SOCK_STREAM).connect((host, port)): the first IPv4 address of
        // the host, no timeout yet (settimeout comes after the connect). A name that does not
        // resolve is `socket.gaierror`; its text is the OS's (not compared).
        let addr = (host, port)
            .to_socket_addrs()
            .map_err(|e| format!("gaierror: {e}"))?
            .find(|a| a.is_ipv4())
            .ok_or_else(|| "gaierror: no IPv4 address".to_owned())?;
        let s = TcpStream::connect(addr).map_err(oserror)?;
        s.set_nodelay(true).map_err(oserror)?;
        let read_timeout = Duration::from_millis(10);
        // self.s.settimeout(self.read_timeout)
        s.set_read_timeout(Some(read_timeout)).map_err(oserror)?;
        s.set_write_timeout(Some(read_timeout)).map_err(oserror)?;
        Ok(BrotherQLBackendNetwork { s, read_timeout })
    }
}

impl BrotherQLBackend for BrotherQLBackendNetwork {
    /// `_write` (`network.py:68-71`): `settimeout(10)`, `sendall`, `settimeout(read_timeout)`.
    /// Python's `sendall` timeout is the whole send's (since 3.5), so the deadline is kept
    /// across the writes.
    fn _write(&mut self, data: &[u8]) -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut sent = 0;
        while sent < data.len() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("TimeoutError: timed out".to_owned());
            }
            self.s.set_write_timeout(Some(left)).map_err(oserror)?;
            match self.s.write(&data[sent..]) {
                Ok(0) => return Err("BrokenPipeError: [Errno 32] Broken pipe".to_owned()),
                Ok(n) => sent += n,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    return Err("TimeoutError: timed out".to_owned());
                }
                Err(e) => return Err(oserror(e)),
            }
        }
        self.s
            .set_write_timeout(Some(self.read_timeout))
            .map_err(oserror)
    }

    /// `_read(length=32)` with the `socket_timeout` strategy (`network.py:73-85`): one
    /// `recv(length)`; a timeout gives `b''`.
    fn _read(&mut self, length: usize) -> Result<Vec<u8>, String> {
        let mut buf = vec![0u8; length];
        match self.s.read(&mut buf) {
            Ok(n) => {
                buf.truncate(n);
                Ok(buf)
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                Ok(Vec::new())
            }
            Err(e) => Err(oserror(e)),
        }
    }

    /// `_dispose` (`network.py:99-101`): `shutdown(SHUT_RDWR)`, `close()`.
    fn _dispose(&mut self) -> Result<(), String> {
        self.s.shutdown(Shutdown::Both).map_err(oserror)
        // close(): when `self` is dropped.
    }
}
