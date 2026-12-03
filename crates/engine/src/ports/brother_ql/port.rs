//! The port's top edge: the engine's [`Port`] for the Brother QL, over the brother_ql port beside
//! it. **Ours**, as `ports/labelle/port.rs`; brother_ql has no such part.
//!
//! - A job is a PNG, printed as `brother_ql -m <model> -p <printer> print -l <label> <file>` does
//!   (`cli.py:135-148`): `convert()` with `exception_on_warning = True` and the command's defaults
//!   (`cli.py:126-133`: rotate auto, threshold 70, no dither, no compression, no red, 300 dpi,
//!   cut), then `send(..., blocking=True)`. `--lq` is not passed on: `convert()` reads `hq`
//!   (`conversion.py:62`), so the command always prints in high quality, and so does this.
//! - The label is the order's `page_size`, a brother_ql label identifier ("62", "29x90", ...):
//!   from the order, never defaulted (`-l` has no default, `cli.py:125`).
//! - A job ends done when brother_ql raises nothing (the command's exit 0), failed with the
//!   exception's message otherwise. `send()`'s outcome ("printed", "error", "sent") and the
//!   printer's errors are what brother_ql logs (`helpers.py:80-101`): shown as the problem.
//! - Nothing is sent while no job runs: brother_ql has no idle polling.
//! - A command, a pause/resume/stop or an answer fails loudly: brother_ql has none.

use super::backends::generic::BrotherQLBackend;
use super::backends::helpers::{self, Status};
use super::backends::network::BrotherQLBackendNetwork;
use super::backends::pyusb::{BrotherQLBackendPyUSB, list_available_devices};
use super::conversion::{self, Options};
use super::raster::{BrotherQLError, BrotherQLRaster};
use crate::ports::labelle::pillow::open::open;
use crate::ports::labelle::pyusb::Backend;
use crate::{Event, Order, Port};
use maker_connect_protocol::{CommandDone, JobEnd, MachineState, Telemetry};
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender};

pub const NO_SUCH_CONTROL: &str = "brother_ql has no such control";
pub const NO_JOB_CONTROL: &str =
    "brother_ql has no pause, resume or stop: a label prints in one go";
pub const NO_QUESTION: &str = "brother_ql asks no question to answer";
pub const NO_LABEL: &str = "no label chosen (brother_ql's --label)";

/// Makes the USB backend of a print (the system's USB devices as they are then).
pub type MakeBackend = Box<dyn Fn() -> Result<Rc<dyn Backend>, String> + Send>;

/// Where the printer is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Connection {
    /// USB: the first printer `list_available_devices` finds (`brother_ql discover`'s first).
    /// ponytail: one Brother on the agent's USB; choose by identifier when there are two.
    Usb,
    /// `tcp://<host>` (port 9100, `network.py:49`).
    Network(String),
}

/// The port of a Brother QL.
pub struct BrotherQl {
    /// brother_ql's model identifier ("QL-580N", `models.py`).
    model: String,
    connection: Connection,
    make_backend: MakeBackend,
}

impl BrotherQl {
    /// The port over nusb (the system's USB).
    pub fn new(model: &str, connection: Connection) -> BrotherQl {
        BrotherQl::with_backend(
            model,
            connection,
            Box::new(|| {
                let backend = crate::ports::labelle::nusb_backend::NusbBackend::new()
                    .map_err(|e| e.to_string())?;
                Ok(Rc::new(backend) as Rc<dyn Backend>)
            }),
        )
    }

    /// The port over another USB backend (the tests').
    pub fn with_backend(
        model: &str,
        connection: Connection,
        make_backend: MakeBackend,
    ) -> BrotherQl {
        BrotherQl {
            model: model.to_owned(),
            connection,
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
        let instructions =
            conversion::convert(&mut qlr, &[image], label, &Options::default()).map_err(error)?;
        match &self.connection {
            Connection::Network(host) => {
                let printer = format!("tcp://{host}");
                helpers::send(
                    &instructions,
                    Some(&printer),
                    Some("network"),
                    true,
                    |_, id| {
                        Ok(
                            Box::new(BrotherQLBackendNetwork::new(id.unwrap_or_default())?)
                                as Box<dyn BrotherQLBackend>,
                        )
                    },
                )
            }
            Connection::Usb => {
                let backend = (self.make_backend)()?;
                let printer = list_available_devices(&backend)
                    .map_err(super::backends::pyusb::py)?
                    .into_iter()
                    .next()
                    .map(|(id, _)| id)
                    .ok_or_else(|| "no Brother printer on USB".to_owned())?;
                helpers::send(
                    &instructions,
                    Some(&printer),
                    Some("pyusb"),
                    true,
                    |_, id| {
                        Ok(Box::new(BrotherQLBackendPyUSB::new(
                            id.unwrap_or_default(),
                            &backend,
                        )?) as Box<dyn BrotherQLBackend>)
                    },
                )
            }
        }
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
        while let Ok(order) = orders.recv() {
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
    /// and label (`tests/brother_ql/convert.txt`: `62-wide-L.png QL-580N 62 default|3964
    /// 26f72742a03218ee706ad471eb12c207`); no label is a failed job.
    #[test]
    fn a_job_sends_brother_qls_instructions() {
        let png = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/brother_ql/png/62-wide-L.png"
        );
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
        let server = std::thread::spawn(move || {
            let (mut c, _) = listener.accept().unwrap();
            let mut buf = Vec::new();
            c.read_to_end(&mut buf).unwrap();
            buf
        });
        let port = Box::new(BrotherQl::new("QL-580N", Connection::Network(host)));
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
