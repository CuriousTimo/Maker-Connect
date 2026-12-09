//! `ESP32_AP-Flasher/src/contentmanager.cpp` (OpenEPaperLink `fb76dc8`): of `drawNew` the part that
//! turns an image for a tag into the file and its data type, for the static image modes
//! (`case 0/22/23/24/25`, `:344-437`).
//!
//! Ported: `drawNew` `:216-221`, `:265` (nextupdate), `:267-311` (the image parameters and the
//! LUT), `:376` (dither), `:389-420` (the data type and its argument).
//! Not ported: the content modes that draw (`:439-` and `content/`), the tag defaults, `interval`
//! and the timestamp (`:313-342`, `config.showtimestamp` 0), preload (`:378-380`: no `preload`
//! key, so off), the upload buffer, `resendCurrentImage`. Ours: the hub sends the sprite's RGB565
//! pixels (`{"image"}`), which `jpg2buffer` (`makeimage.cpp:36-66`) would have drawn into it.

use crate::makeimage::{
    DATATYPE_IMG_RAW_1BPP, DATATYPE_IMG_RAW_2BPP, DATATYPE_IMG_ZLIB, EPD_LUT_DEFAULT,
    EPD_LUT_NO_REPEATS, ImgParam, SHORTLUT_DISABLED, SHORTLUT_ONLY_BLACK, Sprite, spr2buffer,
};
use crate::radiotransport::Io;
use crate::tag_db::{TagRecord, get_hw_type};

/// `EPD_LUT_FAST_NO_REDS`, `EPD_LUT_FAST` (`oepl-definitions.h:181-182`)
const EPD_LUT_FAST_NO_REDS: u8 = 2;
const EPD_LUT_FAST: u8 = 3;

/// What `drawNew` hands to `prepareDataAvail` (`:422`): the file, its data type and
/// `imageDataTypeArgStruct` as a byte
pub struct Drawn {
    pub file: Vec<u8>,
    pub data_type: u8,
    pub data_type_arg: u8,
}

/// `drawNew` for a static image (see the module). `now` is `time(&now)`; `dither` is
/// `cfgobj["dither"]` (ArduinoJson 7.4.3, `platformio.ini:12`: 0 when the key is absent).
/// `None`: "No definition found for tag type" (`:217-221`).
pub fn draw_new(
    io: &mut impl Io,
    taginfo: &mut TagRecord,
    spr: &Sprite,
    dither: u8,
    now: i64,
) -> Option<Drawn> {
    let hwdata = get_hw_type(io, taginfo.hw_type);
    if hwdata.bpp == 0 {
        taginfo.nextupdate = (now + 300) as u32;
        io.log(format!("No definition found for tag type {}\r\n", taginfo.hw_type).as_bytes());
        return None;
    }
    taginfo.nextupdate = (now + 60) as u32;

    let mut p = ImgParam {
        width: hwdata.width,
        height: hwdata.height,
        bpp: hwdata.bpp,
        rotatebuffer: hwdata.rotatebuffer,
        shortlut: hwdata.shortlut,
        has_red: false,
        data_type: DATATYPE_IMG_RAW_1BPP,
        dither: 2,
        bufferbpp: 8,
        invert: taginfo.invert,
        rotate: taginfo.rotate,
        zlib: (hwdata.zlib != 0 && taginfo.tag_software_version >= hwdata.zlib as u16) as u8,
        g5: (hwdata.g5 != 0 && taginfo.tag_software_version >= hwdata.g5 as u16) as u8,
        lut: EPD_LUT_NO_REPEATS,
        hwdata,
    };
    if taginfo.lut == 2 {
        p.lut = EPD_LUT_FAST_NO_REDS;
    }
    if taginfo.lut == 3 {
        p.lut = EPD_LUT_FAST;
    }
    // "somewhere in the middle of the night"; "before 3:00 that's still yesterday's"
    let mut last_midnight = now - now % (24 * 60 * 60) + 3 * 3600;
    if last_midnight > now {
        last_midnight -= 24 * 60 * 60;
    }
    if p.shortlut == SHORTLUT_DISABLED
        || (taginfo.lastfullupdate as i64) < last_midnight
        || taginfo.lut == 1
    {
        p.lut = EPD_LUT_DEFAULT;
        taginfo.lastfullupdate = now as u32;
    }

    p.dither = dither;
    let file = spr2buffer(io, spr, &mut p);

    if p.has_red && p.lut == EPD_LUT_NO_REPEATS && p.shortlut == SHORTLUT_ONLY_BLACK {
        p.lut = EPD_LUT_DEFAULT;
    }
    // `:393-410`, bpp 3/4 and G5 not ported (see makeimage)
    if p.zlib != 0 {
        p.data_type = DATATYPE_IMG_ZLIB;
        io.log(b"datatype: DATATYPE_IMG_ZLIB\r\n");
    } else if p.has_red {
        p.data_type = DATATYPE_IMG_RAW_2BPP;
        io.log(b"datatype: DATATYPE_IMG_RAW_2BPP\r\n");
    } else {
        io.log(b"datatype: DATATYPE_IMG_RAW_1BPP\r\n");
    }
    // `struct imageDataTypeArgStruct` (`oepl-proto.h:202-206`): lut in bits 0-1; no preload
    Some(Drawn {
        file,
        data_type: p.data_type,
        data_type_arg: p.lut & 0x03,
    })
}
