#!/usr/bin/env python3
"""Spoolman API audit (docs/audits/spoolman-api.md): our port against Spoolman aaeccd5.

Cuts Spoolman's own functions and tables out of reference/Spoolman (with `ast`, no import of
Spoolman, so no dependencies), runs them on the cases in crates/hub/tests/spoolman-api-cases.json and
compares their answers with the answers written there. The hub's test
`materials::spoolman::tests::the_cases_as_spoolman_answers_them` runs ours on the same file and
compares with the same answers. With --write the file's answers are written from Spoolman.

    scripts/spoolman-api-audit-check.py [--write]
"""
import ast
import enum
import json
import math
import pathlib
import sys

root = pathlib.Path(__file__).resolve().parent.parent
src = root / "reference/Spoolman/spoolman"
cases_file = root / "crates/hub/tests/spoolman-api-cases.json"


def cut(path, names):
    """The top-level definitions `names` of a Spoolman module, run in a namespace of their own."""
    tree = ast.parse((src / path).read_text())
    keep = []
    for node in tree.body:
        name = getattr(node, "name", None)
        if name is None and isinstance(node, (ast.Assign, ast.AnnAssign)):
            target = node.targets[0] if isinstance(node, ast.Assign) else node.target
            name = getattr(target, "id", None)
        if name in names:
            keep.append(node)
    found = {getattr(n, "name", None) or (n.targets[0] if isinstance(n, ast.Assign) else n.target).id for n in keep}
    missing = set(names) - found
    if missing:
        sys.exit(f"{path}: not found: {sorted(missing)}")
    module = ast.Module(body=keep, type_ignores=[])
    space = {"math": math, "Enum": enum.Enum, "__name__": "cut"}
    # Annotations unevaluated, as Python 3.14 does: Spoolman writes `str | None`.
    flags = __import__("__future__").annotations.compiler_flag
    exec(compile(module, str(src / path), "exec", flags=flags), space)
    return space


utils = cut("database/utils.py", ["SortOrder", "parse_sort", "split_filter_terms"])
maths = cut("math.py", ["weight_from_length", "length_from_weight"])
decode = cut(
    "tags/decode.py",
    ["APPROXIMATE_DENSITY_BY_MATERIAL", "_FALLBACK_DENSITY", "approximate_density", "density_or_fallback"],
)
tag = cut(
    "database/tag.py",
    ["_MIN_DIAMETER_MM", "_MAX_DIAMETER_MM", "_MIN_DENSITY_G_CM3", "_MAX_DENSITY_G_CM3", "_MIN_WEIGHT_G",
     "_MAX_WEIGHT_G", "_DIAMETER_MATCH_TOLERANCE_MM", "_WEIGHT_MATCH_TOLERANCE_G", "_matches"],
)
opt = cut("tags/openprinttag.py", ["MATERIAL_TYPE_MAP"])


def parse_sort(value):
    try:
        return {"ok": [[k, v.name] for k, v in utils["parse_sort"](value).items()]}
    except ValueError as e:
        return {"err": str(e)}


answer = {
    "split_filter_terms": lambda v: utils["split_filter_terms"](v),
    "parse_sort": parse_sort,
    "density_or_fallback": lambda v: decode["density_or_fallback"](v),
    "weight_from_length": lambda v: maths["weight_from_length"](length=v[0], diameter=v[1], density=v[2]),
    "length_from_weight": lambda v: maths["length_from_weight"](weight=v[0], diameter=v[1], density=v[2]),
    "matches": lambda v: tag["_matches"](v[0], v[1], v[2]),
}
constants = {
    "material_types": [opt["MATERIAL_TYPE_MAP"][k] for k in sorted(opt["MATERIAL_TYPE_MAP"])],
    "ranges": {
        "diameter": [tag["_MIN_DIAMETER_MM"], tag["_MAX_DIAMETER_MM"]],
        "density": [tag["_MIN_DENSITY_G_CM3"], tag["_MAX_DENSITY_G_CM3"]],
        "weight": [tag["_MIN_WEIGHT_G"], tag["_MAX_WEIGHT_G"]],
    },
    "tolerances": [tag["_DIAMETER_MATCH_TOLERANCE_MM"], tag["_WEIGHT_MATCH_TOLERANCE_G"]],
}

cases = json.loads(cases_file.read_text())
if "--write" in sys.argv:
    for name, rows in cases["cases"].items():
        for row in rows:
            row[1] = answer[name](row[0])
    cases.update(constants)
    cases_file.write_text(json.dumps(cases, indent=1, ensure_ascii=False) + "\n")
    print(f"written: {cases_file.relative_to(root)}")
    sys.exit(0)

same = differ = 0
for name, rows in cases["cases"].items():
    for given, written in rows:
        got = answer[name](given)
        if json.dumps(got) == json.dumps(written):
            same += 1
        else:
            differ += 1
            print(f"{name}({given!r}): Spoolman {got!r}, the file {written!r}")
for name, value in constants.items():
    if json.dumps(cases.get(name)) == json.dumps(value):
        same += 1
    else:
        differ += 1
        print(f"{name}: Spoolman {value!r}, the file {cases.get(name)!r}")
print(f"{same} identical, {differ} differ")
sys.exit(1 if differ else 0)
