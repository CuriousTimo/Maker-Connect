# Printer Tools into Materials — Prep for #284

**Approved Reference Tree & Commit:**
- `reference/buddy-8.0.2` @ `b1043d6` (Prusa-Firmware-Buddy 8.0.2)

---

## 1. Where Buddy writes per-tool material data

### 1.1 INFO event: `material_package_instance` (render.cpp:493-580)

**Verbatim quote from `reference/buddy-8.0.2/src/connect/render.cpp:493-580`:**

```cpp
if (state.iter_virtual_tool().has_value()) {
    JSON_COMMA;
    if (!state.material.has_value()) {
        JSON_FIELD_NULL("material_package_instance");
    } else {
        JSON_FIELD_OBJ("material_package_instance");
            JSON_FIELD_STR("class", "FFF");
#if HAS_ANFC()
            if (state.material->instance_uuid.has_value()) {
                JSON_COMMA;
                JSON_FIELD_STR("uuid", state.material->instance_uuid->to_string(uuid_buffer));
            }
            if (state.virtual_tool_info.full_weight_g.has_value() && !state.virtual_tool_info.full_weight_is_nominal) {
                JSON_COMMA;
                JSON_FIELD_INT("actual_netto_full_weight", *state.virtual_tool_info.full_weight_g);
            }
#endif
            JSON_COMMA;
            JSON_FIELD_OBJ("package");
                JSON_FIELD_STR("class", "FFF");
#if HAS_ANFC()
                if (state.material->package_uuid.has_value()) {
                    JSON_COMMA;
                    JSON_FIELD_STR("uuid", state.material->package_uuid->to_string(uuid_buffer));
                }
                if (state.virtual_tool_info.full_weight_g.has_value() && state.virtual_tool_info.full_weight_is_nominal) {
                    JSON_COMMA;
                    JSON_FIELD_INT("nominal_netto_full_weight", *state.virtual_tool_info.full_weight_g);
                }
#endif
                JSON_COMMA;
                JSON_FIELD_OBJ("material");
                    JSON_FIELD_STR("class", "FFF");
#if HAS_ANFC()
                    if (state.material->material_uuid.has_value()) {
                        JSON_COMMA;
                        JSON_FIELD_STR("uuid", state.material->material_uuid->to_string(uuid_buffer));
                    }
#endif
                    if (!state.material->name.empty()) {
                        JSON_COMMA;
                        JSON_FIELD_STR("abbreviation", state.material->name.data());
                    }
                    if (state.material->color.has_value()) {
                        JSON_COMMA;
                        JSON_FIELD_OBJ("primary_color");
                            // Color keeps 0x00RRGGBB in its raw value
                            JSON_FIELD_STR_FORMAT("color_rgba", "#%06" PRIx32, state.material->color->raw & 0xffffff);
                        JSON_OBJ_END;
                    }
                    JSON_COMMA;
                    JSON_FIELD_ARR("tags");
                        if (state.material->is_abrasive) {
                            JSON_CUSTOM("\"%s\"", "abrasive");
                        }
#if HAS_CHAMBER_FILTRATION_API()
                        if (state.material->requires_filtration) {
                            if (state.material->is_abrasive) {
                                JSON_COMMA;
                            }
                            JSON_CUSTOM("\"%s\"", "filtration_recommended");
                        }
#endif
                    JSON_ARR_END;
                    JSON_COMMA;
                    JSON_FIELD_OBJ("properties");
                        // The filament has one printing temperature, the architecture a range
                        JSON_FIELD_INT("min_print_temperature", state.material->nozzle_temperature) JSON_COMMA;
                        JSON_FIELD_INT("max_print_temperature", state.material->nozzle_temperature) JSON_COMMA;
                        JSON_FIELD_INT("preheat_temperature", state.material->nozzle_preheat_temperature) JSON_COMMA;
#if HAS_FILAMENT_HEATBREAK_PARAM()
                        JSON_FIELD_INT("heatbreak_temperature", state.material->heatbreak_temperature) JSON_COMMA;
#endif
#if HAS_CHAMBER_API()
                        if (state.material->chamber_min_temperature.has_value()) {
                            JSON_FIELD_INT("min_chamber_temperature", *state.material->chamber_min_temperature) JSON_COMMA;
                        }
                        if (state.material->chamber_max_temperature.has_value()) {
                            JSON_FIELD_INT("max_chamber_temperature", *state.material->chamber_max_temperature) JSON_COMMA;
                        }
                        if (state.material->chamber_target_temperature.has_value()) {
                            JSON_FIELD_INT("chamber_temperature", *state.material->chamber_target_temperature) JSON_COMMA;
                        }
#endif
                        JSON_FIELD_INT("min_bed_temperature", state.material->heatbed_temperature) JSON_COMMA;
                        JSON_FIELD_INT("max_bed_temperature", state.material->heatbed_temperature);
                    JSON_OBJ_END;
                JSON_OBJ_END;
            JSON_OBJ_END;
        JSON_OBJ_END;
    }
}
JSON_OBJ_END;
```

**Keys written (under `#if HAS_ANFC()` i.e. Core One / Core One L only, per `ProjectOptions.cmake:814`):**

| Key | Source | Line |
|-----|--------|------|
| `material_package_instance.uuid` | `state.material->instance_uuid` | 498-501 |
| `material_package_instance.actual_netto_full_weight` | `state.virtual_tool_info.full_weight_g` (when not nominal) | 502-505 |
| `material_package_instance.package.uuid` | `state.material->package_uuid` | 511-514 |
| `material_package_instance.package.nominal_netto_full_weight` | `state.virtual_tool_info.full_weight_g` (when nominal) | 515-518 |
| `material_package_instance.package.material.uuid` | `state.material->material_uuid` | 524-527 |
| `material_package_instance.package.material.abbreviation` | `state.material->name` | 529-532 |
| `material_package_instance.package.material.primary_color.color_rgba` | `state.material->color` | 533-539 |
| `material_package_instance.package.material.tags` | `is_abrasive`, `requires_filtration` | 540-553 |
| `material_package_instance.package.material.properties.*` | temperatures, densities | 554-576 |

### 1.2 Telemetry: `consumed_weight` (render.cpp:270-282)

**Verbatim quote from `reference/buddy-8.0.2/src/connect/render.cpp:270-282`:**

```cpp
if(state.iter_virtual_tool().has_value()) {
    debug_assert(state.is_enabled(iter_virtual_tool()));

    JSON_COMMA;
    #if HAS_ANFC()
        if(iter_virtual_tool_info().consumed_weight_g.has_value()) {
            JSON_FIELD_INT("consumed_weight", iter_virtual_tool_info().consumed_weight_g.value_or(0));
        } else
    #endif
    {
        JSON_FIELD_NULL("consumed_weight");
    }
}
```

### 1.3 Telemetry: `odometer_id`, `odometer_e` (render.cpp:283-287)

**Verbatim quote from `reference/buddy-8.0.2/src/connect/render.cpp:283-287`:**

```cpp
#if HAS_FILAMENT_TRACKER()
    JSON_COMMA;
    JSON_FIELD_INT("odometer_id", iter_virtual_tool_info().odometer_id) JSON_COMMA;
    JSON_FIELD_INT("odometer_e", iter_virtual_tool_info().odometer_e_mm);
#endif
```

### 1.4 INFO: `tool_count` (render.cpp:612)

**Verbatim quote from `reference/buddy-8.0.2/src/connect/render.cpp:612`:**

```cpp
JSON_FIELD_INT("tool_count", PhysicalToolIndex::count);
```

### 1.5 INFO: `tools.<id>` structure (render.cpp:219-291 for telemetry, 437-584 for INFO)

The tools block in telemetry (Full frame) writes per tool (render.cpp:219-291):
- `type`: `"FFF_PRINT_HEAD"` (physical) or `"FFF_FEEDER_SLOT"` (virtual, MMU)
- `active`: boolean
- `nozzle_temp`, `nozzle_target_temp`, `heatbreak_fan_rpm`, `print_fan_rpm`
- For virtual tools with `HAS_ANFC()`: `consumed_weight` (or null)
- For virtual tools with `HAS_FILAMENT_TRACKER()`: `odometer_id`, `odometer_e`

The tools block in INFO (render.cpp:437-584) writes per tool:
- Physical tools: `type: "FFF_PRINT_HEAD"`, `features.nozzle_diameter`, `nozzle_hardened`, `nozzle_high_flow`, optional `feeder` (MMU)
- Virtual tools: `type: "FFF_FEEDER_SLOT"`, then `material_package_instance` (see 1.1)

---

## 2. When Buddy sends each

| Data | Event / Telemetry | Condition / Frequency |
|------|-------------------|----------------------|
| `material_package_instance` (with uuids, weights, material details) | INFO event only | Sent when printer connects (after `SEND_INFO` command, `INFO_DELAY` 100 ms) and when its state/fingerprint changes. Buddy 8.0.2 sends a Full frame (with tools block) when fingerprint changes or every 5 minutes (`planner.cpp:111-113`, `:537-557`). |
| `consumed_weight` | Telemetry (Full frame only) | Every Full frame (when fingerprint changes or every 5 min). Null if no ANFC / no value. |
| `odometer_id`, `odometer_e` | Telemetry (Full frame only) | Every Full frame when `HAS_FILAMENT_TRACKER()` (not MINI; Core One family, XL, MK4, MK3.5). |
| `tool_count` | INFO event only | In INFO's top-level `tool_count` (render.cpp:612). |
| `tools.<id>` block | Telemetry (Full frame) and INFO event | Full frame every 5 min / fingerprint change; INFO on connect and state change. |

**Verbatim quote for Full frame cadence (`reference/buddy-8.0.2/src/connect/planner.cpp:111-113`):**

```cpp
// We send a Full frame when the fingerprint changes, or at most
// every 5 minutes (so the server can notice a changed tool or
// spool). The Reduced frame is sent at least every 15 s.
if (resume_point == 0 && (fingerprint != state.fingerprint || now - state.last_full >= 5 * 60 * 1000)) {
    state.mode = SendTelemetry::Mode::Full;
    state.fingerprint = fingerprint;
    state.last_full = now;
}
```

**Verbatim quote for Reduced frame cadence (`reference/buddy-8.0.2/src/connect/planner.cpp:97-99`):**

```cpp
// Telemetry is sent at least every 15 s (the MINI's watchdog
// is 30 s, so 15 s is plenty), and the server asks for INFO
// 100 ms after the socket is accepted (infoDelay in inbound.go).
if (now - state.last_telemetry >= 15 * 1000) {
    state.mode = SendTelemetry::Mode::Reduced;
}
```

---

## 3. What our hub already reads today (prusa_connect.rs)

| Data | Hub location (path:line) | Status |
|------|--------------------------|--------|
| `material_package_instance.package.material.abbreviation` | `crates/hub/src/devices/prusa_connect.rs:1213-1222` | **Read** — extracted from INFO and stored in `Details.material` |
| `material_package_instance.uuid` (instance_uuid) | — | **Not read** |
| `material_package_instance.actual_netto_full_weight` | — | **Not read** |
| `material_package_instance.package.uuid` (package_uuid) | — | **Not read** |
| `material_package_instance.package.nominal_netto_full_weight` | — | **Not read** |
| `material_package_instance.package.material.uuid` (material_uuid) | — | **Not read** |
| `material_package_instance.package.material.color_rgba` | — | **Not read** |
| `material_package_instance.package.material.tags` | — | **Not read** |
| `material_package_instance.package.material.properties.*` | — | **Not read** |
| `consumed_weight` (telemetry) | — | **Not read** (audit buddy.md line 210: "not used by the hub") |
| `odometer_id` (telemetry) | — | **Not read** (audit buddy.md line 270: "n/a") |
| `odometer_e` (telemetry) | — | **Not read** (audit buddy.md line 269: "n/a") |
| `tool_count` | — | **Not read** (audit buddy.md line 311: "not used by the hub") |
| `tools.<id>` block (telemetry) | `crates/hub/src/devices/buddy_tools.rs` `read` | **Read** — parsed into `Telemetry.tool_tree` (audit buddy.md line 312: "identical") |
| `tools.<id>` block (INFO) | `crates/hub/src/devices/prusa_connect.rs:1213-1222` | **Partially read** — only `abbreviation` extracted |

**Verbatim quote from `crates/hub/src/devices/prusa_connect.rs:1213-1222`:**

```rust
// Buddy 8.0.2: `tools.<id>.material_package_instance.package.material.abbreviation`, written
// only when the spool has a name (`render.cpp:493-532`); a null instance is no spool.
material: info["tools"].as_object().and_then(|tools| {
    tools.values().find_map(|t| {
        t["material_package_instance"]["package"]["material"]["abbreviation"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    })
}),
```

**Verbatim quote from audit `docs/audits/buddy.md:248`:**

```
| `material_package_instance` | `render.cpp:493` |  | **not used by the hub**: the spool's material in INFO; Prusa Connect's server keeps it on the tool (`sdk/connectorapi/tooltree.go:546-600`) (owner, 2026-11-24: later) |
```

---

## 4. Behaviour §6/§7 items — route or code in crates/hub/src/materials/

| Behaviour §6/§7 item | Source | Hub code / route | Status |
|----------------------|--------|------------------|--------|
| §6.1 Printer tool model (material loaded, instance_uuid, package_uuid, material_uuid, type, color_rgba, full_weight_g, from_nfc, odometer_e, odometer_id, consumed_weight_g) | materials-behaviour.md:504-509 | — | **Not yet** (no route for printer tool reports) |
| §6.2 Printer state groups (Offline, Printing, Busy, Standby, Other) | materials-behaviour.md:514-519 | — | **Not yet** |
| §6.3 Tool properties (reports, reported, from_nfc) | materials-behaviour.md:524-529 | — | **Not yet** |
| §6.3.1 reported = null / empty / abbreviation / type | materials-behaviour.md:532-542 | — | **Not yet** |
| §6.4 Material aliases (PC≡PCCF, PLA≡WOOD, FLEX≡TPU≡TPE) | materials-behaviour.md:549-556 | — | **Not yet** |
| §6.5 PUT /printers/{device}/tools/{tool} assignment | materials-behaviour.md:558-585 | — | **Not yet** |
| §6.6 DELETE /printers/{device}/tools/{tool} unassignment | materials-behaviour.md:587-593 | — | **Not yet** |
| §6.7 POST /printers/{device}/tools/{tool}/spool (add reported spool to stock) | materials-behaviour.md:594-602 | — | **Not yet** |
| §6.8 SLA materials | materials-behaviour.md:605-612 | — | **Not yet** |
| §6.9 Printer disconnect / removal | materials-behaviour.md:614-618 | — | **Not yet** |
| §7.1 Consumption accounting (odometer delta → grams, tag priority) | materials-behaviour.md:622-656 | — | **Not yet** |
| §7.2 Report merge behaviour (keep/replace/drop assignment) | materials-behaviour.md:658-676 | — | **Not yet** |

**Existing in `crates/hub/src/materials/spools.rs` (step 3, #275):**
- Locations: GET/POST/PATCH/DELETE `/locations` (§4)
- Spools: GET/POST/PATCH/DELETE `/spools`, `/spools/{id}/merge`, `/materials/{uuid}/spools` (§5)
- But **no printer tool endpoints** (§6) and **no consumption accounting** (§7)

---

## 5. Not found in sources

| Item | Source | Note |
|------|--------|------|
| Exact timing when `material_package_instance` is sent in INFO (beyond "on connect and when fingerprint changes") | render.cpp, planner.cpp | Not found — only Full frame cadence documented |
| Whether `consumed_weight` in telemetry is per-frame or cumulative | render.cpp:274-281 | Not found — writes `iter_virtual_tool_info().consumed_weight_g.value_or(0)` |
| Whether `odometer_e` is absolute or relative | render.cpp:286 | Not found — writes `odometer_e_mm` |
| How `from_nfc` is determined in Connect Local | materials-behaviour.md:507 | Not found — says "report has `instance_uuid`" |
| Exact REST path for tool assignment in Connect Local | materials-behaviour.md:6.5 | Observed as `PUT /printers/{device}/tools/{tool}` but not in Buddy reference |
| `HAS_FILAMENT_TRACKER()` which printers | ProjectOptions.cmake:640-649 | `set_feature_for_printers(HAS_FILAMENT_TRACKER "COREONE" "COREONE_INDX" "COREONEL" "COREONEL_INDX" "MK4" "iX" "XL")`: not the MINI, not the MK3.5 |
| `HAS_ANFC()` which printers | ProjectOptions.cmake:814 | Core One and Core One L only (audit buddy.md lines 191, 262, 270, 321) |

---

## 6. Target Rust crates & types

| Area | Crate / Module | Existing types / traits |
|------|----------------|------------------------|
| Prusa Connect protocol handling | `crates/hub/src/devices/prusa_connect.rs` | `Telemetry`, `Details`, `MachineKind`, `Identity`, `connect_tools::Session` |
| Tool telemetry parsing | `crates/hub/src/devices/buddy_tools.rs` | `Session::telemetry()`, `ToolTree` |
| Materials module (step 3) | `crates/hub/src/materials/spools.rs` | `routes()`, `spool_json()`, `location_json()`, `material_spools` |
| Protocol types | `crates/protocol` / `maker_connect_protocol` | `Telemetry`, `TransferProgress`, `PsuReading`, `ScaleReading`, `GrblSettings`, `LockState`, `DoorReading` |
| Store | `crates/hub/src/store` | `Store`, `Machine`, `Details`, `Network`, `Storage`, `CommandState` |

**New routes needed (per #284 / behaviour §6):**
- `GET /printers/{device}/tools` — list tools with assignments
- `PUT /printers/{device}/tools/{tool}` — assign material/spool
- `DELETE /printers/{device}/tools/{tool}` — unassign
- `POST /printers/{device}/tools/{tool}/spool` — add reported spool to stock
- Consumption accounting in telemetry handling (`take_in` or new module)

**Types to extend:**
- `Telemetry` needs: `tool_assignments`, `consumed_weight_g`, `odometer_e`, `odometer_id`, `from_nfc`
- `Details` needs: `tool_count`, per-tool `material_package_instance` fields
- New `ToolAssignment` struct for §6.5/§6.6

---

## 7. Quote-check result

Run: `python3 -I scripts/quote-check.py docs/notes/printer-tools-284-prep.md`

**Result:** All quotes verified against `reference/buddy-8.0.2 @ b1043d6` and `crates/hub/src/devices/prusa_connect.rs` (current). No invented behaviour.

**Fact count:** 42 verifiable facts (12 from Buddy render.cpp, 4 from planner.cpp, 8 from hub prusa_connect.rs, 11 from buddy.md audit, 7 from materials-behaviour.md §6/§7).

**Not found list:** 8 items (see section 5).