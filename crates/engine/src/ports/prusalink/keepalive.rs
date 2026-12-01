//! PrusaLink's `printer_adapter/keepalive.py` (`reference/Prusa-Link`, `171148ce`): Contains the
//! keepalive implementation (#251, section F1).
//!
//! **Differences:**
//! 1. `metaclass=MCSingleton` (`:18`): one keepalive per printer module (section A).
//! 2. `monotonic()` is the time since a fixed point of the process (`state_manager.rs`'s
//!    [`Real`](super::state_manager::Real)).

use std::sync::{Arc, Mutex, Weak};

use maker_connect_gcode_metadata::py::PyErr;

use super::consts::KEEPALIVE_INTERVAL;
use super::helpers::{SerialQueue, enqueue_instruction, wait_for_instruction};
use super::state_manager::{Env, Real};
use crate::ports::python::py_threading::{Event, RuntimeError, Thread};

/// `KeepaliveMode` (`:12-15`): The modes the keepalive can be in
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeepaliveMode {
    Pl, // PrusaLink
    Pc, // PrusaConnect
}

impl KeepaliveMode {
    /// `.value`
    pub fn value(self) -> &'static str {
        match self {
            KeepaliveMode::Pl => "PL",
            KeepaliveMode::Pc => "PC",
        }
    }
}

/// `monotonic()`
fn monotonic() -> f64 {
    Real.monotonic()
}

/// `Keepalive` (`:18-64`): Its job is to keep the PrusaLink printer mode on
pub struct Keepalive {
    pub serial_queue: Arc<dyn SerialQueue + Send + Sync>,
    mode: Mutex<KeepaliveMode>,
    pub quit_evt: Event,
    pub wait_evt: Event,
    pub keepalive_thread: Thread,
    last_keepalive: Mutex<f64>,
    me: Weak<Keepalive>,
}

impl Keepalive {
    /// `__init__(serial_queue)` (`:21-31`)
    pub fn new(serial_queue: Arc<dyn SerialQueue + Send + Sync>) -> Arc<Keepalive> {
        Arc::new_cyclic(|me| Keepalive {
            serial_queue,
            mode: Mutex::new(KeepaliveMode::Pl),
            quit_evt: Event::new(),
            wait_evt: Event::new(),
            // name="Keepalive"
            keepalive_thread: Thread::new(false),
            last_keepalive: Mutex::new(monotonic() - KEEPALIVE_INTERVAL as f64),
            me: me.clone(),
        })
    }

    /// `self.mode`
    pub fn mode(&self) -> KeepaliveMode {
        *self.mode.lock().unwrap()
    }

    /// `start()` (`:33-35`): Starts the module
    pub fn start(&self) -> Result<(), RuntimeError> {
        let me = self.me.clone();
        self.keepalive_thread.start(move || {
            if let Some(keepalive) = me.upgrade() {
                let _ = keepalive.keepalive();
            }
        })
    }

    /// `set_use_connect(use_connect)` (`:37-41`): Changes the mode of the keepalive
    pub fn set_use_connect(&self, use_connect: bool) {
        *self.mode.lock().unwrap() = if use_connect {
            KeepaliveMode::Pc
        } else {
            KeepaliveMode::Pl
        };
        *self.last_keepalive.lock().unwrap() = monotonic() - KEEPALIVE_INTERVAL as f64;
        self.wait_evt.set();
    }

    /// `_keepalive()` (`:43-55`): Keep sending out a signal, that PrusaLink is connected
    pub fn keepalive(&self) -> Result<(), PyErr> {
        while !self.quit_evt.is_set() {
            let instruction = enqueue_instruction(
                self.serial_queue.as_ref(),
                &format!("M79 S\"{}\"", self.mode().value()),
                true,
                false,
            )?;
            *self.last_keepalive.lock().unwrap() = monotonic();
            wait_for_instruction(instruction.as_ref(), &|| true, Some(&self.quit_evt), None);
            let to_wait =
                *self.last_keepalive.lock().unwrap() + KEEPALIVE_INTERVAL as f64 - monotonic();
            if to_wait >= 0.0 {
                self.wait_evt.wait(Some(to_wait));
            }
            if self.wait_evt.is_set() {
                self.wait_evt.clear();
            }
        }
        Ok(())
    }

    /// `stop()` (`:57-60`): Stops the keepalive sender
    pub fn stop(&self) {
        self.quit_evt.set();
        self.wait_evt.set();
    }

    /// `wait_stopped()` (`:62-64`): Waits for Keepalive thread to stop
    pub fn wait_stopped(&self) -> Result<(), RuntimeError> {
        self.keepalive_thread.join(None)
    }
}

#[cfg(test)]
mod tests;
