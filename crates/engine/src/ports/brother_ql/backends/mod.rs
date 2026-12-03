//! `brother_ql/backends/__init__.py` (brother_ql 0dee94b): the backends and `guess_backend`.
//!
//! brother_ql: Copyright (c) Philipp Klaus, GPL-3.0-or-later (`reference/brother_ql/LICENSE`).
//!
//! Not ported: `linux_kernel` (`/dev/usb/lp*`, Linux only); the agent uses `pyusb` for USB on every
//! OS (owner 2026-12-03: USB and network on Windows, Linux and macOS). `backend_factory` is the
//! caller's `match` on the name.

pub mod generic;
pub mod helpers;
pub mod network;
pub mod pyusb;

/// `available_backends` (`__init__.py:5-9`).
pub const AVAILABLE_BACKENDS: [&str; 3] = ["pyusb", "network", "linux_kernel"];

/// `guess_backend(identifier)` (`__init__.py:11-20`).
pub fn guess_backend(identifier: &str) -> Result<&'static str, String> {
    if identifier.starts_with("usb://") || identifier.starts_with("0x") {
        Ok("pyusb")
    } else if identifier.starts_with("file://")
        || identifier.starts_with("/dev/usb/")
        || identifier.starts_with("lp")
    {
        Ok("linux_kernel")
    } else if identifier.starts_with("tcp://") {
        Ok("network")
    } else {
        Err(format!(
            "Cannot guess backend for given identifier: {identifier}"
        ))
    }
}
