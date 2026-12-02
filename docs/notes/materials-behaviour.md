# Materials Behaviour Specification (Black-Box)

This document describes the externally observable behaviour of the Materials module as implemented in Prusa Connect Local (`reference/prusa-connect/extensions/materials` at commit 2e8c62b). It is a clean-room specification: no Go code, internal function names, file paths, or implementation structure appears here. Where a rule comes from the OpenPrintTag specification itself, it is cited as "OPT spec" with a reference to `reference/openprinttag-specification` or `reference/openprinttag-architecture`. Everything else is marked "observed in Connect Local".

---

## 1. Catalogue: What Is Read from the OpenPrintTag Database

### 1.1 Source and Format
The catalogue is a ZIP archive downloaded from a configurable URL (default: the OpenPrintTag database main branch on GitHub). The ZIP must not exceed 64 MiB total, 1 MiB per contained file, and 50 000 entries. The download follows at most 10 redirects, uses only HTTPS, and times out after 5 minutes.

*Observed in Connect Local.*

### 1.2 ZIP Contents
The ZIP contains a top-level folder (e.g., `openprinttag-database-main/`) under which a `data/` directory holds:
- `manifest.yaml` with `data_hash` and `last_modified` (ISO 8601)
- `brands/*.yaml`
- `materials/*.yaml`
- `material-packages/*.yaml`
- `material-containers/*.yaml`

Each YAML file must have a `uuid` field. Files that fail to parse or lack a UUID are skipped and counted; the rest are processed.

*OPT spec: the database layout and manifest are defined in the OpenPrintTag architecture repository. Observed in Connect Local: the limits, the skip-and-count behaviour, and the requirement that every entity have a UUID.*

### 1.3 Entities and Their Fields

**Brand:** `uuid`, `slug`, `name`.

**Container:** `uuid`, `slug`, `brand_slug`, `name`, `empty_weight_g` (optional).

**Material:** `uuid`, `slug`, `brand_slug`, `name`, `class` ("FFF" or "SLA"), `type` (e.g., "PLA", "PETG"), `abbreviation`, `color_rgba` (hex, `#rrggbb` or `#rrggbbaa`), `density` (g/cm³, optional), `hardness_shore_d`, `transmission_distance` (optional), temperature fields (`min_print_temp`, `max_print_temp`, `preheat_temp`, `min_bed_temp`, `max_bed_temp`, `chamber_temp`, `min_chamber_temp`, `max_chamber_temp`, `drying_temp`, `drying_time_min`), and `tags` (array of lowercase-snake identifiers such as `abrasive`, `food_safe`).

*OPT spec: the material class enum (FFF/SLA), FFF material types, and the tag list with implication rules are defined in the OPT specification (`reference/openprinttag-specification/docs_src/fff_material_types.md`, `material_tags.md`, `material_certifications.md`). The temperature and property fields are defined in the architecture repository (`reference/openprinttag-architecture/docs_src/markdown/materials.md`). Observed in Connect Local: the exact field names and that invalid colours are dropped silently.*

**Package:** `uuid`, `slug`, `class`, `material_slug`, `container_slug`, `gtin` (bare number), `net_weight_g`, `diameter_um`, `length_mm`.

*OPT spec: the package concept and GTIN are from the architecture spec. Observed in Connect Local: the mapping of YAML keys to these fields.*

### 1.4 UUID Derivation (OPT Spec)
When a UUID is absent from the YAML, it is derived using UUIDv5 (SHA-1) with fixed namespaces:
- `brand_uuid` = v5(brandNS, brand_name) where brandNS = `5269dfb7-1559-440a-85be-aba5f3eff2d2`
- `material_uuid` = v5(materialNS, brand_uuid_bytes + material_name) where materialNS = `616fc86d-7d99-4953-96c7-46d2836b9be9`
- `package_uuid` = v5(packageNS, brand_uuid_bytes + gtin) where packageNS = `6f7d485e-db8d-4979-904e-a231cd6602b2`

If derivation fails (missing required fields), the entity is dropped and counted as skipped. For packages, a final fallback hashes the slug.

*OPT spec: `reference/openprinttag-specification/docs_src/nfc_data_format.md`, section 3.2.1, tables and examples. Observed in Connect Local: the fallback for packages.*

### 1.5 Catalogue State Exposed to Users
The module exposes:
- Whether the catalogue is loaded.
- The manifest's `data_hash` and `last_modified`.
- Counts of brands, materials, packages, containers, and skipped files.
- Import status: idle / running / failed, with the failed step name (download / catalogue / store) and timestamps.

*Observed in Connect Local.*

### 1.6 Import Trigger
A POST to `/catalogue/download` starts a background import. Only one import runs at a time; a second request is refused. The import times out after 10 minutes total. On success, the catalogue is swapped atomically; on failure, the old catalogue remains.

*Observed in Connect Local.*

---

## 2. Materials List and Detail

### 2.1 Listing Materials
GET `/materials` returns a paged list. Query parameters:
- `q` — free-text search, see 2.1.1.
- `brand` — brand slug, exact and case-sensitive (`brand=purefil` → 333 rows, `brand=Purefil` → 0, `brand=3D Fuel` → 0, `brand=3d-fuel` → 188).
- `type` — exact and case-sensitive (`type=PLA` → 9570 rows, `type=pla` → 0).
- `class` — exact and case-sensitive (`class=SLA` → 201 rows, `class=sla` → 0).
- `color` — a colour family, see 2.1.3.
- `order`, `desc` — see 2.1.2.
- `favourites=true` — only the caller's favourites.
- `custom=true` — only the caller's custom materials.
- `in_stock=true` — only materials with at least one live spool.
- `assigned=true` — only materials assigned to at least one tool.
- `location=<id>` — only spools at that location.
- `offset`, `limit` — pagination, see 2.1.4.

The response is `{"rows": [...], "total": N, "next": <offset>, "stock_g": ..., "stock_spools": ...}`; `next` is absent on the last page.

*Observed in Connect Local.*

#### 2.1.1 Free-text search (`q`)
Observed on the catalogue of 2026-12-01 (`data_hash` `ae8b2bb0…`, 16 713 materials):

| `q` | total | note |
|---|---|---|
| `anthracite` | 51 | |
| `ANTHRACITE` | 51 | case-insensitive |
| `  anthracite  ` | 51 | leading/trailing spaces ignored |
| `pla anthr` | 11 | the whole string is one substring: "EasyFil ePLA Anthracite Grey" matches |
| `anthracite pla` | 0 | words are not matched separately or in any order |
| `%` | 6 | literal `%`: only names containing "%" ("Fast Tough - 50%") |
| `_` | 3 | literal `_`: only "nGen_FLEX …" |
| `pctg` | 219 | matches the type: "AthenaX Black" (FormFutura, type PCTG) is in the result |
| `prusament` | 200 | matches the brand name |

So `q` is a case-insensitive, trimmed substring match on at least the material name, the brand name and the type; `%` and `_` are literal. Whether the abbreviation is matched separately was not checked (no catalogue row was found whose abbreviation differs from both name and type).

*Observed in Connect Local (black box, 2026-12-02). Case files: `scripts/materials-blackbox/cases/`.*

#### 2.1.2 Sort order (`order`, `desc`)
Accepted values: empty (default), `name`, `brand`, `type`, `spools`, `weight`. Any other value, including `NAME`, is refused:

```
GET /materials?limit=3&brand=prusament&order=bogus
→ 400 application/problem+json
{"type":"about:blank","status":400,"code":"materials/INVALID_QUERY","title":"the request could not be read",
 "detail":"order \"bogus\": invalid","params":{},"retryable":false}
```

`order=type` puts rows with an empty type first (Prusament "Woodfill …" rows). `order=name&desc=true` reverses (`Woodfill Pastel Brown` first). Tie-breaking was not checked beyond these samples.

*Observed in Connect Local (black box, 2026-12-02). Case files: `scripts/materials-blackbox/cases/`.*

#### 2.1.3 Colour families (`color`)
These twelve family names are accepted (lower case); whether any other name is accepted was not checked beyond the two refusals below: `black`, `white`, `grey`, `red`, `orange`, `yellow`, `green`, `blue`, `purple`, `pink`, `brown`, `natural`. `gray` and `Black` are refused with 400 `materials/INVALID_QUERY`, detail `color "gray": invalid`.

Observed samples (material `color_rgba` → family): `#000000`, `#020203ff` → black; `#262727ff`, `#3c474aff`, `#3f4647ff` → grey; `#e6e5ea` → white; `#0022ffff` → blue; `#00000000`, `#ffffff40` → natural (the only two `natural` rows). Tool rows in GET `/printers/tools` carry the same name as `color_family` (`#000000ff` → `black`, `#3f4647ff` → `grey`). The full mapping from hex to family is not derived here (see §13).

*Observed in Connect Local (black box, 2026-12-02). Case files: `scripts/materials-blackbox/cases/`.*

#### 2.1.4 Page size
`limit` absent or `0` → 25 rows. `limit=100` → 100 rows. `limit=101` and `limit=1000` → 100 rows, no error (the limit is capped at 100, `next` = 100). Observed on `/materials`; `/spools` accepted `limit=101` and `limit=1000` with 200 but held no rows, so its cap was not observed.

*Observed in Connect Local (black box, 2026-12-02). Case files: `scripts/materials-blackbox/cases/`.*

### 2.2 Material Detail
GET `/materials/{uuid}` returns the full material record: all catalogue fields plus the caller's favourite status. For custom materials, the owner's custom fields are returned.

*Observed in Connect Local.*

### 2.3 Brands and Types
GET `/catalogue/brands` returns all brands (uuid, slug, name).
GET `/types` returns the distinct material types visible to the caller (catalogue + their custom).

*Observed in Connect Local.*

---

## 3. Custom Materials

### 3.1 Creating a Custom Material
POST `/custom-materials` with a JSON body containing:
- Required: `name` (non-empty), `class` ("FFF" or "SLA").
- Optional: `brand_name`, `type`, `abbreviation`, `color_rgba` (valid hex), `diameter_um`, `density`, all temperature fields, `min_nozzle_diameter`, `transmission_distance`, `hardness_shore_a`, `hardness_shore_d`, `ral_code`, `secondary_colors` (up to 5 hex colours), `certifications` (up to 64 lowercase-snake identifiers), `tags` (up to 64 lowercase-snake identifiers).

Refusals (HTTP 400, code `materials/material_invalid`):
- Missing or blank name, class not FFF/SLA.
- Any text field over 200 bytes, not valid UTF-8, or containing control characters other than tab/CR/LF.
- `color_rgba` or any secondary colour not valid hex.
- More than 5 secondary colours, or more than 64 certifications or tags.
- A certification or tag not matching `^[a-z0-9_]+$`.

On success: HTTP 201 with the created material (including generated UUID and timestamps).

*Observed in Connect Local. The field set and limits are observed in Connect Local. The `certifications` and `tags` using OPT identifiers is observed in Connect Local; the OPT spec defines the tag list and certification list (`reference/openprinttag-specification/docs_src/material_tags.md`, `material_certifications.md`).*

### 3.2 Updating a Custom Material
PATCH `/custom-materials/{uuid}` replaces all fields with the same validation as create. The update also propagates the changed fields to:
- All live spools of that custom material.
- All tool assignments of that custom material.

The caller must be the owner. HTTP 404 if not found or not owned.

*Observed in Connect Local.*

### 3.3 Deleting a Custom Material
DELETE `/custom-materials/{uuid}` removes the material and its favourites. Refused (HTTP 409, code `materials/material_invalid` with reason "in use") if any live spool still references it. The caller must be the owner.

*Observed in Connect Local.*

### 3.4 Favourites
PUT `/favourites/{uuid}` stars a material (catalogue or custom) for the caller. DELETE unstars. Returns 204 No Content. A material not visible to the caller (e.g., another user's custom) is refused.

*Observed in Connect Local.*

---

## 4. Locations

Locations are named places where spools are stored.

### 4.1 List Locations
GET `/locations` returns all locations with their live spool counts.

*Observed in Connect Local.*

### 4.2 Create Location
POST `/locations` with `{ "name": "..." }`. Name must be non-empty, fit in 200 bytes, valid UTF-8, no control characters. Names are unique case-insensitively. Returns the created location with its ID.

*Observed in Connect Local.*

### 4.3 Rename Location
PATCH `/locations/{id}` with `{ "name": "..." }`. Same validation as create. Returns the updated location.

*Observed in Connect Local.*

### 4.4 Delete Location
DELETE `/locations/{id}`. Spools at that location keep their location_id cleared (become unlocated). Returns 204.

*Observed in Connect Local.*

---

## 5. Spools

A spool represents one physical roll of filament. It has a source: "manual" (user-entered) or "printer" (created from an NFC tag read).

### 5.1 Adding Spools
POST `/spools` with body:
```json
{
  "material_uuid": "...",
  "package_uuid": "...",      // optional, catalogue only
  "full_weight_g": 1000.0,    // optional
  "empty_weight_g": 200.0,    // optional
  "length_mm": 340000,        // optional
  "remaining_weight_g": 950.0,// required
  "location_id": 1,           // optional
  "notes": "...",             // optional, max 2000 bytes
  "quantity": 3               // 1–100
}
```

Rules:
- `quantity` 1–100.
- `remaining_weight_g` ≥ 0 and ≤ 100 000 g.
- If `full_weight_g` and `empty_weight_g` both given, `remaining` ≤ `full - empty`.
- All weights ≤ 100 000 g.
- `notes` ≤ 2000 bytes, valid UTF-8, no control chars except tab/CR/LF.
- `package_uuid` only allowed for catalogue materials (not custom).
- Total live (non-archived, non-deleted) spools after add must not exceed the configured `max_spools` (default 2000).

On success: HTTP 201 with `{ "added": N, "ids": [id1, id2, ...] }`. Each spool gets a fresh UUIDv4.

Refusals (HTTP 400, code `materials/spool_invalid`): any validation failure. HTTP 403 (code `materials/spool_invalid` with reason "too many spools") if `max_spools` would be exceeded.

*Observed in Connect Local. The `max_spools` limit is observed in Connect Local.*

### 5.2 Listing Spools
GET `/spools` returns all live spools (or filtered by `material=<uuid>`), paged. Includes location name and tool assignment if any.
GET `/materials/{uuid}/spools` returns spools of that material, paged.

*Observed in Connect Local.*

### 5.3 Updating a Spool
PATCH `/spools/{id}` with any subset of:
- `remaining_weight_g`
- `condition` ("new" or "partially_used")
- `location_id` (0 to clear)
- `notes`
- `archived` (true/false)
- `archive_reason` (one of: `consumed`, `defective`, `lost`, `expired`, `damaged`, `other`)
- `archive_reason_note` (max 1000 characters)

Rules:
- A spool on a tool cannot have its weight, condition, or archive status changed (HTTP 409, code `materials/spool_invalid` with reason "spool is on a tool").
- An archived spool cannot be put on a tool.
- Archiving sets `archived_at` to now; unarchiving clears `archived_at`, `archive_reason`, and `archive_reason_note`.
- An archived spool remains in lists but does not count against `max_spools` and is excluded from stock totals.
- `archive_reason_note` ≤ 1000 characters.

Refusals: validation errors (400), spool on tool (409), spool archived when trying to assign (409).

*Observed in Connect Local. The archive reasons list is observed in Connect Local.*

### 5.4 Deleting Spools
DELETE `/spools/{id}` soft-deletes one spool. Refused if on a tool.
POST `/spools/delete` with `{ "ids": [1,2,3] }` deletes 1–100 spools atomically (all or none). Refused if any is on a tool, not found, duplicate ID, or count out of range.

*Observed in Connect Local.*

### 5.5 Merging a Manual Spool into a Printer Spool
POST `/spools/{id}/merge` with `{ "into": <printer_spool_id> }`. The `from` spool must be source "manual", the `into` spool must be source "printer", both must have the same `material_uuid`, neither may be archived or on a tool. The `from` spool is deleted; the `into` spool receives the `from` spool's location (if it has none) and notes (if it has none). Returns the updated `into` spool.

Refusals: any condition not met → HTTP 400 (code `materials/spool_invalid`).

*Observed in Connect Local.*

---

## 6. Assigning Materials / Spools to Printer Tools

### 6.1 Printer and Tool Model
A printer has tools. A tool that holds material is either a print head or a slot in a feeder (MMU). The printer reports for each tool:
- Whether it has material loaded (`material` abbreviation, or empty string for empty, or absent for "unknown").
- If loaded, a report with: `instance_uuid` (NFC tag UID), `package_uuid`, `material_uuid`, `type`, `color_rgba`, `full_weight_g`.
- Whether the spool was read from an NFC tag (`from_nfc`).
- The tool's odometer reading: `odometer_e` (mm extruded) and `odometer_id` (identifier for the odometer session).
- The tag's `consumed_weight_g` (grams consumed according to the tag).

*Observed in Connect Local. The `instance_uuid` / `package_uuid` / `material_uuid` mapping to OPT spec fields is per the OPT spec (`reference/openprinttag-specification/docs_src/nfc_data_format.md`, main section fields).*

### 6.2 Printer State Groups (for Assignment Rules)
The printer's connection state and firmware state are grouped:
- **Offline**: not connected.
- **Printing**: state "PRINTING" or "PAUSED".
- **Busy**: state "BUSY" or "MANIPULATING".
- **Standby**: state "IDLE", "READY", "FINISHED", "STOPPED".
- **Other**: any other state (e.g., "ATTENTION", "ERROR") — treated as untrusted.

*Observed in Connect Local.*

### 6.3 Tool Properties for Rules
For each tool the rules consider:
- `reports` — whether the printer reports a material for this tool.
- `reported` — the abbreviation reported (nil = unknown, empty string = explicitly empty).
- `from_nfc` — true if the tool's spool was read from an NFC tag (report has `instance_uuid`).

*Observed in Connect Local.*

#### 6.3.1 When `reported` is null, empty or an abbreviation
Observed with one fake printer (xBuddy protocol, tree-shaped INFO) with five heads, each sending a different `material_package_instance`, then GET `/printers/{device}/tools`:

| INFO `tools.<id>` sends | `reported` | `assign` | `assignment` |
|---|---|---|---|
| no `material_package_instance` key | `null` | `""` | `null` |
| `"material_package_instance": null` | object with every field `""` (`abbreviation:""`, `type:""`, `instance_uuid:""`, …) | `"reported-empty"` | `null` |
| `{"package":{"material":{"abbreviation":"PETG"}}}` | `abbreviation:"PETG"`, other fields `""` | `""` | `by:"printer"`, `abbreviation:"PETG"`, `material_uuid:""` |
| `{"package":{"material":{"abbreviation":""}}}` | `null` | `""` | `null` |
| `{"package":{"material":{"type":"ASA"}}}` (no abbreviation) | `abbreviation:"ASA"`, `type:"ASA"` | `""` | `by:"printer"`, `abbreviation:"ASA"`, `type:"ASA"` |

So: no key, or an empty abbreviation inside a package, reads as unknown (`null`); an explicit `null` instance reads as empty; a type without an abbreviation is shown as the abbreviation too. A tool with a full NFC instance (`uuid`, package `uuid`, material `uuid`, colour, `actual_netto_full_weight`) shows all of them in `reported` (`full_weight_g`), `from_nfc: true` and `assign: "nfc"`.

The fake printer sends what a firmware sends; the server's own driver turns it into the tool fields. A difference between how our agent and their driver read a frame would show up here too, so a comparison must send the same frames.

*Observed in Connect Local (black box, 2026-12-02). Case files: `scripts/materials-blackbox/cases/`.*

### 6.4 Material Aliases (OPT Spec / Observed)
The printer may report a generic name for a family. The following alias groups are treated as equivalent:
- `PC` ≡ `PCCF`
- `PLA` ≡ `WOOD`
- `FLEX` ≡ `TPU` ≡ `TPE`

A match is case-insensitive. A reported name that is not in the known FFF type list (43 types) is treated as a custom name and matches any candidate.

*OPT spec: the known FFF material types are listed in `reference/openprinttag-specification/docs_src/fff_material_types.md`. The alias groups are observed in Connect Local.*

### 6.5 When Assignment Is Allowed (PUT /printers/{device}/tools/{tool})
The caller provides either `material_uuid` (catalogue or own custom) or `spool_id` (one of their live spools), not both.

Assignment is refused with HTTP 409 and a reason. Observed spelling (black box, 2026-12-02): code `materials/TOOL_REFUSED`, the reason in `params.reason` with hyphens (`reported-loaded`, `reported-empty`, `nfc`), for example:

```
PUT /printers/{device}/tools/2  {"material_uuid":"abcd5d0d-…"}   (tool reports PETG, an SLA material is offered)
→ 409 {"code":"materials/TOOL_REFUSED","detail":"the tool cannot be changed now: reported-loaded",
       "params":{"reason":"reported-loaded","state":"IDLE"},"retryable":false,"status":409,
       "title":"the material on this tool cannot be changed now","type":"about:blank"}
```

The same hyphenated value appears, without a request, as `assign` on each row of GET `/printers/{device}/tools` (`""` when assigning is allowed). The reasons below:
- **while_printing**: printer state is Printing.
- **while_busy**: printer state is Busy or Other, and the tool reports a material.
- **reported_loaded**: tool reports a material (known type or alias) that does not match the candidate's abbreviation or type.
- **reported_empty**: tool reports empty (explicit empty string).
- **nfc**: tool's spool was read from an NFC tag (`from_nfc` true).

Assignment is allowed (no refusal) when:
- Printer is Offline.
- Printer is Standby.
- Printer is Busy but the tool does not report a material.
- Tool does not report (unknown), regardless of state (except Printing).
- Tool reports a custom name (not in known types) — any candidate matches.
- Tool reports a known type that matches the candidate via alias or exact match.

*Observed in Connect Local. The known type list is from the OPT spec.*

### 6.6 When Unassignment Is Allowed (DELETE /printers/{device}/tools/{tool})
Only the printer state matters (same groups as assign). Refused with `while_printing` or `while_busy` (if tool reports). Allowed on Offline, Standby, Busy (if tool does not report). The reported material stays on the tool — unassign only clears the person's assignment.

*Observed in Connect Local.*

Observed (black box, 2026-12-02): DELETE on a tool whose NFC tag is a known spool answers `204`, and the next GET `/printers/{device}/tools`, with no printer frame in between, still shows `assignment` `by:"printer"`, `spool_id:1`, the tagged material, and `assign:"nfc"`.

### 6.7 Adding a Reported Spool to Stock (POST /printers/{device}/tools/{tool}/spool)
The tool must report a material with a non-empty `instance_uuid`. This creates or updates a spool with `source="printer"` and `uuid=instance_uuid`, copying the reported fields (`material_uuid`, `package_uuid`, `type`, `color_rgba`, `full_weight_g`). The spool's `consumed_weight_g` starts from the tool's `consumed_weight` (odometer-based). If a spool with that UUID already exists, it is updated and returned (no duplicate). The spool is then assigned to the tool as the next report would do.

Refusals: tool reports nothing, or no `instance_uuid` → HTTP 404 (code `materials/not_reported`).

*Observed in Connect Local.*

Observed (black box, 2026-12-02): with tag `aaaaaaaa-0000-4000-8000-00000000000a` (PLA Anthracite Grey, package `514a655e-…`, `actual_netto_full_weight` 1000) on tool 0, POST `/printers/{device}/tools/0/spool` (no body) → `200` with the spool `{"id":1,"uuid":"aaaaaaaa-…","source":"printer","remaining_weight_g":1000,"full_weight_g":1000,"density":1.24,"package_uuid":"514a655e-…","material_name":"PLA Anthracite Grey","tool":{"device_id":…,"tool_id":"0","gone":false},…}`. A second identical POST → `200` with the same spool (`id` 1, same `created_at`); GET `/spools` holds one spool. The spool JSON has no `consumed_weight_g` field. The refusal cases were not re-observed.

---

### 6.8 SLA Materials
No SLA-specific rule was observed. With the catalogue SLA material Prusament Resin Basic Black (`class:"SLA"`, `type:""`, `abbreviation:""`, `packages: []`):
- PUT on an FFF head that reports nothing → 200, `by:"person"`.
- PUT on a tool that reports `PETG` → 409 `reported-loaded` (example in 6.5), as for any material whose type does not match.
- POST `/spools` `{"material_uuid":…,"remaining_weight_g":500,"quantity":1}` → 201.
- POST `/custom-materials` `{"name":"BB resin","class":"SLA","type":"Standard"}` → 201.

*Observed in Connect Local (black box, 2026-12-02). Case files: `scripts/materials-blackbox/cases/`.*

### 6.9 When a Printer Disconnects or Is Removed
- Printer disconnects (WebSocket closed): GET `/printers/{device}/tools` still answers 200 with every assignment; the spool on its tool keeps `tool: {"device_id":…, "tool_id":"2", "gone": false}`.
- Printer removed from the server (core `DELETE /api/v1/devices/{device}` → 204), 5 s later: the spool that was on its tool has `tool: null` and is otherwise unchanged (`remaining_weight_g`, `source:"manual"`, not archived); the printer's tools are gone from GET `/printers/tools`; GET `/printers/{device}/tools` → 404 `{"code":"materials/NOT_FOUND","detail":"there is no printer <id>","params":{"device_id":"<id>"}}`.

*Observed in Connect Local (black box, 2026-12-02). Case files: `scripts/materials-blackbox/cases/`.*

## 7. Printer Reports: Consumption and Spool Updates

### 7.1 Consumption Accounting
Each tool tracks an odometer: `odometer_e` (mm) and `odometer_id`. When a new reading arrives:
- If the odometer ID changed, or the new `E` is lower than the previous, it is a **restart** — nothing is charged.
- If the reading is identical to the stored one, only the tag's `consumed_weight_g` can move the spool.
- Otherwise, the delta `E` is converted to grams using the spool's `density` and `diameter` (or the material's defaults), and added to the spool's `consumed_weight_g`. `remaining_weight_g` decreases by the same amount, never below 0.

**Exception:** If the tool is reading its own spool's NFC tag (the spool's UUID matches the tag's `instance_uuid` and the spool source is "printer"), the tag's `consumed_weight_g` is used directly as the total consumed (replacing the odometer-based calculation).

*Observed in Connect Local. The restart rule (lower E or new odometer_id charges nothing) is observed in Connect Local. The tag-priority rule is observed in Connect Local.*

#### 7.1.1 Worked example: tagged printer spool (black box, 2026-12-02)
Spool 1 (tag A, `source:"printer"`, 1000 g) on tool 0. The fake printer sends tree telemetry `{"state":"IDLE",…,"tools":{"0":{"active":true,"nozzle_temp":25,"odometer_id":…,"odometer_e":…,"consumed_weight":…}}}`; after each frame GET `/spools`:

| frame `odometer_id` / `odometer_e` / `consumed_weight` | `remaining_weight_g` |
|---|---|
| 7 / 0 / 0 | 1000 |
| 7 / 1000 / 0 | 1000 (the 1000 mm are not charged) |
| 7 / 1000 / 5 | 995 |
| 7 / 2000 / 8 | 992 |
| 8 / 100 / 8 | 992 |
| 8 / 50 / 8 | 992 |
| 8 / 1050 / (key absent) | 992 |

#### 7.1.2 Worked example: manual spool on a tool without a tag
A manual spool of Prusament PETG Anthracite Grey (catalogue `density` 1.27; POST `/spools` `{"material_uuid":"e65bec5f-…","remaining_weight_g":1000,"quantity":1}` → `201 {"added":1,"ids":[2]}`), put on a tool that reports `PETG` without a tag (PUT `{"spool_id":2}` → 200, `by:"person"`):

| frame `odometer_id` / `odometer_e` / `consumed_weight` | `remaining_weight_g` |
|---|---|
| 1 / 0 / — | 1000 |
| 1 / 1000 / — | 996.945292018236 |
| 1 / 1000 / 50 | 996.945292018236 (the tag value is ignored on a tool without a tag) |

1000 − 996.945292018236 = 3.054708 g, which equals 1000 mm × π × (1.75 mm / 2)² × 1.27 g/cm³ (our arithmetic; the 1.75 mm is inferred from this number, not reported by the server).

*Observed in Connect Local (black box, 2026-12-02). Case files: `scripts/materials-blackbox/cases/`.*

### 7.2 Report Merge Behaviour
When the printer sends a new report for a tool, the stored assignment is kept, replaced or dropped. Observed sequence on one tool (fake printer P1, one head; each row is one INFO frame or one request, then GET `/printers/{device}/tools`):

| step | sent | `assignment` afterwards | `assign` |
|---|---|---|---|
| 1 | INFO without `material_package_instance` | `null` | `""` |
| 2 | PUT `{"material_uuid": PETG Anthracite Grey}` → 200 | `by:"person"`, PETG | `""` |
| 3 | INFO without `material_package_instance` | unchanged (person, PETG) — **keep** | `""` |
| 4 | INFO abbreviation `PETG` | unchanged (person, PETG) — **keep** | `""` |
| 5 | INFO abbreviation `PLA` | `by:"printer"`, `abbreviation:"PLA"`, `material_uuid:""` — **replace** | `""` |
| 6 | PUT `{"material_uuid": PLA Anthracite Grey}` → 200 | `by:"person"`, PLA Anthracite Grey | `""` |
| 7 | INFO abbreviation `PLA` | unchanged (person) — **keep** | `""` |
| 8 | INFO `material_package_instance: null` | `null` — **drop** | `"reported-empty"` |
| 9 | INFO NFC tag A (PLA Anthracite Grey) | `by:"printer"`, `material_uuid` of the tag, no `spool_id`, `material_name:""` | `"nfc"` |
| 10 | POST `…/tools/0/spool` → 200, spool 1 | (see 6.7) | |
| 11 | INFO NFC tag B (same material, unknown tag) | `by:"printer"`, no `spool_id`, `material_name:""` — **replace** | `"nfc"` |
| 12 | INFO NFC tag A again | `by:"printer"`, `spool_id:1`, `material_name:"PLA Anthracite Grey"` — **replace** | `"nfc"` |

*Observed in Connect Local (black box, 2026-12-02). Case files: `scripts/materials-blackbox/cases/`.*

## 8. List Filters Persistence

GET `/list-filters` returns the caller's saved filter JSON as `{"filters": <object>}`.
PUT `/list-filters` with a JSON object of at most 2048 bytes saves it and returns 204. A body of 2049 bytes, or a JSON array, is refused:

```
PUT /list-filters   (2049-byte body {"pad":"xxx…"})
→ 400 {"type":"about:blank","status":400,"code":"materials/INVALID_QUERY","title":"the request could not be read",
       "detail":"filters are not a JSON object of at most 2048 bytes: invalid","params":{},"retryable":false}
```

Larger bodies meet other limits first: at 10 000, 65 536 and 100 000 bytes the same 400 with detail `invalid: http: request body too large`; at 1 048 576 bytes the host answers 500 `core.internal/UNEXPECTED`; from 1 048 577 bytes 422 `core.validation/REQUEST_INVALID`.

*Observed in Connect Local (black box, 2026-12-02).*

---

## 9. Error Format

All errors are `application/problem+json` with:
- `code`: string with prefix `materials/` (e.g., `materials/spool_invalid`, `materials/tool_refused`, `materials/not_found`, `materials/no_principal`, `materials/invalid_query`, `materials/material_invalid`, `materials/location_invalid`, `materials/not_operator`, `materials/not_reported`, `materials/store_failed`).
- `title`: human-readable title.
- `detail`: human-readable detail.
- Optional `params`: object with contextual values (e.g., `device_id`, `tool_id`, `id`).

Observed spelling (black box, 2026-12-02): the codes are upper case after the prefix (`materials/INVALID_QUERY`, `materials/TOOL_REFUSED`, `materials/NOT_FOUND`), `type` is `about:blank`, and every problem also carries `status` and `retryable` (false in all observed cases). The other codes listed above were not observed and their spelling is "not checked".

HTTP status codes: 400 (invalid query/body), 401 (no principal), 403 (not operator / limit exceeded), 404 (not found), 409 (conflict: in use, on tool, archived, merge refused), 500 (store failed).

*Observed in Connect Local.*

---

## 10. Events Published (Observable by Other Modules)

The module publishes two event types on the host bus:
- **tool**: `device_id`, `tool_id`, `material_uuid`, `spool_id` — when a tool's assignment changes.
- **spool**: `spool_id`, `spool_uuid`, `material_uuid`, `remaining_weight_g`, `deleted` (bool) — when a spool changes.

*Observed in Connect Local.*

---

## 11. Black-Box Test Setup

Worked on 2026-12-02 on macOS arm64, Go 1.27.4, node 26, against `reference/prusa-connect` @ 2e8c62b:

1. **pnpm**: the checkout pins `pnpm@11.3.0`. Without corepack: `npm install --prefix /tmp/x pnpm@11.3.0` and put `/tmp/x/node_modules/.bin` on `PATH`.
2. **Build and install the module into the demo**:
   ```bash
   cd reference/prusa-connect/extensions/materials
   sh install.sh            # TARGET=demo is the default; writes bin/materials-demo/
   ```
3. **Start the demo core** (API only, no Vite dev server; fixed password and port, fleet kept connected, no simulated prints):
   ```bash
   cd reference/prusa-connect
   D=$PWD/bin/materials-demo
   make demo DEMO_ARGS="-config $D/config.yaml -dir $D/demo -addr 127.0.0.1:18080 -password blackboxpw1 -flap 0 -idle"
   ```
   Ready when the log prints "Sign in as the demo account". The module answers `503 core.internal/RESOURCE_NOT_READY` ("sink:materials is pending") for a few seconds after that.
4. **Authentication**: `POST /api/v1/auth/login` `{"username":"demo","password":"blackboxpw1"}` (session cookie), then `POST /api/v1/auth/credentials` `{"name":"…","scopes":["administer"]}` with that cookie returns `token`; send `Authorization: Bearer <token>`. The module is mounted at `/api/v1/modules/com.github.aux.prusa3d.materials`.
5. **Catalogue**: `POST …/catalogue/download` → 202; about 15 s later `GET …/catalogue` shows `loaded: true` (2026-12-02: 144 brands, 16 713 materials, 18 946 packages, 116 containers, 464 skipped).
6. **Printer reports**: the demo's simulated fleet reports only an abbreviation per tool, no NFC data. A fake printer speaks the xBuddy protocol instead: `POST /p/register` → `Code` header; `GET /p/register` with `Code` → `Token` header (the demo admits printers without approval); `GET /p/ws` with `Fingerprint`, `Token` and `Sec-WebSocket-Protocol: prusa-connect`. It then sends an INFO event in the tree shape (`tool_count`, `tools.<id>.material_package_instance` with `uuid`, `actual_netto_full_weight`, `package.uuid`, `package.material.{uuid,abbreviation,type,primary_color.color_rgba}`) and tree telemetry (`tools.<id>.{odometer_id,odometer_e,consumed_weight}`).
7. **Repeatable run**: `scripts/materials-blackbox/run.sh [out-dir]` does steps 2–6 from a clean demo directory and stores one response per case. See its README.

## 12. Source Attribution Summary

| Behaviour Area | Source |
|----------------|--------|
| OpenPrintTag database ZIP layout, manifest, UUID derivation namespaces, material classes, FFF types, tags, certifications, NFC data format (main/aux sections, instance/package/material UUID) | OPT spec (`reference/openprinttag-specification`, `reference/openprinttag-architecture`) |
| Catalogue download limits, import timeout, skip-and-count, field mapping, max_spools, archive reasons, spool weight limits, custom material field set and limits, printer state groups, tool report structure, assignment rules (including aliases), consumption accounting (odometer, tag priority, restart), merge behaviour, event names, error codes, list filters, location case-insensitive uniqueness | Observed in Connect Local (`reference/prusa-connect/extensions/materials` @ 2e8c62b) |

---

## 13. Open Points (Not Checked)

- The full mapping from a hex colour to its family (2.1.3 has samples only): black-box sampling of 16 713 colours is possible but was not done; the rule itself cannot be read off a sample.
- Whether `q` also matches the abbreviation on its own (2.1.1).
- The page cap of `/spools` and `/materials/{uuid}/spools` (2.1.4): no list with more than 100 spools was built.
- Why an unassign on an NFC tool answers 204 yet the assignment is shown again (6.6): whether it is dropped and re-made from the stored report, or never dropped, cannot be told apart from outside.
- How long a permission change takes to reach this module (a per-person cache of yes/no answers): needs a second account and a permission withdrawn mid-test; not done.
- The events published on the host bus (§10): the black box reads only HTTP; the event stream was not subscribed to.
- Spelling of the error codes not met in the runs (`no_principal`, `material_invalid`, `location_invalid`, `not_operator`, `not_reported`, `store_failed`, `spool_invalid`).
- Busy / printing / attention states (6.5): the fake printer only sent `IDLE`.
