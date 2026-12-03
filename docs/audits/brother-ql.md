# Brother QL-580N and QL-1060N (#307)

Reference: brother_ql (pklaus/brother_ql, GPL-3.0-or-later) at `0dee94b5fc3721159bae556b8bd2d975f92b7b8b`,
run in `reference/.venv-brother-ql` (Python 3.14, pillow 12.3.0, packbits 0.6; `scripts/venvs/brother-ql.txt`).
Ours: `crates/engine/src/ports/brother_ql/` (`models.rs`, `raster.rs`).
Checker: `scripts/brother-ql-port-check.py`; test `ports::brother_ql::tests::identical_to_brother_ql`.

## Raster instructions

Real `BrotherQLRaster` and the port get the calls of `conversion.convert()` (`conversion.py:71-198`,
its `except BrotherQLUnsupportedCmd: pass` kept) for every model of `ALL_MODELS` (19), with
`exception_on_warning` off and on, three media (endless 0x0A, die-cut 0x0B, P-touch endless 0x00),
one image and two (red), one 3-row "L" picture at the model's pixel width: 228 cases, every byte compared.

**Result: identical, 228 of 228.**

## Not covered

- Compression: `packbits.encode` (`raster.py:245`) is not ported; the port returns an error.
- The error routes: `BrotherQLRasterError` (wrong width, two images of different size), the
  `AttributeError` of `add_media_and_quality` before `mtype` is set, and `bytes([translen])` past 255.
  None of the 228 cases reaches one.
- `add_print(last_page=False)`, `dpi_600`, `cut_every` other than 1, pictures that are not "L".
- `conversion.py` (picture to raster image), `labels.py`, `reader.py`, the backends (USB, network): not ported yet.
- Pillow's `transpose(FLIP_LEFT_RIGHT)`, `convert("1")` and `tobytes()` only through 3-row "L" pictures at the model's width.
- `if second_image:` (`raster.py:227`, an image's truthiness) is read as "an image was given": not checked.
- `add_media_and_quality`'s `is not None` bits (`raster.py:150-152`) are always set in the port: the setters never store None, and unset attributes are the `AttributeError` above.
- Not tried on a printer.
