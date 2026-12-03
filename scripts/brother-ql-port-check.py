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
r = subprocess.run(["cargo", "test", "-q", "-p", "maker-connect-engine", "--lib", "brother_ql"], cwd=ROOT)
sys.exit(r.returncode)
