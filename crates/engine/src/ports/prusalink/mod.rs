//! What PrusaLink shows and sends to a printer's screen, for a Marlin printer on the agent
//! (#187, #189). The reference is PrusaLink (`reference/Prusa-Link`, commit
//! `171148ce7dbc7f1fb0633ea519523f3258877e2e`), the maker's own software, files named in each module.
//! PrusaLink has no licence on GitHub ("Freeware" in `setup.py`); the owner decided to port it
//! (2026-11-12, CLAUDE.md).
//!
//! These are deliberate exceptions to "OctoPrint is the reference for a Marlin printer"
//! (`docs/audits/octoprint-marlin.md`): OctoPrint sends no `M73` and no `M117` of its own.

// Ported to the letter (CLAUDE.md, "port, don't paraphrase"): the reference's own structure is kept,
// so clippy's style, complexity and performance rewrites are not applied here; its correctness
// lints still hold.
#![allow(clippy::style, clippy::complexity, clippy::perf)]

pub mod auto_telemetry;
pub mod blinker;
pub mod carousel;
/// Section L compared with PrusaLink's `structures/carousel.py`.
#[cfg(test)]
mod carousel_compare;
pub mod command;
pub mod command_handlers;
pub mod conditions;
pub mod config;
pub mod consts;
pub mod controls;
pub mod file_printer;
/// Section G1 compared with the SDK's `Printer` (Linux only: it needs inotify).
#[cfg(all(test, target_os = "linux"))]
mod g1_compare;
/// Section G2 compared with PrusaLink's `MyPrinter` (Linux only: the SDK printer needs inotify).
#[cfg(all(test, target_os = "linux"))]
mod g2_compare;
/// Section H1 compared with PrusaLink's `command_handlers.py`.
#[cfg(test)]
mod h1_compare;
/// Section H2 compared with PrusaLink's `file_printer.py`.
#[cfg(test)]
mod h2_printer_compare;
/// Section H2 compared with PrusaLink's `print_stats.py`.
#[cfg(test)]
mod h2_stats_compare;
/// Section H2 compared with PrusaLink's `filesystem/storage.py` (Unix permissions).
#[cfg(all(test, unix))]
mod h2_storage_compare;
pub mod heap;
pub mod helpers;
/// Section I compared with PrusaLink's `web/controls.py`.
#[cfg(test)]
mod i_compare;
pub mod instruction;
pub mod ip_updater;
pub mod is_planner_fed;
pub mod item_updater;
pub mod job;
/// Section K compared with PrusaLink's `ip_updater.py`.
#[cfg(test)]
mod k_compare;
pub mod keepalive;
pub mod lcd_printer;
/// Section L compared with PrusaLink's `lcd_printer.py` (in a test process of its own).
#[cfg(test)]
mod lcd_printer_compare;
pub mod link_lcd_printer;
pub mod link_print_stats;
pub mod mc_singleton;
pub mod mmu_observer;
pub mod model;
pub mod model_classes;
pub mod module_data_classes;
pub mod my_printer;
pub mod print_stat_doubler;
pub mod print_stats;
pub mod printer_polling;
pub mod prusa_link;
pub mod pydantic;
pub mod regular_expressions;
pub mod sd_card;
#[cfg(target_os = "linux")]
pub mod serial;
pub mod serial_adapter;
pub mod serial_parser;
pub mod serial_queue;
pub mod sortedcontainers;
pub mod special_commands;
pub mod state_manager;
pub mod storage;
pub mod telemetry_passer;
pub mod udev;
pub mod unidecode;
pub mod updatable;
pub mod util;
#[rustfmt::skip]
mod unidecode_data;

/// The tests run PrusaLink's own Python (`reference/.venv-prusalink`) on the same examples, as the
/// estimator's test runs OctoPrint's.
#[cfg(test)]
pub(crate) mod python {
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    pub const COMMON: &str = include_str!("driver_common.py");

    fn repo() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    fn var_or(var: &str, local: &str) -> PathBuf {
        std::env::var_os(var)
            .map(PathBuf::from)
            .unwrap_or_else(|| repo().join(local))
    }

    /// `COMMON` and `driver` run with `stdin`; the one JSON line it prints. As the SDK's reference
    /// tests (crates/connect-sdk/tests/download_reference.rs): the Python with PrusaLink's
    /// packages in `PRUSALINK_PYTHON`, PrusaLink's and the SDK's checkouts in `PRUSALINK_SRC` and
    /// `PRUSALINK_SDK_SRC` (CI), else the local `reference/`; `None` (said on stderr) without
    /// that Python, and the test passes.
    pub fn run(driver: &str, stdin: &serde_json::Value) -> Option<serde_json::Value> {
        let python = var_or("PRUSALINK_PYTHON", "reference/.venv-prusalink/bin/python");
        if !python.exists() {
            eprintln!("not compared: no Python at {python:?} (set PRUSALINK_PYTHON)");
            return None;
        }
        let link = var_or("PRUSALINK_SRC", "reference/Prusa-Link");
        // the SDK at PrusaLink's pin c0d7d233 (`docs/archive/plans/mk3-port-plan.md`)
        let sdk = var_or(
            "PRUSALINK_SDK_SRC",
            "reference/Prusa-Connect-SDK-Printer-c0d7d233",
        );
        let mut child = Command::new(&python)
            .args(["-I", "-W", "ignore", "-c"])
            .arg(format!("{COMMON}\n{driver}"))
            .arg(&link)
            .arg(&sdk)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap_or_else(|e| panic!("{}: {e}", python.display()));
        child
            .stdin
            .take()
            .unwrap()
            .write_all(stdin.to_string().as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "the Python driver failed");
        Some(serde_json::from_slice(&out.stdout).expect("one JSON line"))
    }
}
