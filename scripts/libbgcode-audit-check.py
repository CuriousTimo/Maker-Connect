#!/usr/bin/env python3
"""The libbgcode audit (docs/audits/libbgcode.md): libbgcode's own `bgcode` command, built here
from reference/libbgcode @ d7353765 with the dependencies it pins (zlib 1.2.11, heatshrink 0.4.1,
Boost.Beast 1.82.0 base64), and the Rust port (crates/hub/src/bgcode), run on the same files;
what each writes (or its error) compared byte for byte.

The files: libbgcode's own test files, files libbgcode's command makes from its own text test
files in every compression and encoding it offers, and broken copies (checksum, size, block
type, cut short). Then every line range the port cites in libbgcode is checked to hold the name
cited with it. Writes the generated section of the audit; `--check` fails if it differs.

Needs: reference/libbgcode, reference/zlib-dl/zlib-1.2.11, reference/heatshrink-dl/heatshrink-0.4.1,
reference/boost-beast-1.82 (base64.hpp/ipp) and Boost's headers (/opt/homebrew/include) for
`beast/core/string.hpp` and `nowide`; clang, clang++.
"""
import hashlib, itertools, os, re, shutil, subprocess, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
REF = ROOT / "reference"
LIB = REF / "libbgcode"
COMMIT = "d7353765dfc4b74d2503e4c86f081b5429ecec8b"
WORK = ROOT / "target" / "libbgcode-audit"
AUDIT = ROOT / "docs" / "audits" / "libbgcode.md"
PORT = ROOT / "crates" / "hub" / "src" / "bgcode"
PINS = {
    REF / "heatshrink-dl" / "v0.4.1.zip": "2e2db2366bdf36cb450f0b3229467cbc6ea81a8c690723e4227b0b46f92584fe",
    REF / "zlib-dl" / "v1.2.11.zip": "f5cc4ab910db99b2bdbba39ebbdc225ffc2aa04b4057bc2817f1b94b6978cfc3",
}


def run(cmd, **kw):
    return subprocess.run(cmd, check=True, capture_output=True, text=True, **kw)


def build():
    head = (LIB / ".git" / "HEAD").read_text().strip() if (LIB / ".git" / "HEAD").exists() else ""
    if head and head != COMMIT and not head.startswith("ref:"):
        sys.exit(f"reference/libbgcode is at {head}, not {COMMIT}")
    for path, digest in PINS.items():
        if hashlib.sha256(path.read_bytes()).hexdigest() != digest:
            sys.exit(f"{path}: not the archive libbgcode pins (deps/*/*.cmake URL_HASH)")
    for name in ("base64.hpp", "base64.ipp"):
        if (REF / "boost-beast-1.82" / name).read_bytes() != Path(
            "/opt/homebrew/include/boost/beast/core/detail", name
        ).read_bytes():
            sys.exit(f"Boost.Beast {name} here differs from 1.82.0's")
    b = WORK / "build"
    if (b / "bgcode").exists():
        return b / "bgcode"
    shutil.rmtree(b, ignore_errors=True)
    for m in ("core", "binarize", "convert", "heatshrink"):
        (b / "inc" / m).mkdir(parents=True)
    for m in ("core", "binarize", "convert"):
        (b / "inc" / m / "export.h").write_text(f"#pragma once\n#define BGCODE_{m.upper()}_EXPORT\n")
    hs = REF / "heatshrink-dl" / "heatshrink-0.4.1"
    for h in hs.glob("*.h"):
        shutil.copy(h, b / "inc" / "heatshrink")
    z = REF / "zlib-dl" / "zlib-1.2.11"
    objs = []
    for f in ("adler32", "crc32", "inffast", "inflate", "inftrees", "zutil", "deflate", "trees"):
        # zlib 1.2.11's zutil.h defines fdopen away on macOS, which the SDK's stdio.h declares.
        run(["clang", "-c", "-O2", "-w", "-Dfdopen=fdopen", "-DHAVE_UNISTD_H", str(z / f"{f}.c"), "-o", str(b / f"{f}.o")])
        objs.append(str(b / f"{f}.o"))
    for f in ("heatshrink_decoder", "heatshrink_encoder"):
        # libbgcode links heatshrink_dynalloc (binarize/CMakeLists.txt:39).
        run(["clang", "-c", "-O2", "-DHEATSHRINK_DYNAMIC_ALLOC=1", f"-I{b / 'inc' / 'heatshrink'}", str(hs / f"{f}.c"), "-o", str(b / f"{f}.o")])
        objs.append(str(b / f"{f}.o"))
    s = LIB / "src" / "LibBGCode"
    srcs = [s / "core/core.cpp", s / "binarize/binarize.cpp", s / "binarize/meatpack.cpp", s / "convert/convert.cpp", s / "cmd/main.cpp"]
    run(["clang++", "-std=c++17", "-O2", "-w", '-DLibBGCode_VERSION="0"', "-DHEATSHRINK_DYNAMIC_ALLOC=1",
         "-DBOOST_BEAST_HEADER_ONLY", f"-I{b / 'inc'}", f"-I{s}", f"-I{z}",
         "-I/opt/homebrew/include", *map(str, srcs), *objs, "-o", str(b / "bgcode")])
    return b / "bgcode"


COMPRESSIONS = ["None", "Deflate", "Heatshrink_11_4", "Heatshrink_12_4"]
ENCODINGS = ["None", "MeatPack", "MeatPackComments"]


def examples(bgcode):
    """(name, what it shows, path) of every file both are run on."""
    ex = WORK / "examples"
    shutil.rmtree(ex, ignore_errors=True)
    ex.mkdir(parents=True)
    out = []
    for name in ("mini_cube_b", "mini_cube_ps2.8.1"):
        shutil.copy(LIB / "tests/data" / f"{name}.bgcode", ex / f"{name}.bgcode")
        out.append((name, "libbgcode's own test file", ex / f"{name}.bgcode"))
    # libbgcode's command makes them from its own text test files (`--checksum=`,
    # `--*_compression=`, `--gcode_encoding=`, cmd/main.cpp:26-35).
    for src, (gc, enc), (meta, cs) in itertools.product(
        ("mini_cube_a", "mini_cube_ps2.8.1"),
        itertools.product(range(4), range(3)),
        ((0, 1), (1, 1), (3, 0)),
    ):
        stem = f"{src}-g{gc}e{enc}m{meta}c{cs}"
        shutil.copy(LIB / "tests/data" / f"{src}.gcode", ex / f"{stem}.gcode")
        args = [f"--checksum={cs}", f"--gcode_compression={gc}", f"--gcode_encoding={enc}"]
        args += [f"--{k}_compression={meta}" for k in ("file_metadata", "print_metadata", "printer_metadata", "slicer_metadata")]
        run([str(bgcode), str(ex / f"{stem}.gcode"), *args])
        (ex / f"{stem}.gcode").unlink()
        what = (f"made by libbgcode from `{src}.gcode`: G-code {COMPRESSIONS[gc]}, {ENCODINGS[enc]}; "
                f"metadata {COMPRESSIONS[meta]}; {'CRC32' if cs else 'no checksum'}")
        out.append((stem, what, ex / f"{stem}.bgcode"))
    # Broken copies of libbgcode's test file.
    good = (LIB / "tests/data" / "mini_cube_b.bgcode").read_bytes()
    broken = {
        "broken_crc": ("the last checksum byte changed", good[:-1] + bytes([good[-1] ^ 1])),
        "broken_cut": ("cut one byte short", good[:-1]),
        "broken_cut_header": ("only the file header", good[:10]),
        "broken_version": ("version 2", good[:4] + (2).to_bytes(4, "little") + good[8:]),
        "broken_checksum_type": ("checksum type 2", good[:8] + (2).to_bytes(2, "little") + good[10:]),
        "broken_block_type": ("first block type 9", good[:10] + (9).to_bytes(2, "little") + good[12:]),
        "broken_compression": ("first block compression 7", good[:12] + (7).to_bytes(2, "little") + good[14:]),
        "broken_first_block": ("first block a thumbnail", good[:10] + (5).to_bytes(2, "little") + good[12:]),
    }
    for name, (what, data) in broken.items():
        (ex / f"{name}.bgcode").write_bytes(data)
        out.append((name, what, ex / f"{name}.bgcode"))
    return out


def reference(bgcode, path):
    """libbgcode's command: the file it writes (`<stem>.gcode`, cmd/main.cpp:182-187) or its error."""
    p = subprocess.run([str(bgcode), str(path)], capture_output=True, text=True)
    if p.returncode == 0:
        return path.with_suffix(".gcode").read_bytes(), None
    m = re.search(r"Error: (.*)", p.stdout)
    return None, m.group(1) if m else p.stdout.strip()


def ours(path):
    o, e = path.with_suffix(".ours"), path.with_suffix(".ours-error")
    if o.exists():
        return o.read_bytes(), None
    return None, e.read_text()


def run_port(ex):
    for p in ex.parent.glob("*.ours*"):
        p.unlink()
    env = dict(os.environ, MC_BGCODE_DIR=str(ex.parent), SQLX_OFFLINE="true")
    subprocess.run(["cargo", "test", "-p", "maker-connect-hub", "--lib", "bgcode::tests::audit_convert_dir",
                    "--", "--ignored", "--exact"], check=True, cwd=ROOT, env=env, capture_output=True)


CITE = re.compile(r"`([A-Za-z_:~0-9]+)`[^`\n]*?\(((?:[a-z_]+/)*[a-z_]+\.(?:cpp|hpp)):(\d+)-(\d+)")


def citations():
    """Every `name` ... (file.cpp:a-b) in the port: the name is in those lines of libbgcode."""
    files = {p.name: p for p in (LIB / "src" / "LibBGCode").rglob("*.[ch]pp")}
    rows = []
    for rs in sorted(PORT.glob("*.rs")):
        for m in CITE.finditer(rs.read_text()):
            name, f, a, b = m.group(1), Path(m.group(2)).name, int(m.group(3)), int(m.group(4))
            if f not in files:
                continue
            lines = files[f].read_text().splitlines()[a - 1 : b]
            short = name.split("::")[-1]
            rows.append((rs.name, name, f"{f}:{a}-{b}", any(short in l for l in lines)))
    return rows


def main():
    bgcode = build()
    ex = examples(bgcode)
    run_port(ex[0][2])
    table, same = [], 0
    for name, what, path in ex:
        r, re_ = reference(bgcode, path)
        o, oe = ours(path)
        ok = (r == o) and (re_ == oe)
        same += ok
        theirs = f"{len(r)} bytes, sha256 `{hashlib.sha256(r).hexdigest()[:12]}`" if r is not None else f"error `{re_}`"
        result = "**identical**" if ok else f"**differs**: ours {'error `%s`' % oe if o is None else '%d bytes' % len(o)}"
        table.append(f"| `{name}` | {what} | {theirs} | {result} |")
    cites = citations()
    good = sum(c[3] for c in cites)
    gen = [
        f"libbgcode `{COMMIT[:8]}`'s own `bgcode` command (built here from its source with zlib 1.2.11, heatshrink 0.4.1 "
        f"and Boost.Beast 1.82.0's base64, the versions it pins) and the port, on the same files: what each writes, "
        f"or its error, compared byte for byte. Run by `scripts/libbgcode-audit-check.py`.",
        "",
        f"**{same} of {len(ex)} files identical.**",
        "",
        "| File | What it shows | libbgcode | Result |",
        "|---|---|---|---|",
        *table,
        "",
        f"**{good} of {len(cites)} cited line ranges hold the name cited** (every `` `name` `` followed by "
        f"`(file.cpp:a-b)` in `crates/hub/src/bgcode/*.rs`, looked up in libbgcode's source):",
        "",
        "| Port file | Name | libbgcode lines | Result |",
        "|---|---|---|---|",
        *[f"| `{f}` | `{n}` | `{at}` | {'**identical**' if ok else '**not found**'} |" for f, n, at, ok in cites],
    ]
    text = AUDIT.read_text()
    new = re.sub(r"(<!-- generated: begin -->\n).*?(<!-- generated: end -->)",
                 lambda m: m.group(1) + "\n".join(gen) + "\n" + m.group(2), text, flags=re.S)
    if "--check" in sys.argv:
        if new != text:
            sys.exit("docs/audits/libbgcode.md is not what the checker makes: run it without --check")
    else:
        AUDIT.write_text(new)
    print(f"{same} of {len(ex)} files identical; {good} of {len(cites)} citations hold")
    sys.exit(0 if same == len(ex) and good == len(cites) else 1)


if __name__ == "__main__":
    main()
