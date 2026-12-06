//! **Ours: the port's top edge** for the Star TSP143IIILAN, as the DYMO LabelWriter port's (`dymo_cups::port`):
//! a job's PNG made into the page ([`page`]), `rastertostar` ([`rastertostar::main`]) writing into the
//! pipe of the `socket` backend ([`socket_backend::main`]) to `socket://<host>`, both started together as
//! CUPS starts them.
//!
//! - Nothing is sent while idle: the driver asks the printer nothing. **Ours, owner 2026-12-06**: while
//!   idle, a plain TCP connect to the printer's port every 30 s, no byte sent ([`super::super::reach`]):
//!   unreachable is Gone, reachable again Back; never during a job.
//! - A Stop during a print ends the filter (SIGTERM) and the backend while it still waits; once it
//!   prints, the backend sends what it has (it ignores SIGTERM then, `runloop.c:164-183`).
//! - Commands, pause/resume and answers fail loudly: the driver has none.
//! - The back channel the backend passes on is not read: `rastertostar` reads none (not covered).

use super::super::dymo_cups::cups::usb_backend::{BackChannel, CUPS_BACKEND_OK, Pipe};
use super::super::dymo_cups::stderr;
use super::{page, rastertostar, socket_backend, tsp143_ppd};
use crate::{Event, Order, Port};
use maker_connect_protocol::{CommandDone, JobEnd, JobOrder, MachineState, Telemetry};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};

pub const NO_SUCH_CONTROL: &str = "the Star driver has no such control";
pub const NO_JOB_CONTROL: &str = "the Star driver has no pause, resume or stop outside a print";
pub const NO_QUESTION: &str = "the Star driver asks no question to answer";

/// The Star TSP143 (`tsp143.ppd`) on the LAN: `host` is the printer's address, `DEVICE_URI` is
/// `socket://<host>` (port 9100, `socket.c:167-168`).
pub struct Tsp143 {
    device_uri: String,
}

impl Tsp143 {
    pub fn new(host: &str) -> Tsp143 {
        let host = host.trim();
        Tsp143 {
            device_uri: if host.starts_with("socket://") {
                host.to_owned()
            } else {
                format!("socket://{host}")
            },
        }
    }
}

fn telemetry(state: MachineState, problem: Option<&str>) -> Event {
    Event::Telemetry(Box::new(Telemetry {
        state,
        problem: problem.map(str::to_owned),
        ..Telemetry::default()
    }))
}

/// The filter's stdout: the pipe to the backend; a Stop ends the filter.
struct PipeOut<'a> {
    pipe: &'a Pipe,
    orders: &'a Receiver<Order>,
    pending: &'a mut Vec<Order>,
    stopped: &'a AtomicBool,
}

impl PipeOut<'_> {
    fn look(&mut self) -> bool {
        while let Ok(order) = self.orders.try_recv() {
            match order {
                Order::Control(maker_connect_protocol::JobControl::Stop) => {
                    self.stopped.store(true, Ordering::SeqCst)
                }
                Order::Close => {
                    self.stopped.store(true, Ordering::SeqCst);
                    self.pending.push(Order::Close);
                }
                other => self.pending.push(other),
            }
        }
        self.stopped.load(Ordering::SeqCst)
    }
}

impl std::io::Write for PipeOut<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.look() {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        let stopped = self.stopped;
        self.pipe
            .write(buf, &mut || stopped.load(Ordering::SeqCst))
            .map_err(|_| std::io::Error::from(std::io::ErrorKind::BrokenPipe))?;
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

enum Outcome {
    Done,
    Failed(String),
    Stopped,
}

fn first_error(lines: &[String]) -> Option<String> {
    lines
        .iter()
        .find_map(|l| l.strip_prefix("ERROR: ").map(|e| e.trim_end().to_owned()))
}

impl Tsp143 {
    fn print(
        &self,
        order: &JobOrder,
        file: &std::path::Path,
        orders: &Receiver<Order>,
        pending: &mut Vec<Order>,
    ) -> Outcome {
        let page = match page::decode_png(file)
            .and_then(|p| page::make_page(&p, order.page_size.as_deref(), "", &tsp143_ppd))
        {
            Ok(p) => p,
            Err(why) => return Outcome::Failed(why),
        };
        let pipe = Pipe::new();
        let stopped = Arc::new(AtomicBool::new(false));
        let backend = {
            let (uri, pipe, stop) = (self.device_uri.clone(), pipe.clone(), stopped.clone());
            std::thread::spawn(move || {
                stderr::start(None);
                let status = socket_backend::main(&uri, &pipe, BackChannel::new(), &stop);
                (status, stderr::take())
            })
        };
        stderr::start(None);
        let argv: Vec<String> = vec![
            "rastertostar".into(),
            order.id.to_string(),
            "maker-connect".into(),
            order.name.clone(),
            "1".into(),
            String::new(),
        ];
        let raster = super::super::dymo_cups::cups::raster::CupsRaster::open(vec![page]);
        let filter = {
            let mut out = PipeOut {
                pipe: &pipe,
                orders,
                pending,
                stopped: &stopped,
            };
            rastertostar::main(&mut out, &argv, raster, &|| {
                (tsp143_ppd(), super::ppd_tsp143::MODEL_NUMBER)
            })
        };
        let lines = stderr::take();
        pipe.close_writer();
        // the backend ends on its own; a Stop meanwhile ends its waits
        while !backend.is_finished() {
            PipeOut {
                pipe: &pipe,
                orders,
                pending,
                stopped: &stopped,
            }
            .look();
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let (status, backend_lines) = backend.join().unwrap();
        match (filter, status) {
            (_, None) | (Err(_), _) => Outcome::Stopped,
            (_, Some(s)) if s != CUPS_BACKEND_OK => Outcome::Failed(
                first_error(&backend_lines)
                    .unwrap_or_else(|| "Unable to send data to printer.".to_owned()),
            ),
            (Ok(0), _) => Outcome::Done,
            (Ok(s), _) => Outcome::Failed(
                first_error(&lines).unwrap_or_else(|| format!("rastertostar failed ({s})")),
            ),
        }
    }
}

impl Port for Tsp143 {
    fn run(self: Box<Self>, orders: Receiver<Order>, events: Sender<Event>) {
        let _ = events.send(telemetry(MachineState::Idle, None));
        let mut pending: Vec<Order> = Vec::new();
        // ours, owner 2026-12-06: the idle check of `socket://host[:port]` (9100 unless given, socket.c:167-168)
        let mut reach = socket_backend::separate_uri(&self.device_uri).map(|(host, port, _)| {
            super::super::reach::Reach::new(&host, if port == 0 { 9100 } else { port })
        });
        if let Some(r) = &mut reach {
            r.check(&events);
        }
        loop {
            let order = if pending.is_empty() {
                match orders.recv_timeout(super::super::reach::EVERY) {
                    Ok(o) => o,
                    Err(RecvTimeoutError::Timeout) => {
                        if let Some(r) = &mut reach {
                            r.check(&events);
                        }
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            } else {
                pending.remove(0)
            };
            match order {
                Order::Command { id, .. } => {
                    let _ = events.send(Event::Done(CommandDone {
                        id,
                        ok: false,
                        reason: Some(NO_SUCH_CONTROL.to_owned()),
                        output: Vec::new(),
                    }));
                }
                Order::SdJob { order, .. } => {
                    crate::refuse_sd_job(&order, NO_SUCH_CONTROL, &events)
                }
                Order::Job { order, file } => {
                    let _ = events.send(telemetry(MachineState::Busy, None));
                    let outcome = self.print(&order, &file, &orders, &mut pending);
                    let (ok, stopped, reason) = match outcome {
                        Outcome::Done => (true, false, None),
                        Outcome::Stopped => (false, true, Some("stopped".to_owned())),
                        Outcome::Failed(why) => (false, false, Some(why)),
                    };
                    let _ = events.send(telemetry(MachineState::Idle, None));
                    let _ = events.send(Event::JobEnd(JobEnd {
                        id: order.id,
                        ok,
                        stopped,
                        reason,
                        restart_line: None,
                    }));
                    // ours, owner 2026-12-06: whether it is there, right after the job
                    if let Some(r) = &mut reach {
                        r.check(&events);
                    }
                }
                Order::Control(_) => {
                    let _ = events.send(telemetry(MachineState::Idle, Some(NO_JOB_CONTROL)));
                }
                Order::Answer(_) => {
                    let _ = events.send(telemetry(MachineState::Idle, Some(NO_QUESTION)));
                }
                Order::Close => {
                    for o in pending.drain(..) {
                        if let Order::Command { id, .. } = o {
                            crate::fail_command(id, &events);
                        }
                    }
                    crate::fail_queued_commands(&orders, &events);
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::mpsc::channel;

    fn start(port: u16) -> (Sender<Order>, Receiver<Event>, std::thread::JoinHandle<()>) {
        let (orders_tx, orders) = channel();
        let (events_tx, events) = channel();
        let star = Box::new(Tsp143::new(&format!("127.0.0.1:{port}")));
        let run = std::thread::spawn(move || star.run(orders, events_tx));
        assert!(matches!(events.recv().unwrap(), Event::Telemetry(_)));
        (orders_tx, events, run)
    }

    /// The idle check (ours, owner 2026-12-06): a printer there is not Gone; one not there is.
    #[test]
    fn an_idle_printer_not_there_is_gone() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (orders, events, run) = start(port);
        orders.send(Order::Close).unwrap();
        run.join().unwrap();
        assert!(events.try_iter().all(|e| e != Event::Gone));

        drop(listener);
        let (orders, events, run) = start(port);
        assert_eq!(events.recv().unwrap(), Event::Gone);
        orders.send(Order::Close).unwrap();
        run.join().unwrap();
    }
}
