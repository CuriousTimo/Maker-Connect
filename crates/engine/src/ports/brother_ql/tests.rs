//! The port's proof: `scripts/brother-ql-port-check.py` runs real brother_ql's `BrotherQLRaster`
//! on every case and writes `tests/brother_ql/expected.txt`; this runs the port on the same
//! cases and compares byte for byte.

use super::models::all_models;
use super::raster::{BrotherQLError, BrotherQLRaster};
use crate::ports::labelle::pillow::{Image, Mode};

const HEIGHT: usize = 3;

fn image(width: usize, k: usize) -> Image {
    let mut im = Image::new(Mode::L, width, HEIGHT);
    for y in 0..HEIGHT {
        for x in 0..width {
            im.data[y * width + x] = ((x * 7 + y * 13 + k) % 256) as u8;
        }
    }
    im
}

fn name(e: &BrotherQLError) -> String {
    match e {
        BrotherQLError::UnsupportedCmd(m) => format!("BrotherQLUnsupportedCmd: {m}"),
        BrotherQLError::UnknownModel => "BrotherQLUnknownModel: ".to_owned(),
        BrotherQLError::RasterError(m) => format!("BrotherQLRasterError: {m}"),
        BrotherQLError::Other(m) => format!("Other: {m}"),
    }
}

/// `try: ... except BrotherQLUnsupportedCmd: pass`
fn pass(r: Result<(), BrotherQLError>) -> Result<(), BrotherQLError> {
    match r {
        Err(BrotherQLError::UnsupportedCmd(_)) => Ok(()),
        r => r,
    }
}

fn case(
    model: &str,
    ewarn: bool,
    media: (i64, i64, i64, u16),
    red: bool,
) -> Result<String, BrotherQLError> {
    let (mtype, mwidth, mlength, margin) = media;
    let mut q = BrotherQLRaster::new(model)?;
    q.exception_on_warning = ewarn;
    pass(q.add_switch_mode())?;
    q.add_invalidate();
    q.add_initialize();
    pass(q.add_switch_mode())?;
    q.add_status_information();
    q.set_mtype(mtype);
    q.set_mwidth(mwidth);
    q.set_mlength(mlength);
    q.set_pquality(true);
    q.add_media_and_quality(HEIGHT as u32)?;
    pass(q.add_autocut(true).and_then(|_| q.add_cut_every(1)))?;
    q.dpi_600 = false;
    q.cut_at_end = true;
    q.two_color_printing = red;
    pass(q.add_expanded_mode())?;
    q.add_margins(margin);
    let w = q.get_pixel_width();
    if red {
        q.add_raster_data(&image(w, 0), Some(&image(w, 101)))?;
    } else {
        q.add_raster_data(&image(w, 0), None)?;
    }
    q.add_print(true);
    Ok(q.data.iter().map(|b| format!("{b:02x}")).collect())
}

#[test]
fn identical_to_brother_ql() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/brother_ql/expected.txt");
    let expected = std::fs::read_to_string(path).unwrap();
    let media = [
        ("endless", (0x0A, 62, 0, 35)),
        ("diecut", (0x0B, 29, 90, 0)),
        ("ptendless", (0x00, 12, 0, 14)),
    ];
    let mut ours = Vec::new();
    for m in all_models() {
        for ewarn in [false, true] {
            for (mname, md) in media {
                for red in [false, true] {
                    let got = case(m.identifier, ewarn, md, red)
                        .unwrap_or_else(|e| format!("error {}", name(&e)));
                    ours.push(format!(
                        "{} {} {mname} {}|{got}",
                        m.identifier, ewarn as u8, red as u8
                    ));
                }
            }
        }
    }
    let ours = ours.join("\n") + "\n";
    let diff: Vec<_> = expected
        .lines()
        .zip(ours.lines())
        .filter(|(a, b)| a != b)
        .map(|(a, _)| a.split('|').next().unwrap())
        .collect();
    assert!(
        diff.is_empty() && expected.lines().count() == ours.lines().count(),
        "differs: {diff:?}"
    );
}
