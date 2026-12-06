//! **Ours: the page CUPS would hand `rastertostar`, made from the hub's PNG.** In a CUPS queue an upstream
//! filter rasterises the document into the page the PPD describes; here the PNG already is that page.
//!
//! - The header is CUPS's own: `cupsRasterInterpretPPD` over the PPD's defaults with `PageSize` marked
//!   (the job's `page_size`, else the PPD's `DefaultPageSize`). tsp143.ppd sets no colour space, so the page
//!   is CUPS's default, 1 bit `CUPS_CSPACE_K` (`raster-interpret.c:155-185`), 1 = black.
//! - The PNG must be exactly `cupsWidth` x `cupsHeight` and only black (0) and white (255): the hub's
//!   label PNG is one pixel per dot, black or white. Anything else fails the job: nothing is scaled,
//!   dithered or thresholded (no rule of ours decides a dot).

use super::super::dymo_cups::cups::options::{CupsOption, cups_parse_options};
use super::super::dymo_cups::cups::ppd::PpdFile;
use super::super::dymo_cups::cups::raster::{CUPS_CSPACE_K, RasterPage, cups_raster_interpret_ppd};
pub use super::super::dymo_cups::page::{Picture, decode_png};

/// The page for a picture: the header of the PPD's defaults and `options` (`-o` as CUPS takes it), with
/// `page_size` marked when given, and the picture's dots.
pub fn make_page(
    picture: &Picture,
    page_size: Option<&str>,
    options: &str,
    open: &dyn Fn() -> PpdFile,
) -> Result<RasterPage, String> {
    let mut opts: Vec<CupsOption> = Vec::new();
    cups_parse_options(options, &mut opts);
    let mut ppd = open();
    ppd.mark_defaults();
    ppd.cups_mark_options(&opts);
    if let Some(name) = page_size {
        if !ppd.page_size_names().contains(&name) {
            return Err(format!("no PageSize {name} in the PPD"));
        }
        ppd.mark_option("PageSize", name);
    }
    let h = cups_raster_interpret_ppd(&mut ppd, &opts)?;
    if (h.cups_color_space, h.cups_bits_per_pixel) != (CUPS_CSPACE_K, 1) {
        return Err(format!(
            "the PPD's page has colour space {}, {} bits per pixel",
            h.cups_color_space, h.cups_bits_per_pixel
        ));
    }
    if (picture.width, picture.height) != (h.cups_width, h.cups_height) {
        return Err(format!(
            "the picture is {} x {} dots, the page ({}) needs {} x {} dots",
            picture.width, picture.height, h.cups_page_size_name, h.cups_width, h.cups_height
        ));
    }
    let (w, bpl) = (h.cups_width as usize, h.cups_bytes_per_line as usize);
    let mut pixels = vec![0u8; bpl * h.cups_height as usize];
    for (i, p) in picture.rgb.chunks_exact(3).enumerate() {
        match p {
            [0, 0, 0] => pixels[(i / w) * bpl + (i % w) / 8] |= 0x80 >> (i % w % 8),
            [255, 255, 255] => {}
            _ => return Err("the picture is not only black and white dots".to_owned()),
        }
    }
    Ok(RasterPage { header: h, pixels })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_page_is_72_by_200_mm_at_203_dpi() {
        // 204 x 566 pt at 203 dpi: (204 * 203 / 72 + 0.5) = 575, (566 * 203 / 72 + 0.5) = 1596
        let pic = Picture {
            width: 575,
            height: 1596,
            rgb: vec![255; 575 * 1596 * 3],
        };
        let p = make_page(&pic, None, "", &super::super::tsp143_ppd).unwrap();
        assert_eq!(
            (
                p.header.cups_width,
                p.header.cups_height,
                p.header.cups_bytes_per_line
            ),
            (575, 1596, 72)
        );
        assert_eq!(p.header.cups_page_size_name, "X72MMY200MM");
        let mut gray = pic.rgb.clone();
        gray[0] = 128;
        let bad = Picture { rgb: gray, ..pic };
        assert!(make_page(&bad, None, "", &super::super::tsp143_ppd).is_err());
    }
}
