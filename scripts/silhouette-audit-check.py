#!/usr/bin/env python3
"""Checks mc-silhouette (crates/silhouette) against inkscape-silhouette d3c97e4, mechanically.

Per example: the same job through their own Graphtec.SilhouetteCameo (dry_run, cmdfile,
inc_queries, called as sendto_silhouette.py effect() calls it; scripts/silhouette/isil_job.py)
and through `mc-silhouette --dry-run --inc-queries --cmdfile`; the bytes must be identical.
Dry run without a device: both answer queries with their mock_responses (Graphtec.py:719-722).

Needs reference/inkscape-silhouette/.venv (docs/rules/drivers.md, Silhouette section) and
cargo. Run: python3 -I scripts/silhouette-audit-check.py
"""
import json
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
REF = ROOT / "reference"
if not REF.exists() and ROOT.parent.name == "worktrees":
    REF = ROOT.parent.parent.parent / "reference"
TREE = REF / "inkscape-silhouette"
PY = TREE / ".venv" / "bin" / "python"

# sendto_silhouette.py's defaults (:228-377) after effect()'s normalisation (:1115-1181).
SETUP = dict(media=132, pen=None, toolholder=None, cuttingmat="cameo_12x12", sharpencorners=False,
             sharpencorners_start=0.1, sharpencorners_end=0.1, autoblade=False, depth=None,
             sw_clipping=True, bladediameter=0.9, pressure=10, speed=10, skip_init=False)
TESTCUT = [[(6.0, 4.577), (6.5, 3.711), (9.721, 9.289), (3.279, 9.289), (6.5, 3.711), (7.0, 4.577)],
           [(2.5, 1.5), (1.5, 1.5), (1.5, 11.5), (11.5, 11.5), (11.5, 1.5), (1.5, 1.5), (1.5, 2.5)]]
PLOT = dict(pathlist=TESTCUT, mediawidth=210.0, mediaheight=297.0, x_off=0.0, y_off=0.0,
            bboxonly=False, endposition="below", end_offset=0.0, autocrop=False,
            skip_init=False, skip_reset=False)
# Paths outside the media (clipping), a one-point path (skipped), half-way rounding.
EDGE = [[(-5.0, 10.0), (50.0, 10.0), (50.0, 400.0)], [(3.0, 3.0)],
        [(0.025, 0.075), (0.125, 0.175), (300.0, 0.0)]]

MODELS = ["Silhouette_Portrait4", "Silhouette_Portrait3", "Silhouette_Portrait2", "Silhouette_Portrait",
          "Silhouette_Cameo", "Silhouette_Cameo3", "Silhouette_Cameo4", "Silhouette_Cameo5_Alpha",
          "Craft_Robo_CC300-20", ""]


def examples():
    for m in MODELS:
        yield m, "defaults", {}, {}
        yield m, "pen", dict(media=113, pressure=None, speed=None), {}
        yield m, "autoblade depth", dict(autoblade=True, depth=3, pen=False), {}
        yield m, "toolholder 2, sharpen", dict(toolholder=2, sharpencorners=True,
                                               sharpencorners_start=0.35, sharpencorners_end=0.25), {}
        yield m, "high pressure, media 300", dict(media=300, pressure=45, speed=40), {}
        yield m, "no mat", dict(cuttingmat="no_mat"), {}
        yield m, "portrait mat", dict(cuttingmat="portrait_8_5x12"), {}
        yield m, "clipping", {}, dict(pathlist=EDGE)
        yield m, "no sw clipping", dict(sw_clipping=False), dict(pathlist=EDGE)
        yield m, "bbox only, end start", {}, dict(bboxonly=True, endposition="start")
        yield m, "autocrop, offsets", {}, dict(autocrop=True, x_off=12.5, y_off=7.25, end_offset=5.0)
        yield m, "skip init and reset", dict(skip_init=True), dict(skip_init=True, skip_reset=True)
        yield m, "empty page", {}, dict(pathlist=[])
        big = [[(i * 0.37 % 180, (i * 1.13) % 250) for i in range(j, j + 40)] for j in range(0, 2000, 40)]
        yield m, "long job (several 1024-byte chunks)", {}, dict(pathlist=big)


def main():
    subprocess.run(["cargo", "build", "-q", "-p", "mc-silhouette"], cwd=ROOT, check=True)
    ours_bin = ROOT / "target" / "debug" / "mc-silhouette"
    if not ours_bin.exists():
        meta = json.loads(subprocess.run(["cargo", "metadata", "-q", "--format-version", "1",
                                          "--no-deps"], cwd=ROOT, capture_output=True, check=True).stdout)
        ours_bin = Path(meta["target_directory"]) / "debug" / "mc-silhouette"
    failed = 0
    count = 0
    with tempfile.TemporaryDirectory() as tmp:
        for model, name, s, p in examples():
            job = {"setup": {**SETUP, **s}, "plot": {**PLOT, **p}}
            data = json.dumps(job)
            theirs_f, ours_f = Path(tmp, "theirs"), Path(tmp, "ours")
            subprocess.run([str(PY), "-I", str(ROOT / "scripts/silhouette/isil_job.py"), str(TREE),
                            str(theirs_f), model], input=data.encode(), check=True, cwd=tmp)
            args = [str(ours_bin), "--dry-run", "--inc-queries", "--cmdfile", str(ours_f)]
            if model:
                args += ["--force-hardware", model]
            r = subprocess.run(args, input=data.encode(), capture_output=True, cwd=tmp)
            theirs, ours = theirs_f.read_bytes(), ours_f.read_bytes() if ours_f.exists() else b""
            count += 1
            label = f"{model or 'Crashtest Dummy Device'} / {name}"
            if theirs == ours:
                print(f"identical  {label} ({len(theirs)} bytes)")
            else:
                failed += 1
                i = next((k for k in range(min(len(theirs), len(ours))) if theirs[k] != ours[k]),
                         min(len(theirs), len(ours)))
                print(f"DIFFERS    {label} at byte {i}: theirs {theirs[i:i+60]!r} ours {ours[i:i+60]!r}"
                      f" (exit {r.returncode}: {r.stdout.decode().strip()[-200:]})")
    print(f"{count - failed}/{count} identical")
    sys.exit(1 if failed else 0)


main()
