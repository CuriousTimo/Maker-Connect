//! `mc-oepl <port>`: the port's own `ap_task` against an ESP32-C6 radio on a serial port, started
//! by the Maker Connect agent (`docs/design/prusa-sdk-extension.md`, part 15). CC BY-NC-SA 4.0, as
//! the crate.
//!
//! **Ours, between the agent and this program only** (nothing of it reaches the radio): stdout has
//! one JSON line per `setAPstate` (`{"ap_state": {"online": .., "state": ..}}`, `Io::ap_state`) and
//! per `addRXQueue` (`{"event": "<Debug>"}`), or `{"error": ".."}` when the serial port fails, after
//! which it exits 1. The AP's log goes to stderr. Its stdin closing (the agent gone) ends it.
//! The bytes to the radio are only the port's (`docs/audits/oepl-v2-link.md`).

/// The build's stamp, kept in the program's bytes, as `mc-silhouette`'s.
#[used]
static STAMP: &str = concat!(
    "MC-BUILD:",
    env!("MC_VERSION"),
    " ",
    env!("MC_COMMIT"),
    " ",
    env!("MC_BUILT"),
    "\n"
);

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::time::{Duration, Instant};

use mc_oepl::radiotransport::{Event, Io};
use mc_oepl::serialap::Ap;

fn out(v: serde_json::Value) {
    let mut o = std::io::stdout().lock();
    let _ = writeln!(o, "{v}");
    let _ = o.flush();
}

/// A serial error ends the program: `{"error"}`, exit 1 (the agent starts it again).
fn fail(what: &str, e: impl std::fmt::Display) -> ! {
    out(serde_json::json!({ "error": format!("{what}: {e}") }));
    std::process::exit(1);
}

struct Port {
    port: Box<dyn serialport::SerialPort>,
    rx: VecDeque<u8>,
    t0: Instant,
}

impl Io for Port {
    fn write(&mut self, wire: &[u8]) {
        if let Err(e) = self.port.write_all(wire) {
            fail("serial write", e);
        }
    }
    fn available(&mut self) -> bool {
        if self.rx.is_empty() {
            let n = self
                .port
                .bytes_to_read()
                .unwrap_or_else(|e| fail("serial", e)) as usize;
            if n > 0 {
                let mut b = vec![0; n];
                let got = self
                    .port
                    .read(&mut b)
                    .unwrap_or_else(|e| fail("serial read", e));
                self.rx.extend(&b[..got]);
            }
        }
        !self.rx.is_empty()
    }
    fn read(&mut self) -> u8 {
        self.rx
            .pop_front()
            .unwrap_or_else(|| fail("serial read", "no byte available"))
    }
    fn begin(&mut self, baud: u32) {
        self.set_baud(baud);
    }
    fn set_baud(&mut self, baud: u32) {
        if let Err(e) = self.port.set_baud_rate(baud) {
            fail("set baud", e);
        }
    }
    fn flush(&mut self) {
        if let Err(e) = self.port.flush() {
            fail("serial flush", e);
        }
    }
    fn millis(&mut self) -> u32 {
        self.t0.elapsed().as_millis() as u32
    }
    fn delay(&mut self, ms: u32) {
        std::thread::sleep(Duration::from_millis(ms.into()));
    }
    fn log(&mut self, text: &[u8]) {
        let _ = std::io::stderr().write_all(text);
    }
    fn add_rx_queue(&mut self, event: Event) {
        out(serde_json::json!({ "event": format!("{event:?}") }));
    }
    fn ap_state(&mut self, is_online: bool, state: u8) {
        out(serde_json::json!({ "ap_state": { "online": is_online, "state": state } }));
    }
    // ponytail: no tags yet (part 15, step 1): nothing pending, an empty allow list; newproto and
    // tag_db come with the tags.
    fn refresh_all_pending(&mut self) {}
    fn allow_list_macs(&mut self) -> Vec<[u8; 8]> {
        Vec::new()
    }
    fn ws_err(&mut self, text: &str) {
        eprintln!("{text}");
    }
}

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        fail("usage", "mc-oepl <serial port>");
    };
    // Ours: the agent gone (stdin closed) ends this program.
    std::thread::spawn(|| {
        let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        std::process::exit(0);
    });
    // 115200: what every radio starts with (`serialap.cpp:320`), as `examples/c6_live.rs` opens it.
    let port = serialport::new(&path, 115200)
        .timeout(Duration::from_millis(10))
        .open()
        .unwrap_or_else(|e| fail(&path, e));
    Ap::new(Port {
        port,
        rx: VecDeque::new(),
        t0: Instant::now(),
    })
    .ap_task();
}
