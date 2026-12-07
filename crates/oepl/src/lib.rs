//! Port of OpenEPaperLink's ESP32 access point, the S3 side of the link to the radio
//! (`github.com/OpenEPaperLink/OpenEPaperLink` `fb76dc8`, 2026-12-04, `reference/OpenEPaperLink`).
//!
//! (c) the OpenEPaperLink contributors. Licensed under CC BY-NC-SA 4.0 (`LICENSE`, OpenEPaperLink's
//! own); this port too. Non-commercial: no commercial use or distribution.
//!
//! Function by function, with the reference's names in the comments (`name` (file:lines)); checked
//! by `scripts/oepl-audit-check.py`, audit `docs/audits/oepl-v2-link.md`.

pub mod radio_v2;
pub mod v2transport;
