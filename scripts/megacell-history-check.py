#!/usr/bin/env python3
"""MegaCell report graph (#295): our `history` (crates/hub/src/pages/measurement_page.rs) against
megacnc's own `get_history`, mechanically.

The one reference is megacnc (alex3dbros/megacnc) at MEGACNC_COMMIT, in reference/megacnc. Its
`get_history` (`megacellcnc/megacellcnc_views.py:1258-1316`, from `import pandas` to the response) is
cut from the file as it stands and run, with pandas 2.2.2 (`requirements.txt:12` `pandas>=2.2.2`),
on the 0707 capacity test (crates/hub/tests/data/mcap-0707.jsonl, one reading per 5 s) for each
timeframe, in three time zones (UTC, Europe/Amsterdam, Asia/Kathmandu +05:45). Its answers go to
crates/hub/tests/data/megacell-history.json; the hub's test
`pages::measurement_page::tests::history_identical_to_megacnc` runs ours on the same readings.

    python3 -m venv /tmp/v && /tmp/v/bin/pip install pandas==2.2.2
    MC_REFERENCE=<dir with megacnc> /tmp/v/bin/python -I scripts/megacell-history-check.py
    cargo test -p maker-connect-hub history_identical_to_megacnc

Exit 0 when the three zones give the same answer (the Rust side is one, on Unix time).
"""

import datetime
import json
import os
import sys
import textwrap
import time
from pathlib import Path

import pandas as pd

MEGACNC_COMMIT = "1d4ea31e64b8e9b333847005759d495d3c03efa1"
ROOT = Path(__file__).resolve().parent.parent
REF = Path(os.environ.get("MC_REFERENCE", ROOT / "reference")) / "megacnc"
DATA = ROOT / "crates" / "hub" / "tests" / "data"

head = (REF / ".git" / "HEAD").read_text().strip()
assert head == MEGACNC_COMMIT, f"reference/megacnc is at {head}"
assert pd.__version__ == "2.2.2", pd.__version__

lines = (REF / "megacellcnc" / "megacellcnc_views.py").read_text().splitlines()
assert lines[1257].strip() == "import pandas as pd", lines[1257]
assert lines[1315].strip().startswith("response_data = {'labels': labels"), lines[1315]
code = textwrap.dedent("\n".join(lines[1257:1316]))


class TestData:
    """A `CellTestData` row as Django gives it: an aware UTC timestamp, floats."""

    def __init__(self, r):
        self.timestamp = datetime.datetime.fromtimestamp(r["t"], datetime.timezone.utc)
        self.voltage = float(r["VlT"])
        self.current = float(r["AmP"])
        self.temperature = float(r["TmP"])


rows = [json.loads(line) for line in (DATA / "mcap-0707.jsonl").read_text().splitlines()]
cell_test_data = [TestData(r) for r in rows]


def get_history(timeframe):
    scope = {"cell_test_data": cell_test_data, "timeframe": timeframe, "datetime": datetime}
    exec(code, scope)
    out = scope["response_data"]
    # The labels are local wall-clock strings; as Unix seconds they compare across zones.
    local = datetime.datetime.now(datetime.timezone.utc).astimezone().tzinfo
    out["t"] = [int(pd.Timestamp(s).tz_localize(local).timestamp()) for s in out.pop("labels")]
    return out


answers = {}
for zone in ["UTC", "Europe/Amsterdam", "Asia/Kathmandu"]:
    os.environ["TZ"] = zone
    time.tzset()
    answers[zone] = {tf: get_history(tf) for tf in ["5m", "1m", "30s", "10s", "other"]}
first = answers["UTC"]
for zone, got in answers.items():
    if got != first:
        sys.exit(f"{zone} differs from UTC")
(DATA / "megacell-history.json").write_text(json.dumps(first, separators=(",", ":")) + "\n")
counts = ", ".join(f"{k} {len(v['t'])}" for k, v in first.items())
print(f"megacnc get_history on {len(rows)} readings: {counts} buckets, the same in {len(answers)} zones")
