#!/usr/bin/env python3
"""Lists every settings read in the OctoPrint 2.0.2 files the Marlin port ports
(plugins/serial_connector/serial_comm.py, printer/standard.py): `settings().get*(...)`, and in
serial_comm.py the plugin's `self._settings.get*(...)` (path prefixed with
["plugins", "serial_connector"], plugin/__init__.py:488 `_prefix_path`) and
`self._settings.global_get*(...)` (path as it is, :499); extracted with Python's own parser, for the test
`every_settings_path_comm_reads_exists` (crates/engine/src/ports/octoprint/settings_call_paths.txt).
Each line: file:line<TAB>method<TAB>path as JSON<TAB>"exists" or "missing" in the defaults
(default_settings.json, OctoPrint's own dump; a missing path makes OctoPrint's get return None). A call whose path is not a literal is written
with path "NOT LITERAL" (not covered). Run from the repository root with python3 -I."""
import ast, json

SRC = "reference/OctoPrint-2.0.2/src/octoprint/"
FILES = ["plugins/serial_connector/serial_comm.py", "printer/standard.py"]
PREFIX = ["plugins", "serial_connector"]
OUT = "crates/engine/src/ports/octoprint/settings_call_paths.txt"


def literal(node):
    try:
        return ast.literal_eval(node)
    except Exception:
        return None


DEFAULTS = json.load(open("crates/engine/src/ports/octoprint/default_settings.json"))


def exists(path):
    node = DEFAULTS
    for key in path:
        if not isinstance(node, dict) or key not in node:
            return "missing"
        node = node[key]
    return "exists"


lines = []
for name in FILES:
    tree = ast.parse(open(SRC + name).read())
    for node in ast.walk(tree):
        if not (isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute)):
            continue
        recv = node.func.value
        method = node.func.attr
        is_global = isinstance(recv, ast.Call) and isinstance(recv.func, ast.Name) and recv.func.id == "settings"
        is_plugin = (isinstance(recv, ast.Attribute) and recv.attr == "_settings"
                     and isinstance(recv.value, ast.Name) and recv.value.id == "self")
        if not (is_global or is_plugin):
            continue
        prefixed = is_plugin and not method.startswith("global_")
        if not (method.startswith("get") or method.startswith("global_get")) or method in ("getBaseFolder",):
            continue
        path = literal(node.args[0]) if node.args else None
        if prefixed and isinstance(path, list):
            path = PREFIX + path
        shown = json.dumps(path) if isinstance(path, list) else "NOT LITERAL"
        state = exists(path) if isinstance(path, list) else "unknown"
        lines.append(f"{name}:{node.lineno}\t{method}\t{shown}\t{state}")

lines.sort(key=lambda l: (l.split(":")[0], int(l.split(":")[1].split("\t")[0])))
with open(OUT, "w") as f:
    f.write("\n".join(lines) + "\n")
print(len(lines), "calls;", sum("NOT LITERAL" in l for l in lines), "not literal;",
      [l for l in lines if l.endswith("missing")])
