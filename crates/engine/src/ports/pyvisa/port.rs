//! The engine's [`Port`] for an SCPI instrument over the pyvisa-py port beside it. **Ours**, as a
//! pyvisa user's script is the user's: what is asked and when.
//!
//! - On start: `open_resource(name)`, `read_termination` set when one is given (pyvisa's default
//!   `None` otherwise), then `query("*IDN?")` once, exactly as pyvisa sends and reads it.
//! - The answer, as `query` returns it (one string, not split), is the report's
//!   [`Identity::idn`]; the device counts as there ([`Event::Back`]) only once it answered.
//! - Anything that fails (the name, the open, the query) is the report's problem, the device not
//!   there ([`Event::Gone`]). Nothing is tried again and nothing is polled: a new try is the
//!   module turned off and on.
//! - Commands and jobs are refused: nothing is sent but `*IDN?` (control comes later, #314).

use super::Error;
use super::messagebased::{MessageBasedResource, open_resource};
use crate::{Event, Order, Port};
use maker_connect_protocol::{CommandDone, Identity, JobEnd, MachineState, Telemetry};
use std::sync::mpsc::{Receiver, Sender};

/// The one query sent (`*IDN?`, as pyvisa's documentation's first example asks it).
pub const IDN_QUERY: &str = "*IDN?";

/// What a command or a job gets.
pub const NO_COMMANDS: &str = "Not Implemented";

/// The port of an SCPI instrument.
pub struct Scpi {
    resource_name: String,
    read_termination: Option<String>,
}

impl Scpi {
    /// `resource_name` as pyvisa takes it (`TCPIP::192.168.1.20::5025::SOCKET`,
    /// `ASRL/dev/ttyUSB0::INSTR`); `read_termination` as a pyvisa user sets it, `None` for
    /// pyvisa's default.
    pub fn new(resource_name: &str, read_termination: Option<String>) -> Scpi {
        Scpi {
            resource_name: resource_name.to_owned(),
            read_termination,
        }
    }
}

/// Open, set the read termination, ask `*IDN?`.
fn identify(
    name: &str,
    read_termination: Option<&str>,
) -> Result<(MessageBasedResource, String), Error> {
    let mut resource = open_resource(name)?;
    let answer = (|| {
        if read_termination.is_some() {
            resource.set_read_termination(read_termination)?;
        }
        resource.query(IDN_QUERY)
    })();
    match answer {
        Ok(idn) => Ok((resource, idn)),
        Err(e) => {
            resource.close();
            Err(e)
        }
    }
}

/// An order: a command or a job is refused; true when it is `Close`.
fn handle(order: Order, events: &Sender<Event>) -> bool {
    match order {
        Order::Close => return true,
        Order::Command { id, .. } => {
            let _ = events.send(Event::Done(CommandDone {
                id,
                ok: false,
                reason: Some(NO_COMMANDS.to_owned()),
                output: Vec::new(),
            }));
        }
        Order::Job { order, .. } | Order::SdJob { order, .. } => {
            let _ = events.send(Event::JobEnd(JobEnd {
                id: order.id,
                ok: false,
                stopped: false,
                reason: Some(NO_COMMANDS.to_owned()),
                restart_line: None,
            }));
        }
        Order::Control(_) | Order::Answer(_) => {}
    }
    false
}

impl Port for Scpi {
    fn run(self: Box<Self>, orders: Receiver<Order>, events: Sender<Event>) {
        // not there until it answered
        let _ = events.send(Event::Gone);
        let mut resource = match identify(&self.resource_name, self.read_termination.as_deref()) {
            Ok((resource, idn)) => {
                let _ = events.send(Event::Telemetry(Box::new(Telemetry {
                    state: MachineState::Idle,
                    identity: Some(Identity {
                        idn: Some(idn),
                        ..Identity::default()
                    }),
                    ..Telemetry::default()
                })));
                let _ = events.send(Event::Back);
                Some(resource)
            }
            Err(e) => {
                let _ = events.send(Event::Telemetry(Box::new(Telemetry {
                    problem: Some(e.to_string()),
                    ..Telemetry::default()
                })));
                None
            }
        };
        while let Ok(order) = orders.recv() {
            if handle(order, &events) {
                break;
            }
        }
        if let Some(r) = resource.as_mut() {
            r.close();
        }
        crate::fail_queued_commands(&orders, &events);
    }
}
