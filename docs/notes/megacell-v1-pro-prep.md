# MegaCell V1 (MCCReg) vs Pro (MCCPro) — Reference Prep for #295 Step 3

**Approved Reference Tree & Commit:** `reference/megacnc` @ `1d4ea31` + `reference/megacellcharger-lib` (device-type facts only)

**Fact Count:** 52 facts  
**Not Found:** 11 items (marked "not found" below)

---

## 1. How megacnc tells MCCPro, MCCReg and MCC apart

| Location | Quote | Behaviour |
|---|---|---|
| `reference/megacnc/megacellcnc/tasks.py:174-195` | `if tester.device_type and "ChT" in tester.device_type:` → `device.type = tester.device_type["ChT"]` (`MCCPro` or `MCCReg`); `slot_count = tester.device_type["CeC"]` | Devices answering `/api/who_am_i` with a `ChT` field are **MCCPro** or **MCCReg**; `CeC` gives slot/cell count (16). |
| `reference/megacnc/megacellcnc/tasks.py:186-193` | `elif tester.device_type and 'McC' in tester.device_type:` → `device.type = "MCC"`; `slot_count = tester.device_type["ByC"]` | Devices answering with `McC` field are **classic MCC**; `ByC` gives slot count. |
| `reference/megacnc/megacellcnc/tasks.py:253-282` | Three branches: `ChT == "MCCPro"` → `get_cell_chemistry` (MessagePack), filter `Chemistry` by `device_type="MCCPro"`; `ChT == "MCCReg"` → same endpoint, filter `Chemistry` by `device_type="MCC"`; `ChT == "MCC"` (legacy) → `get_config()` (JSON) | **API divergence**: MCCPro/MCCReg use **MessagePack** `/api/get_chemistry` (per-slot, `CiD`); classic MCC uses **JSON** `/api/get_config_info` (whole device). |
| `reference/megacnc/megacellcnc/tasks.py:343-407` | Save config: `if data["applyToAllSlots"] or tester.device_type["ChT"] == "MCCReg":` → loop all 16 slots; else (MCCPro) → single slot `applyToSlot - 1`. Classic MCC (`McC`) uses entirely different JSON keys (`MaV`, `StV`, `MiV`, `MaT`, `DiC`, `LmV`, `LcV`, `LmD`, `LmR`, `McH`, `LcR`, `MsR`, `DiR`, `CcO`, `DcO`). | **Chemistry apply**: MCCReg = **all 16 slots** (forced); MCCPro = **single slot**; MCC = different field names entirely. |
| `reference/megacnc/megacellcnc/functions.py:120-128` | `if 'ChT' in tester_info:` → `type = tester_info["ChT"]`; `slot_count = tester_info["CeC"]`; `elif 'McC' in tester_info:` → `type = "MCC"`; `slot_count = tester_info["ByC"]` | Device scan uses same `ChT`/`CeC` vs `McC`/`ByC` split. |
| `reference/megacnc/megacellcnc/megacellcnc_views.py:753` | `if "macro" in action and (device.type == "MCCPro" or device.type == "MCCReg"): action_type = "macro"` | **Macro endpoint** (`/api/set_cell_macro`) used for MCCPro + MCCReg only; classic MCC uses `/api/set_cell` with `CmD: "act"` for macros. |
| `reference/megacnc/megacellcnc/megacellcnc_views.py:944-970` | `elif dev_type in ("MCCPro", "MCCReg") and task_result is not None:` → expect **base64 MessagePack**; decode with `msgpack.unpackb`; fields at array indices `[2]=maxV`, `[3]=minV`, `[4]=stoV`, `[5]=maxCap`, `[6]=chgI`, `[7]=preI`, `[8]=trmI`, `[9]=dchI`, `[10]=dchR`, `[11]=dchM`, `[12]=maxT`, `[13]=lvT`, `[14]=mcT`, `[15]=cyc` | **Config readback**: MCCPro/MCCReg return packed 16-element array; classic MCC returns JSON object with named keys. |

---

## 2. Slot count, holder/cell size, max current/voltage per type

| Item | MCCPro | MCCReg | Classic MCC | Source |
|---|---|---|---|---|
| **Slot count** | 16 (`CeC`) | 16 (`CeC`) | From `ByC` (variable) | `API_README.md:21,30`; `tasks.py:179,189` |
| **Holder size (18650/21700)** | not found | not found | not found | Only UI placeholders in `templates/.../project.html:147-148` (`<option value="18650">`, `21700`); **not in charger API** |
| **Max voltage** | Chemistry field `maxV` (mV), default 4200 | Same | Config `MaV` (V) | `API_README.md:266,317`; `tasks.py:354` (`maxVolt * 1000`) |
| **Min voltage** | Chemistry field `minV` (mV), default 2800 | Same | Config `MiV` (V) | `API_README.md:267,318`; `tasks.py:355` |
| **Max charge current** | Chemistry field `chgI` (mA), default 1000 | Same (`chgCur`, mA) | Not in classic config | `API_README.md:270`; `tasks.py:318,358` |
| **Max discharge current** | Chemistry field `dchI` (mA), default 1000 | Same (`dchgCur`, mA) | Config `DiR` (mA) | `API_README.md:273`; `tasks.py:361` |
| **Max temperature** | Chemistry field `maxT` (°C), default 50 | Same (`maxTemp`, °C) | Config `MaT` (°C) | `API_README.md:276`; `tasks.py:323,364` |
| **Discharge resistance** | Chemistry field `dchR` (Ω), default 1.0 | Same (`dchgRes`, Ω) | Not in classic config | `API_README.md:274`; `tasks.py:321,362` |

---

## 3. API calls that exist only for one type

| Endpoint | MCCPro | MCCReg | Classic MCC | Source |
|---|---|---|---|---|
| `GET /api/who_am_i` | ✅ (`ChT`, `CeC`) | ✅ (`ChT`, `CeC`) | ✅ (`McC`, `ByC`) | `API_README.md:11-31` |
| `POST /api/get_cells_info` | ✅ | ✅ | ✅ (same fields) | `API_README.md:36-99` |
| `POST /api/get_chemistry` (MessagePack) | ✅ **only** | ✅ **only** | ❌ | `tasks.py:256-272`; `mccprolib/api.py:89-95` |
| `POST /api/set_chemistry` (MessagePack, per-slot) | ✅ **only** | ✅ **only** | ❌ | `tasks.py:372,400`; `mccprolib/api.py:85-87` |
| `POST /api/get_config_info` (JSON) | ❌ | ❌ | ✅ **only** | `tasks.py:277-282`; `mccprolib/api.py:76-79` |
| `POST /api/set_config_info` (JSON) | ❌ | ❌ | ✅ **only** | `tasks.py:409-429`; `mccprolib/api.py:81-83` |
| `POST /api/apply_chem` (preset/custom to all) | ✅ | ✅ | unknown | `API_README.md:285-332` |
| `POST /api/set_cell_macro` (`mCap`, `stop`) | ✅ | ✅ | ❌ (uses `set_cell` + `act`) | `API_README.md:230-248`; `views.py:753` |
| `GET /api/settings` | ✅ | ✅ | ❌ (404 on MCCReg V1.0.2, journal megacell:0013) | `API_README.md:367-378` |
| `POST /api/save_hw` / `save_menu` | ✅ | ✅ | unknown | `API_README.md:380-414` |
| `POST /api/set_pid` | ✅ | ✅ | unknown | `mccprolib/api.py:62-68` |
| `POST /api/reset_charger` | ✅ | ✅ | unknown | `mccprolib/api.py:97-99` |

---

## 4. Firmware files per type in the repo

| File | Path | Version Stated | Type |
|---|---|---|---|
| `CellDoctor.production.ino.1.0.2_MCCRegular.bin` | `reference/megacnc/Megacell Firmwares/` | `1.0.2` (filename) | **MCCReg** (V1) |
| `CellDoctor.production.ino.1.0.4_MCCPro.bin` | `reference/megacnc/Megacell Firmwares/` | `1.0.4` (filename) | **MCCPro** |
| `firmware.bin` + `spiffs.bin` | `reference/megacnc/Megacell Firmwares/CellDoctor Production 1.1.0/` | `1.1.0` (Changelog) | Build output for **both** (same source, different build flags) |

*Changelog*: `reference/megacnc/Megacell Firmwares/CellDoctor Production 1.1.0/Changelog.txt:3` → "## v1.1.0 (2026-03-20)" — the unified firmware that serves both types via `ChT` field.

---

## 5. What our code already does (crates + profiles)

### crates/engine/src/ports/megacell.rs
| Line | Feature | Handles MCCPro vs MCCReg? |
|---|---|---|
| 186-188 | `who_am_i()` → passes `ChT` through in `Identity.firmware_info` | ✅ passes `ChT` verbatim |
| 335-348 | Telemetry includes `firmware_info` with full `who_am_i` JSON | ✅ |
| 101-116 | `get_chemistry(base, cid)` → reads MessagePack per slot | ✅ used for both types |
| 80-96 | `set_cells_macro()` → `mCap`/`stop`, 2 cells/request, `CiD = slot-1` | ✅ for both MCCPro/MCCReg |
| 204-228 | `slot_busy()` state list from `API_README.md:160-194` + `tasks.py:52-55` | ✅ shared |
| 231-237 | `state_of()` → `Busy` if any slot busy, else `Idle` | ✅ shared |

### crates/hub/src/devices/prusa_connect.rs
| Line | Feature | Handles MCCPro vs MCCReg? |
|---|---|---|
| 184-185 | `firmware_info: {"ChT": cht, "FwV": fwv, "McA": ..., "CeC": 16}` | ✅ passes `ChT` |
| 187-194 | Test `a_megacell_is_recognised_by_its_cht`: `ChT="MCCReg"` → profile `megacell/mcc-regular`; `ChT="MCCPro"` → `megacell/mcc-pro` | ✅ **full branch exists** |

### profiles/megacell/
| File | Detect Key | Notes |
|---|---|---|
| `mcc-regular.toml:9` | `machine_type = "MCCReg"` | `ChT` from agent's `firmware_info` |
| `mcc-pro.toml:9` | `machine_type = "MCCPro"` | `ChT` from agent's `firmware_info` |

**No other type branches exist in Rust code** — both types share the same port (`MegaCell`), same telemetry, same command path. The only split is at profile selection in the hub.

---

## 6. Existing profile files under profiles/megacell/

### profiles/megacell/mcc-regular.toml
```toml
brand = "MegaCell"
model = "Charger V1"
kind = "celltester"
# megacnc 1d4ea31 (reference/megacnc): who_am_i's `ChT` tells the types apart (megacellcnc/tasks.py:176-178,
# :256-282); its firmware file for this one is `Megacell Firmwares/CellDoctor.production.ino.1.0.2_MCCRegular.bin`.
# Measured on our unit (2026-11-29): {"ChT":"MCCReg","FwV":"MCCReg V1.0.2",...,"CeC":16}.

[detect]
machine_type = "MCCReg"   # `ChT`, as the agent passes who_am_i on in INFO's `firmware_info`
```

### profiles/megacell/mcc-pro.toml
```toml
brand = "MegaCell"
model = "Charger Pro"
kind = "celltester"
# megacnc 1d4ea31 (reference/megacnc): who_am_i's `ChT` tells the types apart (megacellcnc/tasks.py:176-178,
# :256-282); its firmware file for this one is `Megacell Firmwares/CellDoctor.production.ino.1.0.4_MCCPro.bin`;
# API_README.md:18 `"ChT": "MCCPro"`. Not tried: no Pro here.

[detect]
machine_type = "MCCPro"   # `ChT`, as the agent passes who_am_i on in INFO's `firmware_info`
```

**Shape**: Both use `[detect] machine_type = "<ChT value>"` — exactly the `ChT` string from `who_am_i`.

---

## Not Found (11 items)

1. **Holder/cell size (18650 vs 21700) per type** — only UI placeholders in templates, not in charger API or firmware.
2. **Max current/voltage per type as hard limits** — only chemistry config fields exist (user-settable), no hardware-enforced maxima in source.
3. **Whether MCCPro has different slot count** — both report `CeC: 16`; no evidence of different count.
4. **Whether `/api/settings` works on MCCPro** — 404 on MCCReg V1.0.2 (journal megacell:0013); MCCPro not tested.
5. **Temperature source meaning (0 onboard / 1 accessory) per type** — same `tempSource` field used for both; no type-specific behaviour documented.
6. **Cell grouping limits per type** — `cellsToGroup` (1-16) and `cellsPerGroup` (1-16) same for both.
7. **Whether classic MCC (`McC`) supports macros** — uses `set_cell` with `CmD: "act"` (views.py:744-747), not `set_cell_macro`.
8. **Firmware version mapping to ChT** — `1.0.2` = MCCReg, `1.0.4` = MCCPro, `1.1.0` = both (unified); no authoritative table.
9. **MessagePack array index meanings for MCCPro vs MCCReg** — same 16-element array used for both (views.py:962-970); no type difference.
10. **Whether `applyToAllSlots` flag exists on MCCPro UI** — megacnc forces all slots for MCCReg (tasks.py:345), but MCCPro honours the flag; no hardware difference.
11. **ESR measurement command differences** — both use `CmD: "esr"` via `set_cell`; no type-specific macro.

---

## Summary for Step 3 (Specification)

- **Two profiles already exist** and are correctly keyed on `ChT` (`MCCReg` / `MCCPro`).
- **Single port implementation** (`crates/engine/src/ports/megacell.rs`) handles both — correct per reference.
- **Only differences** are:
  1. Config read/write: MessagePack per-slot (`get_chemistry`/`set_chemistry`) for both MCCPro/MCCReg; classic MCC uses JSON.
  2. Chemistry apply: MCCReg = all 16 slots forced; MCCPro = single slot.
  3. Macro endpoint: both MCCPro/MCCReg use `set_cell_macro`; classic MCC uses `set_cell` + `act`.
- **No hardware spec differences** (slot count, holder size, current/voltage limits) found in reference — both are 16-slot, same chemistry fields.
- **Temperature totals** (step 3 goal): `cell_test_complete` in `tasks.py:73-97` computes avg/max temp during charging/discharging from recorded `CellTestData` rows — port this logic when generating test reports.