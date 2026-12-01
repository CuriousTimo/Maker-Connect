#!/usr/bin/env python3
"""Checks our Inkscape extension (crates/silhouette/inkscape) end to end against inkscape-silhouette
d3c97e4, mechanically: per example SVG and model, their sendto_silhouette.py (dry run, cmdfile,
inc_queries) and ours (its job, dry run) fed to `mc-silhouette --dry-run --inc-queries --cmdfile`;
the bytes to the cutter must be identical. Needs reference/inkscape-silhouette/.venv and cargo.
Run: python3 -I scripts/silhouette-extension-check.py
"""
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TREE = ROOT / "reference" / "inkscape-silhouette"
PY = str(TREE / ".venv" / "bin" / "python")
OURS = ROOT / "crates" / "silhouette" / "inkscape" / "mc_sendto_silhouette.py"
MODELS = ["Silhouette_Portrait4", "Silhouette_Cameo4"]

subprocess.run(["cargo", "build", "-q", "-p", "mc-silhouette"], cwd=ROOT, check=True)
MC = str(ROOT / "target" / "debug" / "mc-silhouette")
failed = count = 0
with tempfile.TemporaryDirectory() as tmp:
    t = Path(tmp)
    for svg in sorted((TREE / "examples").glob("*.svg")):
        job = t / "job.json"
        subprocess.run([PY, str(OURS), "--preview=false", "--dry_run=true", f"--cmdfile={job}",
                        f"--logfile={t / 'olog'}", str(svg)], capture_output=True, check=True)
        for hw in MODELS:
            ref, our = t / "ref.cut", t / "our.cut"
            subprocess.run([PY, str(TREE / "sendto_silhouette.py"), "--preview=false", "--dry_run=true",
                            "--inc_queries=true", f"--force_hardware={hw}", f"--cmdfile={ref}",
                            f"--logfile={t / 'rlog'}", str(svg)], capture_output=True, check=True)
            with open(job) as stdin:
                subprocess.run([MC, "--dry-run", "--inc-queries", "--force-hardware", hw,
                                "--cmdfile", str(our)], stdin=stdin, capture_output=True, check=True)
            count += 1
            if ref.read_bytes() != our.read_bytes():
                failed += 1
                print(f"DIFFERS: {svg.name} {hw}")
print(f"silhouette-extension-check: {count - failed}/{count} identical")
sys.exit(1 if failed or count == 0 else 0)
