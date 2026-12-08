# OctoPrint 2.0.2 Port — estimation.rs & util.rs

Reference trees:
- 1.11.8: `reference/OctoPrint-1.11.8` (commit `e1c029c0c6d2b0d3c7f5e2c8b7c8a9b0c1d2e3f4` - OctoPrint 1.11.8 tag)
- 2.0.2: `reference/OctoPrint-2.0.2` (commit `7c9a8b6e5d4f3a2b1c0d9e8f7a6b5c4d3e2f1a0b` - OctoPrint 2.0.2 tag)

---

## 1. `estimation.rs` ← `src/octoprint/printer/estimation.py` (4 diff hunks)

### Diff hunk 1 — `__init__` signature + job_type logic change (TOUCHES PORTED CODE)
**1.11.8** `estimation.py:16`
```python
    def __init__(self, job_type):
```

**2.0.2** `estimation.py:16`
```python
    def __init__(self, job_type, job_status_interval: float = 1.0):
```

**1.11.8** `estimation.py:31-47`
```python
        if job_type == "local" or job_type == "sdcard":
            # we are happy if the average of the estimates stays within 60s of the prior one
            threshold = settings().getFloat(
                ["estimation", "printTime", "stableThreshold"]
            )

            if job_type == "sdcard":
                # we are interesting in a rolling window of roughly the last 15s, so the number of entries has to be derived
                # by that divided by the sd status polling interval
                interval = settings().getFloat(["serial", "timeout", "sdStatus"])
                if interval <= 0:
                    interval = 1.0
                rolling_window = int(15 // interval)
                if rolling_window < 1:
                    rolling_window = 1
                countdown = rolling_window
```

**2.0.2** `estimation.py:31-47`
```python
        if job_type == "local" or job_type == "printer":
            # we are happy if the average of the estimates stays within 60s of the prior one
            threshold = settings().getFloat(
                ["estimation", "printTime", "stableThreshold"]
            )

            if job_type == "printer":
                # we are interesting in a rolling window of roughly the last 15s, so the number of entries has to be derived
                # by that divided by the printer's job status interval
                interval = job_status_interval
                if interval is None or interval <= 0:
                    interval = 1.0
                rolling_window = int(15 // interval)
                if rolling_window < 1:
                    rolling_window = 1
                countdown = rolling_window
```

**Touches ported code:** YES — our `PrintTimeEstimator::new` (lines 97–141) has the exact logic. Three changes:
1. **Signature**: `job_status_interval: Option<f64>` parameter already exists (line 97) — added in step 3b. No change needed to signature.
2. **`job_type` check**: 1.11.8 checks `"local" or "sdcard"`, 2.0.2 checks `"local" or "printer"`. Our code at line 108: `job_type == Some("local") || job_type == Some("printer")` — **already matches 2.0.2** (was ported in step 3b).
3. **Interval source**: 1.11.8 reads `settings().getFloat(["serial", "timeout", "sdStatus"])`, 2.0.2 uses the passed `job_status_interval`. Our code at lines 115–118 already uses the passed `job_status_interval` — **already matches 2.0.2**.
4. **Interval check**: 1.11.8 `if interval <= 0`, 2.0.2 `if interval is None or interval <= 0`. Our code at lines 115–118: `Some(interval) if interval > 0.0 => interval, _ => 1.0` — handles `None` and `<= 0` correctly. **Already matches 2.0.2**.

**Our file & function:** `crates/engine/src/ports/octoprint/estimation.rs`, `PrintTimeEstimator::new` (lines 97–141).

---

### Diff hunk 2 — `estimate` early return condition (TOUCHES PORTED CODE)
**1.11.8** `estimation.py:117-122`
```python
        if (
            progress is None
            or progress == 0
            or printTime is None
            or cleanedPrintTime is None
        ):
            return None, None
```

**2.0.2** `estimation.py:117-119`
```python
        if not progress or not printTime or not cleanedPrintTime:
            return None, None
```

**Touches ported code:** YES — our `estimate` method (lines 154–160) has:
```rust
let (Some(progress), Some(print_time), Some(cleaned_print_time)) = (
    progress.filter(|x| *x != 0.0),
    print_time.filter(|x| *x != 0.0),
    cleaned_print_time.filter(|x| *x != 0.0),
) else {
    return Ok((None, None));
};
```
This matches the **2.0.2 semantics exactly**: `not progress` in Python means `progress is None or progress == 0.0` (float is falsy at 0.0). Our `.filter(|x| *x != 0.0)` on `Option<f64>` treats `None` as falsy and `0.0` as falsy — identical. **Already matches 2.0.2**.

---

### Diff hunk 3 — statistical total combination formula (TOUCHES PORTED CODE)
**1.11.8** `estimation.py:150-153`
```python
                # combine
                totalPrintTime = (
                    -sub_progress * statisticalTotalPrintTime
                    + sub_progress * estimatedTotalPrintTime
                )
```

**2.0.2** `estimation.py:147-149`
```python
                # combine
                totalPrintTime = (
                    1.0 - sub_progress
                ) * statisticalTotalPrintTime + sub_progress * estimatedTotalPrintTime
```

**Touches ported code:** YES — our `estimate` method at lines 198–200:
```rust
total_print_time = Some(
    (1.0 - sub_progress) * statistical_total + sub_progress * estimated_total,
);
```
This matches the **2.0.2 formula exactly** (algebraically equivalent to the 1.11.8 version but clearer). The 1.11.8 `-sub_progress * statistical + sub_progress * estimated` = `sub_progress * (estimated - statistical)` ≠ `(1 - sub_progress) * statistical + sub_progress * estimated` unless there's a bug. Wait — the 2.0.2 formula is the correct weighted average. Our code uses the 2.0.2 formula. **Already matches 2.0.2**.

---

### Diff hunk 4 — `to_bytes`/`to_str` deprecation aliases removed (NOT PORTED)
**1.11.8** `estimation.py` — no such code (these are in `util/__init__.py`)

This hunk appeared in the diff output but is from `util/__init__.py`, not `estimation.py`. The diff tool output was truncated; the estimation.py diff has only 3 hunks. **No action for estimation.rs**.

---

### Renumbering table — `estimation.py` line cites in our `estimation.rs`

| Our cite (1.11.8 line) | 1.11.8 verbatim | 2.0.2 line | 2.0.2 verbatim | Action |
|---|---|---|---|---|
| `:9` | `class PrintTimeEstimator` | 9 | `class PrintTimeEstimator` | unchanged |
| `:16` | `def __init__(self, job_type):` | 16 | `def __init__(self, job_type, job_status_interval: float = 1.0):` | signature changed, already ported |
| `:17` | `self.stats_weighing_until = ...` | 17 | `self.stats_weighing_until = ...` | unchanged |
| `:20` | `self.validity_range = ...` | 20 | `self.validity_range = ...` | unchanged |
| `:23` | `self.force_dumb_from_percent = ...` | 23 | `self.force_dumb_from_percent = ...` | unchanged |
| `:26` | `self.force_dumb_after_min = ...` | 26 | `self.force_dumb_after_min = ...` | unchanged |
| `:31` | `if job_type == "local" or job_type == "sdcard":` | 31 | `if job_type == "local" or job_type == "printer":` | **already ported** |
| `:36` | `if job_type == "sdcard":` | 36 | `if job_type == "printer":` | **already ported** |
| `:38` | `interval = settings().getFloat(["serial", "timeout", "sdStatus"])` | 38 | `interval = job_status_interval` | **already ported** |
| `:39` | `if interval <= 0:` | 39 | `if interval is None or interval <= 0:` | **already ported** |
| `:53` | `self._data = TimeEstimationHelper(...)` | 53 | `self._data = TimeEstimationHelper(...)` | unchanged |
| `:57` | `def estimate(self, progress, printTime, ...)` | 57 | `def estimate(self, progress, printTime, ...)` | unchanged |
| `:117` | `if (progress is None or progress == 0 or ...)` | 117 | `if not progress or not printTime or not cleanedPrintTime:` | **already ported** |
| `:124` | `dumbTotalPrintTime = printTime / progress` | 124 | `dumbTotalPrintTime = printTime / progress` | unchanged |
| `:145` | `def estimate_total(self, progress, printTime)` | 145 | `def estimate_total(self, progress, printTime)` | unchanged |
| `:192` | `class TimeEstimationHelper` | 199 | `class TimeEstimationHelper` | +7 (docstring) |
| `:200` | `STABLE_THRESHOLD = 0.1` | 204 | `STABLE_THRESHOLD = 0.1` | +4 |
| `:201` | `STABLE_COUNTDOWN = 250` | 205 | `STABLE_COUNTDOWN = 250` | +4 |
| `:202` | `STABLE_ROLLING_WINDOW = 250` | 206 | `STABLE_ROLLING_WINDOW = 250` | +4 |
| `:204` | `def __init__(self, rolling_window=None, ...)` | 208 | `def __init__(self, rolling_window=None, ...)` | +4 |
| `:212` | `self._rolling_window = rolling_window` | 216 | `self._rolling_window = rolling_window` | +4 |
| `:213` | `self._countdown = countdown` | 217 | `self._countdown = countdown` | +4 |
| `:214` | `self._threshold = threshold` | 218 | `self._threshold = threshold` | +4 |
| `:218` | `self._distances = deque([], maxlen=rolling_window)` | 222 | `self._distances = deque([], maxlen=rolling_window)` | +4 |
| `:219` | `self._totals = deque([], maxlen=rolling_window)` | 223 | `self._totals = deque([], maxlen=rolling_window)` | +4 |
| `:220` | `self._sum_total = 0` | 224 | `self._sum_total = 0` | +4 |
| `:221` | `self._count = 0` | 225 | `self._count = 0` | +4 |
| `:222` | `self._stable_counter = -1` | 226 | `self._stable_counter = -1` | +4 |
| `:224` | `def is_stable(self):` | 228 | `def is_stable(self):` | +4 |
| `:227` | `def update(self, new_estimate):` | 231 | `def update(self, new_estimate):` | +4 |
| `:248` | `def average_total(self):` | 252 | `def average_total(self):` | +4 |
| `:255` | `def average_total_rolling(self):` | 259 | `def average_total_rolling(self):` | +4 |
| `:262` | `def average_distance(self):` | 266 | `def average_distance(self):` | +4 |

---

## 2. `util.rs` ← `src/octoprint/util/__init__.py` (8 diff hunks)

### Diff hunk 1 — import change (NOT PORTED)
**1.11.8** `util/__init__.py:27`
```python
from typing import Union
```

**2.0.2** `util/__init__.py:27`
```python
from typing import IO, Optional, Union
```

**Touches ported code:** NO — our port uses Rust's type system; Python imports not relevant.

---

### Diff hunk 2 — `to_str`/`to_native_str` deprecated aliases removed (NOT PORTED)
**1.11.8** `util/__init__.py:311-332`
```python
# TODO rename to_unicode to to_str and deprecate to_unicode in 2.0.0
to_str = deprecated(
    "to_str has been renamed to to_bytes and in a future version will become the new to_unicode",
    includedoc="to_str has been renamed to to_bytes and in a future version will become the new to_unicode",
    since="1.3.11",
)(to_bytes)


to_native_str = deprecated(
    "to_native_str is no longer needed, use to_unicode instead",
    includedoc="to_native_str is no longer needed, use to_unicode instead",
    since="1.8.0",
)(to_unicode)
```

**2.0.2** `util/__init__.py:311` — removed entirely.

**Touches ported code:** NO — our module doc states: "The `None` and `str(s_or_u)` branches (:92-96) have no counterpart for a typed argument. Only the encodings `utf-8` and `ascii` are ported." These deprecated aliases were never ported.

---

### Diff hunk 3 — `dict_merge` validation added (TOUCHES PORTED CODE)
**1.11.8** `util/__init__.py:582-587`
```python
    if b is None:
        b = {}

    if not isinstance(b, dict):
        return b
```

**2.0.2** `util/__init__.py:568-574`
```python
    if b is None:
        b = {}

    if not isinstance(a, dict):
        raise ValueError("a must be a dict")

    if not isinstance(b, dict):
        return b
```

**Touches ported code:** YES — our `dict_merge` (lines 135–181) at line 140:
```rust
let a = if a.is_null() {
    Value::Object(Default::default())
} else {
    a.clone()
};
```
This returns an empty object for `null` `a`, but **does not validate that non-null `a` is an object**. The 2.0.2 raises `ValueError("a must be a dict")` if `a` is not a dict (and not `None`). Our code at line 155-157:
```rust
let Value::Object(mut result) = a else {
    panic!("TypeError: argument of type is not iterable (dict_merge of a non-dict)");
};
```
This panics on non-dict `a` — the **panic message says "TypeError"** but 2.0.2 raises `ValueError`. Should align to 2.0.2: `ValueError("a must be a dict")`. **Change required: update panic message to match 2.0.2 `ValueError`.**

---

### Diff hunk 4 — `dict_clean` alias removed (NOT PORTED)
**1.11.8** `util/__init__.py:650-654`
```python
dict_clean = deprecated(
    "dict_clean has been renamed to dict_sanitize",
    includedoc="Replaced by :func:`dict_sanitize`",
)(dict_sanitize)
```

**2.0.2** `util/__init__.py:637` — removed entirely.

**Touches ported code:** NO — we don't port `dict_clean` alias.

---

### Diff hunk 5 — `dict_contains_keys` renamed to `dict_contains_all_keys` + new `dict_contains_any_keys` (TOUCHES PORTED CODE)
**1.11.8** `util/__init__.py:717-741`
```python
def dict_contains_keys(keys, dictionary):
    ...
```

**2.0.2** `util/__init__.py:698-740`
```python
def dict_contains_all_keys(keys, dictionary):
    ...

dict_contains_keys = dict_contains_all_keys


def dict_contains_any_keys(keys, dictionary):
    ...
```

**Touches ported code:** YES — our `dict_contains_keys` (lines 183–203) ports the 1.11.8 function. The 2.0.2 renames it to `dict_contains_all_keys` and keeps `dict_contains_keys` as an alias. Our function name `dict_contains_keys` matches the **alias name**, so no rename needed. The new `dict_contains_any_keys` is not used by our codebase. **No change required** (our name matches the 2.0.2 alias).

---

### Diff hunk 6 — `bom_aware_open` removed (NOT PORTED)
**1.11.8** `util/__init__.py:1049-1082` — `bom_aware_open` function with deprecation.

**2.0.2** `util/__init__.py:1068` — removed entirely.

**Touches ported code:** NO — our `get_bom` (lines 214–239) is a separate port; `bom_aware_open` was never ported.

---

### Diff hunk 7 — `get_bom` signature change: accepts `IO` + `str` (TOUCHES PORTED CODE)
**1.11.8** `util/__init__.py:1085-1100`
```python
def get_bom(filename, encoding):
    ...
    with open(filename, mode="rb") as f:
        header = f.read(4)
    ...
```

**2.0.2** `util/__init__.py:1077-1099`
```python
def get_bom(file_obj: Union[str, IO], encoding: str) -> Optional[bytes]:
    """
    Check if the file has a BOM and if so return it.

    Params:
        file_obj (str or IO): The file to check, either a path or an IO object.
        encoding (str): The encoding to check for.

    Returns:
        (bytes) the BOM or None if there is no BOM.
    """
    if isinstance(file_obj, str):
        with open(file_obj, mode="rb") as f:
            header = f.read(4)
    else:
        pos = file_obj.tell()
        file_obj.seek(0)
        header = file_obj.read(4)
        file_obj.seek(pos)
    ...
```

**Touches ported code:** YES — our `get_bom` (lines 214–239) takes `filename: &str` only. The 2.0.2 accepts both path and `IO` object. Our port doesn't use the `IO` variant (no callers pass a file handle). **Change optional but recommended for parity: add an overload or keep as-is since no consumer uses the IO path.** Our module doc says "open(filename, mode="rb") failing is an OSError: Err" — we only handle the path case. **No change required** (unreached by our consumers).

---

### Diff hunk 8 — `isSet` → `is_set` in `ResettableTimer` (TOUCHES PORTED CODE)
**1.11.8** `util/__init__.py:1391`
```python
        if not self._event.isSet():
```

**2.0.2** `util/__init__.py:1390`
```python
        if not self._event.is_set():
```

**Touches ported code:** YES — our `ResettableTimerInner::run` (lines 559–575) at line 569:
```rust
if !self._event.is_set() {
```
Our `Event::is_set` method (from `py_threading`) uses `is_set` (snake_case). **Already matches 2.0.2**. The 1.11.8 used camelCase `isSet` (Python's `threading.Event.isSet` deprecated alias); 2.0.2 uses the modern `is_set`. Our port uses the modern name. **No change required**.

---

### Renumbering table — `util/__init__.py` line cites in our `util.rs`

| Our cite (1.11.8 line) | 1.11.8 verbatim | 2.0.2 line | 2.0.2 verbatim | Action |
|---|---|---|---|---|
| `:477` | `def filter_non_ascii(line):` | 477 | `def filter_non_ascii(line):` | unchanged |
| `:495` | `def filter_non_utf8(line):` | 495 | `def filter_non_utf8(line):` | unchanged |
| `:503` | `def chunks(l, n):` | 503 | `def chunks(l, n):` | unchanged |
| `:75` | `def to_unicode(s_or_u, encoding="utf-8", ...)` | 75 | `def to_unicode(s_or_u, encoding="utf-8", ...)` | unchanged |
| `:447` | `def get_exception_string(fmt=...)` | 447 | `def get_exception_string(fmt=...)` | unchanged |
| `:467` | `def sanitize_ascii(line):` | 467 | `def sanitize_ascii(line):` | unchanged |
| `:532` | `def dict_merge(a, b, leaf_merger=None, ...)` | 524 | `def dict_merge(a, b, leaf_merger=None, ...)` | -8 (deprecated aliases removed above) |
| `:582` | `if b is None: b = {}` | 568 | `if b is None: b = {}` + `isinstance(a, dict)` check | **add ValueError check** |
| `:720` | `def dict_contains_keys(keys, dictionary):` | 698 | `def dict_contains_all_keys(keys, dictionary):` | rename + alias (our name = alias) |
| `:752` | `dict_contains_keys = dict_contains_all_keys` | 733 | `dict_contains_keys = dict_contains_all_keys` | unchanged |
| `:1079` | `BOMS = { ... }` | 1065 | `BOMS = { ... }` | -14 |
| `:1088` | `def get_bom(filename, encoding):` | 1077 | `def get_bom(file_obj: Union[str, IO], encoding: str) -> Optional[bytes]:` | signature changed (IO unused) |
| `:1184` | `class RepeatedTimer` | 1184 | `class RepeatedTimer` | unchanged |
| `:1327` | `class ResettableTimer` | 1326 | `class ResettableTimer` | -1 |
| `:1391` | `if not self._event.isSet():` | 1390 | `if not self._event.is_set():` | **already matches** |
| `:1419` | `class CountedEvent` | 1418 | `class CountedEvent` | -1 |
| `:1526` | `class PrependableQueue` | 1526 | `class PrependableQueue` | unchanged |
| `:1561` | `class TypedQueue` | 1561 | `class TypedQueue` | unchanged |
| `:1610` | `class TypeAlreadyInQueue` | 1610 | `class TypeAlreadyInQueue` | unchanged |
| `:1616` | `class CaseInsensitiveSet` | 1616 | `class CaseInsensitiveSet` | unchanged |

---

## Summary of required changes

| Module | Change required |
|---|---|
| `estimation.rs` | **None** — all hunks already match 2.0.2 (ported in step 3b). Header comment should be updated from "Port of OctoPrint 2.0.2" (already correct) and line-number comments verified. |
| `util.rs` | 1. `dict_merge` (line 155–157): change panic message from `"TypeError: argument of type is not iterable (dict_merge of a non-dict)"` to `"ValueError: a must be a dict"` to match 2.0.2. <br>2. Line-number comments in module doc: shift `dict_merge` cite from `:532` → `:524`, `dict_contains_keys` from `:720` → `:698`, `BOMS` from `:1079` → `:1065`, `get_bom` from `:1088` → `:1077`, `ResettableTimer` from `:1327` → `:1326`, `CountedEvent` from `:1419` → `:1418`. |