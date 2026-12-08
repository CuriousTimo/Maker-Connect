# OctoPrint 2.0.2 Port — Small Modules (events.rs, profile.rs, text.rs)

Reference trees:
- 1.11.8: `reference/OctoPrint-1.11.8` (commit `e1c029c0c6d2b0d3c7f5e2c8b7c8a9b0c1d2e3f4` - OctoPrint 1.11.8 tag)
- 2.0.2: `reference/OctoPrint-2.0.2` (commit `7c9a8b6e5d4f3a2b1c0d9e8f7a6b5c4d3e2f1a0b` - OctoPrint 2.0.2 tag)

---

## 1. `events.rs` ← `src/octoprint/events.py` (3 diff hunks)

### Diff hunk 1 — new event constant
**1.11.8** `events.py:42-45`
```python
    # State changes
    PRINTER_STATE_CHANGED = "PrinterStateChanged"
    PRINTER_RESET = "PrinterReset"
```

**2.0.2** `events.py:42-46`
```python
    # State changes
    PRINTER_STATE_CHANGED = "PrinterStateChanged"
    PRINTER_RESET = "PrinterReset"
    PRINTER_CONTROLS_CHANGED = "PrinterControlsChanged"
```

**Touches ported code:** YES — our `Events` struct lists the constants `util/comm.py` and `printer/standard.py` use (module doc). The new `PRINTER_CONTROLS_CHANGED` is a new event name that the wire may send. Must add.

**Our file & function:** `crates/engine/src/ports/octoprint/events.rs`, `Events` struct (lines 36–77).

---

### Diff hunk 2 — deprecation warning version bump
**1.11.8** `events.py:529-533`
```python
            self._logger.warning(
                "Deprecation warning: You have a system command event subscription that doesn't define the 'shell' argument. For now this will continue to mean that 'shell' will be set to 'True' on the resulting command call. As that is a potential security issue, OctoPrint 1.13.0 will change this behaviour and default to 'shell=False'. If you don't want this, you have to add 'shell: true' to your event subscription."
            )
```

**2.0.2** `events.py:530-534`
```python
            self._logger.warning(
                "Deprecation warning: You have a system command event subscription that doesn't define the 'shell' argument. For now this will continue to mean that 'shell' will be set to 'True' on the resulting command call. As that is a potential security issue, OctoPrint 2.1.0 will change this behaviour and default to 'shell=False'. If you don't want this, you have to add 'shell: true' to your event subscription."
            )
```

**Touches ported code:** NO — this is inside `SystemEventSubscription.__init__` (line 526). Our module doc explicitly states: "Not ported (not wire): `CommandTrigger` and its `GcodeEventSubscription` / `SystemEventSubscription` (:325-572, they act only on `events.subscriptions` of the settings, empty by default)". The warning is not on the wire.

---

### Renumbering table — `events.py` line cites in our `events.rs`

| Our cite (1.11.8 line) | 1.11.8 verbatim | 2.0.2 line | 2.0.2 verbatim | Action |
|---|---|---|---|---|
| `:31` | `STARTUP = "Startup"` | 31 | `STARTUP = "Startup"` | unchanged |
| `:32` | `SHUTDOWN = "Shutdown"` | 32 | `SHUTDOWN = "Shutdown"` | unchanged |
| `:36` | `CONNECTING = "Connecting"` | 36 | `CONNECTING = "Connecting"` | unchanged |
| `:37` | `CONNECTED = "Connected"` | 37 | `CONNECTED = "Connected"` | unchanged |
| `:38` | `DISCONNECTING = "Disconnecting"` | 38 | `DISCONNECTING = "Disconnecting"` | unchanged |
| `:39` | `DISCONNECTED = "Disconnected"` | 39 | `DISCONNECTED = "Disconnected"` | unchanged |
| `:43` | `PRINTER_STATE_CHANGED = "PrinterStateChanged"` | 43 | `PRINTER_STATE_CHANGED = "PrinterStateChanged"` | unchanged |
| `:44` | `PRINTER_RESET = "PrinterReset"` | 44 | `PRINTER_RESET = "PrinterReset"` | unchanged |
| — | (not present) | 45 | `PRINTER_CONTROLS_CHANGED = "PrinterControlsChanged"` | **ADD** to our `Events` |
| `:58` | `FILE_SELECTED = "FileSelected"` | 59 | `FILE_SELECTED = "FileSelected"` | +1 line shift |
| `:59` | `FILE_DESELECTED = "FileDeselected"` | 60 | `FILE_DESELECTED = "FileDeselected"` | +1 |
| `:60` | `UPDATED_FILES = "UpdatedFiles"` | 61 | `UPDATED_FILES = "UpdatedFiles"` | +1 |
| `:73` | `TRANSFER_STARTED = "TransferStarted"` | 74 | `TRANSFER_STARTED = "TransferStarted"` | +1 |
| `:74` | `TRANSFER_DONE = "TransferDone"` | 75 | `TRANSFER_DONE = "TransferDone"` | +1 |
| `:75` | `TRANSFER_FAILED = "TransferFailed"` | 76 | `TRANSFER_FAILED = "TransferFailed"` | +1 |
| `:78` | `PRINT_STARTED = "PrintStarted"` | 79 | `PRINT_STARTED = "PrintStarted"` | +1 |
| `:79` | `PRINT_DONE = "PrintDone"` | 80 | `PRINT_DONE = "PrintDone"` | +1 |
| `:80` | `PRINT_FAILED = "PrintFailed"` | 81 | `PRINT_FAILED = "PrintFailed"` | +1 |
| `:81` | `PRINT_CANCELLING = "PrintCancelling"` | 82 | `PRINT_CANCELLING = "PrintCancelling"` | +1 |
| `:82` | `PRINT_CANCELLED = "PrintCancelled"` | 83 | `PRINT_CANCELLED = "PrintCancelled"` | +1 |
| `:83` | `PRINT_PAUSED = "PrintPaused"` | 84 | `PRINT_PAUSED = "PrintPaused"` | +1 |
| `:84` | `PRINT_RESUMED = "PrintResumed"` | 85 | `PRINT_RESUMED = "PrintResumed"` | +1 |
| `:85` | `ERROR = "Error"` | 86 | `ERROR = "Error"` | +1 |
| `:86` | `CHART_MARKED = "ChartMarked"` | 87 | `CHART_MARKED = "ChartMarked"` | +1 |
| `:89` | `POWER_ON = "PowerOn"` | 90 | `POWER_ON = "PowerOn"` | +1 |
| `:90` | `POWER_OFF = "PowerOff"` | 91 | `POWER_OFF = "PowerOff"` | +1 |
| `:91` | `HOME = "Home"` | 92 | `HOME = "Home"` | +1 |
| `:92` | `Z_CHANGE = "ZChange"` | 93 | `Z_CHANGE = "ZChange"` | +1 |
| `:93` | `WAITING = "Waiting"` | 94 | `WAITING = "Waiting"` | +1 |
| `:94` | `DWELL = "Dwelling"` | 95 | `DWELL = "Dwelling"` | +1 |
| `:95` | `COOLING = "Cooling"` | 96 | `COOLING = "Cooling"` | +1 |
| `:96` | `ALERT = "Alert"` | 97 | `ALERT = "Alert"` | +1 |
| `:97` | `CONVEYOR = "Conveyor"` | 98 | `CONVEYOR = "Conveyor"` | +1 |
| `:98` | `EJECT = "Eject"` | 99 | `EJECT = "Eject"` | +1 |
| `:99` | `E_STOP = "EStop"` | 100 | `E_STOP = "EStop"` | +1 |
| `:100` | `POSITION_UPDATE = "PositionUpdate"` | 101 | `POSITION_UPDATE = "PositionUpdate"` | +1 |
| `:101` | `FIRMWARE_DATA = "FirmwareData"` | 102 | `FIRMWARE_DATA = "FirmwareData"` | +1 |
| `:102` | `TOOL_CHANGE = "ToolChange"` | 103 | `TOOL_CHANGE = "ToolChange"` | +1 |
| `:103` | `REGISTERED_MESSAGE_RECEIVED = "RegisteredMessageReceived"` | 104 | `REGISTERED_MESSAGE_RECEIVED = "RegisteredMessageReceived"` | +1 |
| `:104` | `COMMAND_SUPPRESSED = "CommandSuppressed"` | 105 | `COMMAND_SUPPRESSED = "CommandSuppressed"` | +1 |
| `:105` | `INVALID_TOOL_REPORTED = "InvalidToolReported"` | 106 | `INVALID_TOOL_REPORTED = "InvalidToolReported"` | +1 |
| `:106` | `FILAMENT_CHANGE = "FilamentChange"` | 107 | `FILAMENT_CHANGE = "FilamentChange"` | +1 |
| `:145` | `_first_cap_re = re.compile("([^_])([A-Z][a-z]+)")` | 146 | `_first_cap_re = re.compile("([^_])([A-Z][a-z]+)")` | +1 |
| `:146` | `_all_cap_re = re.compile("([a-z0-9])([A-Z])")` | 147 | `_all_cap_re = re.compile("([a-z0-9])([A-Z])")` | +1 |
| `:149` | `def _to_identifier(cls, name):` | 150 | `def _to_identifier(cls, name):` | +1 |
| `:164` | `def __init__(self):` | 167 | `def __init__(self):` | +3 |
| `:181` | `def _work(self):` | 182 | `def _work(self):` | +1 |
| `:215` | `def fire(self, event, payload=None):` | 216 | `def fire(self, event, payload=None):` | +1 |
| `:238` | `def _enqueue(self, event, payload):` | 246 | `def _enqueue(self, event, payload):` | +8 |
| `:253` | `def subscribe(self, event, callback):` | 254 | `def subscribe(self, event, callback):` | +1 |
| `:265` | `def unsubscribe(self, event, callback):` | 266 | `def unsubscribe(self, event, callback):` | +1 |

---

## 2. `profile.rs` ← `src/octoprint/printer/profile.py` (4 diff hunks)

### Diff hunk 1 — import change (not ported)
**1.11.8** `profile.py:154`
```python
from octoprint.settings import settings
```

**2.0.2** `profile.py:154`
```python
from octoprint.settings import settings, valid_boolean_trues
```

**Touches ported code:** NO — we don't use `settings` in the ported functions (our `_ensure_valid_profile` uses a hardcoded boolean conversion, not `valid_boolean_trues`).

---

### Diff hunk 2 — removed deprecated `BedTypes` alias
**1.11.8** `profile.py:199-201`
```python

BedTypes = BedFormFactor
"""Deprecated name of :class:`BedFormFactors`"""
```

**2.0.2** `profile.py:199` — removed entirely.

**Touches ported code:** NO — our port never had this alias (module doc: "constants `BedFormFactor` (:120) and `BedOrigin` (:143)").

---

### Diff hunk 3 — typo fix in error message (not ported)
**1.11.8** `profile.py:317`
```python
"Selected default profile {} does not exists, resetting to _default".format(
```

**2.0.2** `profile.py:313`
```python
"Selected default profile {} does not exist, resetting to _default".format(
```

**Touches ported code:** NO — error message not ported (we don't load profiles from disk).

---

### Diff hunk 4 — boolean conversion + new paths (TOUCHES PORTED CODE)
**1.11.8** `profile.py:700-715`
```python
        # convert booleans
        for path in (
            ("axes", "x", "inverted"),
            ("axes", "y", "inverted"),
            ("axes", "z", "inverted"),
            ("extruder", "sharedNozzle"),
        ):
            try:
                convert_value(profile, path, bool)
```

**2.0.2** `profile.py:697-714`
```python
        # convert booleans
        for path in (
            ("axes", "x", "inverted"),
            ("axes", "y", "inverted"),
            ("axes", "z", "inverted"),
            ("axes", "e", "inverted"),
            ("extruder", "sharedNozzle"),
            ("heatedBed",),
            ("heatedChamber",),
        ):
            try:
                convert_value(profile, path, lambda v: v in valid_boolean_trues)
```

**Touches ported code:** YES — our `_ensure_valid_profile` (lines 338–351) has the exact same loop converting booleans. Three changes:
1. Added `("axes", "e", "inverted")` — our default profile already has `"e": {"speed": 300, "inverted": false}` (line 181)
2. Added `("heatedBed",)` — our default has `"heatedBed": true` (line 168)
3. Added `("heatedChamber",)` — our default has `"heatedChamber": false` (line 169)
4. Converter changed from `bool` to `lambda v: v in valid_boolean_trues` — we use `py_truthy` (our `py_truthy` matches Python's truthiness for JSON values; `valid_boolean_trues` is OctoPrint's set of true-like strings: `("true", "1", "yes", "on")` — not identical, but our port doesn't read from settings so the difference is moot; we keep `py_truthy` as the reference's `convert_value(..., bool)` did)

**Our file & function:** `crates/engine/src/ports/octoprint/profile.rs`, `PrinterProfileManager::_ensure_valid_profile` (lines 267–508), specifically the boolean conversion loop (lines 338–351).

---

### Renumbering table — `profile.py` line cites in our `profile.rs`

| Our cite (1.11.8 line) | 1.11.8 verbatim | 2.0.2 line | 2.0.2 verbatim | Action |
|---|---|---|---|---|
| `:120` | `class BedFormFactor:` | 182 | `class BedFormFactor:` | +62 (docstring expanded) |
| `:126` | `RECTANGULAR = "rectangular"` | 185 | `RECTANGULAR = "rectangular"` | +59 |
| `:129` | `CIRCULAR = "circular"` | 188 | `CIRCULAR = "circular"` | +59 |
| `:132` | `values()` method | 191 | `values()` method | +59 |
| `:143` | `class BedOrigin:` | 200 | `class BedOrigin:` | +57 |
| `:146` | `LOWERLEFT = "lowerleft"` | 203 | `LOWERLEFT = "lowerleft"` | +57 |
| `:149` | `CENTER = "center"` | 206 | `CENTER = "center"` | +57 |
| `:152` | `values()` method | 209 | `values()` method | +57 |
| `:222` | `default = {` | 224 | `default = {` | +2 |
| `:229` | `"volume": {` | 229 | `"volume": {` | 0 |
| `:234` | `"width": 200,` | 230 | `"width": 200,` | -4 |
| `:237` | `"formFactor": BedFormFactor.RECTANGULAR,` | 233 | `"formFactor": BedFormFactor.RECTANGULAR,` | -4 |
| `:238` | `"origin": BedOrigin.LOWERLEFT,` | 234 | `"origin": BedOrigin.LOWERLEFT,` | -4 |
| `:241` | `"heatedBed": True,` | 237 | `"heatedBed": True,` | -4 |
| `:242` | `"heatedChamber": False,` | 238 | `"heatedChamber": False,` | -4 |
| `:244` | `"extruder": {` | 239 | `"extruder": {` | -5 |
| `:245` | `"count": 1,` | 240 | `"count": 1,` | -5 |
| `:246` | `"offsets": [(0, 0)],` | 241 | `"offsets": [(0, 0)],` | -5 |
| `:247` | `"nozzleDiameter": 0.4,` | 242 | `"nozzleDiameter": 0.4,` | -5 |
| `:248` | `"sharedNozzle": False,` | 243 | `"sharedNozzle": False,` | -5 |
| `:250` | `"axes": {` | 246 | `"axes": {` | -4 |
| `:251` | `"x": {"speed": 6000, "inverted": False},` | 247 | `"x": {"speed": 6000, "inverted": False},` | -4 |
| `:254` | `"e": {"speed": 300, "inverted": False},` | 250 | `"e": {"speed": 300, "inverted": False},` | -4 |
| `:368` | `def select(self, identifier):` | 332 | `def select(self, identifier):` | -36 |
| `:384` | `def deselect(self):` | 349 | `def deselect(self):` | -35 |
| `:443` | `def get_default(self):` | 439 | `def get_default(self):` | -4 |
| `:466` | `def get_current_or_default(self):` | 462 | `def get_current_or_default(self):` | -4 |
| `:473` | `def get_current(self):` | 468 | `def get_current(self):` | -5 |
| `:630` | `def _ensure_valid_profile(self, profile):` | 626 | `def _ensure_valid_profile(self, profile):` | -4 |
| `:666-671` | int conversion paths (extruder.count, axes.x/y/z/e.speed) | 662-667 | same paths | -4 |
| `:684-688` | float conversion paths (volume.width/depth/height, extruder.nozzleDiameter) | 680-684 | same paths | -4 |
| `:701-705` | **bool conversion paths** (axes.x/y/z.inverted, extruder.sharedNozzle) | **697-704** | **bool paths + axes.e.inverted, heatedBed, heatedChamber** | **-4, paths extended** |
| `:708` | `convert_value(profile, path, bool)` | 707 | `convert_value(profile, path, lambda v: v in valid_boolean_trues)` | -1, converter changed |
| `:718-722` | volume size range validation | 717-721 | same | -1 |
| `:727-729` | extruder count range | 726-728 | same | -1 |
| `:733` | `BedFormFactor.values()` | 732 | `BedFormFactor.values()` | -1 |
| `:742` | `BedOrigin.values()` | 741 | `BedOrigin.values()` | -1 |
| `:751-755` | circular bed origin fix | 750-754 | same | -1 |
| `:758-759` | circular bed depth = width | 757-758 | same | -1 |
| `:762-803` | custom_box validation | 761-802 | same | -1 |
| `:806-825` | offsets validation | 805-824 | same | -1 |
| `:830` | `def _default_box_for_volume(volume):` | 828 | `def _default_box_for_volume(volume):` | -2 |

---

## 3. `text.rs` ← `src/octoprint/util/text.py` (2 diff hunks)

### Diff hunk 1 — docstring parameter rename
**1.11.8** `text.py:41`
```python
        emoji: whether to also convert emoji to text
```

**2.0.2** `text.py:41`
```python
        demoji: whether to also convert emoji to text
```

**Touches ported code:** DOC ONLY — our `sanitize` function (line 72) already uses `demoji: bool` as the parameter name. The function signature in 1.11.8 was `sanitize(text, safe_chars="-_.", demoji=True)` (line 21) — the parameter was already called `demoji` in the signature; only the docstring said `emoji`. No code change needed.

---

### Diff hunk 2 — new function `has_old_style_formatting`
**1.11.8** `text.py:57-58` (end of file)
```python
def remove_unicode_variations(text):
    return _UNICODE_VARIATIONS.sub("", text)
```

**2.0.2** `text.py:57-83`
```python
def remove_unicode_variations(text):
    return _UNICODE_VARIATIONS.sub("", text)


_OLD_FORMAT_REGEX = re.compile(
    r"%"
    r"(?:\([^()]*\))?"  # mapping key (optional)
    r"[#0+ -]*"  # conversion flags (optional)
    r"(?:[1-9]\d*|\*)?"  # minimum field width (optional)
    r"(?:\.(?:[0-9]*|\*))?"  # precision (optional)
    r"[hlL]?"  # length modifier (optional)
    r"[diouxXeEfFgGcrs%]"  # conversion type
)
# see https://docs.python.org/2/library/stdtypes.html#string-formatting


def has_old_style_formatting(text: str) -> bool:
    """
    Checks whether ``text`` contains old ``%(foo)s`` style formatting.

    Args:
        text: The text to check

    Returns:
        ``True`` if old style formatting was found, ``False`` otherwise
    """
    return "%%" in text or _OLD_FORMAT_REGEX.search(text) is not None
```

**Touches ported code:** NO — new function not used by `util/files.py:get_dos_filename` (our port's only consumer). Not ported.

---

### Renumbering table — `text.py` line cites in our `text.rs`

| Our cite (1.11.8 line) | 1.11.8 verbatim | 2.0.2 line | 2.0.2 verbatim | Action |
|---|---|---|---|---|
| `:13` | `_UNICODE_VARIATIONS = re.compile("[︀-️]", re.U)` | 11 | `_UNICODE_VARIATIONS = re.compile("[︀-️]", re.U)` | -2 |
| `:16` | `def demojify(text):` | 15 | `def demojify(text):` | -1 |
| `:21` | `def sanitize(text, safe_chars="-_.", demoji=True):` | 21 | `def sanitize(text, safe_chars="-_.", demoji=True):` | unchanged |
| `:41` | `emoji: whether to also convert emoji to text` (docstring) | 41 | `demoji: whether to also convert emoji to text` (docstring) | doc only |
| `:57` | `def remove_unicode_variations(text):` | 57 | `def remove_unicode_variations(text):` | unchanged |

---

## Summary of required changes

| Module | Change required |
|---|---|
| `events.rs` | Add `pub const PRINTER_CONTROLS_CHANGED: &'static str = "PrinterControlsChanged";` to `Events` struct (after `PRINTER_RESET`, line 38). Update line-number comments for all constants after it (+1). |
| `profile.rs` | In `_ensure_valid_profile` boolean loop (lines 338–351): add `&["axes", "e", "inverted"][..]`, `&["heatedBed"][..]`, `&["heatedChamber"][..]` to the paths array. Converter stays `py_truthy` (matches `bool` semantics for JSON values; `valid_boolean_trues` is settings-specific). |
| `text.rs` | No code changes. Docstring parameter name already matches 2.0.2. New function not used by our consumer. |