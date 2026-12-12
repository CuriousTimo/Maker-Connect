#!/usr/bin/env python3
"""The G-code viewer's files in the hub (crates/hub/src/gcodeviewer) are OctoPrint 2.0.2's, byte for byte (#113).

Run with `python3 -I scripts/gcodeviewer-check.py`. Standard library only."""
import hashlib, os, sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
REF = os.path.join(ROOT, "reference", "OctoPrint-2.0.2", "src", "octoprint")
OURS = os.path.join(ROOT, "crates", "hub", "src", "gcodeviewer")
PAIRS = {
    "viewer/ui.js": "plugins/gcodeviewer/static/js/viewer/ui.js",
    "viewer/reader.js": "plugins/gcodeviewer/static/js/viewer/reader.js",
    "viewer/renderer.js": "plugins/gcodeviewer/static/js/viewer/renderer.js",
    "viewer/worker.js": "plugins/gcodeviewer/static/js/viewer/worker.js",
    "lib/pako.js": "plugins/gcodeviewer/static/js/lib/pako.js",
    "gcodeviewer.css": "plugins/gcodeviewer/static/css/gcodeviewer.css",
    "lib/jquery.min.js": "static/js/lib/jquery/jquery.min.js",
    "lib/modernizr.custom.js": "static/js/lib/modernizr.custom.js",
    "lib/lodash.min.js": "static/js/lib/lodash.min.js",
    "lib/pusher.color.min.js": "static/js/lib/pusher.color.min.js",
    "lib/loglevel.min.js": "static/js/lib/loglevel.min.js",
}
if not os.path.isdir(REF):
    sys.exit("reference/OctoPrint-2.0.2 not found")
sha = lambda p: hashlib.sha256(open(p, "rb").read()).hexdigest()
bad = [o for o, r in PAIRS.items() if sha(os.path.join(OURS, o)) != sha(os.path.join(REF, r))]
for o in bad:
    print(f"gcodeviewer-check: {o} differs from OctoPrint 2.0.2")
print(f"gcodeviewer-check: {len(PAIRS) - len(bad)}/{len(PAIRS)} identical")
sys.exit(1 if bad else 0)
