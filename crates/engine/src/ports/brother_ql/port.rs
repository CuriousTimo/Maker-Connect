//! The port's top edge: the engine's [`Port`] for the Brother QL, over the brother_ql port beside
//! it. **Ours**, as `ports/labelle/port.rs`; brother_ql has no such part.
//!
//! - A job is a PNG, printed as `brother_ql -m <model> -p <printer> print -l <label> <file>` does
//!   (`cli.py:135-148`): `convert()` with `exception_on_warning = True` and the command's defaults
//!   (`cli.py:126-133`: rotate auto, threshold 70, no dither, no compression, no red, 300 dpi,
//!   cut; `-r 0` on an endless roll, as brother_ql_web, below), then `send(..., blocking=True)` with no `-b`: `guess_backend` takes the backend from
//!   the printer identifier (`usb://0x04f9:0x2015[/serial]`, `tcp://host[:port]`; owner
//!   2026-12-03: "brother_ql volgen"). `--lq` is not passed on: `convert()` reads `hq`
//!   (`conversion.py:62`), so the command always prints in high quality, and so does this.
//! - The label is the order's `page_size`, a brother_ql label identifier ("62", "29x90", ...):
//!   from the order, never defaulted (`-l` has no default, `cli.py:125`).
//! - A job ends done when brother_ql raises nothing (the command's exit 0), failed with the
//!   exception's message otherwise. `send()`'s outcome ("printed", "error", "sent") and the
//!   printer's errors are what brother_ql logs (`helpers.py:80-101`): shown as the problem.
//! - Nothing is sent to TCP 9100 while no job runs: brother_ql has no idle polling. **Ours**
//!   (#309, owner 2026-12-04): a `tcp://` printer is asked its status over SNMP (`snmp.rs`) every
//!   30 s while no job runs and right after each print; never during one. **Ours, owner 2026-12-06**: at
//!   the same turns a plain TCP connect to its port (9100 unless given), no byte sent
//!   ([`crate::ports::reach`]): unreachable is Gone, reachable again Back.
//! - A command, a pause/resume/stop or an answer fails loudly: brother_ql has none.

use super::backends::generic::BrotherQLBackend;
use super::backends::helpers::{self, Status};
use super::backends::network::BrotherQLBackendNetwork;
use super::backends::pyusb::BrotherQLBackendPyUSB;
use super::conversion::{self, Options, Rotate};
use super::labels::{self, FormFactor};
use super::raster::{BrotherQLError, BrotherQLRaster};
use crate::ports::labelle::pillow::open::open;
use crate::ports::labelle::pyusb::Backend;
use crate::{Event, Order, Port};
use maker_connect_protocol::{CommandDone, JobEnd, MachineState, Telemetry};
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

pub const NO_SUCH_CONTROL: &str = "brother_ql has no such control";
pub const NO_JOB_CONTROL: &str =
    "brother_ql has no pause, resume or stop: a label prints in one go";
pub const NO_QUESTION: &str = "brother_ql asks no question to answer";
pub const NO_LABEL: &str = "no label chosen (brother_ql's --label)";
/// How often a network printer is asked over SNMP while idle (owner 2026-12-04, #309).
const SNMP_EVERY: Duration = Duration::from_secs(30);

/// Makes the USB backend of a print (the system's USB devices as they are then).
pub type MakeBackend = Box<dyn Fn() -> Result<Rc<dyn Backend>, String> + Send>;

/// The port of a Brother QL.
pub struct BrotherQl {
    /// brother_ql's model identifier ("QL-580N", `models.py`).
    model: String,
    /// brother_ql's printer identifier (`-p`, `cli.py:23`).
    printer: String,
    make_backend: MakeBackend,
}

impl BrotherQl {
    /// The port over nusb (the system's USB).
    pub fn new(model: &str, printer: &str) -> BrotherQl {
        BrotherQl::with_backend(
            model,
            printer,
            Box::new(|| {
                let backend = crate::ports::labelle::nusb_backend::NusbBackend::new()
                    .map_err(|e| e.to_string())?;
                Ok(Rc::new(backend) as Rc<dyn Backend>)
            }),
        )
    }

    /// The port over another USB backend (the tests').
    pub fn with_backend(model: &str, printer: &str, make_backend: MakeBackend) -> BrotherQl {
        BrotherQl {
            model: model.to_owned(),
            printer: printer.to_owned(),
            make_backend,
        }
    }

    /// `print_cmd` (`cli.py:135-148`) of one picture.
    fn print(&self, file: &Path, label: &str) -> Result<Status, String> {
        let bytes = std::fs::read(file).map_err(|e| e.to_string())?;
        let name = file.to_string_lossy();
        let image = open(&bytes, &name).map_err(|e| e.to_string())?;
        let mut qlr = BrotherQLRaster::new(&self.model).map_err(error)?;
        qlr.exception_on_warning = true;
        // An endless roll as brother_ql_web prints it (pklaus/brother_ql_web a55dd93,
        // `brother_ql_web.py:198`, owner 2026-12-04 "volg brother_ql_web"): `rotate = 0` for its
        // "standard" picture, across the roll; the hub sends a "rotated" one already turned, so
        // its picture is across the roll too. A die-cut label: `'auto'`, as there.
        let mut options = Options::default();
        if labels::get_label_by_identifier(label)
            .is_ok_and(|l| matches!(l.form_factor, FormFactor::Endless))
        {
            options.rotate = Rotate::Degrees(0);
        }
        let instructions =
            conversion::convert(&mut qlr, &[image], label, &options).map_err(error)?;
        // `backend_factory(selected_backend)` (`__init__.py:23-40`); `linux_kernel` not ported.
        helpers::send(
            &instructions,
            Some(&self.printer),
            None,
            true,
            |name, id| {
                let id = id.unwrap_or_default();
                match name {
                    "pyusb" => {
                        let backend = (self.make_backend)()?;
                        Ok(Box::new(BrotherQLBackendPyUSB::new(id, &backend)?)
                            as Box<dyn BrotherQLBackend>)
                    }
                    "network" => {
                        Ok(Box::new(BrotherQLBackendNetwork::new(id)?)
                            as Box<dyn BrotherQLBackend>)
                    }
                    other => Err(format!(
                        "NotImplementedError: Backend {other} not implemented."
                    )),
                }
            },
        )
    }
}

/// A brother_ql exception's message.
fn error(e: BrotherQLError) -> String {
    match e {
        BrotherQLError::UnsupportedCmd(m)
        | BrotherQLError::RasterError(m)
        | BrotherQLError::Other(m) => m,
        BrotherQLError::UnknownModel => "unknown model".to_owned(),
    }
}

/// What brother_ql logs at warning or error level after a `send` (`helpers.py:80-101`), or
/// nothing when it printed and the printer is ready.
fn logged(status: &Status) -> Option<String> {
    let mut out = Vec::new();
    if let Some(state) = &status.printer_state
        && !state.errors.is_empty()
    {
        out.push(format!("Errors occured: {:?}", state.errors));
    }
    // The network backend returns after the write (`helpers.py:64-66`): no reply is waited for.
    if status.outcome != "sent" {
        if !status.did_print {
            out.push("'printing completed' status not received.".to_owned());
        }
        if !status.ready_for_next_job {
            out.push("'waiting to receive' status not received.".to_owned());
        }
    }
    (!out.is_empty()).then(|| out.join(" "))
}

/// The host of a `tcp://host[:port]` printer identifier.
fn tcp_host(printer: &str) -> Option<&str> {
    let rest = printer.strip_prefix("tcp://")?;
    Some(rest.rsplit_once(':').map_or(rest, |(h, _)| h))
}

/// The idle telemetry from a network printer's SNMP answer: the roll's name, whether one is in,
/// and the conditions it reports (RFC 2790's words) or its open cover as the problem.
fn snmp_telemetry(
    status: &super::snmp::Status,
    identity: Option<maker_connect_protocol::Identity>,
) -> Event {
    let mut problems: Vec<&str> = status.errors.clone();
    if status.cover_open() && !problems.contains(&"doorOpen") {
        problems.push("coverOpen");
    }
    Event::Telemetry(Box::new(Telemetry {
        state: MachineState::Idle,
        cassette: Some(status.roll_in()),
        media_name: status.media.clone(),
        identity,
        problem: (!problems.is_empty()).then(|| problems.join(", ")),
        ..Telemetry::default()
    }))
}

fn telemetry(state: MachineState, problem: Option<String>) -> Event {
    Event::Telemetry(Box::new(Telemetry {
        state,
        problem,
        ..Telemetry::default()
    }))
}

impl Port for BrotherQl {
    fn run(self: Box<Self>, orders: Receiver<Order>, events: Sender<Event>) {
        let _ = events.send(telemetry(MachineState::Idle, None));
        let host = tcp_host(&self.printer).map(str::to_owned);
        // What it is, asked once (its model, serial number, print server, network name, MAC
        // address), as `firmware_info`, kept in each SNMP report (a report replaces the last).
        let identity = host
            .as_deref()
            .and_then(|h| super::snmp::ask_about(h, Duration::from_secs(2)).ok())
            .filter(|about| !about.is_empty())
            .map(|about| maker_connect_protocol::Identity {
                firmware_info: Some(
                    about
                        .into_iter()
                        .map(|(k, v)| (k.to_owned(), v.into()))
                        .collect(),
                ),
                ..Default::default()
            });
        let ask = |events: &Sender<Event>| {
            if let Some(host) = &host
                && let Ok(status) = super::snmp::ask(host, Duration::from_secs(2))
            {
                let _ = events.send(snmp_telemetry(&status, identity.clone()));
            }
        };
        // ours, owner 2026-12-06: the idle check of `tcp://host[:port]` (`network.py`'s 9100 unless given)
        let mut reach = host.as_ref().map(|h| {
            let port = self
                .printer
                .rsplit_once(':')
                .and_then(|(_, p)| p.parse().ok());
            crate::ports::reach::Reach::new(h, port.unwrap_or(9100))
        });
        let mut idle = |events: &Sender<Event>| {
            if let Some(r) = &mut reach {
                r.check(events);
            }
            ask(events);
        };
        idle(&events);
        loop {
            let order = match host {
                Some(_) => match orders.recv_timeout(SNMP_EVERY) {
                    Ok(order) => order,
                    Err(RecvTimeoutError::Timeout) => {
                        idle(&events);
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                },
                None => match orders.recv() {
                    Ok(order) => order,
                    Err(_) => return,
                },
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
                    let result = match order.page_size.as_deref() {
                        Some(label) => self.print(&file, label),
                        None => Err(NO_LABEL.to_owned()),
                    };
                    let (problem, reason) = match &result {
                        Ok(status) => (logged(status), None),
                        Err(why) => (None, Some(why.clone())),
                    };
                    let _ = events.send(telemetry(MachineState::Idle, problem));
                    let _ = events.send(Event::JobEnd(JobEnd {
                        id: order.id,
                        ok: result.is_ok(),
                        stopped: false,
                        reason,
                        restart_line: None,
                    }));
                    // Over TCP brother_ql waits for no reply (`helpers.py:64-66`): its logged
                    // problem is never set there, so the printer's own answer follows.
                    idle(&events);
                }
                Order::Control(_) => {
                    let _ = events.send(telemetry(
                        MachineState::Idle,
                        Some(NO_JOB_CONTROL.to_owned()),
                    ));
                }
                Order::Answer(_) => {
                    let _ =
                        events.send(telemetry(MachineState::Idle, Some(NO_QUESTION.to_owned())));
                }
                Order::Close => {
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

    #[test]
    fn tcp_hosts() {
        assert_eq!(tcp_host("tcp://192.168.60.152"), Some("192.168.60.152"));
        assert_eq!(tcp_host("tcp://printer:9100"), Some("printer"));
        assert_eq!(tcp_host("usb://0x04f9:0x2015"), None);
    }
    use maker_connect_protocol::JobOrder;
    use md5::{Digest, Md5};
    use std::io::Read;
    use std::net::TcpListener;
    use std::sync::mpsc::channel;

    fn order(page_size: Option<&str>) -> JobOrder {
        JobOrder {
            id: 7,
            name: String::new(),
            download: String::new(),
            size: 0,
            from_line: None,
            tape_mm: None,
            label_length_mm: None,
            page_size: page_size.map(str::to_owned),
            tag_mac: None,
        }
    }

    fn job_end(events: &Receiver<Event>) -> JobEnd {
        loop {
            if let Event::JobEnd(end) = events.recv().unwrap() {
                return end;
            }
        }
    }

    /// A job over the network sends what real brother_ql's `convert()` gives for the same PNG
    /// and label, an endless one as `-r 0` (`tests/brother_ql/convert.txt`:
    /// `62-wide-L.png QL-580N 62 r0|3964 26f72742a03218ee706ad471eb12c207`); no label is a failed job.
    #[test]
    fn a_job_sends_brother_qls_instructions() {
        let png = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/brother_ql/png/62-wide-L.png"
        );
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
        // the idle check's connects (ours, owner 2026-12-06) send nothing: the job's is the first with bytes
        let server = std::thread::spawn(move || {
            loop {
                let (mut c, _) = listener.accept().unwrap();
                let mut buf = Vec::new();
                c.read_to_end(&mut buf).unwrap();
                if !buf.is_empty() {
                    return buf;
                }
            }
        });
        let port = Box::new(BrotherQl::new("QL-580N", &format!("tcp://{host}")));
        let (orders_tx, orders) = channel();
        let (events_tx, events) = channel();
        let run = std::thread::spawn(move || port.run(orders, events_tx));

        orders_tx
            .send(Order::Job {
                order: order(None),
                file: png.into(),
            })
            .unwrap();
        let end = job_end(&events);
        assert!(!end.ok);
        assert_eq!(end.reason.as_deref(), Some(NO_LABEL));

        orders_tx
            .send(Order::Job {
                order: order(Some("62")),
                file: png.into(),
            })
            .unwrap();
        let end = job_end(&events);
        assert!(end.ok, "{:?}", end.reason);
        let sent = server.join().unwrap();
        assert_eq!(
            (sent.len(), format!("{:x}", Md5::digest(&sent))),
            (3964, "26f72742a03218ee706ad471eb12c207".to_owned())
        );
        orders_tx.send(Order::Close).unwrap();
        run.join().unwrap();
    }
}
