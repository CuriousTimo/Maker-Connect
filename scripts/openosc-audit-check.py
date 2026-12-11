#!/usr/bin/env python3
"""OpenOSC audit (docs/audits/openosc.md): the firmware's own SCPI engine, per board, on every query zoyi_gui sends.

Builds scripts/openosc-audit/harness.cpp with reference/OpenOSC (cf0c263; ZT703S, ZT706S) and
reference/OpenOSC-ZT702S (4c58645; ZT702S) src/scpi/* and the sources they link, unchanged but for the
`.scpi_measure` section attribute Mach-O refuses. Runs each scenario and compares with
scripts/openosc-audit/expected.json, the bytes our port is held to. --write regenerates it.

    scripts/openosc-audit-check.py [--write]
"""
import json
import pathlib
import re
import subprocess
import sys
import tempfile

root = pathlib.Path(__file__).resolve().parent.parent
here = root / "scripts/openosc-audit"
BOARDS = {"702": "OpenOSC-ZT702S", "703": "OpenOSC", "706": "OpenOSC"}
LINKED = ["data/decimal", "decode/settings", "measurement/dmm/function", "measurement/dmm/ranges",
          "measurement/dmm/thermocouple", "generator/waveform", "generator/module_wave", "generator/frame_codec",
          "ui/scope/screen_readouts", "acquisition/signal_band", "acquisition/measurements", "acquisition/frame",
          "acquisition/record_readouts", "platform/timer_plan", "dsp/sample_moments", "acquisition/analysis",
          "acquisition/record_moments", "acquisition/tone_estimate"]


def queries():
    # Every query zoyi_gui (cfb0c0d) names as a string literal: the ones our port will send.
    found = set()
    for f in (root / "reference/zoyi_gui").rglob("*.cpp"):
        found |= set(re.findall(r'"(\*[A-Z]{3}\?|[A-Z][A-Z0-9]{2,}(?::[A-Za-z0-9]+)+\?)[ "]', f.read_text(errors="replace")))
    return sorted(found)


def scenarios():
    out = {"identity": ["*IDN?", "SYST:CAP?", "SYST:MODE?", "SYST:MODE DMM", "SYST:MODE?", "*IDN?",
                        "SYST:MODE GEN", "SYST:MODE?", "SYST:MODE SCOP", "SYST:ERR?"]}
    for q in queries():
        out[q] = [q, "SYST:ERR?"]
    return out


def build(board, tmp):
    tree = root / "reference" / BOARDS[board]
    srcs = sorted((tree / "src/scpi").glob("*.cpp")) + [tree / "src" / f"{f}.cpp" for f in LINKED]
    for s in srcs:
        text = s.read_text().replace('__attribute__((section(".scpi_measure")))', "")
        (tmp / (str(s.relative_to(tree)).replace("/", "_"))).write_text(text)
    exe = tmp / f"h{board}"
    subprocess.run(["c++", "-std=gnu++17", "-O1", "-w", f"-I{tree / 'include'}", f"-DOPENOSC_BOARD={board}",
                    *[str(p) for p in tmp.glob("src_*.cpp")], str(here / "harness.cpp"), "-o", str(exe)], check=True)
    for p in tmp.glob("src_*.cpp"):
        p.unlink()
    return exe


def run():
    result = {}
    with tempfile.TemporaryDirectory() as t:
        tmp = pathlib.Path(t)
        for board in BOARDS:
            exe = build(board, tmp)
            for name, lines in scenarios().items():
                out = subprocess.run([str(exe)], input="".join(l + "\n" for l in lines), capture_output=True,
                                     text=True, check=True).stdout
                result.setdefault(name, {})[f"ZT{board}S"] = [json.loads(l) for l in out.splitlines()]
    return result


got = run()
path = here / "expected.json"
if "--write" in sys.argv:
    path.write_text(json.dumps(got, indent=1) + "\n")
    print(f"wrote {path.relative_to(root)}: {len(got)} scenarios x {len(BOARDS)} boards")
    sys.exit(0)
want = json.loads(path.read_text())
bad = [k for k in sorted(set(got) | set(want)) if got.get(k) != want.get(k)]
for k in bad:
    print(f"DIFF {k}\n  reference: {got.get(k)}\n  expected:  {want.get(k)}")
print(f"{len(got) - len(bad)}/{len(got)} scenarios identical")
sys.exit(1 if bad else 0)
