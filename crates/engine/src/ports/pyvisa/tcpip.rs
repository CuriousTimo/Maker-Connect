//! pyvisa-py `tcpip.py` `TCPIPSocketSession` ("A TCPIP Session that uses the network standard
//! library to do the low level communication"): `after_parsing`, `_connect`, `read`, `write` and
//! `close`, with `common.py` `connect_timeout`. `select.select` is [`select`]: `poll(2)` on Unix,
//! WinSock's `select` on Windows. Python's `max(min(x, hi), lo)` is `x.clamp(lo, hi)`: the same
//! while `lo <= hi`, which holds for every pair here.

use super::Error;
use super::constants::{
    DEFAULT_OPEN_TIMEOUT, TCPIP_MAX_RECV_SIZE, TCPIP_SOCKET_SUPPRESS_END_EN, TCPIP_WRITE_CHUNK,
    VI_ATTR_SEND_END_EN_DEFAULT, VI_ATTR_TERMCHAR_DEFAULT, VI_ATTR_TERMCHAR_EN_DEFAULT,
    VI_ATTR_TMO_VALUE_DEFAULT, VI_ERROR_IO, VI_ERROR_RSRC_NFOUND, VI_ERROR_TMO, VI_SUCCESS,
    VI_SUCCESS_MAX_CNT, VI_SUCCESS_TERM_CHAR,
};
use super::sessions::{self, time};
use socket2::{Domain, Socket, Type};
use std::net::{SocketAddr, ToSocketAddrs};

/// `connect_timeout(open_timeout)`: "Seconds to allow for connecting, from a VISA `open_timeout`
/// in ms." `None` and `0` both mean `DEFAULT_OPEN_TIMEOUT`.
pub fn connect_timeout(open_timeout: Option<u32>) -> f64 {
    match open_timeout {
        None | Some(0) => DEFAULT_OPEN_TIMEOUT / 1000.0,
        Some(t) => f64::from(t) / 1000.0,
    }
}

/// The session: its socket (`self.interface`) and the attributes `after_parsing` sets.
pub struct TcpipSocketSession {
    interface: Option<Socket>,
    /// `self.timeout`, seconds or `None`.
    pub timeout: Option<f64>,
    max_recv_size: usize,
    /// "This buffer is used to store the bytes that appeared after termination char"
    pending_buffer: Vec<u8>,
    pub termchar: u8,
    pub termchar_en: bool,
    pub suppress_end_en: bool,
    pub send_end_en: bool,
}

impl TcpipSocketSession {
    /// `Session.__init__` then `after_parsing`: connect, or `OpenError()`
    /// (`VI_ERROR_RSRC_NFOUND`).
    pub fn open(host_address: &str, port: u16, open_timeout: Option<u32>) -> Result<Self, Error> {
        let mut session = TcpipSocketSession {
            interface: None,
            timeout: sessions::timeout_from_visa(VI_ATTR_TMO_VALUE_DEFAULT),
            max_recv_size: 0,
            pending_buffer: Vec::new(),
            termchar: VI_ATTR_TERMCHAR_DEFAULT,
            termchar_en: VI_ATTR_TERMCHAR_EN_DEFAULT,
            suppress_end_en: false,
            send_end_en: false,
        };
        let ret_status = session.connect(host_address, port, open_timeout)?;
        if ret_status != VI_SUCCESS {
            session.close();
            return Err(Error::Visa(VI_ERROR_RSRC_NFOUND));
        }
        session.max_recv_size = TCPIP_MAX_RECV_SIZE;
        // "to use same default as ni visa driver (NI-VISA 15.0)"
        session.suppress_end_en = TCPIP_SOCKET_SUPPRESS_END_EN;
        session.send_end_en = VI_ATTR_SEND_END_EN_DEFAULT;
        Ok(session)
    }

    /// `_connect()`: a non-blocking connect, then `select` until the socket is readable or
    /// writable, in steps that halve, until `connect_timeout`.
    fn connect(
        &mut self,
        host_address: &str,
        port: u16,
        open_timeout: Option<u32>,
    ) -> Result<i32, Error> {
        let timeout = connect_timeout(open_timeout);
        // `LOGGER.exception("could not connect: ...")`, then `OpenError()`
        let open_error = |_e: String| Error::Visa(VI_ERROR_RSRC_NFOUND);
        let socket =
            Socket::new(Domain::IPV4, Type::STREAM, None).map_err(|e| open_error(e.to_string()))?;
        let address = ipv4(host_address, port).map_err(open_error)?;
        let _ = socket.set_nonblocking(true);
        // `connect_ex`: its error number is not looked at
        let _ = socket.connect(&address.into());
        let _ = socket.set_nonblocking(false);
        self.interface = Some(socket);
        let socket = self.interface.as_ref().unwrap();

        // "minimum is in interval 100 - 500ms based on timeout"
        let min_select_timeout = (timeout / 10.0).clamp(0.1, 0.5);
        // "initial 'select_timout' is half of timeout or max 2 secs"
        let mut select_timout = (timeout / 2.0).clamp(min_select_timeout, 2.0);
        // "time, when loop shall finish"
        let finish_time = time() + timeout;
        loop {
            let (r, w) = select(socket, true, true, Some(select_timout))
                .map_err(|e| Error::Os(e.to_string()))?;
            if r || w {
                return Ok(VI_SUCCESS);
            }
            if time() >= finish_time {
                // "reached timeout"
                return Ok(VI_ERROR_TMO);
            }
            // "`select_timout` decreased to 50% of previous or min_select_timeout"
            select_timout = (select_timout / 2.0).max(min_select_timeout);
        }
    }

    /// `close()`.
    pub fn close(&mut self) {
        self.interface = None;
    }

    fn socket(&self) -> Result<&Socket, Error> {
        self.interface
            .as_ref()
            .ok_or_else(|| Error::Os("the session is closed".to_owned()))
    }

    /// `read(count)`: "Reads data from device or interface synchronously."
    pub fn read(&mut self, count: usize) -> Result<(Vec<u8>, i32), Error> {
        let chunk_length = if count < self.max_recv_size {
            count
        } else {
            self.max_recv_size
        };
        let term_byte = [self.termchar];
        let term_char_en = self.termchar_en;
        let suppress_end_en = self.suppress_end_en;

        // "minimum is in interval 1 - 100ms based on timeout, 1sec if no timeout defined"
        let min_select_timeout = match self.timeout {
            None => 1.0,
            Some(t) => (t / 100.0).clamp(0.001, 0.1),
        };
        // "initial 'select_timout' is half of timeout or max 2 secs"
        let mut select_timout = match self.timeout {
            None => 2.0,
            Some(t) => (t / 2.0).clamp(min_select_timeout, 2.0),
        };
        // "time, when loop shall finish, None means never ending story if no data arrives"
        let finish_time = self.timeout.map(|t| time() + t);
        loop {
            // "check, if we have any data received (from pending buffer or further reading)"
            if term_char_en && let Some(index) = sessions::find(&self.pending_buffer, &term_byte) {
                let mut term_byte_index = index + 1;
                let status = if term_byte_index > count {
                    term_byte_index = count;
                    VI_SUCCESS_MAX_CNT
                } else {
                    VI_SUCCESS_TERM_CHAR
                };
                let out: Vec<u8> = self.pending_buffer.drain(..term_byte_index).collect();
                return Ok((out, status));
            }

            if self.pending_buffer.len() >= count {
                let out: Vec<u8> = self.pending_buffer.drain(..count).collect();
                return Ok((out, VI_SUCCESS_MAX_CNT));
            }

            // "use select to wait for read ready, max `select_timout` seconds"
            let socket = self.socket()?;
            let (r, _w) = select(socket, true, false, Some(select_timout))
                .map_err(|e| Error::Os(e.to_string()))?;

            let mut read_data: Vec<u8> = Vec::new();
            if r {
                read_data = recv(socket, chunk_length)?;
                self.pending_buffer.extend_from_slice(&read_data);
            }

            if read_data.is_empty() {
                // "can't read chunk or timeout"
                let take = count.min(self.pending_buffer.len());
                if !self.pending_buffer.is_empty() && !suppress_end_en {
                    // "we have some data without termchar but no further data expected"
                    let out: Vec<u8> = self.pending_buffer.drain(..take).collect();
                    return Ok((out, VI_SUCCESS));
                }

                if let Some(finish) = finish_time
                    && finish != 0.0
                    && time() >= finish
                {
                    // "reached timeout"
                    let out: Vec<u8> = self.pending_buffer.drain(..take).collect();
                    return Ok((out, VI_ERROR_TMO));
                }

                // "`select_timout` decreased to 50% of previous or min_select_timeout"
                select_timout = (select_timout / 2.0).max(min_select_timeout);
            }
        }
    }

    /// `write(data)`: "Writes data to device or interface synchronously." In blocks of 4096
    /// bytes, each after `select` says the socket is writable; a short `send` is `VI_ERROR_IO`.
    pub fn write(&mut self, data: &[u8]) -> Result<(usize, i32), Error> {
        let chunk_size = TCPIP_WRITE_CHUNK;
        let sz = data.len();
        let mut num = sz;
        let mut offset = 0;
        let socket = self.socket()?;
        while num > 0 {
            let block = &data[offset..(offset + chunk_size).min(sz)];
            // "use select to wait for write ready"
            select(socket, false, true, None).map_err(|e| Error::Os(e.to_string()))?;
            // `socket.timeout` (VI_ERROR_IO) cannot come: the socket blocks, it has no timeout
            let size = socket.send(block).map_err(|e| Error::Os(e.to_string()))?;
            if size < block.len() {
                return Ok((offset, VI_ERROR_IO));
            }
            offset += size;
            num -= size;
        }
        Ok((offset, VI_SUCCESS))
    }
}

/// `socket.connect_ex((host, port))` on an `AF_INET` socket: the host's first IPv4 address.
fn ipv4(host_address: &str, port: u16) -> Result<SocketAddr, String> {
    (host_address, port)
        .to_socket_addrs()
        .map_err(|e| e.to_string())?
        .find(SocketAddr::is_ipv4)
        .ok_or_else(|| format!("no IPv4 address for {host_address}"))
}

/// `socket.recv(bufsize)`: what came, empty at the stream's end.
fn recv(socket: &Socket, bufsize: usize) -> Result<Vec<u8>, Error> {
    use std::io::Read;
    let mut buf = vec![0u8; bufsize];
    let n = (&*socket)
        .read(&mut buf)
        .map_err(|e| Error::Os(e.to_string()))?;
    buf.truncate(n);
    Ok(buf)
}

/// `select.select(rlist, wlist, [], timeout)` on one socket: whether it is readable, writable.
/// `timeout` `None` waits for ever. An error condition counts as both, as `select(2)` reports it.
#[cfg(unix)]
pub fn select(
    socket: &Socket,
    read: bool,
    write: bool,
    timeout: Option<f64>,
) -> std::io::Result<(bool, bool)> {
    use std::os::fd::AsRawFd;
    let mut events = 0;
    if read {
        events |= libc::POLLIN;
    }
    if write {
        events |= libc::POLLOUT;
    }
    let mut fd = libc::pollfd {
        fd: socket.as_raw_fd(),
        events,
        revents: 0,
    };
    let wait_ms = timeout.map_or(-1, |t| (t * 1000.0).ceil() as libc::c_int);
    loop {
        // SAFETY: one valid pollfd, for the length given.
        let rc = unsafe { libc::poll(&mut fd, 1, wait_ms) };
        if rc < 0 {
            let e = std::io::Error::last_os_error();
            if e.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(e);
        }
        let failed = fd.revents & (libc::POLLERR | libc::POLLHUP) != 0;
        return Ok((
            read && (fd.revents & libc::POLLIN != 0 || failed),
            write && (fd.revents & libc::POLLOUT != 0 || failed),
        ));
    }
}

/// `select.select(rlist, wlist, [], timeout)` on one socket, WinSock's `select` as CPython's.
#[cfg(windows)]
pub fn select(
    socket: &Socket,
    read: bool,
    write: bool,
    timeout: Option<f64>,
) -> std::io::Result<(bool, bool)> {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{FD_SET, TIMEVAL, select as ws_select};
    let s = socket.as_raw_socket() as usize;
    let set = |on: bool| FD_SET {
        fd_count: u32::from(on),
        fd_array: {
            let mut a = [0usize; 64];
            a[0] = s;
            a
        },
    };
    let (mut r, mut w) = (set(read), set(write));
    let tv = timeout.map(|t| TIMEVAL {
        tv_sec: t.trunc() as i32,
        tv_usec: ((t - t.trunc()) * 1e6) as i32,
    });
    // SAFETY: three valid fd sets and a valid or null timeval for the call.
    let rc = unsafe {
        ws_select(
            0,
            if read { &mut r } else { std::ptr::null_mut() },
            if write { &mut w } else { std::ptr::null_mut() },
            // pyvisa-py passes no exceptional set (`[]`): a failed connect, which WinSock puts
            // there, is never seen ready
            std::ptr::null_mut(),
            tv.as_ref()
                .map_or(std::ptr::null(), |t| t as *const TIMEVAL),
        )
    };
    if rc < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok((read && r.fd_count > 0, write && w.fd_count > 0))
}
