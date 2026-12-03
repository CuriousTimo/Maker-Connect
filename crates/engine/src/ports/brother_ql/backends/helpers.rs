//! `brother_ql/backends/helpers.py` (brother_ql 0dee94b): `send`, the instructions to a printer
//! and the wait for its status replies.
//!
//! brother_ql: Copyright (c) Philipp Klaus, GPL-3.0-or-later (`reference/brother_ql/LICENSE`).
//!
//! `backend_factory` (`__init__.py:23-40`) is the caller's: `send` gets it as `open`, which
//! builds the backend for the selected name and the identifier. Not ported: `discover`
//! (`helpers.py:17-24`, only the `discover` command uses it). `logger.*`: kept as comments.

use super::generic::BrotherQLBackend;
use super::guess_backend;
use crate::ports::brother_ql::reader::{self, Named, Response};
use std::time::{Duration, Instant};

/// Python's `repr` of a str without `"`, `\\` or unprintables (the `NameError` texts).
fn repr(v: &str) -> String {
    if v.contains('\'') {
        format!("\"{v}\"")
    } else {
        format!("'{v}'")
    }
}

/// The `status` dict (`helpers.py:36-42`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub instructions_sent: bool,
    pub outcome: &'static str,
    pub printer_state: Option<Response>,
    pub did_print: bool,
    pub ready_for_next_job: bool,
}

/// `BrotherQLBackendGeneric.__del__` (`generic.py:54`): CPython disposes `printer` when `send`
/// returns or raises.
struct Disposing(Box<dyn BrotherQLBackend>);

impl Drop for Disposing {
    fn drop(&mut self) {
        self.0.dispose();
    }
}

/// `send(instructions, printer_identifier=None, backend_identifier=None, blocking=True)`
/// (`helpers.py:26-103`).
pub fn send(
    instructions: &[u8],
    printer_identifier: Option<&str>,
    backend_identifier: Option<&str>,
    blocking: bool,
    open: impl FnOnce(&str, Option<&str>) -> Result<Box<dyn BrotherQLBackend>, String>,
) -> Result<Status, String> {
    let mut status = Status {
        instructions_sent: true,
        outcome: "unknown",
        printer_state: None,
        did_print: false,
        ready_for_next_job: false,
    };
    let selected_backend = match backend_identifier.filter(|b| !b.is_empty()) {
        Some(b) => b,
        // guess_backend(None) raises too (`None.startswith`): the bare `except` takes both.
        None => match printer_identifier.map(guess_backend) {
            Some(Ok(b)) => b,
            _ => {
                // logger.info("No backend stated. Selecting the default linux_kernel backend.")
                "linux_kernel"
            }
        },
    };

    let mut printer = Disposing(open(selected_backend, printer_identifier)?);

    let start = Instant::now();
    // logger.info('Sending instructions to the printer. Total: %d bytes.', len(instructions))
    printer.0.write(instructions)?;
    status.outcome = "sent";

    if !blocking {
        return Ok(status);
    }
    if selected_backend == "network" {
        // No need to wait for completion. The network backend doesn't support readback.
        return Ok(status);
    }

    while start.elapsed() < Duration::from_secs(10) {
        let data = printer.0.read(32)?;
        if data.is_empty() {
            std::thread::sleep(Duration::from_millis(5));
            continue;
        }
        // `except ValueError` does not catch the `NameError` that `interpret_response` raises
        // (`reader.py:162`, `:164`): it leaves `send`.
        let result = reader::interpret_response(&data)
            .map_err(|reader::NameError(m, h)| format!("NameError: ({}, {})", repr(m), repr(&h)))?;
        status.printer_state = Some(result.clone());
        // logger.debug('TIME %.3f - result: %s', ...)
        if !result.errors.is_empty() {
            // logger.error('Errors occured: %s', result['errors'])
            status.outcome = "error";
            break;
        }
        if result.status_type == Named::Name("Printing completed") {
            status.did_print = true;
            status.outcome = "printed";
        }
        if result.status_type == Named::Name("Phase change")
            && result.phase_type == Named::Name("Waiting to receive")
        {
            status.ready_for_next_job = true;
        }
        if status.did_print && status.ready_for_next_job {
            break;
        }
    }

    // logger.warning / logger.info on the outcome (`helpers.py:94-101`).
    Ok(status)
}
