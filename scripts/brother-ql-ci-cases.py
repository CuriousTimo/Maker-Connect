#!/usr/bin/env python3
"""CI's share of tests/brother_ql/convert.txt (owner 2026-12-04, "ja, a b en c"): the full 8120 cases
took 50+ min a CI job. Picks, smallest image first, cases until every model, label, option, image size
kind (exact, turned, wrong, x2, wide, small, big), image mode and distinct error answer is in at least
once. Writes convert-ci.txt; the lines are convert.txt's own.
Run after scripts/brother-ql-port-check.py."""
import os
import struct

DIR = os.path.join(os.path.dirname(__file__), "..", "crates", "engine", "tests", "brother_ql")
size = {}
for f in os.listdir(os.path.join(DIR, "png")):
    with open(os.path.join(DIR, "png", f), "rb") as fh:
        w, h = struct.unpack(">II", fh.read(24)[16:24])  # PNG IHDR width, height
    size[f] = w * h
rows = []
with open(os.path.join(DIR, "convert.txt")) as fh:
    for line in fh:
        line = line.rstrip("\n")
        case, want = line.split("|", 1)
        f, model, label, option = case.split(" ")
        _, kind, mode = f[: -len(".png")].rsplit("-", 2)
        shows = {("kind", kind), ("mode", mode), ("model", model), ("label", label), ("option", option),
                 ("answer", want if want.startswith("error") else "ok")}
        rows.append((size[f], line, shows))
left = set().union(*(s for _, _, s in rows))
pick = []
for _, line, shows in sorted(rows, key=lambda r: (r[0], r[1])):
    if shows & left:
        pick.append(line)
        left -= shows
with open(os.path.join(DIR, "convert-ci.txt"), "w") as fh:
    fh.write("\n".join(pick) + "\n")
print(f"{len(pick)} of {len(rows)} cases")
