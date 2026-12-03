#!/usr/bin/env python3
"""Brother QL port (#307): our Rust `raster.rs`/`models.rs` against brother_ql, mechanically.

The one reference is brother_ql (pklaus/brother_ql, GPL-3.0-or-later) at BROTHER_QL_COMMIT, in
reference/brother_ql, installed with its runtime in reference/.venv-brother-ql (Python 3.14,
pillow 12.3.0, pyusb 1.3.1, packbits 0.6, attrs, future, click). The script re-runs itself there.

1. Real `BrotherQLRaster` gets the calls of `conversion.convert()` (`conversion.py:71-198`, its
   try/except blocks kept) for every model of `ALL_MODELS`, with exception_on_warning off and on,
   endless and die-cut media, one image and two (red); compression off (packbits is not ported).
   Each case's bytes (or its exception) go to crates/engine/tests/brother_ql/expected.txt.
2. `cargo test -p maker-connect-engine brother_ql` runs the same cases on the port and compares.
Exit 0 only when every case is identical.
"""

import os
import subprocess
import sys
from pathlib import Path

BROTHER_QL_COMMIT = "0dee94b5fc3721159bae556b8bd2d975f92b7b8b"
ROOT = Path(__file__).resolve().parent.parent
VENV_PY = ROOT / "reference" / ".venv-brother-ql" / "bin" / "python"
OUT = ROOT / "crates" / "engine" / "tests" / "brother_ql" / "expected.txt"

if Path(sys.prefix).resolve() != VENV_PY.parent.parent.resolve():
    os.execv(str(VENV_PY), [str(VENV_PY), "-I", __file__, *sys.argv[1:]])

head = subprocess.run(["git", "-C", str(ROOT / "reference" / "brother_ql"), "rev-parse", "HEAD"],
                      capture_output=True, text=True, check=True).stdout.strip()
assert head == BROTHER_QL_COMMIT, f"reference/brother_ql is at {head}"

from PIL import Image  # noqa: E402
from brother_ql.raster import BrotherQLRaster  # noqa: E402
from brother_ql.models import ALL_MODELS  # noqa: E402
from brother_ql.exceptions import BrotherQLUnsupportedCmd  # noqa: E402

# (name, mtype, mwidth, mlength, feed_margin): conversion.py:162-173's three media branches.
MEDIA = [("endless", 0x0A, 62, 0, 35), ("diecut", 0x0B, 29, 90, 0), ("ptendless", 0x00, 12, 0, 14)]
HEIGHT = 3


def image(width, k):
    """The same "L" picture the Rust test makes: pixel (x, y) = (x*7 + y*13 + k) % 256."""
    im = Image.new("L", (width, HEIGHT))
    im.putdata([(x * 7 + y * 13 + k) % 256 for y in range(HEIGHT) for x in range(width)])
    return im


def case(model, ewarn, media, red):
    _, mtype, mwidth, mlength, margin = media
    qlr = BrotherQLRaster(model)
    qlr.exception_on_warning = ewarn
    try:
        try:
            qlr.add_switch_mode()
        except BrotherQLUnsupportedCmd:
            pass
        qlr.add_invalidate()
        qlr.add_initialize()
        try:
            qlr.add_switch_mode()
        except BrotherQLUnsupportedCmd:
            pass
        qlr.add_status_information()
        qlr.mtype, qlr.mwidth, qlr.mlength = mtype, mwidth, mlength
        qlr.pquality = 1
        qlr.add_media_and_quality(HEIGHT)
        try:
            qlr.add_autocut(True)
            qlr.add_cut_every(1)
        except BrotherQLUnsupportedCmd:
            pass
        try:
            qlr.dpi_600 = False
            qlr.cut_at_end = True
            qlr.two_color_printing = red
            qlr.add_expanded_mode()
        except BrotherQLUnsupportedCmd:
            pass
        qlr.add_margins(margin)
        w = qlr.get_pixel_width()
        if red:
            qlr.add_raster_data(image(w, 0), image(w, 101))
        else:
            qlr.add_raster_data(image(w, 0))
        qlr.add_print()
        return qlr.data.hex()
    except Exception as e:  # noqa: BLE001
        return f"error {type(e).__name__}: {e}"


# --- conversion.convert(): real brother_ql on PNG files, the port on the same files ---
import hashlib  # noqa: E402
import random  # noqa: E402
from brother_ql.conversion import convert  # noqa: E402
from brother_ql.labels import ALL_LABELS, FormFactor  # noqa: E402

PNG_DIR = OUT.parent / "png"
PNG_DIR.mkdir(parents=True, exist_ok=True)


def png(name, mode, size, seed):
    """Flat areas with a noisy band (rows 8-23, so the files stay small), saved as PNG by Pillow."""
    rnd = random.Random(seed)
    w, h = size
    bands = {"1": 1, "L": 1, "P": 1, "LA": 2, "RGB": 3, "RGBA": 4}[mode]
    px = []
    for y in range(h):
        for x in range(w):
            flat = (x // 9 + y // 7) % 3
            vals = tuple((rnd.randrange(256) if 8 <= y < 24 or flat == 0 and y % 50 == 0 else (0, 255)[flat - 1]) for _ in range(bands))
            px.append(vals[0] if bands == 1 else vals)
    base = "L" if mode in ("1", "P") else mode
    im = Image.new(base, size)
    im.putdata(px)
    if mode == "1":
        im = im.convert("1")
    elif mode == "P":
        im = im.convert("P")
    path = PNG_DIR / f"{name}.png"
    im.save(path)
    return path


MODES = ["L", "RGB", "RGBA", "LA", "P", "1"]
CONV_MODELS = ["QL-580N", "QL-1060N", "QL-500", "PT-P750W"]
# Every mode on these labels; on the others one mode a size, in turn.
ALL_MODES_ON = ("62", "102", "29x90", "102x51", "d24", "pt24")
OPTIONS = [
    ("default", {}),
    ("dither", {"dither": True}),
    ("nocut", {"cut": False}),
    ("lq", {"hq": False}),
    ("t50", {"threshold": 50.0}),
    ("r90", {"rotate": "90"}),
    ("r180", {"rotate": "180"}),
    ("r270", {"rotate": "270"}),
    ("r0", {"rotate": "0"}),
    ("dpi600", {"dpi_600": True}),
]
conv_lines = []
seed = 0
for label in ALL_LABELS:
    w, h = label.dots_printable
    if label.form_factor in (FormFactor.ENDLESS, FormFactor.PTOUCH_ENDLESS):
        sizes = [("wide", (w, 40)), ("small", (97, 31)), ("big", (w + 53, 23))]
    else:
        sizes = [("exact", (w, h)), ("turned", (h, w)), ("wrong", (w + 1, h)), ("x2", (2 * w, 2 * h))]
    for sname, size in sizes:
        modes = MODES if label.identifier in ALL_MODES_ON else [MODES[seed % len(MODES)]]
        for mode in modes:
            seed += 1
            name = f"{label.identifier}-{sname}-{mode}"
            path = png(name, mode, size, seed)
            for model in CONV_MODELS:
                for oname, kw in OPTIONS:
                    qlr = BrotherQLRaster(model)
                    qlr.exception_on_warning = True
                    try:
                        data = convert(qlr, [str(path)], label.identifier, **kw)
                        got = f"{len(data)} {hashlib.md5(data).hexdigest()}"
                    except Exception as e:  # noqa: BLE001
                        got = f"error {type(e).__name__}: {e}"
                    conv_lines.append(f"{name}.png {model} {label.identifier} {oname}|{got}")
(OUT.parent / "convert.txt").write_text("\n".join(conv_lines) + "\n")
print(f"{len(conv_lines)} convert cases")

# --- reader.interpret_response(): every byte value at each position it reads, and the errors ---
from brother_ql.reader import interpret_response  # noqa: E402

base = bytearray(b"\x80\x20\x42" + bytes(29))
replies = [bytes(base), bytes(base[:31]), b"", b"\x80\x20\x43" + bytes(29), bytes(base) + b"\x01\x02"]
for pos in (8, 9, 10, 11, 17, 18, 19):
    for v in range(256):
        r = bytearray(base)
        r[pos] = v
        replies.append(bytes(r))
rnd = random.Random(7)
for _ in range(500):
    replies.append(b"\x80\x20\x42" + bytes(rnd.randrange(256) for _ in range(29 + rnd.randrange(4))))
resp_lines = []
for r in replies:
    try:
        d = interpret_response(r)
        got = repr(sorted(d.items()))
    except NameError as e:
        got = f"NameError {e.args!r}"
    resp_lines.append(f"{r.hex()}|{got}")
(OUT.parent / "response.txt").write_text("\n".join(resp_lines) + "\n")
print(f"{len(resp_lines)} response cases")

lines = []
for m in ALL_MODELS:
    for ewarn in (False, True):
        for media in MEDIA:
            for red in (False, True):
                name = f"{m.identifier} {int(ewarn)} {media[0]} {int(red)}"
                lines.append(f"{name}|{case(m.identifier, ewarn, media, red)}")
OUT.parent.mkdir(parents=True, exist_ok=True)
OUT.write_text("\n".join(lines) + "\n")
print(f"{len(lines)} cases -> {OUT.relative_to(ROOT)}")
r = subprocess.run(["cargo", "test", "-q", "--release", "-p", "maker-connect-engine", "--lib", "brother_ql"], cwd=ROOT)
sys.exit(r.returncode)
