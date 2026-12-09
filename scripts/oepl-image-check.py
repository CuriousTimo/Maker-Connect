#!/usr/bin/env python3
"""OpenEPaperLink tag image audit (docs/audits/oepl-tags.md): crates/oepl's makeimage, colorquant,
getHwType and drawNew against OpenEPaperLink fb76dc8.

Compiles OpenEPaperLink's own ESP32_AP-Flasher/src/makeimage.cpp (with include/colorquant.h) and
lib/miniz-oepl/miniz-oepl.cpp unchanged, and the lines of tag_db.cpp (getHwType) and
contentmanager.cpp (drawNew) named below cut out of them unchanged, with ArduinoJson 7.4.3 (the
version platformio.ini pins), host stand-ins (scripts/oepl/imgstub) and scripts/oepl/image.cpp.
Runs it and crates/oepl/examples/image_check.rs on the same tag types, tag settings and images
(real PNGs from this repository and drawn ones, some with repeats more than 4096 bytes back) and
compares every output line: the file a tag downloads (zlib or raw), data type, argument, log lines.

    scripts/oepl-image-check.py          ArduinoJson: reference/arduinojson-dl/ArduinoJson-v7.4.3.h
"""
import hashlib
import os
import pathlib
import random
import struct
import subprocess
import sys
import tempfile
import zlib

root = pathlib.Path(__file__).resolve().parent.parent
ref = root / "reference/OpenEPaperLink"
if not ref.exists():  # a worktree: reference/ is in the main checkout
    ref = pathlib.Path(subprocess.run(["git", "rev-parse", "--path-format=absolute", "--git-common-dir"],
                                      cwd=root, capture_output=True, text=True, check=True).stdout.strip()).parent / "reference/OpenEPaperLink"
head = (ref / ".git/HEAD").read_text().strip()
if not head.startswith("fb76dc8"):
    sys.exit(f"reference/OpenEPaperLink is at {head}, the audit is for fb76dc8")
# ArduinoJson 7.4.3: https://github.com/bblanchon/ArduinoJson/releases/download/v7.4.3/ArduinoJson-v7.4.3.h
AJ = ref.parent / "arduinojson-dl/ArduinoJson-v7.4.3.h"
AJ_SHA = "ab5fbb8268b846b5f4bc5a5fee11bb2c96f7b8b846f5bef6540afb6a9cc76a5b"
if hashlib.sha256(AJ.read_bytes()).hexdigest() != AJ_SHA:
    sys.exit(f"{AJ}: not ArduinoJson 7.4.3's release header")
AP = ref / "ESP32_AP-Flasher"
assert "bblanchon/ArduinoJson@7.4.3" in (AP / "platformio.ini").read_text()

# The lines run from tag_db.cpp and contentmanager.cpp (1-based, inclusive), each checked by its
# first line so a moved reference fails here instead of running other code.
CUTS = {
    "gethwtype": ("src/tag_db.cpp", [(473, 541)], "HwType getHwType(const uint16_t id) {"),
    "drawnew_head": ("src/contentmanager.cpp", [(216, 221), (257, 261), (265, 311), (376, 376)],
                     "    const HwType hwdata = getHwType(taginfo->hwType);"),
    "drawnew_tail": ("src/contentmanager.cpp", [(389, 420)],
                     "                if (imageParams.hasRed && imageParams.lut == EPD_LUT_NO_REPEATS && imageParams.shortlut == SHORTLUT_ONLY_BLACK) {"),
}


def png_rgb(path, maxrows=256):
    """The first maxrows RGB rows of a non-interlaced 8-bit PNG (colour types 0, 2, 3, 4, 6), stdlib only."""
    b = path.read_bytes()
    pos, idat, plte = 8, b"", None
    while pos < len(b):
        n, t = struct.unpack(">I4s", b[pos:pos + 8])
        d = b[pos + 8:pos + 8 + n]
        if t == b"IHDR":
            w, h, depth, ct, _, _, il = struct.unpack(">IIBBBBB", d)
        elif t == b"PLTE":
            plte = d
        elif t == b"IDAT":
            idat += d
        pos += 12 + n
    assert depth == 8 and il == 0, path
    ch = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}[ct]
    raw, stride, prev, out = zlib.decompress(idat), w * ch, bytearray(w * ch), []
    i = 0
    for _ in range(min(h, maxrows)):
        f, line = raw[i], bytearray(raw[i + 1:i + 1 + stride])
        i += 1 + stride
        for x in range(stride):
            a = line[x - ch] if x >= ch else 0
            up, c = prev[x], prev[x - ch] if x >= ch else 0
            if f == 1: line[x] = (line[x] + a) & 255
            elif f == 2: line[x] = (line[x] + up) & 255
            elif f == 3: line[x] = (line[x] + (a + up) // 2) & 255
            elif f == 4:
                p = a + up - c
                pa, pb, pc = abs(p - a), abs(p - up), abs(p - c)
                line[x] = (line[x] + (a if pa <= pb and pa <= pc else up if pb <= pc else c)) & 255
        prev = line
        row = []
        for x in range(w):
            px = line[x * ch:(x + 1) * ch]
            if ct == 0 or ct == 4: row.append((px[0],) * 3)
            elif ct == 3: row.append(tuple(plte[px[0] * 3:px[0] * 3 + 3]))
            else: row.append(tuple(px[:3]))
        out.append(row)
    return w, len(out), out


def rgb565(r, g, b):
    return ((r >> 3) << 11) | ((g >> 2) << 5) | (b >> 3)


def fit(w, h, rows, tw, th):
    """The image cropped or padded white to tw x th, from the top left (as a JPEG drawn at 0,0
    into a white sprite of the tag's size, makeimage.cpp:60-61)."""
    return [rgb565(*rows[y][x]) if y < h and x < w else 0xFFFF for y in range(th) for x in range(tw)]


SIZES = {0x57: (200, 200), 0x58: (256, 128), 0x69: (250, 136)}
# 57: 170 * 25 = 4250 bytes; 69: 242 * 17 = 4114 bytes; 58's plane is 4096 bytes in all, so 58
# has none (its repeat at 200 columns is 3200 bytes back)
FAR = {(200, 200): 170, (256, 128): 200, (250, 136): 242}
rng = random.Random(316)


def drawn(kind, tw, th):
    if kind == "white":
        return [0xFFFF] * (tw * th)
    if kind == "bw_text":  # black blocks and lines, as a status screen
        return [0x0000 if (y // 9) % 3 == 0 and (x // 5) % 4 != 3 and 10 < x < tw - 10 else 0xFFFF
                for y in range(th) for x in range(tw)]
    if kind == "red_bands":
        return [0xF800 if (x + y) % 37 < 9 else 0x0000 if (x * y) % 53 < 7 else 0xFFFF for y in range(th) for x in range(tw)]
    if kind == "noise":
        return [rng.choice((0xFFFF, 0x0000, 0xF800, 0x8410, 0xFC00)) for _ in range(tw * th)]
    if kind == "gradient":  # greys and colours: every dither path
        return [rgb565((x * 255) // tw, (y * 255) // th, ((x + y) * 255) // (tw + th)) for y in range(th) for x in range(tw)]
    if kind == "far_repeat":  # random columns repeated FAR[hw] columns later: the buffer (turned 90
        # degrees, rotatebuffer 1) repeats FAR * ceil(height / 8) > 4096 bytes later
        p = FAR[(tw, th)]
        band = [rng.choice((0xFFFF, 0x0000, 0xF800)) for _ in range(th * p)]
        return [band[y * p + x % p] for y in range(th) for x in range(tw)]
    raise ValueError(kind)


pngs = ["crates/engine/tests/labelle/pngs/tall_rgb.png", "crates/engine/tests/labelle/pngs/hub_label.png",
        "crates/engine/tests/labelle/pngs/palette_short.png", "crates/engine/tests/labelle/pngs/tall_grey.png",
        "docs/screenshots/now.png", "docs/screenshots/machines.png"]
decoded = {p: png_rgb(root / p) for p in pngs}
cases = {}
for hw, (tw, th) in SIZES.items():
    imgs = {k: drawn(k, tw, th) for k in ["white", "bw_text", "red_bands", "noise", "gradient", "far_repeat"]}
    for p in pngs:
        w, h, rows = decoded[p]
        imgs[pathlib.Path(p).stem] = fit(w, h, rows, tw, th)
    for name, px in imgs.items():
        for dither in ["{}", '{"dither":"0"}', '{"dither":"1"}', '{"dither":"2"}']:
            # zlib: tag firmware >= 0x27 (tagtypes "zlib_compression": "27"); raw below it
            for swver in [0x27, 0x26]:
                tag = f"{hw:x}-{name}-d{dither[-3] if dither != '{}' else 'x'}-v{swver:x}"
                cases[tag] = f"{hw} {swver} 0 0 0 0 1765260000 {tw} {th} {dither}\n" + " ".join(f"{v:04x}" for v in px) + "\n"
    # the tag's own settings: invert, rotate, lut, a full update today (shortlut 2 on 57 keeps the
    # short LUT), an unknown type
    # A tag turned 90 or 270 degrees (rotate 1, 3) needs a sprite of th x tw: spr2color reads the
    # sprite turned (makeimage.cpp:96-108; a tw x th one is read past its end). Not covered: type
    # 69 with rotate 1 or 3, where quantizeImage's rows ((bufw + 7) / 8 bytes, colorquant.h:117)
    # write past spr2buffer's buffer ((bufw + 7) / 8 * bufh of the sprite, makeimage.cpp:313):
    # 32 * 136 = 4352 bytes into 17 * 250 = 4250, undefined behaviour in the reference.
    w, h, rows = decoded[pngs[0]]
    for inv, rot, lut, last in [(1, 0, 0, 0), (0, 1, 0, 0), (0, 2, 0, 0), (0, 3, 0, 0), (0, 0, 1, 0), (0, 0, 2, 1765250000),
                                (0, 0, 3, 1765250000), (0, 0, 0, 1765250000), (1, 3, 0, 1765250000)]:
        if hw == 0x69 and rot % 2:
            continue
        sw, sh = (th, tw) if rot % 2 else (tw, th)
        px = fit(w, h, rows, sw, sh)
        cases[f"{hw:x}-tall_rgb-i{inv}r{rot}l{lut}f{last}"] = (f"{hw} 39 {inv} {rot} {lut} {last} 1765260000 {sw} {sh} {{}}\n"
                                                              + " ".join(f"{v:04x}" for v in px) + "\n")
cases["unknown-type-10"] = "16 39 0 0 0 0 1765260000 2 2 {}\nffff ffff ffff ffff\n"

with tempfile.TemporaryDirectory() as t:
    t = pathlib.Path(t)
    for name, (f, ranges, first) in CUTS.items():
        lines = (AP / f).read_text().splitlines()
        assert lines[ranges[0][0] - 1] == first, f"{f}:{ranges[0][0]} is not `{first}`"
        (t / f"{name}.inc").write_text("".join("\n".join(lines[a - 1:b]) + "\n" for a, b in ranges))
    exe = t / "ref"
    cc = ["c++", "-std=c++17", "-O1", "-w", "-DBOARD_HAS_PSRAM", f'-DARDUINOJSON_SINGLE_HEADER="{AJ}"',
          "-I", str(root / "scripts/oepl/imgstub"), "-I", str(AP / "include"), "-I", str(AP / "lib/miniz-oepl"),
          f'-DGETHWTYPE_INC="{t / "gethwtype.inc"}"', f'-DDRAWNEW_HEAD_INC="{t / "drawnew_head.inc"}"',
          f'-DDRAWNEW_TAIL_INC="{t / "drawnew_tail.inc"}"']
    subprocess.run(cc + [str(root / "scripts/oepl/image.cpp"), str(AP / "src/makeimage.cpp"),
                         str(AP / "lib/miniz-oepl/miniz-oepl.cpp"), "-o", str(exe)], check=True)
    env = dict(os.environ, OEPL_TAGTYPES=str(ref / "resources/tagtypes"))
    theirs = {n: subprocess.run([str(exe)], input=i, capture_output=True, text=True, check=True, env=env).stdout
              for n, i in cases.items()}
subprocess.run(["cargo", "build", "-q", "-p", "mc-oepl", "--example", "image_check"], cwd=root, check=True)
target = pathlib.Path(os.environ.get("CARGO_TARGET_DIR", root / "target"))
if not target.is_absolute():
    target = root / target
def ours_run(i):
    r = subprocess.run([str(target / "debug/examples/image_check")], input=i, capture_output=True, text=True)
    return r.stdout + (f"exit {r.returncode}: {r.stderr.strip()[-300:]}\n" if r.returncode else "")


ours = {n: ours_run(i) for n, i in cases.items()}

# the tag type files in the crate are the reference's, unchanged
for hw in SIZES:
    f = f"{hw:02X}.json"
    assert (root / "crates/oepl/tagtypes" / f).read_bytes() == (ref / "resources/tagtypes" / f).read_bytes(), f

if os.environ.get("OEPL_DUMP"):  # OEPL_DUMP=dir: both outputs of every case into dir
    d = pathlib.Path(os.environ["OEPL_DUMP"])
    for n in cases:
        (d / f"{n}.theirs").write_text(theirs[n])
        (d / f"{n}.ours").write_text(ours[n])
bad, far, zl = [], 0, 0
for name in cases:
    a, b = ours[name].splitlines(), theirs[name].splitlines()
    file = next((l for l in b if l.startswith("file ")), "file ")[5:]
    if "datatype 30" in theirs[name]:
        zl += 1
        if "far_repeat" in name and not name.startswith("58"):
            far += 1
    if a == b:
        print(f"  {name}: identical ({len(b)} lines, file {len(file) // 2} bytes)")
    else:
        bad.append(name)
        for i, (x, y) in enumerate(zip(a + [""] * len(b), b + [""] * len(a))):
            if x != y:
                print(f"  {name}: DIFFERS at line {i + 1}:\n    ours   {x[:200]}\n    theirs {y[:200]}")
                break
print(f"{len(cases) - len(bad)}/{len(cases)} cases identical ({zl} zlib, {far} of them with repeats > 4096 bytes back)")
sys.exit(1 if bad else 0)
