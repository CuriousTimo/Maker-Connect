//! **Ours, owner 2026-12-06** ("ja, bouw 1 t/m 3"): an idle reachability check for a LAN printer whose
//! reference asks an idle printer nothing (CUPS's `socket` backend for the Star TSP143, brother_ql over
//! `tcp://`). While no job runs, every [`EVERY`] a plain TCP connect to the printer's port within
//! [`TIMEOUT`], closed at once, no byte sent. Unreachable is [`Event::Gone`], reachable again
//! [`Event::Back`]. The port calls it only between jobs, never during one.

use crate::Event;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::Sender;
use std::time::Duration;

/// Ours, owner 2026-12-06: the check's interval.
pub const EVERY: Duration = Duration::from_secs(30);
/// Ours: the connect's timeout (the same 2 s as the Brother's own SNMP ask, #309).
pub const TIMEOUT: Duration = Duration::from_secs(2);

/// The check of one printer at `host:port`; it starts as there (the engine's report starts connected).
pub struct Reach {
    host: String,
    port: u16,
    there: bool,
}

impl Reach {
    pub fn new(host: &str, port: u16) -> Reach {
        Reach {
            host: host.to_owned(),
            port,
            there: true,
        }
    }

    /// Connects once and closes; tells [`Event::Gone`] / [`Event::Back`] when it changes.
    pub fn check(&mut self, events: &Sender<Event>) {
        let there = (self.host.as_str(), self.port)
            .to_socket_addrs()
            .is_ok_and(|mut a| a.any(|a| TcpStream::connect_timeout(&a, TIMEOUT).is_ok()));
        if there != self.there {
            self.there = there;
            let _ = events.send(if there { Event::Back } else { Event::Gone });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::net::TcpListener;
    use std::sync::mpsc::channel;

    /// A listener there: nothing told, no byte sent; gone: Gone once; there again: Back.
    #[test]
    fn gone_and_back_with_no_byte_sent() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = channel();
        let mut reach = Reach::new("127.0.0.1", port);
        reach.check(&tx);
        let (mut c, _) = listener.accept().unwrap();
        let mut buf = Vec::new();
        c.read_to_end(&mut buf).unwrap();
        assert!(buf.is_empty());
        assert!(rx.try_recv().is_err());
        drop((c, listener));
        reach.check(&tx);
        reach.check(&tx);
        assert_eq!(rx.try_recv(), Ok(Event::Gone));
        assert!(rx.try_recv().is_err());
        let _listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
        reach.check(&tx);
        assert_eq!(rx.try_recv(), Ok(Event::Back));
    }
}
