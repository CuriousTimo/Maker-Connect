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