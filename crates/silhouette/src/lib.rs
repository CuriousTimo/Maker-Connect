//! Port of inkscape-silhouette `silhouette/Graphtec.py` and `silhouette/Transport.py`
//! (fablabnbg/inkscape-silhouette `d3c97e4`, 2026-11-26).
//!
//! (c) 2013,2014 jw@suse.de, (c) 2016 juewei@fabmail.org, (c) 2016 Alexander Wenger,
//! (c) 2017 Johann Gail, (c) 2026 inkscape-silhouette contributors.
//! Distribute under GPLv2 or ask (`Graphtec.py:6`). This port: GPL-2.0-only.
//!
//! Function by function, in the reference's order and names. Not ported: Bluetooth
//! (`BluetoothTransport`, `BLETransport`), registration marks, `load_dumpfile`, `try_read`.
//! Ours (no reference): `UsbTransport` on `nusb` in place of pyusb/libusb1, see there.

use std::io::Write;
use std::thread::sleep;
use std::time::Duration;

/// `MEDIA` (`Graphtec.py:88-118`): media, pressure, speed, depth, cap-color, name.
pub type MediaRow = (
    i64,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    &'static str,
    &'static str,
);
pub const MEDIA: &[MediaRow] = &[
    (300, None, None, None, "custom", "Custom"),
    (
        100,
        Some(27),
        Some(10),
        Some(1),
        "yellow",
        "Card without Craft Paper Backing",
    ),
    (
        101,
        Some(27),
        Some(10),
        Some(1),
        "yellow",
        "Card with Craft Paper Backing",
    ),
    (102, Some(10), Some(5), Some(1), "blue", "Vinyl Sticker"),
    (106, Some(14), Some(10), Some(1), "blue", "Film Labels"),
    (111, Some(27), Some(10), Some(1), "yellow", "Thick Media"),
    (112, Some(2), Some(10), Some(1), "blue", "Thin Media"),
    (113, Some(18), Some(10), None, "pen", "Pen"),
    (
        120,
        Some(30),
        Some(10),
        Some(1),
        "blue",
        "Bond Paper 13-28 lbs (105g)",
    ),
    (
        121,
        Some(30),
        Some(10),
        Some(1),
        "yellow",
        "Bristol Paper 57-67 lbs (145g)",
    ),
    (
        122,
        Some(30),
        Some(10),
        Some(1),
        "yellow",
        "Cardstock 40-60 lbs (90g)",
    ),
    (
        123,
        Some(30),
        Some(10),
        Some(1),
        "yellow",
        "Cover 40-60 lbs (170g)",
    ),
    (
        124,
        Some(1),
        Some(10),
        Some(1),
        "blue",
        "Film, Double Matte Translucent",
    ),
    (
        125,
        Some(1),
        Some(10),
        Some(1),
        "blue",
        "Film, Vinyl With Adhesive Back",
    ),
    (
        126,
        Some(1),
        Some(10),
        Some(1),
        "blue",
        "Film, Window With Kling Adhesive",
    ),
    (
        127,
        Some(30),
        Some(10),
        Some(1),
        "red",
        "Index 90 lbs (165g)",
    ),
    (
        128,
        Some(20),
        Some(10),
        Some(1),
        "yellow",
        "Inkjet Photo Paper 28-44 lbs (70g)",
    ),
    (
        129,
        Some(27),
        Some(10),
        Some(1),
        "red",
        "Inkjet Photo Paper 45-75 lbs (110g)",
    ),
    (130, Some(30), Some(3), Some(1), "red", "Magnetic Sheet"),
    (
        131,
        Some(30),
        Some(10),
        Some(1),
        "blue",
        "Offset 24-60 lbs (90g)",
    ),
    (
        132,
        Some(5),
        Some(10),
        Some(1),
        "blue",
        "Print Paper Light Weight",
    ),
    (
        133,
        Some(25),
        Some(10),
        Some(1),
        "yellow",
        "Print Paper Medium Weight",
    ),
    (134, Some(20), Some(10), Some(1), "blue", "Sticker Sheet"),
    (
        135,
        Some(20),
        Some(10),
        Some(1),
        "red",
        "Tag 100 lbs (275g)",
    ),
    (
        136,
        Some(30),
        Some(10),
        Some(1),
        "blue",
        "Text Paper 24-70 lbs (105g)",
    ),
    (
        137,
        Some(30),
        Some(10),
        Some(1),
        "yellow",
        "Vellum Bristol 57-67 lbs (145g)",
    ),
    (
        138,
        Some(30),
        Some(10),
        Some(1),
        "blue",
        "Writing Paper 24-70 lbs (105g)",
    ),
];

/// `CAMEO_MATS` (`Graphtec.py:120-128`): name, code, then the two numbers in inches
/// (`None` for `False`).
pub const CAMEO_MATS: &[(&str, &str, Option<f64>, Option<f64>)] = &[
    ("no_mat", "0", None, None),
    ("cameo_12x12", "1", Some(12.0), Some(12.0)),
    ("cameo_12x24", "2", Some(24.0), Some(12.0)),
    ("portrait_8x12", "3", Some(12.0), Some(8.0)),
    ("cameo_plus_15x15", "8", Some(15.0), Some(15.0)),
    ("cameo_pro_24x24", "9", Some(24.0), Some(24.0)),
    ("portrait_8_5x12", "11", Some(12.0), Some(8.5)),
];

pub const VENDOR_ID_GRAPHTEC: u16 = 0x0b4d;
pub const VENDOR_ID_CAMEO5ALPHA: u16 = 0x3844;

pub const PRODUCT_ID_CC200_20: u16 = 0x110a;
pub const PRODUCT_ID_CC300_20: u16 = 0x111a;
pub const PRODUCT_ID_SILHOUETTE_SD_1: u16 = 0x111c;
pub const PRODUCT_ID_SILHOUETTE_SD_2: u16 = 0x111d;
pub const PRODUCT_ID_SILHOUETTE_CAMEO: u16 = 0x1121;
pub const PRODUCT_ID_SILHOUETTE_CAMEO2: u16 = 0x112b;
pub const PRODUCT_ID_SILHOUETTE_CAMEO3: u16 = 0x112f;
pub const PRODUCT_ID_SILHOUETTE_CAMEO4: u16 = 0x1137;
pub const PRODUCT_ID_SILHOUETTE_CAMEO4PLUS: u16 = 0x1138;
pub const PRODUCT_ID_SILHOUETTE_CAMEO4PRO: u16 = 0x1139;
pub const PRODUCT_ID_SILHOUETTE_CAMEO5: u16 = 0x1140;
pub const PRODUCT_ID_SILHOUETTE_CAMEO5PLUS: u16 = 0x1141;
pub const PRODUCT_ID_SILHOUETTE_CAMEO_PRO_MK_II: u16 = 0x1146;
pub const PRODUCT_ID_SILHOUETTE_CAMEO5ALPHA: u16 = 0x0001;
pub const PRODUCT_ID_SILHOUETTE_CAMEO5ALPHA_PLUS: u16 = 0x0002;
pub const PRODUCT_ID_SILHOUETTE_PORTRAIT: u16 = 0x1123;
pub const PRODUCT_ID_SILHOUETTE_PORTRAIT2: u16 = 0x1132;
pub const PRODUCT_ID_SILHOUETTE_PORTRAIT3: u16 = 0x113a;
pub const PRODUCT_ID_SILHOUETTE_PORTRAIT4: u16 = 0x113f;

/// `PRODUCT_LINE_CAMEO4` (`Graphtec.py:155-166`).
pub const PRODUCT_LINE_CAMEO4: &[u16] = &[
    PRODUCT_ID_SILHOUETTE_CAMEO4,
    PRODUCT_ID_SILHOUETTE_CAMEO4PLUS,
    PRODUCT_ID_SILHOUETTE_CAMEO4PRO,
    PRODUCT_ID_SILHOUETTE_CAMEO5,
    PRODUCT_ID_SILHOUETTE_CAMEO5PLUS,
    PRODUCT_ID_SILHOUETTE_CAMEO_PRO_MK_II,
    PRODUCT_ID_SILHOUETTE_CAMEO5ALPHA,
    PRODUCT_ID_SILHOUETTE_CAMEO5ALPHA_PLUS,
    PRODUCT_ID_SILHOUETTE_PORTRAIT3,
    PRODUCT_ID_SILHOUETTE_PORTRAIT4,
];

/// `PRODUCT_LINE_CAMEO3_ON = PRODUCT_LINE_CAMEO4 + [PRODUCT_ID_SILHOUETTE_CAMEO3]` (`:168`).
fn in_cameo3_on(p: Option<u16>) -> bool {
    in_list(p, PRODUCT_LINE_CAMEO4) || p == Some(PRODUCT_ID_SILHOUETTE_CAMEO3)
}
/// `PRODUCTS_WITH_TWO_TOOLS` (`:169`): CAMEO3_ON without Portrait 3 and 4.
fn with_two_tools(p: Option<u16>) -> bool {
    in_cameo3_on(p)
        && p != Some(PRODUCT_ID_SILHOUETTE_PORTRAIT3)
        && p != Some(PRODUCT_ID_SILHOUETTE_PORTRAIT4)
}
/// `PRODUCTS_WITH_AUTOBLADE_DEPTH = PRODUCT_LINE_CAMEO3_ON + [PORTRAIT2]` (`:170`).
fn with_autoblade_depth(p: Option<u16>) -> bool {
    in_cameo3_on(p) || p == Some(PRODUCT_ID_SILHOUETTE_PORTRAIT2)
}
fn in_list(p: Option<u16>, list: &[u16]) -> bool {
    p.is_some_and(|p| list.contains(&p))
}

/// `CMD_ETX` (`:173`).
pub const CMD_ETX: u8 = 0x03;
/// `CMD_ESC` (`:175`).
pub const CMD_ESC: u8 = 0x1b;
/// `CMD_EOT` (`:179`).
pub const CMD_EOT: u8 = 0x04;
/// `CMD_ENQ` (`:181`).
pub const CMD_ENQ: u8 = 0x05;
/// `CMD_NAK` (`:183`).
pub const CMD_NAK: u8 = 0x15;
/// `QUERY_FIRMWARE_VERSION` (`:186`).
pub const QUERY_FIRMWARE_VERSION: &str = "FG";

pub const SILHOUETTE_CAMEO4_TOOL_EMPTY: i64 = 0;
pub const SILHOUETTE_CAMEO4_TOOL_AUTOBLADE: i64 = 2;

/// One entry of `DEVICE` (`Graphtec.py:207-268`), or the dicts `_find_usb_device` makes.
#[derive(Clone, Debug, PartialEq)]
pub struct Hardware {
    pub name: String,
    pub vendor_id: Option<u16>,
    pub product_id: Option<u16>,
    pub width_mm: Option<f64>,
    pub length_mm: Option<f64>,
    pub margin_left_mm: Option<f64>,
    pub margin_top_mm: Option<f64>,
    pub quadregmarks: bool,
    pub max_pressure: Option<i64>,
}

#[allow(clippy::too_many_arguments)]
const fn hw(
    name: &'static str,
    vendor: u16,
    product: u16,
    width: Option<f64>,
    length: Option<f64>,
    margins: Option<(f64, f64)>,
    quad: bool,
    max_pressure: Option<i64>,
) -> DeviceRow {
    (
        name,
        vendor,
        product,
        width,
        length,
        margins,
        quad,
        max_pressure,
    )
}

/// name, vendor, product, width_mm, length_mm, (margin_left_mm, margin_top_mm), quadregmarks,
/// max_pressure.
pub type DeviceRow = (
    &'static str,
    u16,
    u16,
    Option<f64>,
    Option<f64>,
    Option<(f64, f64)>,
    bool,
    Option<i64>,
);

/// `DEVICE` (`Graphtec.py:207-268`), in its order: name, vendor, product, width_mm, length_mm,
/// (margin_left_mm, margin_top_mm), quadregmarks, max_pressure.
pub const DEVICE: &[DeviceRow] = &[
    hw(
        "Silhouette_Portrait",
        VENDOR_ID_GRAPHTEC,
        PRODUCT_ID_SILHOUETTE_PORTRAIT,
        Some(206.0),
        Some(3000.0),
        None,
        false,
        None,
    ),
    hw(
        "Silhouette_Portrait2",
        VENDOR_ID_GRAPHTEC,
        PRODUCT_ID_SILHOUETTE_PORTRAIT2,
        Some(203.0),
        Some(3000.0),
        None,
        false,
        None,
    ),
    hw(
        "Silhouette_Portrait3",
        VENDOR_ID_GRAPHTEC,
        PRODUCT_ID_SILHOUETTE_PORTRAIT3,
        Some(203.0),
        Some(18290.0),
        None,
        false,
        None,
    ),
    hw(
        "Silhouette_Portrait4",
        VENDOR_ID_GRAPHTEC,
        PRODUCT_ID_SILHOUETTE_PORTRAIT4,
        Some(216.0),
        Some(18290.0),
        None,
        false,
        None,
    ),
    hw(
        "Silhouette_Cameo_Pro_MK-II",
        VENDOR_ID_GRAPHTEC,
        PRODUCT_ID_SILHOUETTE_CAMEO_PRO_MK_II,
        Some(609.0),
        Some(18290.0),
        None,
        true,
        None,
    ),
    hw(
        "Silhouette_Cameo",
        VENDOR_ID_GRAPHTEC,
        PRODUCT_ID_SILHOUETTE_CAMEO,
        Some(304.0),
        Some(3000.0),
        Some((9.0, 1.0)),
        false,
        None,
    ),
    hw(
        "Silhouette_Cameo2",
        VENDOR_ID_GRAPHTEC,
        PRODUCT_ID_SILHOUETTE_CAMEO2,
        Some(304.0),
        Some(3000.0),
        Some((0.0, 0.0)),
        false,
        None,
    ),
    hw(
        "Silhouette_Cameo3",
        VENDOR_ID_GRAPHTEC,
        PRODUCT_ID_SILHOUETTE_CAMEO3,
        Some(304.8),
        Some(3000.0),
        Some((0.0, 0.0)),
        false,
        None,
    ),
    hw(
        "Silhouette_Cameo4",
        VENDOR_ID_GRAPHTEC,
        PRODUCT_ID_SILHOUETTE_CAMEO4,
        Some(304.8),
        Some(3000.0),
        Some((0.0, 0.0)),
        false,
        None,
    ),
    hw(
        "Silhouette_Cameo4_Plus",
        VENDOR_ID_GRAPHTEC,
        PRODUCT_ID_SILHOUETTE_CAMEO4PLUS,
        Some(372.0),
        Some(3000.0),
        Some((0.0, 0.0)),
        false,
        None,
    ),
    hw(
        "Silhouette_Cameo4_Pro",
        VENDOR_ID_GRAPHTEC,
        PRODUCT_ID_SILHOUETTE_CAMEO4PRO,
        Some(600.0),
        Some(3000.0),
        Some((0.0, 0.0)),
        false,
        None,
    ),
    hw(
        "Silhouette_Cameo5",
        VENDOR_ID_GRAPHTEC,
        PRODUCT_ID_SILHOUETTE_CAMEO5,
        Some(330.2),
        Some(3000.0),
        Some((0.0, 0.0)),
        false,
        None,
    ),
    hw(
        "Silhouette_Cameo5_Plus",
        VENDOR_ID_GRAPHTEC,
        PRODUCT_ID_SILHOUETTE_CAMEO5PLUS,
        Some(372.0),
        Some(3000.0),
        Some((0.0, 0.0)),
        false,
        None,
    ),
    hw(
        "Silhouette_Cameo5_Alpha",
        VENDOR_ID_CAMEO5ALPHA,
        PRODUCT_ID_SILHOUETTE_CAMEO5ALPHA,
        Some(330.2),
        Some(3000.0),
        Some((0.0, 0.0)),
        true,
        Some(40),
    ),
    hw(
        "Silhouette_Cameo5_Alpha_Plus",
        VENDOR_ID_CAMEO5ALPHA,
        PRODUCT_ID_SILHOUETTE_CAMEO5ALPHA_PLUS,
        Some(372.0),
        Some(3000.0),
        Some((0.0, 0.0)),
        true,
        Some(40),
    ),
    hw(
        "Craft_Robo_CC200-20",
        VENDOR_ID_GRAPHTEC,
        PRODUCT_ID_CC200_20,
        Some(200.0),
        Some(1000.0),
        None,
        false,
        None,
    ),
    hw(
        "Craft_Robo_CC300-20",
        VENDOR_ID_GRAPHTEC,
        PRODUCT_ID_CC300_20,
        None,
        None,
        None,
        false,
        None,
    ),
    hw(
        "Silhouette_SD_1",
        VENDOR_ID_GRAPHTEC,
        PRODUCT_ID_SILHOUETTE_SD_1,
        None,
        None,
        None,
        false,
        None,
    ),
    hw(
        "Silhouette_SD_2",
        VENDOR_ID_GRAPHTEC,
        PRODUCT_ID_SILHOUETTE_SD_2,
        None,
        None,
        None,
        false,
        None,
    ),
];

impl Hardware {
    pub fn from_row(row: &DeviceRow) -> Hardware {
        let (name, vendor, product, width, length, margins, quad, max_pressure) = *row;
        Hardware {
            name: name.into(),
            vendor_id: Some(vendor),
            product_id: Some(product),
            width_mm: width,
            length_mm: length,
            margin_left_mm: margins.map(|m| m.0),
            margin_top_mm: margins.map(|m| m.1),
            quadregmarks: quad,
            max_pressure,
        }
    }
    fn named(name: String) -> Hardware {
        Hardware {
            name,
            vendor_id: None,
            product_id: None,
            width_mm: None,
            length_mm: None,
            margin_left_mm: None,
            margin_top_mm: None,
            quadregmarks: false,
            max_pressure: None,
        }
    }
}

/// `_mm_2_SU` (`:335-348`): `int(round(mm * 20.0))`; Python's `round` rounds half to even.
pub fn mm_2_su(mm: f64) -> i64 {
    (mm * 20.0).round_ties_even() as i64
}

/// `_inch_2_SU` (`:350-363`): `int(round(inch * 508.0))`.
pub fn inch_2_su(inch: f64) -> i64 {
    (inch * 508.0).round_ties_even() as i64
}

/// `delimit_commands` (`:371-377`): each command followed by ETX.
pub fn delimit_commands<S: AsRef<str>>(cmds: &[S]) -> Vec<u8> {
    let mut out = Vec::new();
    for c in cmds {
        out.extend_from_slice(c.as_ref().as_bytes());
        out.push(CMD_ETX);
    }
    out
}

/// `SilhouetteCameoTool` (`:381-417`).
pub struct SilhouetteCameoTool {
    pub toolholder: i64,
}

impl SilhouetteCameoTool {
    pub fn new(toolholder: Option<i64>) -> Self {
        SilhouetteCameoTool {
            toolholder: toolholder.unwrap_or(1),
        }
    }
    pub fn select(&self) -> String {
        format!("J{}", self.toolholder)
    }
    pub fn pressure(&self, pressure: i64) -> String {
        format!("FX{},{}", pressure, self.toolholder)
    }
    pub fn speed(&self, speed: i64) -> String {
        format!("!{},{}", speed, self.toolholder)
    }
    pub fn depth(&self, depth: i64) -> String {
        format!("TF{},{}", depth, self.toolholder)
    }
    pub fn cutter_offset(&self, xmm: f64, ymm: f64) -> String {
        format!("FC{},{},{}", mm_2_su(xmm), mm_2_su(ymm), self.toolholder)
    }
    pub fn lift(&self, lift: bool) -> String {
        format!("FE{},{}", if lift { 1 } else { 0 }, self.toolholder)
    }
    pub fn sharpen_corners(&self, start: i64, end: i64) -> Vec<String> {
        vec![
            format!("FF{},0,{}", start, self.toolholder),
            format!("FF{},{},{}", start, end, self.toolholder),
        ]
    }
}

/// A transport error. `Timeout` stands for pyusb's `errno == ETIMEDOUT` (`Graphtec.py:791`).
#[derive(Debug)]
pub enum TransportError {
    Timeout,
    Other(String),
}

impl std::fmt::Display for TransportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TransportError::Timeout => write!(f, "Operation timed out"),
            TransportError::Other(s) => write!(f, "{s}"),
        }
    }
}

/// `Transport` (`Transport.py:18-50`). Timeouts in milliseconds, as there.
pub trait Transport {
    fn location(&self) -> String;
    fn write_bytes(&mut self, data: &[u8], timeout: u64) -> Result<usize, TransportError>;
    fn read_bytes(&mut self, size: usize, timeout: u64) -> Result<Vec<u8>, TransportError>;
}

/// `USBTransport` (`Transport.py:53-113`) on `nusb`: bulk OUT `0x01`, bulk IN `0x82`.
///
/// Ours: nusb needs an IN transfer to be a multiple of the endpoint's max packet size, so a read
/// asks for `size` rounded up to it and returns at most `size` bytes. libusb asks for `size`; the
/// cutter's answers are shorter than one packet either way.
pub struct UsbTransport {
    out: nusb::Endpoint<nusb::transfer::Bulk, nusb::transfer::Out>,
    inp: nusb::Endpoint<nusb::transfer::Bulk, nusb::transfer::In>,
    location: String,
}

fn transfer_error(e: nusb::transfer::TransferError) -> TransportError {
    match e {
        nusb::transfer::TransferError::Cancelled => TransportError::Timeout,
        e => TransportError::Other(e.to_string()),
    }
}

impl UsbTransport {
    pub const ENDPOINT_WRITE: u8 = 0x01;
    pub const ENDPOINT_READ: u8 = 0x82;

    pub fn new(interface: &nusb::Interface, location: String) -> Result<Self, String> {
        Ok(UsbTransport {
            out: interface
                .endpoint(Self::ENDPOINT_WRITE)
                .map_err(|e| e.to_string())?,
            inp: interface
                .endpoint(Self::ENDPOINT_READ)
                .map_err(|e| e.to_string())?,
            location,
        })
    }
}

impl Transport for UsbTransport {
    fn location(&self) -> String {
        self.location.clone()
    }
    fn write_bytes(&mut self, data: &[u8], timeout: u64) -> Result<usize, TransportError> {
        let done = self
            .out
            .transfer_blocking(data.to_vec().into(), Duration::from_millis(timeout));
        done.status.map_err(transfer_error)?;
        Ok(done.actual_len)
    }
    fn read_bytes(&mut self, size: usize, timeout: u64) -> Result<Vec<u8>, TransportError> {
        let mps = self.inp.max_packet_size().max(1);
        let len = size.div_ceil(mps).max(1) * mps;
        let done = self.inp.transfer_blocking(
            nusb::transfer::Buffer::new(len),
            Duration::from_millis(timeout),
        );
        done.status.map_err(transfer_error)?;
        let mut v = done.buffer.to_vec();
        v.truncate(size);
        Ok(v)
    }
}

/// What `status()` returns (`:911-925`): one of `RESP_DECODING`'s strings, or the raw bytes.
#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Ready,
    Moving,
    Unloaded,
    Raw(Vec<u8>),
}

impl std::fmt::Display for Status {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Status::Ready => write!(f, "ready"),
            Status::Moving => write!(f, "moving"),
            Status::Unloaded => write!(f, "unloaded"),
            Status::Raw(b) => write!(f, "{}", String::from_utf8_lossy(b)),
        }
    }
}

/// The bounding box dict of `plot`/`plot_cmds` (`:1442-1481`, `:1512`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bbox {
    pub llx: Option<f64>,
    pub urx: Option<f64>,
    pub lly: Option<f64>,
    pub ury: Option<f64>,
    pub count: usize,
    /// `bbox['only']`: `Some(false)` normal, `Some(true)` draw the bbox, `None` nothing.
    pub only: Option<bool>,
    pub clip: Option<Clip>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub llx: f64,
    pub lly: f64,
    pub urx: f64,
    pub ury: f64,
    pub count: usize,
}

/// `_bbox_extend` (`:320-327`).
fn bbox_extend(bb: &mut Bbox, x: f64, y: f64) {
    if bb.llx.is_none_or(|v| x < v) {
        bb.llx = Some(x);
    }
    if bb.urx.is_none_or(|v| x > v) {
        bb.urx = Some(x);
    }
    if bb.lly.is_none_or(|v| y > v) {
        bb.lly = Some(y);
    }
    if bb.ury.is_none_or(|v| y < v) {
        bb.ury = Some(y);
    }
}

/// The arguments of `setup()` (`:1071`), with its defaults in [`Setup::default`].
#[derive(Clone, Debug)]
pub struct Setup {
    pub media: i64,
    pub speed: Option<i64>,
    pub pressure: Option<i64>,
    pub toolholder: Option<i64>,
    pub pen: Option<bool>,
    pub cuttingmat: Option<String>,
    pub sharpencorners: bool,
    pub sharpencorners_start: f64,
    pub sharpencorners_end: f64,
    pub autoblade: bool,
    pub depth: Option<i64>,
    pub sw_clipping: bool,
    pub clip_fuzz: f64,
    pub trackenhancing: Option<bool>,
    pub bladediameter: f64,
    pub landscape: Option<bool>,
    pub leftaligned: Option<bool>,
    pub mediawidth: f64,
    pub mediaheight: f64,
    pub skip_init: bool,
}

impl Default for Setup {
    /// `setup(media=132, speed=None, pressure=None, toolholder=None, pen=None, cuttingmat=None,
    /// sharpencorners=False, sharpencorners_start=0.1, sharpencorners_end=0.1, autoblade=False,
    /// depth=None, sw_clipping=True, clip_fuzz=0.05, trackenhancing=False, bladediameter=0.9,
    /// landscape=False, leftaligned=None, mediawidth=210.0, mediaheight=297.0, skip_init=False)`
    fn default() -> Self {
        Setup {
            media: 132,
            speed: None,
            pressure: None,
            toolholder: None,
            pen: None,
            cuttingmat: None,
            sharpencorners: false,
            sharpencorners_start: 0.1,
            sharpencorners_end: 0.1,
            autoblade: false,
            depth: None,
            sw_clipping: true,
            clip_fuzz: 0.05,
            trackenhancing: Some(false),
            bladediameter: 0.9,
            landscape: Some(false),
            leftaligned: None,
            mediawidth: 210.0,
            mediaheight: 297.0,
            skip_init: false,
        }
    }
}

/// The arguments of `plot()` (`:1484-1487`) without the registration-mark ones (not covered).
#[derive(Clone, Debug)]
pub struct Plot {
    pub mediawidth: f64,
    pub mediaheight: f64,
    pub margintop: Option<f64>,
    pub marginleft: Option<f64>,
    pub pathlist: Vec<Vec<(f64, f64)>>,
    pub offset: Option<(f64, f64)>,
    pub bboxonly: Option<bool>,
    pub end_paper_offset: f64,
    /// `'start'` or anything else (`'below'`).
    pub endposition: String,
    pub skip_init: bool,
    pub skip_reset: bool,
}

impl Default for Plot {
    fn default() -> Self {
        Plot {
            mediawidth: 210.0,
            mediaheight: 297.0,
            margintop: None,
            marginleft: None,
            pathlist: Vec::new(),
            offset: None,
            bboxonly: Some(false),
            end_paper_offset: 0.0,
            endposition: "below".into(),
            skip_init: false,
            skip_reset: false,
        }
    }
}

/// What `plot()` returns (`:1666-1670`); `unit` is always 1.
#[derive(Clone, Debug)]
pub struct PlotResult {
    pub bbox: Bbox,
    pub trailer: Vec<String>,
}

/// What `_find_usb_device` found: the hardware and its transport.
pub type Found = (Hardware, Box<dyn Transport>);

pub type ProgressCb = Box<dyn FnMut(usize, usize, &str)>;

/// `SilhouetteCameo` (`Graphtec.py:419-1679`).
pub struct SilhouetteCameo {
    pub leftaligned: bool,
    pub log: Box<dyn Write>,
    pub commands: Option<Box<dyn Write>>,
    pub inc_queries: bool,
    pub dry_run: bool,
    pub progress_cb: Option<ProgressCb>,
    pub transport: Option<Box<dyn Transport>>,
    mock_response: Option<Vec<u8>>,
    pub hardware: Hardware,
    pub enable_sw_clipping: bool,
    pub clip_fuzz: f64,
}

macro_rules! log {
    ($s:expr, $($a:tt)*) => {{ let _ = writeln!($s.log, $($a)*); }};
}

impl SilhouetteCameo {
    /// `__init__` (`:420-505`), USB only. `found` is what `_find_usb_device` found: the hardware
    /// and its transport, or `None` (then `dry_run` must be set, as there).
    pub fn new(
        log: Box<dyn Write>,
        cmdfile: Option<Box<dyn Write>>,
        inc_queries: bool,
        dry_run: bool,
        progress_cb: Option<ProgressCb>,
        force_hardware: Option<&str>,
        found: Option<Found>,
    ) -> Result<Self, String> {
        let mut s = SilhouetteCameo {
            leftaligned: false,
            log,
            commands: cmdfile,
            inc_queries,
            dry_run,
            progress_cb,
            transport: None,
            mock_response: None,
            hardware: Hardware::named(String::new()),
            enable_sw_clipping: true,
            clip_fuzz: 0.05,
        };
        if s.dry_run {
            log!(s, "Dry run specified; no commands will be sent to cutter.");
        }
        match found {
            Some((hardware, transport)) => {
                s.hardware = hardware;
                s.transport = Some(transport);
            }
            None => {
                // `_find_usb_device` :556-561
                if !s.dry_run {
                    return Err(
                        "No Graphtec Silhouette devices found.\nCheck USB and Power.".into(),
                    );
                }
                log!(
                    s,
                    "No device detected; continuing dry run with dummy device"
                );
                s.hardware = Hardware::named("Crashtest Dummy Device".into());
            }
        }
        for row in DEVICE {
            if Some(row.0) == force_hardware {
                log!(
                    s,
                    "NOTE: Overriding device from {} to {}",
                    s.hardware.name,
                    row.0
                );
                s.hardware = Hardware::from_row(row);
                break;
            }
        }
        if s.transport.is_none() || s.hardware.width_mm.is_some() {
            s.leftaligned = true;
        }
        Ok(s)
    }

    /// `product_id` (`:728-729`).
    pub fn product_id(&self) -> Option<u16> {
        self.hardware.product_id
    }

    /// `mock_responses` (`:719-722`); registration-mark prefixes not covered.
    fn mock_for(data: &[u8]) -> Option<Vec<u8>> {
        if data == [CMD_ESC, CMD_ENQ] {
            return Some(b"0\x03".to_vec());
        }
        if data == b"FG\x03" {
            return Some(b"None \x03".to_vec());
        }
        None
    }

    /// `write` (`:731-833`).
    pub fn write(&mut self, data: &[u8], is_query: bool, timeout: u64) -> Result<(), String> {
        if let Some(c) = self.commands.as_mut()
            && (!is_query || self.inc_queries)
        {
            c.write_all(data).map_err(|e| e.to_string())?;
        }
        if self.transport.is_none() {
            if let Some(m) = Self::mock_for(data) {
                self.mock_response = Some(m);
            }
            return Ok(());
        }
        if self.dry_run && !is_query {
            return Ok(());
        }
        // poll the inbound buffer
        if let Ok(Some(resp)) = self.read(64, 10)
            && !resp.is_empty()
        {
            log!(
                self,
                "response before write('{}'): '{}'",
                String::from_utf8_lossy(data),
                String::from_utf8_lossy(&resp)
            );
        }
        let chunksz = 4096;
        let mut o = 0;
        let mut msg = String::new();
        let mut retry = 0;
        while o < data.len() {
            if o > 0 {
                if let Some(cb) = self.progress_cb.as_mut() {
                    cb(o, data.len(), &msg);
                } else {
                    let _ = write!(
                        self.log,
                        " {}% {}\r",
                        100.0 * o as f64 / data.len() as f64,
                        msg
                    );
                    let _ = self.log.flush();
                }
            }
            let chunk = &data[o..(o + chunksz).min(data.len())];
            let r = match self.transport.as_mut().unwrap().write_bytes(chunk, timeout) {
                Err(TransportError::Timeout) => {
                    if retry < 5 {
                        sleep(Duration::from_secs(1));
                        retry += 1;
                        msg.push('t');
                        continue;
                    }
                    return Err(format!(
                        "write {} bytes failed: repeated timeout (ETIMEDOUT) after {} retries",
                        chunk.len(),
                        retry
                    ));
                }
                Err(e) => {
                    return Err(format!(
                        "write {} bytes failed: USBError: {}",
                        chunk.len(),
                        e
                    ));
                }
                Ok(r) => {
                    if !msg.is_empty() {
                        msg.clear();
                        let _ = writeln!(self.log);
                    }
                    r
                }
            };
            if r == 0 && retry < 5 {
                sleep(Duration::from_secs(1));
                retry += 1;
                msg.push('r');
            } else if r == 0 {
                return Err(format!("write {} bytes failed: r={}", chunk.len(), r));
            } else {
                retry = 0;
            }
            o += r;
        }
        if o != data.len() {
            return Err(format!("write all {} bytes failed: o={}", data.len(), o));
        }
        Ok(())
    }

    /// `safe_write` (`:835-854`): at most 1024 bytes, cut after the last ETX, then
    /// `wait_for_ready(timeout=120, poll_interval=0.05)`.
    pub fn safe_write(&mut self, data: &[u8]) -> Result<(), String> {
        let safemaxchunksz = 1024;
        let mut so = 0;
        while so < data.len() {
            let safechunksz = safemaxchunksz.min(data.len() - so);
            let candidate = &data[so..so + safechunksz];
            let end = candidate
                .iter()
                .rposition(|&b| b == CMD_ETX)
                .map_or(0, |i| i + 1);
            let safechunk = &candidate[..end];
            self.write(safechunk, false, 10000)?;
            self.wait_for_ready(120.0, 0.05)?;
            so += safechunk.len();
        }
        Ok(())
    }

    /// `send_command` (`:856-858`).
    pub fn send_command<S: AsRef<str>>(&mut self, cmd: &[S], is_query: bool) -> Result<(), String> {
        self.write(&delimit_commands(cmd), is_query, 10000)
    }

    fn send1(&mut self, cmd: &str) -> Result<(), String> {
        self.send_command(&[cmd], false)
    }

    /// `safe_send_command` (`:860-863`).
    pub fn safe_send_command<S: AsRef<str>>(&mut self, cmd: &[S]) -> Result<(), String> {
        let data = delimit_commands(cmd);
        if data.is_empty() {
            return Ok(());
        }
        self.safe_write(&data)
    }

    /// `send_escape` (`:865-867`).
    pub fn send_escape(&mut self, esc: u8, is_query: bool) -> Result<(), String> {
        self.write(&[CMD_ESC, esc], is_query, 10000)
    }

    /// `read` (`:869-889`). `Ok(None)` is the reference's `None` with no device and no mock.
    pub fn read(&mut self, size: usize, timeout: u64) -> Result<Option<Vec<u8>>, TransportError> {
        match self.transport.as_mut() {
            None => Ok(self.mock_response.take()),
            Some(t) => t.read_bytes(size, timeout).map(Some),
        }
    }

    /// `send_receive_command` (`:900-909`), `tx_timeout` 10000.
    pub fn send_receive_command(
        &mut self,
        cmd: &str,
        rx_timeout: u64,
    ) -> Result<Option<String>, String> {
        self.send_command(&[cmd], true)?;
        if let Ok(Some(resp)) = self.read(64, rx_timeout)
            && resp.len() > 1
        {
            return Ok(String::from_utf8(resp[..resp.len() - 1].to_vec()).ok());
        }
        Ok(None)
    }

    /// `status` (`:911-925`). A read error leaves `b"None\x03"` (pyusb's `USBError` is an
    /// `OSError`); no device and no mock is the reference's `TypeError`.
    pub fn status(&mut self) -> Result<Status, String> {
        self.send_escape(CMD_ENQ, true)?;
        let resp = match self.read(64, 5000) {
            Ok(Some(r)) => r,
            Ok(None) => return Err("'NoneType' object is not subscriptable".into()),
            Err(e) => {
                log!(self, "read error in status(): {}", e);
                b"None\x03".to_vec()
            }
        };
        match resp.last() {
            Some(&CMD_ETX) => {}
            last => {
                return Err(format!(
                    "status response not terminated with 0x03: {:?}",
                    last
                ));
            }
        }
        Ok(match &resp[..resp.len() - 1] {
            b"0" => Status::Ready,
            b"1" => Status::Moving,
            b"2" => Status::Unloaded,
            raw => Status::Raw(raw.to_vec()),
        })
    }

    /// `get_tool_setup` (`:927-941`).
    pub fn get_tool_setup(&mut self) -> Result<String, String> {
        if !in_list(self.product_id(), PRODUCT_LINE_CAMEO4) {
            return Ok("none".into());
        }
        self.send_escape(CMD_NAK, true)?;
        if let Ok(Some(resp)) = self.read(64, 1000)
            && resp.len() > 1
            && let Ok(s) = String::from_utf8(resp[..resp.len() - 1].to_vec())
        {
            return Ok(s);
        }
        Ok("none".into())
    }

    /// `wait_for_ready` (`:943-964`), `verbose=False`. Its `state == 'None'` check compares
    /// bytes with a str in Python and never holds, so it is left out.
    pub fn wait_for_ready(&mut self, timeout: f64, poll_interval: f64) -> Result<Status, String> {
        let mut state = self.status()?;
        if self.dry_run {
            return Ok(state);
        }
        let npolls = (timeout / poll_interval) as i64;
        for i in 1..npolls {
            if state == Status::Ready {
                break;
            }
            if state == Status::Unloaded {
                eprint!(" {}/{}: please load media ...\r", i, npolls);
            } else if (i as f64) > npolls as f64 / 3.0 {
                eprint!(" {}/{}: status={}\r", i, npolls, state);
            }
            sleep(Duration::from_secs_f64(poll_interval));
            state = self.status()?;
        }
        Ok(state)
    }

    /// `initialize` (`:966-1026`).
    pub fn initialize(&mut self) -> Result<(), String> {
        self.send_escape(CMD_EOT, false).map_err(|e| {
            format!("Write Exception: {e}\n\nFailed to write the first 3 bytes. Permissions? inf-wizard?")
        })?;
        let v = self.get_version()?;
        log!(self, "Device Version: '{}'", v.as_deref().unwrap_or("None"));
        if in_cameo3_on(self.product_id()) {
            if let Some(resp) = self.send_receive_command("TB71", 1000)?
                && !resp.is_empty()
            {
                log!(self, "TB71: '{}'", resp);
            }
            if let Some(resp) = self.send_receive_command("FA", 1000)?
                && !resp.is_empty()
            {
                log!(self, "FA: '{}'", resp);
            }
        }
        if self.product_id() == Some(PRODUCT_ID_SILHOUETTE_CAMEO3)
            && let Some(resp) = self.send_receive_command("TC", 1000)?
            && !resp.is_empty()
        {
            log!(self, "TC: '{}'", resp);
        }
        Ok(())
    }

    /// `get_version` (`:1028-1030`).
    pub fn get_version(&mut self) -> Result<Option<String>, String> {
        self.send_receive_command(QUERY_FIRMWARE_VERSION, 10000)
    }

    /// `set_boundary` (`:1032-1034`).
    pub fn set_boundary(
        &mut self,
        top: i64,
        left: i64,
        bottom: i64,
        right: i64,
    ) -> Result<(), String> {
        self.send_command(
            &[
                format!("\\{},{}", top, left),
                format!("Z{},{}", bottom, right),
            ],
            false,
        )
    }

    /// `set_cutting_mat` (`:1036-1069`).
    pub fn set_cutting_mat(
        &mut self,
        cuttingmat: Option<&str>,
        mediawidth: f64,
        mediaheight: f64,
    ) -> Result<(), String> {
        if !in_cameo3_on(self.product_id()) {
            return Ok(());
        }
        let matparms = CAMEO_MATS
            .iter()
            .find(|m| Some(m.0) == cuttingmat)
            .map_or(("0", None, None), |m| (m.1, m.2, m.3));
        self.send1(&format!("TG{}", matparms.0))?;
        self.send_command(&["FN0", "TB50,0"], false)?;
        if let (Some(a), Some(b)) = (matparms.1, matparms.2) {
            self.set_boundary(0, 0, inch_2_su(a), inch_2_su(b))
        } else {
            let bottom = mm_2_su(self.hardware.length_mm.unwrap_or(mediaheight));
            let right = mm_2_su(self.hardware.width_mm.unwrap_or(mediawidth));
            self.set_boundary(0, 0, bottom, right)
        }
    }

    /// `setup` (`:1071-1313`).
    pub fn setup(&mut self, a: &Setup) -> Result<(), String> {
        let pid = self.product_id();
        let (mut speed, mut pressure, mut depth, mut pen) = (a.speed, a.pressure, a.depth, a.pen);
        let (mut sc_start, mut sc_end) = (a.sharpencorners_start, a.sharpencorners_end);

        if let Some(l) = a.leftaligned {
            self.leftaligned = l;
        }
        if !a.skip_init {
            self.initialize()?;
            self.set_cutting_mat(a.cuttingmat.as_deref(), a.mediawidth, a.mediaheight)?;
        }

        let mut media = a.media;
        if !(100..=300).contains(&media) {
            media = 300;
        }
        if !in_cameo3_on(pid) && !a.skip_init {
            self.send1(&format!("FW{}", media))?;
        }
        if pen.is_none() {
            pen = Some(media == 113);
        }
        if let Some(m) = MEDIA.iter().find(|m| m.0 == media) {
            log!(self, "Media={}, cap='{}', name='{}'", media, m.4, m.5);
            pressure = pressure.or(m.1);
            speed = speed.or(m.2);
            depth = depth.or(m.3);
        }
        let pen = pen == Some(true);

        let tool = SilhouetteCameoTool::new(a.toolholder);
        let toolholder = a.toolholder.unwrap_or(1);

        let tool_setup = self.get_tool_setup()?;
        let current_tool = if tool_setup == "none" {
            None
        } else {
            let part = tool_setup
                .split(',')
                .nth((toolholder - 1) as usize)
                .ok_or("list index out of range")?;
            Some(
                part.trim()
                    .parse::<i64>()
                    .map_err(|e| format!("invalid literal for int(): {e}"))?,
            )
        };

        if with_two_tools(pid) {
            self.send1(&tool.select())?;
        }
        log!(self, "toolholder: {}", toolholder);

        if in_list(pid, PRODUCT_LINE_CAMEO4) {
            if let Some(p) = pressure.as_mut() {
                match self.hardware.max_pressure {
                    Some(max) if *p > max => *p = max,
                    Some(_) => {}
                    None => *p = (*p).min(33),
                }
                self.send1(&tool.pressure(*p))?;
                log!(self, "pressure: {}", p);
                self.send1("TJ0")?;
            }
            if let Some(s) = speed.as_mut() {
                *s = (*s).clamp(1, 30);
                self.send1(&tool.speed(*s))?;
                log!(self, "speed: {}", s);
            }
            self.send1(&tool.cutter_offset(0.0, 0.05))?;
            self.send1(&tool.lift(a.sharpencorners))?;
            if pen {
                self.send_command(&tool.sharpen_corners(0, 0), false)?;
            } else {
                sc_start = ((sc_start + 0.05) * 10.0).trunc();
                sc_end = ((sc_end + 0.05) * 10.0).trunc();
                self.send_command(&tool.sharpen_corners(sc_start as i64, sc_end as i64), false)?;
            }
            if let Some(p) = pressure.as_mut() {
                *p = (*p).clamp(1, 33);
                self.send1(&tool.pressure(*p))?;
                log!(self, "pressure: {}", p);
                self.send1("TJ3")?;
            }
            if pen {
                self.send1(&tool.cutter_offset(0.0, 0.05))?;
            } else {
                self.send1(&tool.cutter_offset(a.bladediameter, 0.05))?;
            }
        } else {
            let cameo3 = pid == Some(PRODUCT_ID_SILHOUETTE_CAMEO3);
            if let Some(s) = speed.as_mut() {
                *s = (*s).clamp(1, 10);
                if cameo3 {
                    self.send1(&tool.speed(*s))?;
                } else {
                    self.send1(&format!("!{}", s))?;
                }
                log!(self, "speed: {}", s);
            }
            if let Some(p) = pressure.as_mut() {
                *p = (*p).clamp(1, 33);
                if cameo3 {
                    self.send1(&tool.pressure(*p))?;
                } else {
                    self.send1(&format!("FX{}", p))?;
                }
                log!(self, "pressure: {}", p);
            }
            if cameo3 && pen {
                self.send1(&tool.cutter_offset(0.0, 0.05))?;
            }
            if self.leftaligned {
                log!(self, "Loaded media is expected left-aligned.");
            } else {
                log!(self, "Loaded media is expected right-aligned.");
            }
            if cameo3 {
                self.send1(&tool.lift(a.sharpencorners))?;
                if pen {
                    self.send_command(&tool.sharpen_corners(0, 0), false)?;
                } else {
                    sc_start = ((sc_start + 0.05) * 10.0).trunc();
                    sc_end = ((sc_end + 0.05) * 10.0).trunc();
                    self.send_command(
                        &tool.sharpen_corners(sc_start as i64, sc_end as i64),
                        false,
                    )?;
                }
            }
            if cameo3 {
                if !pen {
                    self.send_command(
                        &[
                            tool.cutter_offset(0.0, 0.05),
                            tool.cutter_offset(a.bladediameter, 0.05),
                        ],
                        false,
                    )?;
                }
            } else if pen {
                self.send1("FC0")?;
            } else {
                self.send1(&format!("FC{}", mm_2_su(a.bladediameter)))?;
            }
        }

        if with_autoblade_depth(pid)
            && a.autoblade
            && let Some(d) = depth.as_mut()
        {
            if !matches!(
                current_tool,
                None | Some(SILHOUETTE_CAMEO4_TOOL_AUTOBLADE) | Some(SILHOUETTE_CAMEO4_TOOL_EMPTY)
            ) {
                log!(
                    self,
                    "Expected the tool to be an AutoBlade, found {:?}. Not setting depth.",
                    current_tool
                );
            } else if toolholder != 1 {
                log!(
                    self,
                    "AutoBlade depth can only be set for tool holder 1, not {}",
                    toolholder
                );
            } else {
                *d = (*d).clamp(0, 10);
                if pid == Some(PRODUCT_ID_SILHOUETTE_PORTRAIT2) {
                    self.send1(&tool.select())?;
                }
                self.send1(&tool.depth(*d))?;
                log!(self, "depth: {}", d);
            }
        }

        self.enable_sw_clipping = a.sw_clipping;
        self.clip_fuzz = a.clip_fuzz;

        if let Some(te) = a.trackenhancing
            && !a.skip_init
        {
            if te {
                self.send1("FY0")?;
            } else if !in_cameo3_on(pid) {
                self.send1("FY1")?;
            }
        }

        if !a.skip_init && !in_cameo3_on(pid) {
            if let Some(l) = a.landscape {
                self.send_command(&["FN0", if l { "TB50,1" } else { "TB50,0" }], false)?;
            }
            self.send1("FE0,0")?;
        }
        Ok(())
    }

    /// `move_mm_cmd` (`:1351-1353`).
    pub fn move_mm_cmd(mmy: f64, mmx: f64) -> String {
        format!("M{},{}", mm_2_su(mmy), mm_2_su(mmx))
    }
    /// `draw_mm_cmd` (`:1355-1357`).
    pub fn draw_mm_cmd(mmy: f64, mmx: f64) -> String {
        format!("D{},{}", mm_2_su(mmy), mm_2_su(mmx))
    }
    /// `upper_left_mm_cmd` (`:1359-1361`).
    pub fn upper_left_mm_cmd(mmy: f64, mmx: f64) -> String {
        format!("\\{},{}", mm_2_su(mmy), mm_2_su(mmx))
    }
    /// `lower_right_mm_cmd` (`:1363-1365`).
    pub fn lower_right_mm_cmd(mmy: f64, mmx: f64) -> String {
        format!("Z{},{}", mm_2_su(mmy), mm_2_su(mmx))
    }

    /// `clip_point` (`:1381-1407`).
    fn clip_point(&self, mut x: f64, mut y: f64, bbox: &mut Bbox) -> (f64, f64, bool) {
        let mut inside = true;
        let Some(c) = bbox.clip.as_mut() else {
            return (x, y, inside);
        };
        if c.llx - x > self.clip_fuzz {
            x = c.llx;
            inside = false;
        }
        if x - c.urx > self.clip_fuzz {
            x = c.urx;
            inside = false;
        }
        if c.ury - y > self.clip_fuzz {
            y = c.ury;
            inside = false;
        }
        if y - c.lly > self.clip_fuzz {
            y = c.lly;
            inside = false;
        }
        if !inside {
            c.count += 1;
        }
        (x, y, inside)
    }

    /// `plot_cmds` (`:1410-1481`).
    pub fn plot_cmds(
        &self,
        plist: &[Vec<(f64, f64)>],
        bbox: &mut Bbox,
        mut x_off: f64,
        mut y_off: f64,
    ) -> Vec<String> {
        bbox.count = 0;
        if let Some(c) = &bbox.clip {
            x_off += c.llx;
            y_off += c.ury;
        }
        let normal = bbox.only == Some(false);
        let mut last_inside;
        let mut plotcmds = Vec::new();
        for path in plist {
            if path.len() < 2 {
                continue;
            }
            let (x, y) = (path[0].0 + x_off, path[0].1 + y_off);
            bbox_extend(bbox, x, y);
            bbox.count += 1;
            let (x, y, li) = self.clip_point(x, y, bbox);
            last_inside = li;
            if normal {
                plotcmds.push(Self::move_mm_cmd(y, x));
            }
            for p in &path[1..] {
                let (x, y) = (p.0 + x_off, p.1 + y_off);
                bbox_extend(bbox, x, y);
                bbox.count += 1;
                let (x, y, inside) = self.clip_point(x, y, bbox);
                if normal {
                    if !self.enable_sw_clipping || (inside && last_inside) {
                        plotcmds.push(Self::draw_mm_cmd(y, x));
                    } else {
                        plotcmds.push(Self::move_mm_cmd(y, x));
                    }
                }
                last_inside = inside;
            }
        }
        plotcmds
    }

    /// `plot` (`:1484-1670`), `regmark=False`.
    pub fn plot(&mut self, a: &Plot) -> Result<PlotResult, String> {
        let pid = self.product_id();
        let margintop = a.margintop.or(self.hardware.margin_top_mm).unwrap_or(0.0);
        let marginleft = a.marginleft.or(self.hardware.margin_left_mm).unwrap_or(0.0);
        let mut mediawidth = a.mediawidth;
        if self.leftaligned
            && let Some(w) = self.hardware.width_mm
        {
            mediawidth = w;
        }
        log!(
            self,
            "mediabox: ({},{})-({},{})",
            marginleft,
            margintop,
            mediawidth,
            a.mediaheight
        );

        let (mut width, mut height) = (mediawidth, a.mediaheight);
        let (top, left) = (margintop, marginleft);
        if width < left {
            width = left;
        }
        if height < top {
            height = top;
        }
        let offset = a.offset.unwrap_or((0.0, 0.0));

        if !in_cameo3_on(pid) && !a.skip_init {
            self.send_command(
                &[
                    Self::upper_left_mm_cmd(0.0, 0.0),
                    Self::lower_right_mm_cmd(height, width),
                    "L0".into(),
                    "FE0,0".into(),
                    "FF0,0,0".into(),
                ],
                false,
            )?;
        }

        let mut bbox = Bbox {
            clip: Some(Clip {
                urx: width,
                ury: top,
                llx: left,
                lly: height,
                count: 0,
            }),
            only: a.bboxonly,
            ..Default::default()
        };
        let mut cmd_list = self.plot_cmds(&a.pathlist, &mut bbox, offset.0, offset.1);
        log!(self, "Final bounding box and point counts: {:?}", bbox);

        if a.bboxonly == Some(true) {
            let (llx, urx, lly, ury) = (
                bbox.llx.unwrap_or(0.0),
                bbox.urx.unwrap_or(0.0),
                bbox.lly.unwrap_or(0.0),
                bbox.ury.unwrap_or(0.0),
            );
            cmd_list = vec![
                Self::move_mm_cmd(ury, llx),
                Self::draw_mm_cmd(ury, urx),
                Self::draw_mm_cmd(lly, urx),
                Self::draw_mm_cmd(lly, llx),
                Self::draw_mm_cmd(ury, llx),
            ];
        }

        self.safe_send_command(&cmd_list)?;

        bbox.llx.get_or_insert(0.0);
        bbox.lly.get_or_insert(0.0);
        bbox.urx.get_or_insert(0.0);
        bbox.ury.get_or_insert(0.0);
        let new_home: Vec<String> = if a.endposition == "start" {
            if in_cameo3_on(pid) {
                vec![
                    "L0".into(),
                    Self::upper_left_mm_cmd(0.0, 0.0),
                    Self::move_mm_cmd(0.0, 0.0),
                    "J0".into(),
                    "FN0".into(),
                    "TB50,0".into(),
                ]
            } else {
                vec!["H".into()]
            }
        } else {
            vec![
                Self::move_mm_cmd(bbox.lly.unwrap() + a.end_paper_offset, 0.0),
                "SO0".into(),
            ]
        };
        if !a.skip_reset {
            self.send_command(&new_home, false)?;
        }
        Ok(PlotResult {
            bbox,
            trailer: new_home,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_round_half_to_even_like_python() {
        // Python: int(round(0.025*20.0)) == 0, int(round(0.075*20.0)) == 2, round(2.5) == 2
        assert_eq!(mm_2_su(0.125), 2);
        assert_eq!(mm_2_su(0.175), 4);
        assert_eq!(mm_2_su(-0.125), -2);
        assert_eq!(inch_2_su(8.5), 4318);
        assert_eq!(delimit_commands(&["FN0", "TB50,0"]), b"FN0\x03TB50,0\x03");
    }
}
