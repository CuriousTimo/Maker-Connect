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

/// `conversion.convert()`: the PNG files and real brother_ql's answers of
/// `scripts/brother-ql-port-check.py` (`tests/brother_ql/convert.txt`: the length and MD5 of the
/// instructions, or the exception), the port on the same files.
///
/// CI runs `convert-ci.txt` (`scripts/brother-ql-ci-cases.py`: every model, label, option, size kind,
/// image mode and error answer at least once, smallest images first); all 8120 by hand on a change to the port:
/// `cargo test -p maker-connect-engine --features devices --release --lib convert_identical -- --ignored`.
#[test]
fn convert_identical_to_brother_ql() {
    convert_cases("convert-ci.txt");
}

#[test]
#[ignore = "all 8120 cases, minutes; run by hand on a change to the port"]
fn convert_identical_to_brother_ql_all() {
    convert_cases("convert.txt");
}

fn convert_cases(file: &str) {
    use super::conversion::{Options, Rotate, convert};
    use crate::ports::labelle::pillow::open::open;
    use md5::{Digest, Md5};
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/brother_ql");
    let expected = std::fs::read_to_string(format!("{dir}/{file}")).unwrap();
    let mut diff = Vec::new();
    let mut cache = std::collections::HashMap::new();
    for line in expected.lines() {
        let (case, want) = line.split_once('|').unwrap();
        let f: Vec<&str> = case.split(' ').collect();
        let (file, model, label, oname) = (f[0], f[1], f[2], f[3]);
        let image = cache
            .entry(file)
            .or_insert_with(|| {
                let bytes = std::fs::read(format!("{dir}/png/{file}")).unwrap();
                open(&bytes, file).unwrap()
            })
            .clone();
        let mut kw = Options::default();
        match oname {
            "default" => {}
            "dither" => kw.dither = true,
            "nocut" => kw.cut = false,
            "lq" => kw.hq = false,
            "t50" => kw.threshold = 50.0,
            "r90" => kw.rotate = Rotate::Degrees(90),
            "r180" => kw.rotate = Rotate::Degrees(180),
            "r270" => kw.rotate = Rotate::Degrees(270),
            "r0" => kw.rotate = Rotate::Degrees(0),
            "dpi600" => kw.dpi_600 = true,
            o => panic!("option {o}"),
        }
        let mut q = BrotherQLRaster::new(model).unwrap();
        q.exception_on_warning = true;
        let got = match convert(&mut q, &[image], label, &kw) {
            Ok(data) => {
                let h: String = Md5::digest(&data)
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect();
                format!("{} {h}", data.len())
            }
            Err(BrotherQLError::RasterError(m)) => format!("error BrotherQLRasterError: {m}"),
            Err(BrotherQLError::UnsupportedCmd(m)) => format!("error BrotherQLUnsupportedCmd: {m}"),
            Err(BrotherQLError::Other(m)) => match m.split_once(": ") {
                Some(("ValueError", rest)) => format!("error ValueError: {rest}"),
                _ => format!("error {m}"),
            },
            Err(e) => format!("error {e:?}"),
        };
        if got != want {
            diff.push(format!("{case}: want {want}, got {got}"));
        }
    }
    assert!(
        diff.is_empty(),
        "{} of {} differ, first: {:#?}",
        diff.len(),
        expected.lines().count(),
        &diff[..diff.len().min(8)]
    );
}

/// `reader.interpret_response()`: real brother_ql's dicts (as `repr(sorted(d.items()))`) or
/// `NameError` args, `tests/brother_ql/response.txt`, against the port.
#[test]
fn response_identical_to_brother_ql() {
    use super::reader::{Named, interpret_response};
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/brother_ql/response.txt");
    let expected = std::fs::read_to_string(path).unwrap();
    // Python's repr of a str (these hold no quotes but `'` in "doesn't").
    let s = |v: &str| {
        if v.contains('\'') {
            format!("\"{v}\"")
        } else {
            format!("'{v}'")
        }
    };
    let named = |n: &Named| match n {
        Named::Name(v) => s(v),
        Named::Unknown(b) => b.to_string(),
    };
    let mut diff = Vec::new();
    for line in expected.lines() {
        let (hex, want) = line.split_once('|').unwrap();
        let data: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let got = match interpret_response(&data) {
            Ok(r) => format!(
                "[('errors', [{}]), ('media_length', {}), ('media_type', {}), ('media_width', {}), ('phase_type', {}), ('status_type', {})]",
                r.errors.iter().map(|e| s(e)).collect::<Vec<_>>().join(", "),
                r.media_length,
                named(&r.media_type),
                r.media_width,
                named(&r.phase_type),
                named(&r.status_type),
            ),
            Err(e) => format!("NameError ({}, {})", s(e.0), s(&e.1)),
        };
        if got != want {
            diff.push(format!("{hex}:\n want {want}\n got  {got}"));
        }
    }
    assert!(
        diff.is_empty(),
        "{} of {} differ, first: {:#?}",
        diff.len(),
        expected.lines().count(),
        &diff[..diff.len().min(4)]
    );
}
