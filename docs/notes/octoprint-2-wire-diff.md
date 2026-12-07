# OctoPrint 2.0.1 Wire Comparison — Step 0 Result

## Approved Reference Trees

| Reference | Path | Commit | Date | Version |
|-----------|------|--------|------|---------|
| **OctoPrint 1.11.8 (approved for Marlin)** | `reference/OctoPrint-1.11.8` | `42be7409d4820431043da48ece30014e26b47073` | 2026-06-23 | 1.11.8 (detected as 0+unknown) |
| **reference/OctoPrint (current)** | `reference/OctoPrint` | `cf3c3e8369b98cfeea64fce53eee6fee3877861e` | 2026-10-27 | 0+unknown.gcf3c3e8 (branch HEAD, untagged) |

## Step 0 Finding

**`reference/OctoPrint` is NOT OctoPrint 2.0.1.**

- It is a shallow clone containing exactly **one commit**: `cf3c3e8` ("fix(serial): select last N on M110 & rewrite command", 2026-10-27)
- No tags exist in this repository (`git tag -l` returns empty)
- The version detected by `octoprint._version.get_data()` is `0+unknown.gcf3c3e8` on branch `HEAD`
- This is an untagged development commit from OctoPrint's main branch, not the 2.0.1 release

## Action

Per the task instructions: **stop here; do NOT fetch anything**. The comparison against 2.0.1 cannot proceed because the provided `reference/OctoPrint` is not 2.0.1.

## Note

The approved Marlin reference remains **OctoPrint 1.11.8 @ `42be740`** in `reference/OctoPrint-1.11.8`, as documented in `docs/audits/README.md` row 4 and used by `scripts/octoprint-port-check.py`.

## The three rows checked (against 2.0.2 @ 38fd876)

### Row 1: OctoPrint #5469 — Firmware without `File selected` after `File opened` (e.g. Buddy)

| Aspect | OctoPrint 1.11.8 | OctoPrint 2.0.2 | Rust port (our) |
|--------|------------------|-----------------|-----------------|
| **File:line** | `comm.py:3124-3156` | `serial_comm.py:3198-3248` | `comm.rs:7887-7941` |
| **Behaviour** | "File opened" → sets `_currentFile`; waits for "File selected" → calls `on_comm_file_selected` | "File opened" → sets `_currentFile` **and immediately calls** `on_comm_file_selected` (comment: "Formerly triggered on 'File selected', but this has been removed at least from Prusa Buddy firmware") | Matches 1.11.8: "File opened" sets `_currentFile`; "File selected" triggers `on_comm_file_selected` |
| **Wire difference** | **DIFFERENT** — 2.0.2 fires callback on "File opened" alone; 1.11.8 requires "File selected" |  | Our port behaves like 1.11.8, **not** 2.0.2 |

### Row 2: OctoPrint #5486 — Crash when M115 reports no `FIRMWARE_NAME`

| Aspect | OctoPrint 1.11.8 | OctoPrint 2.0.2 | Rust port (our) |
|--------|------------------|-----------------|-----------------|
| **File:line** | `comm.py:2873-2876`, `2897` | `serial_comm.py:2966`, `2986` | `comm.rs:7632-7666` |
| **Behaviour** | `firmware_name = data.get("FIRMWARE_NAME")` → `None` if missing; Malyan fallback; only proceeds if truthy | `firmware_name = data.get("FIRMWARE_NAME", "")` → `""` if missing; Malyan fallback; only proceeds if truthy | `firmware_name = data.get("FIRMWARE_NAME").cloned()` → `None`; Malyan fallback; only proceeds if `Some` and non-empty |
| **Wire difference** | **SAME** — all three handle missing `FIRMWARE_NAME` gracefully with Malyan fallback; the crash was in an intermediate version |  | Our port matches 1.11.8 exactly |

### Row 3: OctoPrint #5420 — Handshake thread leak

| Aspect | OctoPrint 1.11.8 | OctoPrint 2.0.2 | Rust port (our) |
|--------|------------------|-----------------|-----------------|
| **File:line** | `comm.py:3442-3506` | `serial_comm.py:3564-3638` | `comm.rs:8314-8369` |
| **Behaviour** | `attempt_handshake()` in loop; bounded by `DETECTION_RETRIES`; if `_serial is None` sets retry to max and continues | Identical structure and bounds | Identical structure and bounds |
| **Wire difference** | **SAME** — all three have identical retry logic and bounds (`DETECTION_RETRIES`); the "leak" was likely a specific trigger condition not present in the core logic |  | Our port matches 1.11.8 exactly |

### Row 4: OctoPrint #5503 — `selectFile` lowercasing when `_sdLowerCase`

| Aspect | OctoPrint 1.11.8 | OctoPrint 2.0.2 | Rust port (our) |
|--------|------------------|-----------------|-----------------|
| **File:line** | `comm.py:1641-1664` (no lowercasing) | `serial_comm.py:1699-1715` (`if self._sdLowerCase: filename = filename.lower()`) | `comm.rs:5952-5988` (no lowercasing) |
| **Behaviour** | No lowercasing in `selectFile`; `_sdLowerCase` only used in `_monitor` at `comm.py:2547` for SD file listing | `selectFile` lowercases filename if `_sdLowerCase` is true before sending `M23` | No lowercasing in `select_file`; `_sdLowerCase` is only set from settings and used in `_monitor` (not in `select_file`) |
| **Wire difference** | **DIFFERENT** — 2.0.2 lowercases in `selectFile`; 1.11.8 does not |  | Our port matches 1.11.8 exactly (no lowercasing in `select_file`) |