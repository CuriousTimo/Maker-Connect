//! Runs the port's own `ap_task` against a real ESP32-C6 radio on a serial port, and logs what
//! happens. `cargo run -p mc-oepl --example c6_live -- /dev/cu.usbserial-10 60`
//! (port, seconds; then it stops).
// ponytail: example only; the agent's real `Io` (port discovery, reconnect) comes with the
// hub/agent integration.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::time::{Duration, Instant};

use mc_oepl::radiotransport::{Event, Io};
use mc_oepl::serialap::Ap;

struct Port {
    port: Box<dyn serialport::SerialPort>,
    rx: VecDeque<u8>,
    t0: Instant,
    stop_ms: u32,
}

impl Port {
    fn stamp(&self) -> String {
        format!("[{:>6} ms]", self.t0.elapsed().as_millis())
    }
}

impl Io for Port {
    fn write(&mut self, wire: &[u8]) {
        println!(
            "{} TX {}",
            self.stamp(),
            String::from_utf8_lossy(wire).escape_debug()
        );
        self.port.write_all(wire).expect("serial write");
    }
    fn available(&mut self) -> bool {
        if self.rx.is_empty() {
            let n = self.port.bytes_to_read().expect("bytes_to_read") as usize;
            if n > 0 {
                let mut b = vec![0; n];
                let got = self.port.read(&mut b).expect("serial read");
                self.rx.extend(&b[..got]);
            }
        }
        !self.rx.is_empty()
    }
    fn read(&mut self) -> u8 {
        self.rx.pop_front().expect("read without available")
    }
    fn begin(&mut self, baud: u32) {
        self.set_baud(baud);
    }
    fn set_baud(&mut self, baud: u32) {
        println!("{} baud {baud}", self.stamp());
        self.port.set_baud_rate(baud).expect("set baud");
    }
    fn flush(&mut self) {
        self.port.flush().expect("flush");
    }
    fn millis(&mut self) -> u32 {
        self.t0.elapsed().as_millis() as u32
    }
    fn delay(&mut self, ms: u32) {
        std::thread::sleep(Duration::from_millis(ms.into()));
        if self.millis() >= self.stop_ms {
            println!("{} stop", self.stamp());
            std::process::exit(0);
        }
    }
    fn log(&mut self, text: &[u8]) {
        print!("{}", String::from_utf8_lossy(text));
    }
    fn add_rx_queue(&mut self, event: Event) {
        println!("{} event {event:?}", self.stamp());
    }
    fn ap_state(&mut self, is_online: bool, state: u8) {
        println!("{} ap_state online={is_online} state={state}", self.stamp());
    }
    fn refresh_all_pending(&mut self) {}
    fn allow_list_macs(&mut self) -> Vec<[u8; 8]> {
        Vec::new()
    }
    fn ws_err(&mut self, text: &str) {
        println!("{} ws_err {text}", self.stamp());
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("usage: c6_live <port> [seconds]");
    let secs: u32 = args.next().map_or(60, |s| s.parse().expect("seconds"));
    let port = serialport::new(&path, 115200)
        .timeout(Duration::from_millis(10))
        .open()
        .expect("open port");
    Ap::new(Port {
        port,
        rx: VecDeque::new(),
        t0: Instant::now(),
        stop_ms: secs * 1000,
    })
    .ap_task();
}
