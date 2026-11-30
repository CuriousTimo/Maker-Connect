//! Binary G-code (`.bgcode`): a port of Prusa's **libbgcode** (github.com/prusa3d/libbgcode,
//! AGPL-3.0, commit `d7353765dfc4b74d2503e4c86f081b5429ecec8b`, in `reference/libbgcode`), the
//! read side, file by file and function by function:
//!
//! | libbgcode (`src/LibBGCode/`) | here |
//! |---|---|
//! | `core/core.hpp`, `core/core_impl.hpp`, `core/core.cpp` | `core.rs` |
//! | `binarize/binarize.hpp`, `binarize/binarize.cpp` (read side) | `binarize.rs` |
//! | `binarize/meatpack.cpp` (`unbinarize`) | `meatpack.rs` |
//! | `convert/convert.cpp` (`from_binary_to_ascii`) | `convert.rs` |
//! | its dependency heatshrink 0.4.1 (`heatshrink_decoder.c`, ISC) | `heatshrink.rs` |
//!
//! Deflate is zlib's in libbgcode (`deps/ZLIB`, 1.2.11) and `flate2`'s here (owner,
//! 2026-11-30). Proof: `docs/audits/libbgcode.md`, `scripts/libbgcode-audit-check.py`.

pub mod binarize;
pub mod convert;
pub mod core;
pub mod heatshrink;
pub mod meatpack;

pub use self::core::EResult;

/// A `.bgcode` as ASCII G-code, as libbgcode's `bgcode` command writes it
/// (`cmd/main.cpp:198`: `from_binary_to_ascii(*src_file, *dst_file, true)`, checksums verified).
pub fn to_gcode(bgcode: &[u8]) -> Result<Vec<u8>, EResult> {
    let mut out = Vec::new();
    match convert::from_binary_to_ascii(bgcode, &mut out, true) {
        EResult::Success => Ok(out),
        error => Err(error),
    }
}

#[cfg(test)]
mod tests {
    /// libbgcode's own convert tests (`tests/convert/convert_tests.cpp:108-120, 149-161`), on
    /// its files (`tests/data`, copied to `crates/hub/tests/data/libbgcode`): byte for byte
    /// here, where the reference compares line by line without `\r`.
    #[test]
    fn libbgcode_test_files_convert_byte_for_byte() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/libbgcode/");
        for (bgcode, reference) in [
            ("mini_cube_b.bgcode", "mini_cube_b_ref.gcode"),
            ("mini_cube_ps2.8.1.bgcode", "mini_cube_ps2.8.1_ref.gcode"),
        ] {
            let src = std::fs::read(format!("{dir}{bgcode}")).unwrap();
            let ours = super::to_gcode(&src).unwrap();
            let theirs = std::fs::read(format!("{dir}{reference}")).unwrap();
            assert!(ours == theirs, "{bgcode}: differs from {reference}");
        }
    }

    /// For `scripts/libbgcode-audit-check.py`: converts every `.bgcode` in `MC_BGCODE_DIR` to
    /// `<name>.ours` (or `<name>.ours-error` with libbgcode's message).
    #[test]
    #[ignore = "run by scripts/libbgcode-audit-check.py"]
    fn audit_convert_dir() {
        let dir = std::env::var("MC_BGCODE_DIR").unwrap();
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "bgcode") {
                match super::to_gcode(&std::fs::read(&path).unwrap()) {
                    Ok(text) => std::fs::write(path.with_extension("ours"), text).unwrap(),
                    Err(e) => {
                        std::fs::write(path.with_extension("ours-error"), e.to_string()).unwrap()
                    }
                }
            }
        }
    }

    /// A broken checksum, a broken magic and a cut-off file fail as the reference fails them.
    #[test]
    fn broken_files_fail_as_libbgcode() {
        use super::EResult::*;
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/libbgcode/");
        let good = std::fs::read(format!("{dir}mini_cube_b.bgcode")).unwrap();
        let mut bad = good.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert_eq!(super::to_gcode(&bad), Err(InvalidChecksum));
        assert_eq!(super::to_gcode(b"GCDF"), Err(InvalidMagicNumber));
        assert_eq!(super::to_gcode(&good[..good.len() - 1]), Err(ReadError));
    }
}
