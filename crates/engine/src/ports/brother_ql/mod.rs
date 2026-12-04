//! The Brother QL-580N and QL-1060N port (#307): a port of **brother_ql**
//! (github.com/pklaus/brother_ql, GPL-3.0-or-later, commit
//! `0dee94b5fc3721159bae556b8bd2d975f92b7b8b`, in `reference/brother_ql`). Its source files, one
//! Rust file each, function by function:
//!
//! | brother_ql (`brother_ql/`) | here |
//! |---|---|
//! | `models.py` (with `helpers.py`'s `get_element_by_identifier`) | `models.rs` |
//! | `raster.py`, `exceptions.py` | `raster.rs` |
//! | `labels.py` | `labels.rs` |
//! | `conversion.py` | `conversion.rs` |
//! | `reader.py` (the status reply) | `reader.rs` |
//! | `backends/__init__.py`, `generic.py`, `helpers.py` (`send`), `network.py`, `pyusb.py` | `backends/` |
//!
//! Its runtime: Pillow, the labelle port's (`ports/labelle/pillow`). Port notes:
//! `docs/notes/brother-ql-port.md`. brother_ql is GPL-3.0-or-later, which fits Maker Connect's
//! AGPL-3.0.

// Ported to the letter (CLAUDE.md, "port, don't paraphrase"), as `ports/labelle`.
#![allow(clippy::style, clippy::complexity, clippy::perf)]
#[cfg(feature = "devices")]
pub mod backends;
#[cfg(all(test, feature = "devices"))]
mod backends_tests;
#[cfg(feature = "devices")]
pub mod conversion;
// The labels and models are data, the hub's too (its label sizes): no `devices` needed.
pub mod labels;
pub mod models;
#[cfg(feature = "devices")]
pub mod port;
#[cfg(feature = "devices")]
pub mod raster;
#[cfg(feature = "devices")]
pub mod reader;
// Ours, not brother_ql's (#309): a network printer's status over SNMP.
#[cfg(feature = "devices")]
pub mod snmp;
#[cfg(all(test, feature = "devices"))]
mod tests;
