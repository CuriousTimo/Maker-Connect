// Ported from Star CUPS Driver 3.16.0 for Linux (reference/star-cups-driver-3.16.0,
//   src/Star_CUPS_Driver/src/rastertostar.c).
//
// Copyright (C) 2004-2024 Star Micronics Co., Ltd.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU
// General Public License as published by the Free Software Foundation; either version 2 of the License,
// or (at your option) any later version (taken as version 3, so it combines with this program's AGPL-3.0;
// owner 2026-12-04 "ja, porten onder GPL-2.0-or-later", 2026-12-06 "ja porten").
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even
// the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU General Public
// License for more details.

//! `rastertostar.c`, the Linux build (no `__APPLE__`, no `RPMBUILD`), function by function. Every model's
//! branch is kept as the C has it; the PPD is `tsp143.ppd` only ([`super::ppd_tsp143`], model 143).
//! The command tables are generated from the C source and checked byte for byte by
//! `scripts/star-tsp143-audit-check.py` (`tables`, `check`).
//!
//! `putchar`/`printf` go to `out` (the filter's stdout), `fprintf(stderr, ...)` to [`stderr`]. The PPD
//! is opened by `open_ppd` (`ppdOpenFile(getenv("PPD"))`). Not ported: `jobSetupForPromotion`,
//! `endJobForPromotion` (never called), the `RPMBUILD` dlopen path, the `__APPLE__` paths.

use super::super::dymo_cups::cups::options::{CupsOption, cups_parse_options};
use super::super::dymo_cups::cups::ppd::PpdFile;
use super::super::dymo_cups::cups::raster::CupsRaster;
use super::super::dymo_cups::stderr;
use std::io::Write;

// definitions for model number (:127-144)
const HSP7000R: i32 = 70001;
const TSP1000: i32 = 1000;
const TUP992: i32 = 992;
const TUP942: i32 = 942;
const TSP800: i32 = 800;
const TSP800II: i32 = 8002;
const TSP828L: i32 = 828;
const TSP700II: i32 = 7002;
const TSP700: i32 = 700;
const TSP654: i32 = 654;
const TSP651: i32 = 651;
const TSP643: i32 = 643;
const TSP613: i32 = 613;
const TUP542: i32 = 542;
const TUP592: i32 = 592;
const FVP10: i32 = 10;
const TSP143: i32 = 143;
const TSP113: i32 = 113;

// definitions for printable width (:147-181)
const HSP7000R_MAX_WIDTH: i32 = 72;
const HSP7000R_STD_WIDTH: i32 = 72;
const TSP1000_MAX_WIDTH: i32 = 80;
const TSP1000_STD_WIDTH: i32 = 80;
const TUP900_MAX_WIDTH: i32 = 104;
const TUP900_STD_WIDTH: i32 = 104;
const TSP800_MAX_WIDTH: i32 = 104;
const TSP800_STD_WIDTH: i32 = 104;
const TSP800II_MAX_WIDTH: i32 = 104;
const TSP800II_STD_WIDTH: i32 = 104;
const TSP828L_MAX_WIDTH: i32 = 104;
const TSP828L_STD_WIDTH: i32 = 104;
const TSP700_MAX_WIDTH: i32 = 80;
const TSP700_STD_WIDTH: i32 = 72;
const TSP650_MAX_WIDTH: i32 = 80;
const TSP650_STD_WIDTH: i32 = 72;
const TSP600_MAX_WIDTH: i32 = 72;
const TSP600_STD_WIDTH: i32 = 72;
const TUP500_MAX_WIDTH: i32 = 82;
const TUP500_STD_WIDTH: i32 = 82;
const FVP10_MAX_WIDTH: i32 = 72;
const FVP10_STD_WIDTH: i32 = 72;
const TSP100_MAX_WIDTH: i32 = 72;
const TSP100_STD_WIDTH: i32 = 72;

const FOCUS_LEFT: i32 = 0;
const FOCUS_CENTER: i32 = 1;
const FOCUS_RIGHT: i32 = 2;

const BUZZER_DOC_TOP: i32 = 1;
const BUZZER_DOC_BTM: i32 = 2;

const DATACANCEL_DOC: i32 = 1;

const MELODYSPEAKER_DOC_TOP: i32 = 1;
const MELODYSPEAKER_DOC_BTM: i32 = 2;

const MELODYSPEAKER_AREA_1: i32 = 0;

const PAGETYPE_RECEIPT: usize = 0;
const PAGETYPE_TICKET: i32 = 1;

/// `presenterActionCommand` (rastertostar.c), checked byte for byte by `scripts/star-tsp143-audit-check.py`.
#[rustfmt::skip]
const PRESENTER_ACTION_COMMAND: &[&[u8]] = &[
    &[0x1b, 0x16, 0x32, 0x00],
    &[0x1b, 0x16, 0x32, 0x01],
    &[0x1b, 0x16, 0x32, 0x02],
    &[0x1b, 0x16, 0x32, 0x03],
    &[0x1b, 0x16, 0x32, 0x04],
];
/// `presenterTimeoutCommand` (rastertostar.c), checked byte for byte by `scripts/star-tsp143-audit-check.py`.
#[rustfmt::skip]
const PRESENTER_TIMEOUT_COMMAND: &[&[u8]] = &[
    &[0x1b, 0x16, 0x31, 0x00],
    &[0x1b, 0x16, 0x31, 0x14],
    &[0x1b, 0x16, 0x31, 0x28],
    &[0x1b, 0x16, 0x31, 0x3c],
    &[0x1b, 0x16, 0x31, 0x50],
    &[0x1b, 0x16, 0x31, 0x64],
    &[0x1b, 0x16, 0x31, 0x78],
    &[0x1b, 0x16, 0x31, 0x8c],
    &[0x1b, 0x16, 0x31, 0xa0],
    &[0x1b, 0x16, 0x31, 0xb4],
    &[0x1b, 0x16, 0x31, 0xc8],
    &[0x1b, 0x16, 0x31, 0xdc],
    &[0x1b, 0x16, 0x31, 0xf0],
];
/// `snoutControlCommand` (rastertostar.c), checked byte for byte by `scripts/star-tsp143-audit-check.py`.
#[rustfmt::skip]
const SNOUT_CONTROL_COMMAND: &[&[u8]] = &[
    &[0x1b, 0x1d, 0x1a, 0x11, 0x30, 0x00, 0x00],
    &[0x1b, 0x1d, 0x1a, 0x11, 0x31, 0x00, 0x00],
    &[0x1b, 0x1d, 0x1a, 0x11, 0x32, 0x00, 0x00],
    &[0x1b, 0x1d, 0x1a, 0x11, 0x33, 0x00, 0x00],
];
/// `snout1IntervalCommand` (rastertostar.c), checked byte for byte by `scripts/star-tsp143-audit-check.py`.
#[rustfmt::skip]
const SNOUT1_INTERVAL_COMMAND: &[&[u8]] = &[
    &[0x1b, 0x1d, 0x1a, 0x12, 0x31, 0x00, 0x00],
    &[0x1b, 0x1d, 0x1a, 0x12, 0x31, 0x04, 0x04],
    &[0x1b, 0x1d, 0x1a, 0x12, 0x31, 0x0a, 0x0a],
    &[0x1b, 0x1d, 0x1a, 0x12, 0x31, 0x14, 0x14],
];
/// `snout2IntervalCommand` (rastertostar.c), checked byte for byte by `scripts/star-tsp143-audit-check.py`.
#[rustfmt::skip]
const SNOUT2_INTERVAL_COMMAND: &[&[u8]] = &[
    &[0x1b, 0x1d, 0x1a, 0x12, 0x32, 0x00, 0x00],
    &[0x1b, 0x1d, 0x1a, 0x12, 0x32, 0x04, 0x04],
    &[0x1b, 0x1d, 0x1a, 0x12, 0x32, 0x0a, 0x0a],
    &[0x1b, 0x1d, 0x1a, 0x12, 0x32, 0x14, 0x14],
];
/// `documentTopSoundCommand` (rastertostar.c), checked byte for byte by `scripts/star-tsp143-audit-check.py`.
#[rustfmt::skip]
const DOCUMENT_TOP_SOUND_COMMAND: &[&[u8]] = &[
    &[0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x03, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x04, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x05, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x06, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x07, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x08, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x09, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x0a, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x0b, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x0c, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x0d, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x0e, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x0f, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x10, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x11, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x12, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x13, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x14, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
];
/// `documentBottomSoundCommand` (rastertostar.c), checked byte for byte by `scripts/star-tsp143-audit-check.py`.
#[rustfmt::skip]
const DOCUMENT_BOTTOM_SOUND_COMMAND: &[&[u8]] = &[
    &[0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x03, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x04, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x05, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x06, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x07, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x08, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x09, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x0a, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x0b, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x0c, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x0d, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x0e, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x0f, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x10, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x11, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x12, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x13, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    &[0x1b, 0x1d, 0x73, 0x4f, 0x00, 0x31, 0x14, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
];
/// `topSearchCommand` (rastertostar.c), checked byte for byte by `scripts/star-tsp143-audit-check.py`.
#[rustfmt::skip]
const TOP_SEARCH_COMMAND: &[&[u8]] = &[
    &[0x1b, 0x2a, 0x72, 0x54, 0x32, 0x00],
    &[0x1b, 0x2a, 0x72, 0x54, 0x31, 0x00],
];
/// `printerInitializeCommand` (rastertostar.c), checked byte for byte by `scripts/star-tsp143-audit-check.py`.
#[rustfmt::skip]
const PRINTER_INITIALIZE_COMMAND: &[&[u8]] = &[
    &[0x1b, 0x40],
];
/// `printableWidthCommand` (rastertostar.c), checked byte for byte by `scripts/star-tsp143-audit-check.py`.
#[rustfmt::skip]
const PRINTABLE_WIDTH_COMMAND: &[&[u8]] = &[
    &[0x1b, 0x1e, 0x41, 0x00],
    &[0x1b, 0x1e, 0x41, 0x01],
    &[0x1b, 0x1e, 0x41, 0x02],
    &[0x1b, 0x1e, 0x41, 0x03],
    &[0x1b, 0x1e, 0x41, 0x04],
    &[0x1b, 0x1e, 0x41, 0x05],
    &[0x1b, 0x1e, 0x41, 0x06],
];
/// `printDensityCommand` (rastertostar.c), checked byte for byte by `scripts/star-tsp143-audit-check.py`.
#[rustfmt::skip]
const PRINT_DENSITY_COMMAND: &[&[u8]] = &[
    &[0x1b, 0x1e, 0x64, 0x36],
    &[0x1b, 0x1e, 0x64, 0x35],
    &[0x1b, 0x1e, 0x64, 0x34],
    &[0x1b, 0x1e, 0x64, 0x33],
    &[0x1b, 0x1e, 0x64, 0x32],
    &[0x1b, 0x1e, 0x64, 0x31],
    &[0x1b, 0x1e, 0x64, 0x30],
];
/// `cashDrawer1PulseWidthCommand` (rastertostar.c), checked byte for byte by `scripts/star-tsp143-audit-check.py`.
#[rustfmt::skip]
const CASH_DRAWER1_PULSE_WIDTH_COMMAND: &[&[u8]] = &[
    &[0x1b, 0x07, 0x01, 0x14],
    &[0x1b, 0x07, 0x0a, 0x14],
    &[0x1b, 0x07, 0x14, 0x14],
    &[0x1b, 0x07, 0x1e, 0x14],
    &[0x1b, 0x07, 0x28, 0x14],
    &[0x1b, 0x07, 0x32, 0x14],
    &[0x1b, 0x07, 0x3c, 0x14],
    &[0x1b, 0x07, 0x46, 0x14],
    &[0x1b, 0x07, 0x50, 0x14],
    &[0x1b, 0x07, 0x5a, 0x14],
    &[0x1b, 0x07, 0x64, 0x14],
    &[0x1b, 0x07, 0x6e, 0x14],
    &[0x1b, 0x07, 0x78, 0x14],
];
/// `melodySpeakerSettingCommand` (rastertostar.c), checked byte for byte by `scripts/star-tsp143-audit-check.py`.
#[rustfmt::skip]
const MELODY_SPEAKER_SETTING_COMMAND: &[&[u8]] = &[
    &[0x1b, 0x1d, 0x19, 0x11, 0x02, 0x09, 0x01, 0x1b, 0x1d, 0x19, 0x12, 0x02, 0x01, 0x00],
    &[0x1b, 0x1d, 0x19, 0x11, 0x02, 0x08, 0x02, 0x1b, 0x1d, 0x19, 0x12, 0x02, 0x01, 0x00],
    &[0x1b, 0x1d, 0x19, 0x11, 0x02, 0x07, 0x03, 0x1b, 0x1d, 0x19, 0x12, 0x02, 0x01, 0x00],
    &[0x1b, 0x1d, 0x19, 0x11, 0x02, 0x06, 0x04, 0x1b, 0x1d, 0x19, 0x12, 0x02, 0x01, 0x00],
    &[0x1b, 0x1d, 0x19, 0x11, 0x02, 0x05, 0x05, 0x1b, 0x1d, 0x19, 0x12, 0x02, 0x01, 0x00],
    &[0x1b, 0x1d, 0x19, 0x11, 0x02, 0x04, 0x01, 0x1b, 0x1d, 0x19, 0x12, 0x02, 0x02, 0x00],
    &[0x1b, 0x1d, 0x19, 0x11, 0x02, 0x04, 0x06, 0x1b, 0x1d, 0x19, 0x12, 0x02, 0x01, 0x00],
    &[0x1b, 0x1d, 0x19, 0x11, 0x02, 0x03, 0x02, 0x1b, 0x1d, 0x19, 0x12, 0x02, 0x02, 0x00],
    &[0x1b, 0x1d, 0x19, 0x11, 0x02, 0x03, 0x03, 0x1b, 0x1d, 0x19, 0x12, 0x02, 0x02, 0x00],
    &[0x1b, 0x1d, 0x19, 0x11, 0x02, 0x03, 0x07, 0x1b, 0x1d, 0x19, 0x12, 0x02, 0x01, 0x00],
    &[0x1b, 0x1d, 0x19, 0x11, 0x02, 0x02, 0x04, 0x1b, 0x1d, 0x19, 0x12, 0x02, 0x02, 0x00],
    &[0x1b, 0x1d, 0x19, 0x11, 0x02, 0x02, 0x08, 0x1b, 0x1d, 0x19, 0x12, 0x02, 0x01, 0x00],
    &[0x1b, 0x1d, 0x19, 0x11, 0x02, 0x01, 0x01, 0x1b, 0x1d, 0x19, 0x12, 0x02, 0x05, 0x00],
    &[0x1b, 0x1d, 0x19, 0x11, 0x02, 0x01, 0x03, 0x1b, 0x1d, 0x19, 0x12, 0x02, 0x03, 0x00],
    &[0x1b, 0x1d, 0x19, 0x11, 0x02, 0x01, 0x04, 0x1b, 0x1d, 0x19, 0x12, 0x02, 0x02, 0x00],
    &[0x1b, 0x1d, 0x19, 0x11, 0x02, 0x01, 0x05, 0x1b, 0x1d, 0x19, 0x12, 0x02, 0x02, 0x00],
    &[0x1b, 0x1d, 0x19, 0x11, 0x02, 0x01, 0x06, 0x1b, 0x1d, 0x19, 0x12, 0x02, 0x02, 0x00],
    &[0x1b, 0x1d, 0x19, 0x11, 0x02, 0x01, 0x07, 0x1b, 0x1d, 0x19, 0x12, 0x02, 0x02, 0x00],
    &[0x1b, 0x1d, 0x19, 0x11, 0x02, 0x01, 0x09, 0x1b, 0x1d, 0x19, 0x12, 0x02, 0x01, 0x00],
];
/// `takenSensorControlCommand` (rastertostar.c), checked byte for byte by `scripts/star-tsp143-audit-check.py`.
#[rustfmt::skip]
const TAKEN_SENSOR_CONTROL_COMMAND: &[&[u8]] = &[
    &[0x1b, 0x16, 0x13, 0x00, 0x1b, 0x16, 0x14, 0x00],
    &[0x1b, 0x16, 0x13, 0x01, 0x1b, 0x16, 0x14, 0x01],
];
/// `dataTreatmentRecoverFromErrorCommand` (rastertostar.c), checked byte for byte by `scripts/star-tsp143-audit-check.py`.
#[rustfmt::skip]
const DATA_TREATMENT_RECOVER_FROM_ERROR_COMMAND: &[&[u8]] = &[
    &[0x00],
    &[0x1b, 0x1d, 0x03, 0x03, 0x00, 0x00],
    &[0x1b, 0x1d, 0x03, 0x04, 0x00, 0x00],
];
/// `rasterModeStartCommand` (rastertostar.c), checked byte for byte by `scripts/star-tsp143-audit-check.py`.
#[rustfmt::skip]
const RASTER_MODE_START_COMMAND: &[&[u8]] = &[
    &[0x1b, 0x2a, 0x72, 0x52, 0x1b, 0x2a, 0x72, 0x41],
];
/// `printSpeedCommand` (rastertostar.c), checked byte for byte by `scripts/star-tsp143-audit-check.py`.
#[rustfmt::skip]
const PRINT_SPEED_COMMAND: &[&[u8]] = &[
    &[0x1b, 0x2a, 0x72, 0x51, 0x30, 0x00],
    &[0x1b, 0x2a, 0x72, 0x51, 0x31, 0x00],
    &[0x1b, 0x2a, 0x72, 0x51, 0x32, 0x00],
    &[0x1b, 0x2a, 0x72, 0x51, 0x33, 0x00],
];
/// `cashDrawerSettingCommand` (rastertostar.c), checked byte for byte by `scripts/star-tsp143-audit-check.py`.
#[rustfmt::skip]
const CASH_DRAWER_SETTING_COMMAND: &[&[u8]] = &[
    &[0x1b, 0x2a, 0x72, 0x44, 0x30, 0x00],
    &[0x1b, 0x2a, 0x72, 0x44, 0x31, 0x00],
    &[0x1b, 0x2a, 0x72, 0x44, 0x32, 0x00],
    &[0x1b, 0x2a, 0x72, 0x44, 0x33, 0x00],
];
/// `pageTypeCommand` (rastertostar.c), checked byte for byte by `scripts/star-tsp143-audit-check.py`.
#[rustfmt::skip]
const PAGE_TYPE_COMMAND: &[&[u8]] = &[
    &[0x1b, 0x2a, 0x72, 0x50, 0x30, 0x00],
    &[0x1b, 0x2a, 0x72, 0x50],
    &[0x1b, 0x2a, 0x72, 0x50, 0x30, 0x00],
];
/// `pageCutTypeCommand` (rastertostar.c), checked byte for byte by `scripts/star-tsp143-audit-check.py`.
#[rustfmt::skip]
const PAGE_CUT_TYPE_COMMAND: &[&[u8]] = &[
    &[0x1b, 0x2a, 0x72, 0x46, 0x31, 0x00],
    &[0x1b, 0x2a, 0x72, 0x46, 0x31, 0x33, 0x00],
    &[0x1b, 0x2a, 0x72, 0x46, 0x39, 0x00],
    &[0x1b, 0x2a, 0x72, 0x46, 0x33, 0x00],
];
/// `docCutTypeCommand` (rastertostar.c), checked byte for byte by `scripts/star-tsp143-audit-check.py`.
#[rustfmt::skip]
const DOC_CUT_TYPE_COMMAND: &[&[u8]] = &[
    &[0x1b, 0x2a, 0x72, 0x45, 0x31, 0x00],
    &[0x1b, 0x2a, 0x72, 0x45, 0x31, 0x33, 0x00],
    &[0x1b, 0x2a, 0x72, 0x45, 0x39, 0x00],
    &[0x1b, 0x2a, 0x72, 0x45, 0x33, 0x00],
    &[0x1b, 0x2a, 0x72, 0x46, 0x39, 0x00, 0x1b, 0x2a, 0x72, 0x45, 0x39, 0x00],
    &[0x1b, 0x2a, 0x72, 0x46, 0x31, 0x00, 0x1b, 0x2a, 0x72, 0x45, 0x39, 0x00],
];
/// `startPageCommand` (rastertostar.c), checked byte for byte by `scripts/star-tsp143-audit-check.py`.
#[rustfmt::skip]
const START_PAGE_COMMAND: &[&[u8]] = &[
    &[0x00],
];
/// `endPageCommand` (rastertostar.c), checked byte for byte by `scripts/star-tsp143-audit-check.py`.
#[rustfmt::skip]
const END_PAGE_COMMAND: &[&[u8]] = &[
    &[0x1b, 0x2a, 0x72, 0x59, 0x31, 0x00, 0x1b, 0x0c],
];
/// `endJobCommand` (rastertostar.c), checked byte for byte by `scripts/star-tsp143-audit-check.py`.
#[rustfmt::skip]
const END_JOB_COMMAND: &[&[u8]] = &[
    &[0x04, 0x1b, 0x2a, 0x72, 0x42],
];

/// The tables of the models other than the TSP143 that `jobSetup`/`endJob` index: never reached with
/// `tsp143.ppd` (model 143), so not carried (not covered): `nsbRequestSettingCommand`,
/// `stationSettingCommand`, `printableWidthCommandForTUP500`, `mediaTypeCommand`, `labelDetectCommand`,
/// `peripheralActivationPulseWidthCommand`, `buzzer1*`/`buzzer2*`, `setRasterPageLengthCommand`.
fn other_model(what: &str) -> ! {
    panic!("rastertostar.c's {what}: a model other than the TSP143, not ported")
}

/// `struct settings_` (:207-260).
#[derive(Debug, Clone, Default)]
pub struct Settings {
    pub model_number: i32,
    pub page_width: f32,
    pub page_height: f32,
    pub page_type: i32,
    pub focus_area: i32,
    pub print_speed: i32,
    pub top_search: i32,
    pub page_cut_type: i32,
    pub doc_cut_type: i32,
    pub buzzer1_setting: i32,
    pub buzzer1_on_time: i32,
    pub buzzer1_off_time: i32,
    pub buzzer1_repeat: i32,
    pub buzzer2_setting: i32,
    pub buzzer2_on_time: i32,
    pub buzzer2_off_time: i32,
    pub buzzer2_repeat: i32,
    pub label_detect: i32,
    pub media_type: i32,
    pub print_density: i32,
    pub snout_control: i32,
    pub snout1_interval: i32,
    pub snout2_interval: i32,
    pub document_top_sound: i32,
    pub document_bottom_sound: i32,
    pub data_treatment_recover_from_error: i32,
    pub cash_drawer_setting: i32,
    pub cash_drawer1_pulse_width: i32,
    pub peripheral_setting: i32,
    pub peripheral_activation_pulse_width: i32,
    pub presenter_action: i32,
    pub presenter_timeout: i32,
    pub melody_speaker_setting: i32,
    pub melody_speaker_sound_storage_area: i32,
    pub melody_speaker_sound_number: i32,
    pub melody_speaker_sound_volume: i32,
    pub melody_speaker_repeat: i32,
    pub taken_sensor_hold_print: i32,
    pub bytes_per_scan_line: i32,
    pub bytes_per_scan_line_std: i32,
}

fn e(text: String) {
    stderr::write(&text);
}

/// `debugPrintSettings` (:683-721).
pub fn debug_print_settings(s: &Settings) {
    e(format!("DEBUG: pageType = {}\n", s.page_type));
    e(format!("DEBUG: focusArea = {}\n", s.focus_area));
    e(format!("DEBUG: printSpeed = {}\n", s.print_speed));
    e(format!("DEBUG: topSearch = {}\n", s.top_search));
    e(format!("DEBUG: pageCutType = {}\n", s.page_cut_type));
    e(format!("DEBUG: docCutType = {}\n", s.doc_cut_type));
    e(format!(
        "DEBUG: cashDrawerSetting = {}\n",
        s.cash_drawer_setting
    ));
    e(format!(
        "DEBUG: cashDrawer1PulseWidth = {}\n",
        s.cash_drawer1_pulse_width
    ));
    e(format!(
        "DEBUG: peripheralSetting = {}\n",
        s.peripheral_setting
    ));
    e(format!(
        "DEBUG: peripheralActionPulseWidth = {}\n",
        s.peripheral_activation_pulse_width
    ));
    e(format!("DEBUG: presenterAction = {}\n", s.presenter_action));
    e(format!(
        "DEBUG: presenterTimeout = {}\n",
        s.presenter_timeout
    ));
    e(format!("DEBUG: mediaType = {}\n", s.media_type));
    e(format!("DEBUG: labelDetect = {}\n", s.label_detect));
    e(format!("DEBUG: printDensity = {}\n", s.print_density));
    e(format!("DEBUG: snoutControl = {}\n", s.snout_control));
    e(format!("DEBUG: snout1Interval = {}\n", s.snout1_interval));
    e(format!("DEBUG: snout2Interval = {}\n", s.snout2_interval));
    e(format!(
        "DEBUG: bytesPerScanLine = {}\n",
        s.bytes_per_scan_line
    ));
    e(format!("DEBUG: buzzer1Setting = {}\n", s.buzzer1_setting));
    e(format!("DEBUG: buzzer1OnTime = {}\n", s.buzzer1_on_time));
    e(format!("DEBUG: buzzer1OffTime = {}\n", s.buzzer1_off_time));
    e(format!("DEBUG: buzzer1Repeat = {}\n", s.buzzer1_repeat));
    e(format!("DEBUG: buzzer2Setting = {}\n", s.buzzer2_setting));
    e(format!("DEBUG: buzzer2OnTime = {}\n", s.buzzer2_on_time));
    e(format!("DEBUG: buzzer2OffTime = {}\n", s.buzzer2_off_time));
    e(format!("DEBUG: buzzer2Repeat = {}\n", s.buzzer2_repeat));
    e(format!(
        "DEBUG: melodySpeakerSetting = {}\n",
        s.melody_speaker_setting
    ));
    e(format!(
        "DEBUG: melodySpeakerSoundStorageArea = {}\n",
        s.melody_speaker_sound_storage_area
    ));
    e(format!(
        "DEBUG: melodySpeakerSoundNumber = {}\n",
        s.melody_speaker_sound_number
    ));
    e(format!(
        "DEBUG: melodySpeakerSoundVolume = {}\n",
        s.melody_speaker_sound_volume
    ));
    e(format!(
        "DEBUG: melodySpeakerRepeat = {}\n",
        s.melody_speaker_repeat
    ));
    e(format!(
        "DEBUG: documentTopSound = {}\n",
        s.document_top_sound
    ));
    e(format!(
        "DEBUG: documentBottomSound = {}\n",
        s.document_bottom_sound
    ));
    e(format!(
        "DEBUG: takenSensorHoldPrint = {}\n",
        s.taken_sensor_hold_print
    ));
    e(format!(
        "DEBUG: dataTreatmentRecoverFromError = {}\n",
        s.data_treatment_recover_from_error
    ));
}

/// The filter's stdout: `putchar`/`printf`. An `Err` ends the filter (ours: the job was stopped, as
/// CUPS's SIGTERM ends it).
type Out<'a> = &'a mut dyn Write;

/// `outputCommand` (:723-731).
fn output_command(out: Out, output: &[u8]) -> std::io::Result<()> {
    out.write_all(output)
}

/// C's `atoi`: leading white space, a sign, the digits; 0 when none.
fn atoi(s: &str) -> i32 {
    let t = s.trim_start();
    let (neg, t) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let n = t
        .bytes()
        .take_while(u8::is_ascii_digit)
        .fold(0i64, |n, d| n * 10 + (d - b'0') as i64);
    (if neg { -n } else { n }) as i32
}

/// `getOptionChoiceIndex` (:753-766).
fn get_option_choice_index(choice_name: &str, ppd: &PpdFile) -> i32 {
    let choice = match ppd.find_marked_choice(choice_name) {
        Some(c) => c.name,
        None => {
            let Some(option) = ppd.find_option(choice_name) else {
                return -1;
            };
            match ppd.default_choice(option) {
                Some(c) => c,
                None => return -1,
            }
        }
    };
    atoi(choice)
}

/// `getPageWidthPageHeight` (:768-880).
fn get_page_width_page_height(ppd: &PpdFile, settings: &mut Settings) {
    let page_size = match ppd.find_marked_choice("PageSize") {
        Some(c) => c.name,
        None => {
            let option = ppd.find_option("PageSize").expect("the PPD's PageSize");
            ppd.default_choice(option).expect("PageSize's default")
        }
    };
    let mut width = String::new();
    let mut height = String::new();
    let mut state = 0; // 0 = init, 1 = width, 2 = height, 3 = complete, 4 = fail
    for c in page_size.bytes() {
        if state == 0 {
            if c == b'X' {
                state = 1;
                continue;
            }
        } else if state == 1 {
            if c.is_ascii_digit() {
                width.push(c as char);
                continue;
            } else if c == b'D' {
                width.push('.');
                continue;
            } else if c == b'M' {
                continue;
            } else if c == b'Y' {
                state = 2;
                continue;
            }
        } else if state == 2 {
            if c.is_ascii_digit() {
                height.push(c as char);
                continue;
            } else if c == b'D' {
                height.push('.');
                continue;
            } else if c == b'M' {
                state = 3;
                break;
            }
        }
        state = 4;
        break;
    }
    if state == 3 {
        // `atof` into a float
        settings.page_width = width.parse::<f64>().unwrap_or(0.0) as f32;
        settings.page_height = height.parse::<f64>().unwrap_or(0.0) as f32;
    } else {
        settings.page_width = 0.0;
        settings.page_height = 0.0;
    }
}

/// `initializeSettings` (:882-1028). `open_ppd` is `ppdOpenFile(getenv("PPD"))` with its
/// `ppd->model_number`.
pub fn initialize_settings(
    command_line_option_settings: &str,
    open_ppd: &dyn Fn() -> (PpdFile, i32),
) -> Settings {
    let (mut ppd, model_number) = open_ppd();
    ppd.mark_defaults();

    let mut options: Vec<CupsOption> = Vec::new();
    cups_parse_options(command_line_option_settings, &mut options);
    if !options.is_empty() {
        ppd.cups_mark_options(&options);
    }

    let mut s = Settings {
        model_number,
        ..Settings::default()
    };
    let g = |n: &str| get_option_choice_index(n, &ppd);
    s.page_type = g("PageType");
    s.focus_area = g("FocusArea");
    s.print_speed = g("PrintSpeed");
    s.top_search = g("TopSearch");
    s.page_cut_type = g("PageCutType");
    s.doc_cut_type = g("DocCutType");
    s.cash_drawer_setting = g("CashDrawerSetting");
    s.cash_drawer1_pulse_width = g("CashDrawer1PulseWidth");
    s.peripheral_setting = g("PeripheralSetting");
    s.peripheral_activation_pulse_width = g("PeripheralActivationPulseWidth");
    s.presenter_action = g("PresenterAction");
    s.presenter_timeout = g("PresenterTimeout");
    s.media_type = g("MediaType");
    s.label_detect = g("LabelDetect");
    s.print_density = g("PrintDensity");
    s.snout_control = g("SnoutControl");
    s.snout1_interval = g("Snout1Interval");
    s.snout2_interval = g("Snout2Interval");
    s.document_top_sound = g("DocumentTopSound");
    s.document_bottom_sound = g("DocumentBottomSound");
    s.data_treatment_recover_from_error = g("DataTreatmentRecoverFromError");
    s.melody_speaker_setting = g("MelodySpeakerSetting");
    s.melody_speaker_sound_storage_area = g("MelodySpeakerSoundStorageArea");
    s.melody_speaker_sound_number = g("MelodySpeakerSoundNumber");
    s.melody_speaker_sound_volume = g("MelodySpeakerSoundVolume");
    s.melody_speaker_repeat = g("MelodySpeakerRepeat");
    s.taken_sensor_hold_print = g("TakenSensorHoldPrint");

    let (max, std) = match model_number {
        HSP7000R => (HSP7000R_MAX_WIDTH, HSP7000R_STD_WIDTH),
        TSP1000 => (TSP1000_MAX_WIDTH, TSP1000_STD_WIDTH),
        TUP992 | TUP942 => (TUP900_MAX_WIDTH, TUP900_STD_WIDTH),
        TSP800 => (TSP800_MAX_WIDTH, TSP800_STD_WIDTH),
        TSP800II => (TSP800II_MAX_WIDTH, TSP800II_STD_WIDTH),
        TSP828L => (TSP828L_MAX_WIDTH, TSP828L_STD_WIDTH),
        TSP700II | TSP700 => (TSP700_MAX_WIDTH, TSP700_STD_WIDTH),
        TSP651 | TSP654 => (TSP650_MAX_WIDTH, TSP650_STD_WIDTH),
        TSP643 | TSP613 => (TSP600_MAX_WIDTH, TSP600_STD_WIDTH),
        TUP542 | TUP592 => (TUP500_MAX_WIDTH, TUP500_STD_WIDTH),
        FVP10 => (FVP10_MAX_WIDTH, FVP10_STD_WIDTH),
        TSP143 | TSP113 => (TSP100_MAX_WIDTH, TSP100_STD_WIDTH),
        _ => (0, 0),
    };
    s.bytes_per_scan_line = max;
    s.bytes_per_scan_line_std = std;

    match model_number {
        TSP1000 | TUP992 | TUP942 | TSP800 | TSP800II | TSP828L | TSP700 | TSP643 | TSP613
        | TUP592 | TUP542 | TSP143 | TSP113 => {
            s.buzzer1_setting = 0;
            s.buzzer1_on_time = 0;
            s.buzzer1_off_time = 0;
            s.buzzer1_repeat = 0;
            s.buzzer2_setting = 0;
            s.buzzer2_on_time = 0;
            s.buzzer2_off_time = 0;
            s.buzzer2_repeat = 0;
        }
        TSP654 | TSP651 | HSP7000R | FVP10 | TSP700II => {
            s.buzzer1_setting = g("Buzzer1Setting");
            s.buzzer1_on_time = g("Buzzer1OnTime");
            s.buzzer1_off_time = g("Buzzer1OffTime");
            s.buzzer1_repeat = g("Buzzer1Repeat");
            s.buzzer2_setting = g("Buzzer2Setting");
            s.buzzer2_on_time = g("Buzzer2OnTime");
            s.buzzer2_off_time = g("Buzzer2OffTime");
            s.buzzer2_repeat = g("Buzzer2Repeat");
        }
        _ => {}
    }

    get_page_width_page_height(&ppd, &mut s);

    debug_print_settings(&s);
    s
}

/// The buzzer blocks of `jobSetup` (:1181-1279) and `endJob` (:1394-1492): TSP651, TSP654, HSP7000R,
/// FVP10, TSP700II only.
fn buzzers(s: &Settings, when: i32) {
    if matches!(
        s.model_number,
        TSP651 | TSP654 | HSP7000R | FVP10 | TSP700II
    ) && (s.buzzer1_setting == when || s.buzzer2_setting == when)
    {
        other_model("buzzer1/buzzer2 commands");
    }
}

/// The mC-Sound block of `jobSetup` (:1313-1335) and `endJob` (:1499-1521).
fn melody_speaker(out: Out, s: &Settings, when: i32) -> std::io::Result<()> {
    if s.model_number == TSP143 && s.melody_speaker_setting == when {
        for _ in 0..s.melody_speaker_repeat + 1 {
            output_command(out, MELODY_SPEAKER_SETTING_COMMAND[16])?; //FD
            if s.melody_speaker_sound_storage_area == MELODYSPEAKER_AREA_1 {
                output_command(out, MELODY_SPEAKER_SETTING_COMMAND[4])?; //0F
            } else {
                // MELODYSPEAKER_AREA_2
                output_command(out, MELODY_SPEAKER_SETTING_COMMAND[5])?; //10
            }
            output_command(
                out,
                MELODY_SPEAKER_SETTING_COMMAND[s.melody_speaker_sound_number as usize],
            )?;
            output_command(
                out,
                MELODY_SPEAKER_SETTING_COMMAND[s.melody_speaker_sound_volume as usize],
            )?;
        }
    }
    Ok(())
}

/// `jobSetup` (:1030-1378), Linux.
pub fn job_setup(out: Out, s: &Settings) -> std::io::Result<()> {
    output_command(out, PRINTER_INITIALIZE_COMMAND[0])?;

    if matches!(
        s.model_number,
        FVP10 | TSP800II | TSP700II | TSP654 | TSP651 | TSP143
    ) && s.data_treatment_recover_from_error == DATACANCEL_DOC
    {
        output_command(out, DATA_TREATMENT_RECOVER_FROM_ERROR_COMMAND[1])?;
    }

    if matches!(
        s.model_number,
        HSP7000R
            | TSP1000
            | TSP113
            | TSP651
            | TSP654
            | TSP700II
            | TUP542
            | TUP592
            | FVP10
            | TSP828L
    ) {
        other_model("printable width / station / media commands");
    }

    if s.model_number == TSP143 {
        let w = s.page_width;
        output_command(
            out,
            if w == 72.0f32 {
                PRINTABLE_WIDTH_COMMAND[0]
            } else if w == 50.8f32 {
                PRINTABLE_WIDTH_COMMAND[1]
            } else if w == 34.5f32 {
                PRINTABLE_WIDTH_COMMAND[5]
            } else if w == 32.0f32 {
                PRINTABLE_WIDTH_COMMAND[6]
            } else {
                PRINTABLE_WIDTH_COMMAND[0]
            },
        )?;
    }

    if matches!(
        s.model_number,
        TSP651 | TSP654 | HSP7000R | FVP10 | TSP143 | TSP828L
    ) {
        output_command(out, PRINT_DENSITY_COMMAND[s.print_density as usize])?;
    }

    buzzers(s, BUZZER_DOC_TOP);

    if s.cash_drawer1_pulse_width > -1 {
        output_command(
            out,
            CASH_DRAWER1_PULSE_WIDTH_COMMAND[s.cash_drawer1_pulse_width as usize],
        )?;
    }
    if s.presenter_action > -1 {
        output_command(out, PRESENTER_ACTION_COMMAND[s.presenter_action as usize])?;
    }
    if s.presenter_timeout > -1 {
        output_command(out, PRESENTER_TIMEOUT_COMMAND[s.presenter_timeout as usize])?;
    }
    if s.snout_control > -1 {
        e("DEBUG: \n\n\n\n snout\n".to_owned());
        e(format!("DEBUG: {}\n", s.snout_control));
        e(format!("DEBUG: {}\n", s.snout1_interval));
        e(format!("DEBUG: {}\n", s.snout2_interval));
        output_command(out, SNOUT_CONTROL_COMMAND[s.snout_control as usize])?;
        output_command(out, SNOUT1_INTERVAL_COMMAND[s.snout1_interval as usize])?;
        output_command(out, SNOUT2_INTERVAL_COMMAND[s.snout2_interval as usize])?;
    }
    if s.document_top_sound > -1 {
        output_command(
            out,
            DOCUMENT_TOP_SOUND_COMMAND[s.document_top_sound as usize],
        )?;
    }

    melody_speaker(out, s, MELODYSPEAKER_DOC_TOP)?;

    if s.model_number == TSP143 {
        output_command(
            out,
            TAKEN_SENSOR_CONTROL_COMMAND[s.taken_sensor_hold_print as usize],
        )?;
    }

    output_command(out, RASTER_MODE_START_COMMAND[0])?;

    output_command(out, PRINT_SPEED_COMMAND[s.print_speed as usize])?;
    // setRasterPageLengthCommand: TSP651, TSP654, HSP7000R (other models, refused above)

    if s.cash_drawer_setting > -1 {
        output_command(
            out,
            CASH_DRAWER_SETTING_COMMAND[s.cash_drawer_setting as usize],
        )?;
    }

    output_command(out, PAGE_TYPE_COMMAND[PAGETYPE_RECEIPT])?;

    if s.top_search > -1 {
        output_command(out, TOP_SEARCH_COMMAND[s.top_search as usize])?;
    }
    if s.page_cut_type > -1 {
        output_command(out, PAGE_CUT_TYPE_COMMAND[s.page_cut_type as usize])?;
    }

    output_command(out, DOC_CUT_TYPE_COMMAND[s.doc_cut_type as usize])
}

/// `pageSetup` (:1380-1383).
fn page_setup(out: Out) -> std::io::Result<()> {
    output_command(out, START_PAGE_COMMAND[0])
}

/// `endPage` (:1385-1388).
fn end_page(out: Out) -> std::io::Result<()> {
    output_command(out, END_PAGE_COMMAND[0])
}

/// `endJob` (:1390-1554), Linux.
fn end_job(out: Out, s: &Settings) -> std::io::Result<()> {
    output_command(out, END_JOB_COMMAND[0])?;

    buzzers(s, BUZZER_DOC_BTM);

    if s.document_bottom_sound > -1 {
        output_command(
            out,
            DOCUMENT_BOTTOM_SOUND_COMMAND[s.document_bottom_sound as usize],
        )?;
    }

    melody_speaker(out, s, MELODYSPEAKER_DOC_BTM)?;

    if matches!(
        s.model_number,
        FVP10 | TSP800II | TSP700II | TSP654 | TSP651 | TSP143
    ) && s.data_treatment_recover_from_error == DATACANCEL_DOC
    {
        output_command(out, DATA_TREATMENT_RECOVER_FROM_ERROR_COMMAND[2])?;
    }

    // :1534-1550 `outputDummyData()` for TUP992, TUP942, TUP592, TUP542, TSP700II, TSP800II, TSP654,
    // TSP651, HSP7000R, FVP10: other models (refused in jobSetup); none for the TSP143.
    Ok(())
}

/// `main` (:1617-1837), from `initializeSettings` on (`argv[6]` is not used: the raster is `ras`, the
/// filter's stdin). Returns the exit status; `Err` when `out` failed (the job was stopped).
pub fn main(
    out: Out,
    argv: &[String],
    mut ras: CupsRaster,
    open_ppd: &dyn Fn() -> (PpdFile, i32),
) -> std::io::Result<i32> {
    if argv.len() < 6 || argv.len() > 7 {
        e("ERROR: rastertostar job-id user title copies options [file]\n".to_owned());
        return Ok(1);
    }

    let mut settings = initialize_settings(&argv[5], open_ppd);

    job_setup(out, &settings)?;

    let mut page = 0;
    // `rasterData`: malloc'd once at the first page's `cupsBytesPerLine` (ours: grown if a later page is
    // wider, where the C would write past its buffer)
    let mut raster_data: Vec<u8> = Vec::new();

    while let Some(header) = ras.cups_raster_read_header2() {
        if header.cups_height == 0 || header.cups_bytes_per_line == 0 {
            break;
        }
        let bpl = header.cups_bytes_per_line as usize;
        if raster_data.len() < bpl {
            raster_data.resize(bpl, 0);
        }

        page_setup(out)?;

        page += 1;
        e(format!("PAGE: {} {}\n", page, header.num_copies));

        let mut num_blank_scan_lines = 0;
        let left_byte_diff: i32;

        if header.cups_bytes_per_line as i32 <= settings.bytes_per_scan_line {
            settings.bytes_per_scan_line = header.cups_bytes_per_line as i32;
            left_byte_diff = 0;
        } else {
            settings.bytes_per_scan_line = settings.bytes_per_scan_line_std;
            left_byte_diff = match settings.focus_area {
                FOCUS_CENTER => {
                    (header.cups_bytes_per_line as i32 - settings.bytes_per_scan_line) / 2
                }
                FOCUS_RIGHT => header.cups_bytes_per_line as i32 - settings.bytes_per_scan_line,
                FOCUS_LEFT | _ => 0,
            };
        }

        for y in 0..header.cups_height {
            if (y & 127) == 0 {
                e(format!(
                    "INFO: Printing page {}, {}% complete...\n",
                    page,
                    (100 * y as i32) / header.cups_height as i32
                ));
            }

            if ras.cups_raster_read_pixels(&mut raster_data[..bpl]) < 1 {
                break;
            }

            let line = &raster_data[left_byte_diff as usize..];

            let mut i = settings.bytes_per_scan_line - 1;
            while i >= 0 {
                if line[i as usize] != 0x00 {
                    break;
                }
                i -= 1;
            }

            let scan_line_blank;
            let mut last_black_pixel = 0;
            if i == -1 {
                scan_line_blank = true;
                num_blank_scan_lines += 1;
            } else {
                last_black_pixel = i + 1;
                scan_line_blank = false;
            }

            if !scan_line_blank || settings.page_type == PAGETYPE_TICKET {
                if num_blank_scan_lines > 0 {
                    // printf("\x01b*rY%d", numBlankScanLines); putchar(0x00);
                    write!(out, "\x1b*rY{num_blank_scan_lines}")?;
                    out.write_all(&[0x00])?;
                    num_blank_scan_lines = 0;
                }

                if !scan_line_blank {
                    out.write_all(&[
                        b'b',
                        (if last_black_pixel > 0 {
                            last_black_pixel % 256
                        } else {
                            1
                        }) as u8,
                        (last_black_pixel / 256) as u8,
                    ])?;
                    out.write_all(&line[..last_black_pixel as usize])?;
                }
            }
        }
        end_page(out)?;
    }

    end_job(out, &settings)?;
    out.flush()?;

    if page == 0 {
        e("ERROR: No pages found!\n".to_owned());
    } else {
        e("INFO: Ready to print.\n".to_owned());
    }

    Ok(if page == 0 { 1 } else { 0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atoi_reads_the_choice_number() {
        assert_eq!(atoi("0High"), 0);
        assert_eq!(atoi("12Millis1200"), 12);
        assert_eq!(atoi("X72MMY200MM"), 0);
    }
}
