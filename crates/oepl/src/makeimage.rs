//! `ESP32_AP-Flasher/src/makeimage.cpp` and `include/makeimage.h` (OpenEPaperLink `fb76dc8`): the
//! sprite to the file a tag downloads.
//!
//! Ported: `struct imgParam`, `spr2color`, `prepareHeader`, `initializeCompressor`,
//! `compressAndWrite`, `rewriteHeader`, and of `spr2buffer` the bpp 1 and 2 case built with
//! `BOARD_HAS_PSRAM` (the S3 board's build, `platformio.ini`), zlib and raw.
//! Not ported: `jpg2buffer` and its JPEG decoder (ours starts at the sprite's RGB565 pixels),
//! `doTimestamp` (`config.showtimestamp` defaults to 0, `tag_db.cpp:401`), the `HAS_TFT` "direct"
//! output, G5 (none of tag types 57, 58, 69 has `g5_compression`), bpp 3/4/packed and 16.
//!
//! zlib: OpenEPaperLink's `lib/miniz-oepl` is miniz with `TDEFL_LESS_MEMORY 1`
//! (`miniz-oepl.h:648`); ours is miniz_oxide 0.8.9 with the same three sizes (`vendor/miniz_oxide`).

use miniz_oxide::deflate::core::deflate_flags::TDEFL_WRITE_ZLIB_HEADER;
use miniz_oxide::deflate::core::{CompressorOxide, TDEFLFlush, compress};

use crate::colorquant::{QuantColor, QuantParams, quantize_image};
use crate::radiotransport::Io;
use crate::tag_db::HwType;

/// `DATATYPE_IMG_RAW_1BPP`, `_2BPP`, `DATATYPE_IMG_ZLIB` (`oepl-definitions.h:133-137`)
pub const DATATYPE_IMG_RAW_1BPP: u8 = 0x20;
pub const DATATYPE_IMG_RAW_2BPP: u8 = 0x21;
pub const DATATYPE_IMG_ZLIB: u8 = 0x30;
/// `EPD_LUT_DEFAULT`, `EPD_LUT_NO_REPEATS` (`oepl-definitions.h:179-180`)
pub const EPD_LUT_DEFAULT: u8 = 0;
pub const EPD_LUT_NO_REPEATS: u8 = 1;
/// `SHORTLUT_DISABLED`, `SHORTLUT_ONLY_BLACK` (`makeimage.h:10-11`)
pub const SHORTLUT_DISABLED: u8 = 0;
pub const SHORTLUT_ONLY_BLACK: u8 = 1;

/// `struct imgParam` (`makeimage.h:14-45`), the fields these tag types use
#[derive(Clone, Debug)]
pub struct ImgParam {
    pub hwdata: HwType,
    pub has_red: bool,
    pub data_type: u8,
    pub dither: u8,
    /// `bufferbpp = 8`: the sprite has 16 bits with PSRAM (`makeimage.cpp:44-45`)
    pub bufferbpp: u8,
    pub rotate: u8,
    pub width: u16,
    pub height: u16,
    pub rotatebuffer: u8,
    pub bpp: u8,
    pub invert: u8,
    pub lut: u8,
    pub shortlut: u8,
    pub zlib: u8,
    pub g5: u8,
}

/// `TFT_eSprite` at 16 bits: `readPixel(x, y)` gives the RGB565 colour
pub struct Sprite {
    pub width: u16,
    pub height: u16,
    /// row by row, `width * height`
    pub px: Vec<u16>,
}

/// `spr2color` (`makeimage.cpp:94-134`): "Convert the sprite to the tag's palette: bit planes"
fn spr2color(
    spr: &Sprite,
    p: &mut ImgParam,
    mut plane0: Option<&mut [u8]>,
    mut plane1: Option<&mut [u8]>,
) {
    let mut rotate = p.rotate;
    let (mut bufw, mut bufh) = (spr.width, spr.height);
    if !p.rotatebuffer.is_multiple_of(2) {
        // "turn the image 90 or 270"
        rotate = (rotate + 3) % 4;
        rotate = (rotate + (p.rotatebuffer.wrapping_sub(1))) % 4;
        bufw = spr.height;
        bufh = spr.width;
    } else {
        // "rotate 180"
        rotate = (rotate + p.rotatebuffer) % 4;
    }
    // `memset` of both planes (`:110-111`)
    if let Some(b) = plane0.as_deref_mut() {
        b.fill(0);
    }
    if let Some(b) = plane1.as_deref_mut() {
        b.fill(0);
    }

    let colortable = &p.hwdata.colortable;
    let mut palette: Vec<QuantColor> = colortable
        .iter()
        .map(|c| QuantColor {
            r: c.r,
            g: c.g,
            b: c.b,
        })
        .collect();
    let nominal = if p.hwdata.nominal.len() == colortable.len() {
        &p.hwdata.nominal
    } else {
        colortable
    };
    let mut exact: Vec<u16> = nominal
        .iter()
        .map(|c| ((c.r as u16 & 0xF8) << 8) | ((c.g as u16 & 0xFC) << 3) | (c.b as u16 >> 3))
        .collect();
    if p.invert == 1 {
        palette.swap(0, 1);
        exact.swap(0, 1);
    }
    let params = QuantParams {
        bufw,
        bufh,
        rotate,
        bpp: p.bpp,
        dither: p.dither,
        num_colors: if p.bufferbpp == 1 {
            2
        } else {
            palette.len() as u8
        },
        palette: &palette,
        exact: Some(&exact),
    };
    let w = spr.width as i64;
    if quantize_image(&params, |x, y| spr.px[(y * w + x) as usize], plane0, plane1) {
        p.has_red = true;
    }
}

/// `prepareHeader` (`makeimage.cpp:136-156`), bpp 1 and 2
fn prepare_header(
    headerbuf: &mut [u8; 6],
    bufw: u16,
    bufh: u16,
    p: &ImgParam,
    buffer_size: usize,
) -> usize {
    let headersize = 6u8;
    headerbuf[0] = headersize;
    let (wat, hat) = if p.rotatebuffer % 2 == 1 {
        (3, 1)
    } else {
        (1, 3)
    };
    headerbuf[wat..wat + 2].copy_from_slice(&bufw.to_le_bytes());
    headerbuf[hat..hat + 2].copy_from_slice(&bufh.to_le_bytes());
    if p.has_red && p.bpp > 1 {
        headerbuf[5] = 2;
        buffer_size * 2 + headersize as usize
    } else {
        headerbuf[5] = 1;
        buffer_size + headersize as usize
    }
}

/// `initializeCompressor` (`makeimage.cpp:158-160`): `tdefl_initOEPL(comp, NULL, NULL, flags)`
fn initialize_compressor(flags: u32) -> Box<CompressorOxide> {
    Box::new(CompressorOxide::new(flags))
}

/// `compressAndWrite` (`makeimage.cpp:162-172`): one `tdefl_compressOEPL` call into an output
/// buffer of `outsize` bytes, written to the file
fn compress_and_write(
    io: &mut impl Io,
    comp: &mut CompressorOxide,
    inbuf: &[u8],
    outsize: usize,
    f_out: &mut Vec<u8>,
    flush: TDEFLFlush,
) -> usize {
    let mut zlibbuf = vec![0u8; outsize];
    let t = io.millis();
    let (_, inbytes_compressed, outbytes_compressed) = compress(comp, inbuf, &mut zlibbuf, flush);
    let ms = io.millis().wrapping_sub(t);
    log_line(
        io,
        &format!(
            "zlib: compressed {inbytes_compressed} into {outbytes_compressed} bytes in {ms} ms\r\n"
        ),
    );
    f_out.extend_from_slice(&zlibbuf[..outbytes_compressed]);
    outbytes_compressed
}

/// `rewriteHeader` (`makeimage.cpp:174-185`): the zlib header at file offset 4, "4096" window
fn rewrite_header(f_out: &mut Vec<u8>) {
    let cmf: u8 = 0x48;
    let flevel: u16 = 3;
    let mut header: u16 = (cmf as u16) << 8 | (flevel << 6);
    header += 31 - (header % 31);
    let flg = (header & 0xFF) as u8;
    // `f_out.seek(4); write(cmf); write(flg)`: over the bytes there, or past the end
    f_out.resize(f_out.len().max(6), 0);
    f_out[4] = cmf;
    f_out[5] = flg;
}

fn log_line(io: &mut impl Io, s: &str) {
    io.log(s.as_bytes());
}

/// `spr2buffer` (`makeimage.cpp:263-479`), bpp 1 and 2, built with `BOARD_HAS_PSRAM`: the file's
/// bytes (`fileout`).
pub fn spr2buffer(io: &mut impl Io, spr: &Sprite, p: &mut ImgParam) -> Vec<u8> {
    let t = io.millis();
    let mut f_out = Vec::new();
    if p.bpp == 1 || p.bpp == 2 {
        let (bufw, bufh) = (spr.width as usize, spr.height as usize);
        // "one bit per pixel per plane, rows padded to whole bytes"
        let buffer_size = bufw.div_ceil(8) * bufh;
        // "black and red plane next to each other, filled in one pass"
        let mut buffer = vec![
            0u8;
            if p.bpp == 2 {
                2 * buffer_size
            } else {
                buffer_size
            }
        ];
        {
            let (black, red) = buffer.split_at_mut(buffer_size);
            spr2color(spr, p, Some(black), (p.bpp == 2).then_some(red));
        }
        let red_plane = &buffer[buffer_size..];

        if p.zlib != 0 {
            let mut headerbuf = [0u8; 6];
            let totalbytes =
                prepare_header(&mut headerbuf, bufw as u16, bufh as u16, p, buffer_size);
            f_out.extend_from_slice(&(totalbytes as u32).to_le_bytes());
            // "768 = compression level 9, 1500 = unofficial level 10"
            let mut comp = initialize_compressor(TDEFL_WRITE_ZLIB_HEADER | 1500);
            compress_and_write(
                io,
                &mut comp,
                &headerbuf,
                buffer_size,
                &mut f_out,
                TDEFLFlush::None,
            );
            let flush = if headerbuf[5] == 2 {
                TDEFLFlush::Sync
            } else {
                TDEFLFlush::Finish
            };
            compress_and_write(
                io,
                &mut comp,
                &buffer[..buffer_size],
                buffer_size,
                &mut f_out,
                flush,
            );
            if headerbuf[5] == 2 {
                compress_and_write(
                    io,
                    &mut comp,
                    red_plane,
                    buffer_size,
                    &mut f_out,
                    TDEFLFlush::Finish,
                );
            }
            rewrite_header(&mut f_out);
        } else {
            f_out.extend_from_slice(&buffer[..buffer_size]);
            if p.has_red && p.bpp > 1 {
                f_out.extend_from_slice(red_plane);
            }
        }
    }
    let ms = io.millis().wrapping_sub(t);
    log_line(io, &format!("finished writing buffer {ms}ms\r\n"));
    f_out
}
