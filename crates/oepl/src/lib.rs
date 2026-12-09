//! Port of OpenEPaperLink's ESP32 access point, the S3 side of the link to the radio
//! (`github.com/OpenEPaperLink/OpenEPaperLink` `fb76dc8`, 2026-12-04, `reference/OpenEPaperLink`).
//!
//! (c) the OpenEPaperLink contributors. Licensed under CC BY-NC-SA 4.0 (`LICENSE`, OpenEPaperLink's
//! own); this port too. Non-commercial: no commercial use or distribution.
//!
//! Function by function, with the reference's names in the comments (`name` (file:lines)); checked
//! by `scripts/oepl-audit-check.py`, audit `docs/audits/oepl-v2-link.md`.

/// `Serial.printf(...)` / `Serial.print(...)`: one call to the log port.
macro_rules! log {
    ($t:expr, $($a:tt)*) => { $t.io.log(format!($($a)*).as_bytes()) };
}

pub mod colorquant;
pub mod contentmanager;
pub mod legacytransport;
pub mod makeimage;
pub mod radio_v2;
pub mod radiotransport;
pub mod serialap;
pub mod tag_db;
pub mod v2transport;
