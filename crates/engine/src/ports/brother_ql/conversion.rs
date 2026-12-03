//! `brother_ql/conversion.py` (brother_ql 0dee94b): `convert()`, pictures to raster instructions.
//!
//! brother_ql: Copyright (c) Philipp Klaus, GPL-3.0-or-later (`reference/brother_ql/LICENSE`).
//!
//! The pictures come already opened (`Image.open`, `ports/labelle/pillow/open.rs`): the
//! `isinstance`/`Image.open` branch (`conversion.py:82-88`) is the caller's. Not ported: printing
//! in red (`conversion.py:134-150`, with `image_trafos.filtered_hsv` and `ImageChops.subtract`;
//! only the QL-8xx can, `models.py:55-57`), and `Image.rotate` by angles other than right angles.

use super::labels::{self, FormFactor};
use super::models;
use super::raster::{BrotherQLError, BrotherQLRaster};
use crate::ports::labelle::pillow::resample::Filter;
use crate::ports::labelle::pillow::{Image, Mode};

/// `kwargs.get('rotate', 'auto')`, then `int(rotate)` (`conversion.py:59-60`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rotate {
    Auto,
    Degrees(i64),
}

/// The keyword arguments with their defaults (`conversion.py:55-63`).
#[derive(Debug, Clone)]
pub struct Options {
    pub cut: bool,
    pub dither: bool,
    pub compress: bool,
    pub red: bool,
    pub rotate: Rotate,
    pub dpi_600: bool,
    pub hq: bool,
    pub threshold: f64,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            cut: true,
            dither: false,
            compress: false,
            red: false,
            rotate: Rotate::Auto,
            dpi_600: false,
            hq: true,
            threshold: 70.0,
        }
    }
}

/// A Pillow error, as the exception Python raises.
fn pil(e: String) -> BrotherQLError {
    BrotherQLError::Other(format!("Pillow: {e}"))
}

/// `try: ... except BrotherQLUnsupportedCmd: pass`
fn pass(r: Result<(), BrotherQLError>) -> Result<(), BrotherQLError> {
    match r {
        Err(BrotherQLError::UnsupportedCmd(_)) => Ok(()),
        r => r,
    }
}

/// `convert(qlr, images, label, **kwargs)` (`conversion.py:21-200`): the instructions are added
/// to `qlr.data`, which is returned.
pub fn convert(
    qlr: &mut BrotherQLRaster,
    images: &[Image],
    label: &str,
    kw: &Options,
) -> Result<Vec<u8>, BrotherQLError> {
    let label_specs = labels::get_label_by_identifier(label)
        .map_err(|e| BrotherQLError::Other(format!("ValueError: {e}")))?;

    let dots_printable = label_specs.dots_printable;
    let mut right_margin_dots = label_specs.offset_r as i64;
    let model_obj = models::get_model_by_identifier(&qlr.model)
        .map_err(|e| BrotherQLError::Other(format!("ValueError: {e}")))?;
    right_margin_dots += model_obj.additional_offset_r as i64;
    let device_pixel_width = qlr.get_pixel_width();

    let threshold = 100.0 - kw.threshold;
    let threshold = ((threshold / 100.0 * 255.0) as i64).clamp(0, 255);

    if kw.red && !qlr.two_color_support() {
        return Err(BrotherQLError::UnsupportedCmd(
            "Printing in red is not supported with the selected model.".to_owned(),
        ));
    }
    if kw.red {
        return Err(BrotherQLError::Other(
            "NotPorted: printing in red".to_owned(),
        ));
    }

    pass(qlr.add_switch_mode())?;
    qlr.add_invalidate();
    qlr.add_initialize();
    pass(qlr.add_switch_mode())?;

    for image in images {
        let mut im = image.clone();

        if matches!(im.mode, Mode::LA | Mode::Rgba) {
            // place in front of white background and get red of transparency
            let mut bg = Image::new_white(Mode::Rgb, im.width, im.height).map_err(pil)?;
            let alpha = im.getband(im.mode.bands() - 1);
            bg.paste_mask(&im, &alpha).map_err(pil)?;
            im = bg;
        } else if im.mode == Mode::P {
            // Convert GIF ("P") to RGB
            im = im.convert_l().map_err(pil)?;
        }

        let dots_expected = if kw.dpi_600 {
            (dots_printable.0 * 2, dots_printable.1 * 2)
        } else {
            dots_printable
        };

        match label_specs.form_factor {
            FormFactor::Endless | FormFactor::PtouchEndless => {
                if let Rotate::Degrees(r) = kw.rotate
                    && r != 0
                {
                    im = im.rotate_expand(r).map_err(pil)?;
                }
                if kw.dpi_600 {
                    im = im.resize((im.width / 2, im.height)).map_err(pil)?;
                }
                if im.width != dots_printable.0 {
                    let hsize =
                        ((dots_printable.0 as f64 / im.width as f64) * im.height as f64) as usize;
                    im = im
                        .resize_filter((dots_printable.0, hsize), Filter::Lanczos)
                        .map_err(pil)?;
                    // logger.warning('Need to resize the image...')
                }
                if im.width < device_pixel_width {
                    let mut new_im =
                        Image::new_white(im.mode, device_pixel_width, im.height).map_err(pil)?;
                    new_im
                        .paste(
                            &im,
                            device_pixel_width as i64 - im.width as i64 - right_margin_dots,
                            0,
                        )
                        .map_err(pil)?;
                    im = new_im;
                }
            }
            FormFactor::DieCut | FormFactor::RoundDieCut => {
                match kw.rotate {
                    Rotate::Auto => {
                        if im.width == dots_expected.1 && im.height == dots_expected.0 {
                            im = im.rotate_expand(90).map_err(pil)?;
                        }
                    }
                    Rotate::Degrees(r) if r != 0 => im = im.rotate_expand(r).map_err(pil)?,
                    Rotate::Degrees(_) => {}
                }
                if im.width != dots_expected.0 || im.height != dots_expected.1 {
                    // `dots_expected` is a list with dpi_600, else the label's tuple.
                    let expecting = if kw.dpi_600 {
                        format!("[{}, {}]", dots_expected.0, dots_expected.1)
                    } else {
                        format!("({}, {})", dots_expected.0, dots_expected.1)
                    };
                    return Err(BrotherQLError::Other(format!(
                        "ValueError: Bad image dimensions: ({}, {}). Expecting: {expecting}.",
                        im.width, im.height
                    )));
                }
                if kw.dpi_600 {
                    im = im.resize((im.width / 2, im.height)).map_err(pil)?;
                }
                let mut new_im =
                    Image::new_white(im.mode, device_pixel_width, dots_expected.1).map_err(pil)?;
                new_im
                    .paste(
                        &im,
                        device_pixel_width as i64 - im.width as i64 - right_margin_dots,
                        0,
                    )
                    .map_err(pil)?;
                im = new_im;
            }
        }

        im = im.convert_l().map_err(pil)?;
        im = im.invert().map_err(pil)?;
        if kw.dither {
            im = im.convert_one().map_err(pil)?;
        } else {
            let mut table = [0u8; 256];
            for (x, t) in table.iter_mut().enumerate() {
                *t = if (x as i64) < threshold { 0 } else { 255 };
            }
            im = im.point_to_one(&table).map_err(pil)?;
        }

        qlr.add_status_information();
        let tape_size = label_specs.tape_size;
        match label_specs.form_factor {
            FormFactor::DieCut | FormFactor::RoundDieCut => {
                qlr.set_mtype(0x0B);
                qlr.set_mwidth(tape_size.0);
                qlr.set_mlength(tape_size.1);
            }
            FormFactor::Endless => {
                qlr.set_mtype(0x0A);
                qlr.set_mwidth(tape_size.0);
                qlr.set_mlength(0);
            }
            FormFactor::PtouchEndless => {
                qlr.set_mtype(0x00);
                qlr.set_mwidth(tape_size.0);
                qlr.set_mlength(0);
            }
        }
        qlr.set_pquality(kw.hq);
        qlr.add_media_and_quality(im.height as u32)?;
        if kw.cut {
            pass(qlr.add_autocut(true).and_then(|_| qlr.add_cut_every(1)))?;
        }
        qlr.dpi_600 = kw.dpi_600;
        qlr.cut_at_end = kw.cut;
        qlr.two_color_printing = kw.red;
        pass(qlr.add_expanded_mode())?;
        qlr.add_margins(label_specs.feed_margin);
        if kw.compress {
            pass(qlr.add_compression(true))?;
        }
        qlr.add_raster_data(&im, None)?;
        qlr.add_print(true);
    }

    Ok(qlr.data.clone())
}
