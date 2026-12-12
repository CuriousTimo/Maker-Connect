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

# The port (viewer.js): every function of gcodeviewer.js is named or its lines cited there, or
# stands below with why it is not ported (docs/audits/gcodeviewer.md).
import re
NOT_PORTED = {
    "_retrieveToolOffsets": "OctoPrint's printer profile; the page gives no offsets (one nozzle)",
    "_retrieveAxesConfiguration": "OctoPrint's printer profile; axes not inverted",
    "_configureLayerSlider": "bootstrap-slider; a range input",
    "_configureLayerCommandSlider": "bootstrap-slider; two range inputs",
    "onMouseOver": "Knockout binding; a mouseover listener on the canvas",
    "onMouseOut": "Knockout binding; a mouseout listener on the canvas",
    "onDataUpdaterReconnect": "OctoPrint's socket; the page posts the state on every update",
    "onBeforeBinding": "Knockout; initialize() runs at load",
    "onTabChange": "OctoPrint's tabs; the viewer is its own page in a frame",
}
js = open(os.path.join(REF, "plugins/gcodeviewer/static/js/gcodeviewer.js")).read().splitlines()
ours = open(os.path.join(OURS, "viewer.js")).read()
cited = [(int(a), int(b or a)) for a, b in re.findall(r":(\d+)(?:-(\d+))?", ours)]
funcs = [(i, m.group(1)) for i, l in enumerate(js, 1) if (m := re.match(r"\s{8}self\.(\w+) = function", l))]
missing = [n for i, n in funcs if n not in NOT_PORTED and n not in ours and not any(a <= i <= b for a, b in cited)]
for n in missing:
    print(f"gcodeviewer-check: {n} neither ported nor listed as not ported")
print(f"gcodeviewer-check: {len(funcs) - len(NOT_PORTED) - len(missing)} functions ported, {len(NOT_PORTED)} not ported")
sys.exit(1 if bad or missing else 0)
