#!/usr/bin/env python3
"""Moves an audit's `path:line=token` refs to the nearest line that still holds the token, after code above
them moved. Reads the audit checker's 'the line does not hold' output on stdin. Ours, docs tooling only.

  python3 -I scripts/buddy-audit-check.py | python3 -I scripts/audit-refs-follow.py docs/audits/buddy.md crates/hub/src
"""
import re, sys

audit, root = sys.argv[1], sys.argv[2]
s = open(audit).read()
left = []
for line in sys.stdin:
    m = re.search(r"([\w/]+\.rs):(\d+)(=.+?)?: the line does not hold '(.+)'$", line.strip())
    if not m:
        continue
    path, n, tok = m.group(1), int(m.group(2)), m.group(4)
    after = re.escape(m.group(3)) if m.group(3) else r"(?!\d)"
    lines = open(f"{root}/{path}").read().split("\n")
    hits = [i + 1 for i, l in enumerate(lines) if tok in l]
    best = min(hits, key=lambda h: abs(h - n)) if hits else None
    if best is None or abs(best - n) > 80:
        left.append(line.strip())
        continue
    s = re.sub(rf"{re.escape(path)}:{n}(?={after})", f"{path}:{best}", s)
open(audit, "w").write(s)
for l in left:
    print("not moved:", l)
