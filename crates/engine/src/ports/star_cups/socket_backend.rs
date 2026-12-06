// Ported from CUPS 2.4.20 (reference/cups-2.4.20/backend/socket.c, network.c, runloop.c, snmp-supplies.c;
// cups/http-addrlist.c from the same commit ef80eea). Copyright © 2020-2024 by OpenPrinting, © 2007-2018
// by Apple Inc., © 1997-2007 by Easy Software Products. Apache-2.0 with the GPL/LGPL exception
// (reference/cups-2.4.20/LICENSE).

//! CUPS's `socket` backend (AppSocket, raw TCP, port 9100 by default) as it runs for a queue with
//! `tsp143.ppd`, the filter's output on its stdin (`argc == 6`, `print_fd = 0`, one copy).
//!
//! - SNMP: `snmp_enabled` is on, but `backend_init_supplies` returns before any packet because the PPD
//!   says `*cupsSNMPSupplies: False` (`snmp-supplies.c:516-522`, tsp143.ppd:26): `num_supplies` stays -1,
//!   `backendSNMPSupplies` returns -1 without a packet (:217-231, :426-428), `have_supplies` is 0, and the
//!   loops stop asking (`runloop.c:397-398`, :509-510). Nothing goes on UDP 161, so the UDP socket
//!   `_cupsSNMPOpen` opens is not opened here (ours: no byte differs).
//! - The side channel (`backendNetworkSideCB`, `CUPS_SC_FD`) and `CLASS` are not ported (not covered).
//!
//! **Ours:** the stdin pipe is [`Pipe`] (in-process), `select()` over it and the socket is a 50 ms turn
//! between the two; `httpAddrConnect` tries the addresses one after the other, each with the rest of its
//! 30000 ms, where CUPS starts them 100 ms apart in parallel (the same for the one address of an IP);
//! `stop` (CUPS's SIGTERM) ends the backend while it waits for data or for the printer: once it prints
//! from stdin it ignores SIGTERM (`runloop.c:164-183`) and so does this.

use super::super::dymo_cups::cups::usb_backend::{
    BackChannel, CUPS_BACKEND_FAILED, CUPS_BACKEND_OK, Pipe,
};
use super::super::dymo_cups::stderr;
use socket2::{Domain, Protocol, SockAddr, Socket, Type};
use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Ours: one turn of the select loops over the in-process pipe and the socket.
const TURN: Duration = Duration::from_millis(50);

fn e(text: &str) {
    stderr::write(text);
}

/// `sleep(secs)`, ended early by `stop` (ours: SIGTERM ends the process).
fn sleep(secs: u64, stop: &AtomicBool) -> bool {
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        if stop.load(Ordering::SeqCst) {
            return false;
        }
        std::thread::sleep(TURN);
    }
    true
}

/// The parts of a `socket://host[:port][/resource][?options]` URI (`httpSeparateURI`, the parts used).
pub(super) fn separate_uri(uri: &str) -> Option<(String, u16, String)> {
    let rest = uri.strip_prefix("socket://")?;
    let (hostport, resource) = match rest.find(['/', '?']) {
        Some(i) => (&rest[..i], rest[i..].to_owned()),
        None => (rest, String::new()),
    };
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') || h.starts_with('[') => (h, p.parse().ok()?),
        _ => (hostport, 0),
    };
    Some((host.trim_matches(['[', ']']).to_owned(), port, resource))
}

/// `!value[0] || !strcasecmp(value, "on") || "yes" || "true"` (socket.c:229-249).
fn on(value: &str) -> bool {
    value.is_empty()
        || ["on", "yes", "true"]
            .iter()
            .any(|v| value.eq_ignore_ascii_case(v))
}

/// `backendLookup` (`network.c:49-100`), `cancel` NULL: retries every 10 s until the name resolves.
fn backend_lookup(hostname: &str, port: u16, stop: &AtomicBool) -> Option<Vec<SocketAddr>> {
    e("STATE: +connecting-to-device\n");
    e(&format!("DEBUG: Looking up \"{hostname}\"...\n"));
    let addrlist = loop {
        match (hostname, port).to_socket_addrs() {
            Ok(a) => {
                let a: Vec<SocketAddr> = a.collect();
                if !a.is_empty() {
                    break a;
                }
            }
            Err(_) => {}
        }
        e(&format!("INFO: Unable to locate printer \"{hostname}\".\n"));
        if !sleep(10, stop) {
            return None;
        }
    };
    e("STATE: -connecting-to-device\n");
    for a in &addrlist {
        e(&format!("DEBUG: {hostname}={}\n", a.ip()));
    }
    Some(addrlist)
}

// ponytail: Windows' libc has no EHOSTDOWN (Winsock has no such error), so there it never matches.
#[cfg(unix)]
const EHOSTDOWN: i32 = libc::EHOSTDOWN;
#[cfg(not(unix))]
const EHOSTDOWN: i32 = i32::MIN;

/// `httpAddrConnect(addrlist, &sock)` = `httpAddrConnect2(addrlist, sock, 30000, NULL)`
/// (`http-addrlist.c:36-`): each socket gets `SO_REUSEADDR`, `SO_REUSEPORT`, `SO_NOSIGPIPE` (where there
/// are), `TCP_NODELAY`, `FD_CLOEXEC` (Rust's default), then a non-blocking connect.
fn http_addr_connect(addrlist: &[SocketAddr]) -> Result<(TcpStream, SocketAddr), std::io::Error> {
    let start = Instant::now();
    let mut last = std::io::Error::from_raw_os_error(EHOSTDOWN);
    for addr in addrlist {
        let remaining = Duration::from_millis(30000).saturating_sub(start.elapsed());
        if remaining.is_zero() {
            return Err(std::io::Error::from_raw_os_error(libc::ETIMEDOUT));
        }
        let Ok(s) = Socket::new(
            Domain::for_address(*addr),
            Type::STREAM,
            Some(Protocol::TCP),
        ) else {
            continue;
        };
        let _ = s.set_reuse_address(true);
        #[cfg(all(unix, not(any(target_os = "solaris", target_os = "illumos"))))]
        let _ = s.set_reuse_port(true);
        #[cfg(target_vendor = "apple")]
        let _ = s.set_nosigpipe(true);
        let _ = s.set_nodelay(true);
        match s.connect_timeout(&SockAddr::from(*addr), remaining) {
            Ok(()) => return Ok((s.into(), *addr)),
            Err(err) => {
                // ponytail: Winsock's codes (WSAECONNREFUSED 10061, …) are not the CRT's errno
                // values the checks below use; on Windows they are turned into them by kind.
                let errno = match err.kind() {
                    ErrorKind::TimedOut => Some(libc::ETIMEDOUT),
                    ErrorKind::ConnectionRefused if cfg!(windows) => Some(libc::ECONNREFUSED),
                    ErrorKind::HostUnreachable if cfg!(windows) => Some(libc::EHOSTUNREACH),
                    ErrorKind::NotConnected if cfg!(windows) => Some(libc::ENOTCONN),
                    _ => None,
                };
                last = errno.map_or(err, std::io::Error::from_raw_os_error)
            }
        }
    }
    Err(last)
}

fn strerror(err: &std::io::Error) -> String {
    let t = err.to_string();
    match err.raw_os_error() {
        Some(n) => t
            .strip_suffix(&format!(" (os error {n})"))
            .unwrap_or(&t)
            .to_owned(),
        None => t,
    }
}

/// `wait_bc` (socket.c:456-494): back-channel data within `secs`, passed on; -1 on none or an error.
fn wait_bc(device: &mut TcpStream, secs: u64, bc: &BackChannel) -> isize {
    let _ = device.set_read_timeout(Some(Duration::from_secs(secs)));
    let mut buffer = [0u8; 1024];
    match device.read(&mut buffer) {
        Ok(bytes) => {
            if bytes > 0 {
                e(&format!(
                    "DEBUG: Received {bytes} bytes of back-channel data\n"
                ));
                bc.write(&buffer[..bytes]);
            }
            bytes as isize
        }
        Err(_) => -1,
    }
}

/// `backendRunLoop(print_fd=0, device_fd, snmp_fd=-1, addr, use_bc=1, update_state=0, side_cb)`
/// (`runloop.c:128-409`). Returns the total bytes written, or -1.
fn backend_run_loop(pipe: &Pipe, device: &mut TcpStream, bc: &BackChannel) -> isize {
    e(
        "DEBUG: backendRunLoop(print_fd=0, device_fd=4, snmp_fd=-1, addr=0x0, use_bc=1, side_cb=0x0)\n",
    );
    let _ = device.set_nonblocking(true);
    let mut use_bc = true;
    let mut print_buffer: Vec<u8> = Vec::new();
    let mut total_bytes: isize = 0;
    let mut bc_buffer = [0u8; 1024];
    loop {
        // back-channel data ready (:272-289)
        if use_bc {
            match device.read(&mut bc_buffer) {
                Ok(0) => use_bc = false,
                Ok(n) => {
                    e(&format!("DEBUG: Received {n} bytes of back-channel data\n"));
                    bc.write(&bc_buffer[..n]);
                }
                Err(err)
                    if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
                Err(err) => {
                    e(&format!(
                        "DEBUG: Error reading back-channel data: {}\n",
                        strerror(&err)
                    ));
                    use_bc = false;
                }
            }
        }
        // print data ready (:295-327)
        if print_buffer.is_empty() {
            match pipe.read_wait(8192, TURN) {
                None => continue,
                Some(None) => break, // End of file
                Some(Some(data)) => {
                    e(&format!(
                        "DEBUG: Read {} bytes of print data...\n",
                        data.len()
                    ));
                    print_buffer = data;
                }
            }
        }
        // the device ready and data to send (:334-389)
        match device.write(&print_buffer) {
            Ok(bytes) => {
                e(&format!("DEBUG: Wrote {bytes} bytes of print data...\n"));
                print_buffer.drain(..bytes);
                total_bytes += bytes as isize;
            }
            Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(err)
                if matches!(
                    err.raw_os_error(),
                    Some(libc::ENOSPC) | Some(libc::ENXIO) | Some(libc::ENOTTY)
                ) => {}
            Err(err) => {
                e(&format!(
                    "ERROR: Unable to write print data: {}\n",
                    strerror(&err)
                ));
                return -1;
            }
        }
    }
    let _ = device.set_nonblocking(false);
    total_bytes
}

/// socket.c `main` (:43-449), from the URI on: `device_uri` is `DEVICE_URI`. `stop` is SIGTERM (ours).
/// Returns the exit status, or `None` when it was stopped before it printed.
pub fn main(device_uri: &str, pipe: &Pipe, bc: Arc<BackChannel>, stop: &AtomicBool) -> Option<i32> {
    let result = run(device_uri, pipe, &bc, stop);
    pipe.close_reader();
    bc.close();
    result
}

fn run(device_uri: &str, pipe: &Pipe, bc: &BackChannel, stop: &AtomicBool) -> Option<i32> {
    let Some((hostname, mut port, resource)) = separate_uri(device_uri) else {
        e("INFO: Unable to locate printer.\n");
        return Some(CUPS_BACKEND_FAILED);
    };
    if port == 0 {
        port = 9100; // Default to HP JetDirect/Tektronix PhaserShare
    }

    // Get options, if any... (:174-254)
    let mut waiteof = true;
    let mut contimeout: u64 = 7 * 24 * 60 * 60;
    if let Some((_, options)) = resource.split_once('?') {
        for opt in options.split(['+', '&']) {
            let (name, value) = opt.split_once('=').unwrap_or((opt, ""));
            if name.eq_ignore_ascii_case("waiteof") {
                waiteof = on(value);
            } else if name.eq_ignore_ascii_case("snmp") {
                // snmp_enabled: no SNMP packet either way for this PPD (see the module's text)
            } else if name.eq_ignore_ascii_case("contimeout") {
                let v: i64 = value.parse().unwrap_or(0);
                if v > 0 {
                    contimeout = v as u64;
                }
            }
        }
    }

    // Then try finding the remote host... (:260-262)
    let start_time = Instant::now();
    let addrlist = backend_lookup(&hostname, port, stop)?;

    // Wait for data from the filter... (:283-289): `backendWaitLoop(snmp_fd, ...)`
    e("DEBUG: backendWaitLoop(snmp_fd=-1, addr=0x0, side_cb=0x0)\n");
    let first = loop {
        if stop.load(Ordering::SeqCst) {
            return None;
        }
        match pipe.read_wait(1024, TURN) {
            None => continue,
            Some(None) => return Some(CUPS_BACKEND_OK),
            Some(Some(b)) => break b,
        }
    };

    // Connect to the printer... (:295-373)
    e(&format!("DEBUG: Connecting to {hostname}:{port}\n"));
    e("INFO: Connecting to printer.\n");
    let mut delay = 5;
    let (mut device, addr) = loop {
        match http_addr_connect(&addrlist) {
            Ok(c) => break c,
            Err(err) => {
                e(&format!("DEBUG: Connection error: {}\n", strerror(&err)));
                let error = err.raw_os_error().unwrap_or(0);
                if [
                    libc::ECONNREFUSED,
                    EHOSTDOWN,
                    libc::EHOSTUNREACH,
                    libc::ETIMEDOUT,
                    libc::ENOTCONN,
                ]
                .contains(&error)
                {
                    if contimeout > 0 && start_time.elapsed().as_secs() > contimeout {
                        e("ERROR: The printer is not responding.\n");
                        return Some(CUPS_BACKEND_FAILED);
                    }
                    e(match error {
                        EHOSTDOWN => {
                            "WARNING: The printer may not exist or is unavailable at this time.\n"
                        }
                        libc::ECONNREFUSED => "WARNING: The printer is in use.\n",
                        _ => "WARNING: The printer is unreachable at this time.\n",
                    });
                    if !sleep(delay, stop) {
                        return None;
                    }
                    if delay < 30 {
                        delay += 5;
                    }
                } else {
                    e("ERROR: The printer is not responding.\n");
                    if !sleep(30, stop) {
                        return None;
                    }
                }
            }
        }
    };

    e("STATE: -connecting-to-device\n");
    e("INFO: Connected to printer.\n");
    e(&format!(
        "DEBUG: Connected to {}:{}...\n",
        addr.ip(),
        addr.port()
    ));

    // Print everything... (:383-404)
    let mut tbytes: isize = match device.write_all(&first) {
        Ok(()) => first.len() as isize,
        Err(_) => -1,
    };
    if tbytes >= 0 {
        let bytes = backend_run_loop(pipe, &mut device, bc);
        tbytes = if bytes < 0 { -1 } else { bytes };
    }

    e("STATE: +cups-waiting-for-job-completed\n");

    if waiteof && tbytes >= 0 {
        // Shutdown the socket and wait for the other end to finish...
        e("INFO: Waiting for printer to finish.\n");
        let _ = device.shutdown(Shutdown::Write);
        while wait_bc(&mut device, 90, bc) > 0 {}
    }

    // Close the socket connection...
    drop(device);
    Some(if tbytes >= 0 {
        CUPS_BACKEND_OK
    } else {
        CUPS_BACKEND_FAILED
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_parts() {
        assert_eq!(
            separate_uri("socket://192.168.60.154"),
            Some(("192.168.60.154".into(), 0, String::new()))
        );
        assert_eq!(
            separate_uri("socket://printer:9101?waiteof=false"),
            Some(("printer".into(), 9101, "?waiteof=false".into()))
        );
    }

    /// The bytes the filter writes reach a raw TCP listener as they are, and the backend ends OK once the
    /// other side closes (waiteof).
    #[test]
    fn prints_to_a_listener() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let got = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut all = Vec::new();
            s.read_to_end(&mut all).unwrap();
            s.write_all(b"\x23").unwrap();
            all
        });
        let pipe = Pipe::new();
        let bc = BackChannel::new();
        let data: Vec<u8> = (0..20000u32).map(|i| i as u8).collect();
        pipe.write(&data, &mut || false).unwrap();
        pipe.close_writer();
        stderr::start(None);
        let status = main(
            &format!("socket://127.0.0.1:{port}"),
            &pipe,
            bc.clone(),
            &AtomicBool::new(false),
        );
        let lines = stderr::take();
        assert_eq!(status, Some(CUPS_BACKEND_OK), "{lines:?}");
        assert_eq!(got.join().unwrap(), data);
        let mut b = [0u8; 4];
        assert_eq!(bc.read(&mut b, 0.0), 1);
        assert_eq!(b[0], 0x23);
        assert!(lines.contains(&"STATE: +cups-waiting-for-job-completed\n".to_owned()));
    }
}
