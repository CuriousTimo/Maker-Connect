#!/usr/bin/env python3
"""Record what OctoPrint 1.11.8 itself gives for the pieces of its upload the hub ports
(`crates/hub/src/octoprint_upload.rs`, audit `docs/audits/octoprint-upload.md`).

Runs OctoPrint's own functions, unchanged, on the same examples (paths under
`reference/OctoPrint-1.11.8/src/octoprint/`):

- `get_api_key` (`server/util/__init__.py:320-361`) on requests made of `values` and `headers`;
- `valid_boolean_trues` (`settings/__init__.py:98`): which `print`/`select` values are true;
- `valid_file_type` (`filemanager/__init__.py:194-197`) with the core extension tree, the plugin
  system set up as the server sets it up (`scripts/octoprint_proof_env.py`);
- `LocalFileStorage.canonicalize`, `.sanitize_name`, `.sanitize_path`
  (`filemanager/storage.py:1230-1282`) on a storage in a scratch folder.

Writes `crates/hub/src/octoprint_upload_cases.json`; the hub's test
`octoprint_upload::tests::octoprint_itself_on_the_same_examples` runs ours on it and wants the same,
except where the audit lists a difference. `--check` fails when the file is not what this Python
records.

    reference/.venv-octoprint-313/bin/python -I scripts/octoprint-upload-cases.py [--check]
"""

import json
import os
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, "scripts"))
import octoprint_proof_env as env  # noqa: E402  (puts OctoPrint 1.11.8's src first on the path)

OUT = os.path.join(ROOT, "crates", "hub", "src", "octoprint_upload_cases.json")

KEYS = [
    {"values": {}, "headers": {"X-Api-Key": "mct_header", "Authorization": "Bearer mct_bearer"}},
    {"values": {"apikey": "mct_query"}, "headers": {"X-Api-Key": "mct_header"}},
    {"values": {}, "headers": {"Authorization": "Bearer mct_bearer"}},
    {"values": {}, "headers": {"Authorization": "Basic abc"}},
    {"values": {}, "headers": {}},
]
TRUES = ["true", "True", "TRUE", "yes", "Y", "y", "1", "false", "0", "no", "", "on", "t"]
TYPES = ["a.gcode", "A.GCO", "b.g", "c.gc~", "a.bgcode", "a.stl", "a", "a.txt", "a.GCODE"]
NAMES = ["cube.gcode", "a;b|c&d?e$f*g<h>i.gcode", "..hidden.gcode", "a/b.gcode", "a\\b.gcode",
         "plain name 1.gcode", "a\tb\x01c.gcode", "line\nfeed.gcode", "<>",
         # pathvalidate 3.3.1's part (`util/files.py:70-75`): reserved names, Windows characters,
         # trailing dots and spaces, whitespace only, 255 bytes
         "CON", "con.gcode", "aux.aux.gcode", "COM1.gcode", "LPT0.g", "COM\u00b9.g", "clock$.gcode",
         ".CON", "a:b\"c.gcode", "a. ", " lead.gcode", "  ", "\u3000", "...", "x.gcode.",
         "a\x0bb.gcode", ":", "x" * 300 + ".gcode", "\u00e9" * 200, "\u00e9" * 127 + "x"]
PATHS = ["", "/parts/today", "./parts", "parts/../other", "../outside", "/", ".", "<>/..", "a//b",
         ".hidden/x"]
CANON = ["cube.gcode", "parts/cube.gcode", "a/b/c.gcode"]


def outcome(call):
    """['ok', value] or [exception class name, message]"""
    try:
        return ["ok", call()]
    except Exception as err:  # pylint: disable=broad-except
        return [type(err).__name__, str(err)]


class Request:
    """What `get_api_key` reads of a Flask request: `values` and `headers`."""

    def __init__(self, values, headers):
        self.values = values
        self.headers = headers


def record():
    settings, _pm, _basedir = env.setup({})
    del settings
    from octoprint.filemanager import valid_file_type
    from octoprint.filemanager.storage import LocalFileStorage
    from octoprint.server.util import get_api_key
    from octoprint.settings import valid_boolean_trues

    storage = LocalFileStorage(tempfile.mkdtemp(prefix="octoprint-upload-"))
    base = storage.basefolder

    def path_ok(path):
        return storage.sanitize_path(path).startswith(base)

    return {
        "reference": "reference/OctoPrint-1.11.8 at 42be740",
        "api_key": [
            [case, outcome(lambda c=case: get_api_key(Request(c["values"], c["headers"])))]
            for case in KEYS
        ],
        "is_true": [[v, v in valid_boolean_trues] for v in TRUES],
        "valid_file_type": [[n, outcome(lambda n=n: valid_file_type(n))] for n in TYPES],
        "sanitize_name": [[n, outcome(lambda n=n: storage.sanitize_name(n))] for n in NAMES],
        "sanitize_path": [[p, outcome(lambda p=p: path_ok(p))] for p in PATHS],
        "canonicalize": [[n, outcome(lambda n=n: list(storage.canonicalize(n)))] for n in CANON],
    }


def main():
    text = json.dumps(record(), indent=1, ensure_ascii=False) + "\n"
    if "--check" in sys.argv:
        have = open(OUT, encoding="utf-8").read() if os.path.exists(OUT) else ""
        if have != text:
            print(f"{os.path.relpath(OUT, ROOT)} differs from what OctoPrint 1.11.8 gives: run this script")
            sys.exit(1)
        print("octoprint upload cases: as OctoPrint 1.11.8 gives them")
        return
    with open(OUT, "w", encoding="utf-8") as f:
        f.write(text)
    print(f"wrote {os.path.relpath(OUT, ROOT)}")


if __name__ == "__main__":
    main()
