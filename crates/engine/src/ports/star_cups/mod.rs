//! The Star TSP143IIILAN port (#311): **Star's own CUPS driver**, Star CUPS Driver 3.16.0 for Linux
//! (`reference/star-cups-driver-3.16.0`, tarball sha256
//! `07ebeb4f3492eea6160aeb59038bbacf809f0c036e6a8e0a6665f738583fb1a2`), the filter `rastertostar` with
//! `ppd/tsp143.ppd` (`*cupsModelNumber: 143`), on CUPS 2.4.20 (`ef80eea`) as its runtime: the PPD marking
//! and `cupsRasterInterpretPPD` of `dymo_cups::cups`, and the `socket` backend (raw TCP 9100; owner
//! 2026-12-06 "9100, begin maar").
//!
//! Licence: `rastertostar.c` and the PPD are GPL-2 "or (at your option) any later version" (Copyright (C)
//! 2004-2024 Star Micronics Co., Ltd.), taken as GPL-3 so they combine with this program's AGPL-3.0 (owner
//! 2026-12-04, again 2026-12-06 over the EULA's §2(b): "ja porten").
//!
//! | Reference | Here |
//! |---|---|
//! | `src/rastertostar.c` | [`rastertostar`] |
//! | `ppd/tsp143.ppd` | [`ppd_tsp143`] (generated, checked by `scripts/star-tsp143-audit-check.py`) |
//! | CUPS `backend/socket.c`, `network.c`, `runloop.c`, `snmp-supplies.c`; `cups/http-addrlist.c` | [`socket_backend`] |
//!
//! **Ours:** [`page`] (the PNG as the page CUPS would hand the filter) and [`port`] (the engine's top edge).

#![allow(clippy::style, clippy::complexity, clippy::perf)]

// Generated (byte for byte its generator's output, checked): cargo fmt leaves it alone.
#[rustfmt::skip]
pub mod ppd_tsp143;
#[cfg(feature = "devices")]
pub mod page;
#[cfg(feature = "devices")]
pub mod port;
#[cfg(feature = "devices")]
pub mod rastertostar;
#[cfg(feature = "devices")]
pub mod socket_backend;

#[cfg(feature = "devices")]
pub use port::Tsp143;

use super::dymo_cups::cups::ppd::PpdFile;

/// `ppdOpenFile` of `tsp143.ppd`: nothing marked.
pub fn tsp143_ppd() -> PpdFile {
    PpdFile::new(
        ppd_tsp143::MODEL_NAME,
        ppd_tsp143::OPTIONS,
        ppd_tsp143::SIZES,
    )
}
