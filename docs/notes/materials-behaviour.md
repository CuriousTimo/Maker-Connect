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

A file that does not parse is skipped and counted. A `uuid` field is **not** required everywhere; what happens without one depends on the folder (§1.4):

| folder | without `uuid` | observed |
|---|---|---|
| `brands` | derived from `name` (§1.4); without `name` too: skipped | case 107: `slug: prusament`, `name: Prusament` → `ae5ff34e-298e-50c9-8f77-92a97fb30b09`; a brand with only `slug`: gone, counted |
| `materials` | derived from brand + `name` (§1.4); without `name`, or whose brand was dropped: skipped | cases 109/110; the material without `name` and the one of the dropped brand: gone, counted |
| `material-packages` | derived from brand + `gtin` (§1.4); without `gtin`: an id from the slug (§1.4); without `gtin` and `slug`: skipped | cases 104, 110 |
| `material-containers` | skipped | case 106: the container without `uuid` is not counted in `containers` |

The tiny catalogue of case 105 (2 brands, 3 materials, 2 containers, 4 packages, one of them not valid YAML) gave `brands 1, materials 1, containers 1, packages 2, skipped 6`.

At `a28c37c`, 7 499 of 19 375 package YAMLs have no `uuid`, and none of those 7 499 has a `gtin`. They are loaded (case 104: `123-3d-abs-bruin-123-3d-spool-1kg` is listed under its material with `gtin: ""` and an id from its slug).

Observed on a28c37c (black box, 2026-12-02): `brands 144, materials 16 713, packages 18 946, containers 116, skipped 464` (case 002; `data_hash` `a78f16a5…`). The ZIP holds 144 brand, 16 745 material, 19 375 package and 119 container YAMLs, so 32 + 429 + 3 = 464 are the files skipped; which rule dropped each was not checked.

**Files sharing a uuid** (black box, 2026-12-02, cases 111–114): four materials, four containers and four packages, each four sharing one `uuid`, written into the ZIP in the order `c, a, d, b`. Answer: `materials 1, containers 1, packages 1, skipped 9`; the one kept is `c` in each folder (`Dup c`, its package `bb-pdup-c`, its container `Cdup c`, `empty_weight_g 300`): the first in ZIP order in this one ordering (not the first by name); other orderings not tried. At `a28c37c` the files sharing a `uuid` with another are 32 materials, 429 packages and 3 containers beyond the first of each: 464, the `skipped` of case 002.

**A file over 1 MiB** (cases 120–122): one brand YAML of 1.1 MiB beside a good one: the whole import fails, `"phase":"failed","reason":"catalogue"`, nothing is loaded (`loaded: false`, `brands: []` on a hub with no catalogue before).

**Edges** (cases 123–127, a catalogue of one brand, three materials with `uuid`, two packages, no container): `brands 1, materials 3, packages 2, containers 0, skipped 0`.
- A material with `uuid` whose brand is not in the catalogue is kept: `brand_name ""`, `brand_slug` as written.
- A package with neither `uuid` nor a material in the catalogue (`gtin: 99`) is counted in `packages`; which id it got was not seen (no route lists it): not checked.
- `color_rgba: '#ABCDEF'` comes back as written (upper case kept); `color_rgba: 'red'` comes back `""`.
- `filament_diameter: 2.85` → `diameter_um: 2` (with §1.3's `1.75` → `1`; seen on these two values only: consistent with cutting to whole millimetres, other values not checked).
- `nominal_netto_full_weight: 750.5` → `net_weight_g: 750.5`.
- A package whose container is not in the catalogue: `container_slug` as written, `container_name ""`, no `empty_weight_g`.
- Keys absent in a material YAML: `abbreviation ""`, `color_rgba ""` are present as empty strings; the temperatures, `density`, `tags` are absent (cases 110, 125).

*OPT spec: the database layout and manifest are defined in the OpenPrintTag architecture repository. Observed in Connect Local (black box, 2026-12-02, cases 002, 104–110): the limits, the skip-and-count behaviour, and the table above.*

### 1.3 Entities and Their Fields

Observed on a28c37c (black box, 2026-12-02): `GET /materials/8d952f83-f035-5fcf-bf61-34baa72f6aa6` (case 100) and `GET /catalogue/brands` (case 101) against the YAMLs at `a28c37c`:

**Brand** (`data/brands/prusament.yaml` → `/catalogue/brands` row):

| answer | YAML key | value |
|---|---|---|
| `uuid` | `uuid` | `ae5ff34e-298e-50c9-8f77-92a97fb30b09` |
| `slug` | `slug` | `prusament` |
| `name` | `name` | `Prusament` |

`countries_of_origin` reaches no answer.

**Material** (`data/materials/prusament/prusament-asa-jet-black.yaml` → `material` of the detail):

| answer | YAML key | value |
|---|---|---|
| `uuid` | `uuid` | `8d952f83-f035-5fcf-bf61-34baa72f6aa6` |
| `slug` | `slug` | `prusament-asa-jet-black` |
| `brand_slug` | `brand.slug` | `prusament` |
| `name` | `name` | `ASA Jet Black` |
| `class` | `class` | `FFF` |
| `type` | `type` | `ASA` |
| `abbreviation` | `abbreviation` | `ASA` |
| `color_rgba` | `primary_color.color_rgba` | `#292824ff` |
| `density` | `properties.density` | `1.07` |
| `hardness_shore_d` | `properties.hardness_shore_d` | `78` |
| `min_print_temp` / `max_print_temp` | `properties.min_print_temperature` / `max_print_temperature` | `250` / `270` |
| `preheat_temp` | `properties.preheat_temperature` | `170` |
| `min_bed_temp` / `max_bed_temp` | `properties.min_bed_temperature` / `max_bed_temperature` | `100` / `120` |
| `chamber_temp` | `properties.chamber_temperature` | `90` |
| `min_chamber_temp` / `max_chamber_temp` | `properties.min_chamber_temperature` / `max_chamber_temperature` | `55` / `90` |
| `drying_temp` | `properties.drying_temperature` | `80` |
| `drying_time_min` | `properties.drying_time` | `240` |
| `tags` | `tags` | `[filtration_recommended, uv_resistant, acetone_soluble]` |

The YAML's `transmission_distance: 0.4` (top level) and `photos` reach no answer. Keys absent in the YAML are absent in the answer (case 104: no `preheat_temp`, no `tags`).

**Package** (`data/material-packages/prusament/prusament-asa-jet-black-800-spool.yaml` → `packages[0]` of the detail):

| answer | YAML key | value |
|---|---|---|
| `uuid` | `uuid` | `e84b5751-25ab-5d97-8d82-591644bc93f9` |
| `slug` | `slug` | `prusament-asa-jet-black-800-spool` |
| `class` | `class` | `FFF` |
| `material_slug` | `material.slug` | `prusament-asa-jet-black` |
| `container_slug` | `container.slug` | `prusament-spool-1kg` |
| `gtin` | `gtin` | `"8594173675216"` (a string; `""` when absent) |
| `net_weight_g` | `nominal_netto_full_weight` | `800` |
| `diameter_um` | `filament_diameter` | `1` for `1.75` (both packages of this material; `123-3d-…` with `1.75` too) |
| `length_mm` | `nominal_full_length` | `319872` |
| `container_name` | `name` of the container YAML | `Prusament Spool 1kg` |
| `empty_weight_g` | `empty_weight` of the container YAML | `277` |

`url` reaches no answer. A spool added with only `material_uuid` and this `package_uuid` (cases 102–103) lists `package_uuid` and `diameter_um: 1`, `remaining_weight_g: 0`, and no `full_weight_g`, `empty_weight_g` or `length_mm`.

**Container** (`data/material-containers/prusament-spool-1kg.yaml`): only `name` and `empty_weight` were seen, through the package rows above. Its `uuid`, `brand.slug`, `hole_diameter`, `inner_diameter`, `outer_diameter`, `width` reach no answer observed; no route lists containers (not checked further).

Earlier list (kept as the field names that exist): **Container:** `uuid`, `slug`, `brand_slug`, `name`, `empty_weight_g` (optional).

**Material:** `uuid`, `slug`, `brand_slug`, `name`, `class` ("FFF" or "SLA"), `type` (e.g., "PLA", "PETG"), `abbreviation`, `color_rgba` (hex, `#rrggbb` or `#rrggbbaa`), `density` (g/cm³, optional), `hardness_shore_d`, `transmission_distance` (optional; not seen in an answer), temperature fields (`min_print_temp`, `max_print_temp`, `preheat_temp`, `min_bed_temp`, `max_bed_temp`, `chamber_temp`, `min_chamber_temp`, `max_chamber_temp`, `drying_temp`, `drying_time_min`), and `tags` (array of lowercase-snake identifiers such as `abrasive`, `food_safe`).

*OPT spec: the material class enum (FFF/SLA), FFF material types, and the tag list with implication rules are defined in the OPT specification (`reference/openprinttag-specification/docs_src/fff_material_types.md`, `material_tags.md`, `material_certifications.md`). The temperature and property fields are defined in the architecture repository (`reference/openprinttag-architecture/docs_src/markdown/materials.md`). Observed in Connect Local: the exact field names and that invalid colours are dropped silently.*

**Package:** `uuid`, `slug`, `class`, `material_slug`, `container_slug`, `gtin` (bare number), `net_weight_g`, `diameter_um`, `length_mm`.

*OPT spec: the package concept and GTIN are from the architecture spec. Observed in Connect Local (black box, a28c37c, 2026-12-02, cases 100–104): the mapping of YAML keys to these fields.*

### 1.4 UUID Derivation (OPT Spec)
When a UUID is absent from the YAML, it is derived using UUIDv5 (SHA-1) with fixed namespaces:
- `brand_uuid` = v5(brandNS, brand_name) where brandNS = `5269dfb7-1559-440a-85be-aba5f3eff2d2`
- `material_uuid` = v5(materialNS, brand_uuid_bytes + material_name) where materialNS = `616fc86d-7d99-4953-96c7-46d2836b9be9`
- `package_uuid` = v5(packageNS, brand_uuid_bytes + gtin) where packageNS = `6f7d485e-db8d-4979-904e-a231cd6602b2`

Observed in Connect Local (black box, 2026-12-02, cases 105–110; the tiny catalogue uses the spec's own example names):

| entity | YAML | answer | OPT spec v5 |
|---|---|---|---|
| brand | `name: Prusament`, no `uuid` | `ae5ff34e-298e-50c9-8f77-92a97fb30b09` | same (spec §3.2.0.3 gives this value) |
| material | brand Prusament, `name: PLA Prusa Galaxy Black`, no `uuid` | `1aaca54a-431f-5601-adf5-85dd018f487f` | same (computed by the spec's formula) |
| package | its material's brand Prusament, `gtin: 1234`, no `uuid` | `7ed3ce83-764d-56de-bdcd-dc5226a0efd1` | same (computed by the spec's formula) |
| package | no `uuid`, no `gtin`, `slug: bb-nogtin` | `bd0ffbfb-3726-fba7-466c-467483e03ba2` | not defined by the spec (§3.2.0.1: "the UUID is considered not defined") |
| package | no `uuid`, no `gtin`, `slug: 123-3d-abs-bruin-123-3d-spool-1kg` (a28c37c, case 104) | `29de6a19-59cb-8655-c5d3-09ab7ac74ad4` | not defined by the spec |

The two slug ids carry no UUID version bits (`fba7`, `8655`). They are not v5/SHA-1 over the package namespace + slug. The same slug gave the same id in two separate demo runs (`29de6a19…`). How they are formed is not derived from outside: not checked. A package with neither `uuid`, `gtin` nor `slug` is skipped and counted; so is a material without `name` or whose brand was skipped, and a brand without `uuid` and `name`.

*OPT spec: `reference/openprinttag-specification/docs_src/nfc_data_format.md`, section 3.2.1, tables and examples. Observed in Connect Local: that the spec rule is applied, the slug fallback for packages, the skips.*

### 1.5 Catalogue State Exposed to Users
The module exposes:
- Whether the catalogue is loaded.
- The manifest's `data_hash` and `last_modified`.
- Counts of brands, materials, packages, containers, and skipped files.
- Import status: idle / running / failed, with the failed step name (download / catalogue / store) and timestamps.

*Observed in Connect Local.*

Before any import (case 000): `{"import":{"phase":"idle"},"loaded":false}`.

Observed (black box, 2026-12-02, cases 116–119): a ZIP without `data/manifest.yaml`, and a body that is not a ZIP at all, both end `"phase":"failed","reason":"catalogue"` with `started` and `finished`; `loaded`, `meta` and the catalogue stay as they were. The failed step is in `import.reason`. The `download` and `store` reasons were not met: not checked.

### 1.6 Import Trigger
A POST to `/catalogue/download` starts a background import. Only one import runs at a time; a second request is refused. The import times out after 10 minutes total. On success, the catalogue is swapped atomically; on failure, the old catalogue remains.

*Observed in Connect Local.*

Observed (black box, 2026-12-02): `POST /catalogue/download` → `202` with the `/catalogue` body, `import.phase` `running`. A second POST while it runs → `409`:
```
{"type":"about:blank","status":409,"code":"materials/IMPORT_RUNNING","title":"the catalogue is already being downloaded",
 "detail":"an import is already running","params":{},"retryable":false}
```
Importing a ZIP whose `data_hash` equals the loaded one ends `idle` with `"unchanged": true` and keeps `imported_at` (cases 084, 088). After the tiny catalogue replaced the full one (case 108), `/materials` still listed the catalogue materials that had spools (ASA Jet Black, Basic Black, PETG/PLA Anthracite Grey) beside the new one and the custom material; whether their other fields survive was not checked.

#### 1.6.1 Who may read and start it (Q5)
Scopes tried: `read`, `operate`, `administer` (`POST /api/v1/auth/credentials` `scopes`). Roles: the demo account is `admin` (`GET /api/v1/auth/accounts`); `viewer` and `operator` accounts made with `POST /api/v1/auth/accounts` (201). Observed (cases 079–092):

| caller | `GET /catalogue` | `POST /catalogue/download` |
|---|---|---|
| demo account (role `admin`), scope `administer` | 200 | 202 |
| demo account, scope `operate` | 200 | 202 |
| demo account, scope `read` | 200 | 403 |
| account with role `operator`, scope `administer` | not run | 202 |
| account with role `viewer`, scope `administer` | 200 | 403 |
| account with no role, scope `administer` | 403 | 403 |
| no credential | 401 | 401 |

The 403 body (the core's, not the module's):
```
{"code":"core.auth/ACCESS_DENIED","title":"The caller may not perform that action on that object",
 "detail":"the subject holds no grant reaching this action","params":{"object":"sink:materials","action":"operate_resource"},
 "retryable":false,"type":"https://beta.prusa3d.com/connect-local/docs/error-codes/#core-auth-access-denied","status":403,"instance":"…/catalogue/download"}
```
`GET /catalogue` without a grant names `"action":"view_resource"`. The 401: `core.auth/TOKEN_INVALID`, "The credential is not one this server accepts". So reading takes `view_resource` on the module (viewer and up), starting an import takes `operate_resource` (operator and up, and a credential scope of at least `operate`).

*Observed in Connect Local (black box, a28c37c, 2026-12-02).*

#### 1.6.2 Finding a package by GTIN (Q3)
No route observed. Tried with the GTIN `8594173675216` (Prusament ASA Jet Black 800 g, cases 093–099):

| request | answer |
|---|---|
| `GET /materials?q=8594173675216` | 200, `total 0` |
| `GET /materials?limit=1&gtin=8594173675216` | 200, `total 16714`: the parameter is ignored |
| `GET /packages?gtin=…`, `/packages/{gtin}`, `/catalogue/packages?gtin=…` | 404 `materials/NOT_FOUND`, detail `this module serves no route at /packages` (resp. the path) |
| `GET /materials/8594173675216`, `GET /materials/{package uuid}` | 404 `materials/NOT_FOUND`, detail `not found` |

A package is seen only inside its material's detail (`packages`).

*Observed in Connect Local (black box, a28c37c, 2026-12-02).*

---

## 2. Materials List and Detail

### 2.1 Listing Materials
GET `/materials` returns a paged list. Query parameters:
- `q` — free-text search, see 2.1.1.
- `brand` — brand slug, exact and case-sensitive (`brand=purefil` → 333 rows, `brand=Purefil` → 0, `brand=3D Fuel` → 0, `brand=3d-fuel` → 188; live `ae8b2bb0…`, not re-run on a28c37c). `brand=prusament` → 146 (a28c37c, case 050).
- `type` — exact and case-sensitive (`type=PLA` → 9570 rows on a28c37c, case 059; `type=pla` → 0, live `ae8b2bb0…`).
- `class` — exact and case-sensitive (`class=SLA` → 201 rows, `class=sla` → 0; live `ae8b2bb0…`, not re-run on a28c37c).
- any other parameter (e.g. `gtin`) is ignored (case 094).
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
Observed on a28c37c (black box, 2026-12-02; `data_hash` `a78f16a5…`, 16 713 materials loaded): every total below is the same as first seen on the live catalogue `ae8b2bb0…`:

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

**Ours, not Connect Local** (owner 2026-12-05: "zoekgedrag verbeteren"): the hub splits `q` on white space and
requires every word, each as above, in any order. One word answers as Connect Local; `pla anthr`, `anthracite pla`
and `pla black` (cases 044, 045, 176, 192, 193) answer more rows here than in Connect Local, by design.

So `q` is a case-insensitive, trimmed substring match on at least the material name, the brand name and the type; `%` and `_` are literal. The abbreviation is matched too: `q=PLAPHA` (an abbreviation in no name, brand or type at a28c37c) → 25 rows, colorFabb `bronzeFill` first (case 163). An empty `q` or one space → no filter, `total 16713` (cases 164–165).

*Observed in Connect Local (black box, 2026-12-02). Case files: `scripts/materials-blackbox/cases/`.*

#### 2.1.2 Sort order (`order`, `desc`)
Accepted values: empty (default), `name`, `brand`, `type`, `spools`, `weight`. Any other value, including `NAME`, is refused:

```
GET /materials?limit=3&brand=prusament&order=bogus
→ 400 application/problem+json
{"type":"about:blank","status":400,"code":"materials/INVALID_QUERY","title":"the request could not be read",
 "detail":"order \"bogus\": invalid","params":{},"retryable":false}
```

`order=type` puts rows with an empty type first (Prusament "Woodfill …" rows). `order=name&desc=true` reverses (`Woodfill Pastel Brown` first). `desc=1` reverses like `desc=true` (case 171). Ties: 171 rows match `q=pla black`; with `order=name` they come by name, case-insensitive, and equal names by `uuid` ascending (case 176: five `Carbon Fiber PLA Black` rows, uuids `60f11cbd`, `6ec097a4`, `ae74ba78`, `ee957a41`, `f820d53b`), also under `desc=true` (case 192: `Silk PLA Black` `19639347` before `7a9eeb91`). `order=type` among rows of one type: by name (case 193). `desc=TRUE` as `true` (case 205). Which collation sorts non-ASCII names: not checked. The order of `spools` and `weight` with spools: not checked (step 3).

*Observed in Connect Local (black box, 2026-12-02). Case files: `scripts/materials-blackbox/cases/`.*

#### 2.1.3 Colour families (`color`)
These twelve family names are accepted (lower case); whether any other name is accepted was not checked beyond the two refusals below: `black`, `white`, `grey`, `red`, `orange`, `yellow`, `green`, `blue`, `purple`, `pink`, `brown`, `natural`. `gray` and `Black` are refused with 400 `materials/INVALID_QUERY`, detail `color "gray": invalid`.

Totals on a28c37c: `color=black` → 1413, `color=natural` → 2 (cases 063–064). Observed samples (material `color_rgba` → family): `#000000`, `#020203ff` → black; `#262727ff`, `#3c474aff`, `#3f4647ff` → grey; `#e6e5ea` → white; `#0022ffff` → blue; `#00000000`, `#ffffff40` → natural (the only two `natural` rows). Tool rows in GET `/printers/tools` carry the same name as `color_family` (`#000000ff` → `black`, `#3f4647ff` → `grey`). The full mapping from hex to family is not derived here (see §13).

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

Observed (black box, 2026-12-02, case 115): with a catalogue of one material of type `PLA` and no custom material, `{"types":["PLA"]}`. On the full catalogue at `a28c37c` (case 002a): 37 types in byte order (`…, "PA11", "PA12", "PA6", …`); the SLA materials' empty `type` is not listed.

*Observed in Connect Local.*

---

## 3. Custom Materials

### 3.1 Creating a Custom Material
POST `/custom-materials` with a JSON body containing:
- Required: `name` (non-empty), `class` ("FFF" or "SLA").
- Optional: `brand_name`, `type`, `abbreviation`, `color_rgba` (valid hex), `diameter_um`, `density`, all temperature fields, `min_nozzle_diameter`, `transmission_distance`, `hardness_shore_a`, `hardness_shore_d`, `ral_code`, `secondary_colors` (up to 5 hex colours), `certifications` (up to 64 lowercase-snake identifiers), `tags` (up to 64 lowercase-snake identifiers).

Refusals (as first written; the code and status observed are below: 422 `materials/MATERIAL_INVALID`):
- Missing or blank name, class not FFF/SLA.
- Any text field over 200 bytes, not valid UTF-8, or containing control characters other than tab/CR/LF.
- `color_rgba` or any secondary colour not valid hex.
- More than 5 secondary colours, or more than 64 certifications or tags.
- A certification or tag not matching `^[a-z0-9_]+$`.

On success: HTTP 201 with the created material (including generated UUID and timestamps).

*Observed in Connect Local. The field set and limits are observed in Connect Local. The `certifications` and `tags` using OPT identifiers is observed in Connect Local; the OPT spec defines the tag list and certification list (`reference/openprinttag-specification/docs_src/material_tags.md`, `material_certifications.md`).*

Observed (black box, a28c37c, 2026-12-02, cases 128–134, 161–162): the refusals are **422**, not 400, code `materials/MATERIAL_INVALID`, title `the material was not accepted`, `type` `about:blank`, `params {}`, `retryable false`. Details:

| sent | `detail` |
|---|---|
| no `name`; `class: "fff"` | `custom material needs a name and class FFF or SLA: invalid` |
| `color_rgba: "red"` | `colour "red" is not #rrggbb or #rrggbbaa: invalid` |
| `tags: ["Bad"]` | `label "Bad" is not a lower_snake identifier: invalid` |
| `name` of 201 bytes | `a text of a custom material is at most 200 bytes of plain text: invalid` |
| six `secondary_colors` | `a custom material lists at most 5 colours and 64 labels: invalid` |
| a JSON array as body; `density: "1.2"` | `the body is not what this route reads: json: cannot unmarshal …` (the rest is Go's decoder text) |

The 201 answer (case 128, every field sent) echoes every field sent, with `uuid`, `created_at`, `updated_at` (RFC 3339, UTC, microseconds). Fields not sent (case 039): `abbreviation`, `brand_name`, `color_rgba`, `ral_code`, `type` as `""`, `certifications`, `secondary_colors`, `tags` as `[]`; the numbers absent. A `0` sent is kept (`chamber_temp: 0`).

**Detail of a custom material** (case 135): `GET /materials/{uuid}` → the list row's fields, `packages: []`, and `custom`: the record as the 201 gave it. No `material` key.

**Whose it is** (cases 145–148): another account (role viewer) gets 404 `materials/NOT_FOUND` on the detail, `total 0` on `custom=true`, and 403 (the core's, `operate_resource`) on starring it or creating one. Reading needs `view_resource`, writing `operate_resource`; a custom material is seen only by the account that made it.

**`/types`** (cases 136a, 184): a custom material of type `PLA` adds nothing new; one of type `ZZBB` adds `ZZBB`, sorted in.

**`q` and the abbreviation** (cases 136b, 163): `q=bbp` finds the custom material whose only `BBP` is its abbreviation; on the catalogue too (§2.1.1).

**More refusals** (cases 177–182): `color_rgba` `#AABBCC` and `#aabbcc80` → 201 (kept as sent). `tags: [""]` → `label "" is not a lower_snake identifier: invalid`. `secondary_colors: ["red"]` → `secondary colour "red" is not #rrggbb or #rrggbbaa: invalid`. A name with U+0001 → `a text of a custom material is at most 200 bytes of plain text: invalid`. `name: 5` → Go's decoder text (`cannot unmarshal number into Go struct field MaterialFields.name of type string`), before the name check. Invalid UTF-8: not checked.

**Edges** (cases 207–224, 230): a name of spaces → the name refusal; ` BB pad ` is kept as sent, not trimmed. No name and a bad colour → the name refusal first. `brand_name` of 201 bytes → the 200-byte refusal. A tab in the name → 201; DEL and U+0085 → the plain-text refusal. 64 tags → 201, 65 → the list refusal. `certifications: ["Bad"]` → the label refusal. A tag twice → 201, kept twice. `tags: [5]` → Go's decoder text. `diameter_um: 1750.5` → Go's decoder text (`… of type int`); whether other numbers are whole: not checked. `min_print_temp: -5` → 201. An unknown field → `the body is not what this route reads: json: unknown field "bogus"`. `density: null` → 201, absent. `color_rgba` `aabbcc` and `#abc` → the colour refusal. `density: 1.0` is answered `1`.

**Not checked (custom body):** field names in another case (`"NAME"`; Go's decoder matches them case-insensitively, ours refuses them as unknown), duplicate keys, data after the object, the detail text for an array, string or empty body, which refusal comes first between two faults other than those above, `null` for a text or a list (ours: `""`, `[]`), whether `#AABBCC` is stored lowercased, a label with `-`, non-ASCII, great length or `null`, `diameter_um: 1750.0`, how exponent forms (`1e3`, `1e20`, `1e-7`) are answered, the key order of a multi-key filter (`GET /material-filters`), and everything with a second user (their view, star, `PATCH` or `DELETE` of another's custom uuid).

### 3.2 Updating a Custom Material
PATCH `/custom-materials/{uuid}` replaces all fields with the same validation as create. The update also propagates the changed fields to:
- All live spools of that custom material.
- All tool assignments of that custom material.

The caller must be the owner. HTTP 404 if not found or not owned.

*Observed in Connect Local.*

Observed (cases 185–188): `PATCH` an unknown uuid with a valid body → 404 `materials/NOT_FOUND` `not found`; with an invalid body → 422 first (the body is checked before the uuid). `PATCH` or `DELETE` on a catalogue material's uuid → 404 `not found` (cases 225–226). Another account (viewer) `PATCH` or `DELETE` → 403 (the core's, `operate_resource`). An account of another role than viewer: not checked.

Observed (cases 137–138): `PATCH` with only `name` and `class` → 200 with the record; every other field is cleared (`""`, `[]`, numbers absent); `created_at` kept, `updated_at` new.

### 3.3 Deleting a Custom Material
DELETE `/custom-materials/{uuid}` removes the material and its favourites. Refused (HTTP 409, code `materials/material_invalid` with reason "in use") if any live spool still references it. The caller must be the owner.

*Observed: 409 `materials/MATERIAL_IN_USE`, detail `in use` (case 301, §5.7).*

### 3.4 Favourites
PUT `/favourites/{uuid}` stars a material (catalogue or custom) for the caller. DELETE unstars. Returns 204 No Content. A material not visible to the caller (e.g., another user's custom) is refused.

*Observed in Connect Local.*

Observed (cases 139–144, 150–151, 157–158): `PUT` and `DELETE` → 204 with no body, also a second time. `PUT` on a uuid that is no material → 404 `materials/NOT_FOUND`; `DELETE` on one → 204 (case 227). `favourites=true` lists the caller's starred rows, catalogue and custom, with `is_favourite: true`. Deleting a custom material → 204; again → 404.

**List** (cases 152, 154, 159, 160): `offset=16712&limit=2` → one row, `total 16713`, no `next`. `GET /materials/{unknown}` → 404 `materials/NOT_FOUND`, `detail "not found"`. `in_stock=true` with no spools → `total 0`. `limit=abc` → 400 `materials/INVALID_QUERY`, detail `limit is a whole number, and it reads "abc"`; `limit=-1`, `offset=-1` the same with `"-1"`; `offset=` (empty) → as absent (cases 166–168). `location=abc` → 400 `location is a location id, and it reads "abc"`; `location=1` with no locations → `total 0` (cases 172–173). `color=purplish` and `color=BLACK` → 400 `color "…": invalid` (cases 174–175). `favourites=1` and `favourites=TRUE` act as `true` (cases 169–170).

**The query read** (cases 194–206): a key given twice → the first value (`limit=1&limit=3` → one row; `type=PLA&type=ASA` → `total 9570`). An empty value is as absent, for `brand`, `type`, `class`, `color` too. `location=0` and `-1` → 400 like `abc`. `limit=99999999999999999999` → 400 `limit is a whole number, and it reads "99999999999999999999"`. `order=bogus&limit=abc` → the `limit` refusal (which check comes first among the others: not checked). `q=ÜBER` → `total 0` at a28c37c (whether non-ASCII case folding works: not told apart). A pair with a broken escape (`q=%zz`) is dropped: `total 16713`.

**Not checked (query):** `+` as a space, an escaped key (`%6Cimit`), a key without `=`, `;` as a separator, a truncated escape (`%4`), `limit=&limit=3`, `+5` in a number, `offset=99999999999999999999`, an unknown `location` id, `type=pla`/`class=fff` (ours: exact, case-sensitive), `brand=` on a custom material (ours: never matches, slug NULL), the collation of `order=brand`/`name` for non-ASCII names, non-ASCII case folding on the data side of `q`.

---

## 4. Locations

Locations are named places where spools are stored. Observed in Connect Local (black box,
2026-12-04, catalogue a28c37c); case files `scripts/materials-blackbox/cases/231-304` (`*-s3-*`).

### 4.1 List Locations
GET `/locations` → 200 `{"locations": [{"id", "name", "spools"}]}`, ordered by name (`nnn…` before
`Shelf A` before `Shelf C`; byte or case-folded order not checked). `spools` counts the live spools there;
an archived spool is not counted (cases 231, 244, 266, 277b).

### 4.2 Create Location
POST `/locations` `{"name": "…"}` → **200** (not 201) with `{"id", "name", "spools": 0}` (case 232).
- Refused with 422 `materials/LOCATION_INVALID`, title `the location was not accepted`, detail
  `a location is named in one line of 1 to 200 bytes: invalid`: empty name, no `name`, 201 bytes, a
  U+0001, a tab (cases 234, 235, 237, 238, 239). 200 bytes is accepted (case 236).
- A name already there in another case (`shelf a` after `Shelf A`) is **not refused**: 200 with the
  existing location, its id and its stored name `Shelf A` (case 233).

### 4.3 Rename Location
PATCH `/locations/{id}` `{"name": "…"}` → 200 with the location (case 241). A name another location
has → 409 `materials/LOCATION_TAKEN`, title `another location already has this name`, detail
`"Shelf A" is already a location: name taken` (case 242). Unknown id → 404 `materials/NOT_FOUND`,
title `there is nothing here with that id`, detail `not found` (case 243). Name rules as 4.2: not
checked on rename, except: empty → 422 `LOCATION_INVALID` (case 244a); its own name in another case
(`Shelf C` → `shelf c`) → 200, stored as sent (case 244b).

### 4.4 Delete Location
DELETE `/locations/{id}` → 204, no body, also with spools there (case 285). Those spools then list
with `location` `""` and no `location_id` key (case 286). Again → 404 `NOT_FOUND` (case 287).

---

## 5. Spools

A spool is one physical roll. `source` is `manual` (added here) or `printer` (from a tag, §6, #284).

### 5.1 Adding Spools
POST `/spools` → **201** `{"added": N, "ids": [...]}`, ids consecutive (cases 245, 248).
Body fields seen accepted: `material_uuid`, `package_uuid`, `full_weight_g`, `empty_weight_g`,
`length_mm`, `remaining_weight_g`, `location_id`, `notes`, `quantity`.
- `quantity` 0 or 101 → 422; 100 → 201 (cases 246, 247, 248). No `quantity` → 422 detail `invalid` (case 313).
- `remaining_weight_g` absent → accepted, stored as 0 (cases 260, 263). −1 or 100 001 → 422; 100 000 → 201
  (cases 249, 250, 251).
- `full_weight_g` 100 001 → 422 (case 253). `full` 1000, `empty` 200, `remaining` 900 → 422 (case 252).
  `full` 1000 alone with `remaining` 1500 → 201 (case 322). `empty_weight_g` 100 001 or −1 → 422 (cases 314, 315).
- `notes` of 2001 bytes or with U+0001 → 422; tab, CR, LF accepted and kept (cases 254, 255, 256).
  2000 bytes → 201 (case 321).
- These refusals are 422 `materials/SPOOL_INVALID`, title `the spool was not accepted`, detail `invalid`.
- `location_id` 999999 → 422 `SPOOL_INVALID`, detail `there is no location 999999: invalid` (case 259);
  `location_id` 0 likewise, `there is no location 0: invalid` (case 316).
- A field not in the list above → 422 `SPOOL_INVALID`, detail
  `the body is not what this route reads: json: unknown field "condition"` (case 312).
- `location_id` `"x"` → 422, detail `the body is not what this route reads: json: cannot unmarshal string into Go struct field spoolsRequest.location_id of type int64`;
  `quantity` `"2"` → the same with `spoolsRequest.quantity of type int` (cases 317, 318).
- `package_uuid` of another material, or not there → 404 `NOT_FOUND` (cases 319, 320).
- `created_by`: `user:operator` for the demo login; for a spool added by an admin account `user:` and an
  id of 22 lower-case letters and digits (`user:uuxiovdlxnugsu7ejrv2z`; cases 323, 324).
- `package_uuid` on a custom material → 422 `SPOOL_INVALID`, detail
  `a custom material has no package: invalid` (case 298).
- No `material_uuid`, or an unknown one → 404 `NOT_FOUND` (cases 257, 258).
- The limit of live spools (`max_spools`): **not checked** (needs 2001 spools).
- The page's Add material step 2 (observed in the demo's browser, 2026-12-05): **Add spools** stays disabled with
  no Weight left and not both Full weight and Empty spool weight; Full weight alone keeps it disabled. With Full
  1000 and Empty 250 and no Weight left it sends `{"material_uuid":…,"quantity":1,"remaining_weight_g":750,"notes":"","full_weight_g":1000,"empty_weight_g":250}`;
  Weight left alone (900) sends `remaining_weight_g: 900` and no weights. What it fills in when a package is chosen: not checked.

### 5.2 Listing Spools
GET `/spools` → 200 `{"spools": [...], "total": N, "next": <offset>}`, `next` absent on the last page;
ordered by id (cases 261, 263). Page: no `limit` → 100 rows, `next` 100 (case 261); `limit=101` → 100 rows,
`next` 100; `offset=100&limit=1000` → the last 6 (cases 262, 263); `limit=0` → 100 rows (case 334);
`limit` −1 or `abc`, `offset` −1 → 400 `INVALID_QUERY`, detail `limit is a whole number, and it reads "-1"`
(cases 335–337); `material=nonsense` → 200, no rows, `total` 0 (case 338). An archived spool stays in the list
and in `total` (case 277c). `material=<uuid>` filters; `/materials/{uuid}/spools` gives the same
shape (cases 264, 265).
A spool row: `archived_at`, `archive_reason` and `archive_reason_note` (only when archived),
`brand_name`, `class`, `color_rgba`, `created_at`, `created_by` (`user:operator`), `density`,
`empty_weight_g`, `full_weight_g`, `length_mm` (each only when set), `id`, `location` (`""` when
none), `location_id` (only when set), `material_name`, `material_source` (`catalogue` / `custom`),
`material_uuid`, `notes`, `remaining_weight_g`, `source`, `tool` (null), `type`, `updated_at`,
`uuid` (cases 261, 277, 300).

### 5.3 Updating a Spool
PATCH `/spools/{id}` → 200 with the spool row (cases 271, 274–277).
- Fields seen accepted: `remaining_weight_g`, `location_id` (`0` clears it), `notes`, `archived`,
  `archive_reason`, `archive_reason_note`.
- `condition` is **not a field**: 422 `SPOOL_INVALID`, detail
  `the body is not what this route reads: json: unknown field "condition"` (cases 272, 273).
- `archived: true` sets `archived_at`; `archive_reason` `consumed`, `defective`, `lost`, `expired`,
  `damaged`, `other` accepted, `bogus` → 422 (cases 277, 278, 278a–e).
- Other fields are unknown: `full_weight_g`, `material_uuid` → 422 `SPOOL_INVALID`, detail
  `the body is not what this route reads: json: unknown field "…"` (cases 278f, 278i).
- `remaining_weight_g` 100 001, `notes` of 2001 bytes → 422 detail `invalid` (cases 325, 326).
- `location_id` `"x"` → 422 detail `the body is not what this route reads: json: cannot unmarshal string into Go struct field SpoolPatch.location_id of type int64`
  (case 327); `location_id` `null` → 200, nothing changed (case 328).
- `archive_reason` on a live spool → 422 detail `invalid` (case 329). `archived: true` on an archived spool
  keeps its `archived_at`; `archived: null` and `{}` → 200, nothing changed (cases 330–333).
- `remaining_weight_g` −1, `notes` with U+0001 → 422 detail `invalid`; `location_id` 999999 → 422
  `there is no location 999999: invalid` (cases 278g, 278h, 278j).
- `archive_reason_note`: 1000 × `ä` (2000 bytes) accepted, 1001 ASCII → 422, so the limit counts
  characters (cases 279, 280).
- `archived: false` clears `archived_at` and drops `archive_reason` and `archive_reason_note` from the row (case 283).
- An archived spool leaves the material's `remaining_g` and `spools` and its location's count
  (cases 270 → 277a, 277b).
- Unknown id → 404 `NOT_FOUND` (case 284).
- Rules for a spool on a tool: #284 (no printer spool in these cases).

### 5.4 Deleting Spools
DELETE `/spools/{id}` → 204; again → 404 `NOT_FOUND` (cases 288, 289).
POST `/spools/delete` `{"ids": [...]}` → 204 (case 294); `[]`, one id twice, 101 ids → 422
`SPOOL_INVALID` detail `invalid`; an id not there → 404 `NOT_FOUND` (cases 290–293). `{"ids": ["x"]}` → 422
detail `the body is not what this route reads: json: cannot unmarshal string into spoolIDs.ids.0 of type int64`;
`{}` → 422 detail `invalid` (cases 345, 346). Whether the other ids
were deleted when one is refused: `total` 103 after (case 295) agrees with all or none. Not checked
separately.

### 5.5 Merging a Manual Spool into a Printer Spool
POST `/spools/{id}/merge` `{"into": <id>}`. Into a manual spool of another material, or into
itself → 422 `materials/MERGE_REFUSED`, title
`only a spool added by hand merges, into a spool a printer reported of the same material`, detail
`only a manual spool merges, into a printer spool of the same material` (cases 302, 303). `into`
not there → 404 `NOT_FOUND` (case 304); a spool to merge not there → 404 (case 341); no `into` → 404
(case 339); `into` `"x"` → 422 `SPOOL_INVALID`, detail
`the body is not what this route reads: json: cannot unmarshal string into Go struct field mergeRequest.into of type int64` (case 340). A merge that succeeds needs a printer spool (#284): not checked.

### 5.6 Stock on the materials list
`/materials` rows carry `remaining_g`, `spools` and `assigned_spools`; with `location=<id>` also
`capacity_g` (sum of the spools' net weight, 3 × 1000 → 3000), and `remaining_g`/`spools` count only
that location (cases 267, 268). The answer's `stock_g` and `stock_spools` are the totals over all
live spools, not only the rows shown (`color=black&in_stock=true` → no rows, `stock_g` 103701,
case 269). `in_stock=true` → only materials with a live spool; `order=spools&desc=true` accepted (cases 267, 266a). Without `location`, no `capacity_g` (case 266b). The detail carries the same
three fields (case 270).

### 5.7 A custom material and its spools
A custom material with a live spool: DELETE → 409 `materials/MATERIAL_IN_USE`, title
`a spool in stock is still of this material`, detail `in use` (case 301). PATCH needs `name` and
`class` (only `name` → 422 `MATERIAL_INVALID`, case 299 first run); a rename shows in its spools'
`material_name` (case 300).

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

The same hyphenated value appears, without a request, as `assign` on each row of GET `/printers/{device}/tools` (`""` when assigning is allowed). The `params.reason` values as answered:
- **`printing`**: printer state is `PRINTING` or `PAUSED`; every tool, whatever it reports.
- **`busy`**: printer state is `BUSY` or `MANIPULATING` and the tool's `reported` is not `null` (a reported material, a reported empty, or an NFC tag); or printer state is `ATTENTION` or `ERROR`, on every tool, also one whose `reported` is `null`.
- **`nfc`**: the tool's spool was read from an NFC tag (`from_nfc` true), whatever material is offered (the tag's own type too).
- **`reported-empty`**: the tool reports empty (`material_package_instance: null`).
- **`reported-loaded`**: the tool reports a material that does not match the candidate's type.

Order when more than one holds (the first that holds is the answer): `printing`, then `busy`, then `nfc`, then `reported-empty` / `reported-loaded` (these two never hold together). Seen: `PRINTING` + NFC tag → `printing`; `BUSY` + reports empty → `busy`; `BUSY` + NFC tag → `busy`; NFC tag (PLA) + a PETG candidate in `IDLE` → `nfc`; reports empty in `IDLE` → `reported-empty`.

Standby (`IDLE`, `READY`, `FINISHED`, `STOPPED`): all four answer alike. A tool that reports `PETG` refuses a PLA candidate with `reported-loaded` and takes a PETG candidate (200, `by:"person"`); a tool that reports nothing takes any (200); a tool with an NFC tag refuses with `nfc`; a tool that reports empty refuses with `reported-empty`. `params.state` carries the printer's state as sent (`"IDLE"`, `"READY"`, …).

Assignment is allowed (no refusal) when, and only when, none of the above holds; seen: Standby with a tool that reports nothing or reports the candidate's type, and `BUSY`/`MANIPULATING` with a tool whose `reported` is `null`. Offline, a custom name and the alias groups (6.4) are not in these cases.

Observed in Connect Local (black box, 2026-12-05). Case files: `scripts/materials-blackbox/cases/347-q9-custom-pla.json` … `462-q9-spools.json` (fake printer P3: tool 0 NFC tag PLA, tool 1 reports empty, tool 2 reports `PETG`, tool 3 reports nothing; each state in turn, a PUT of a custom PLA and a custom PETG material per tool, then a DELETE per tool).

### 6.6 When Unassignment Is Allowed (DELETE /printers/{device}/tools/{tool})
Only the printer state and whether `reported` is `null` matter; `nfc`, `reported-empty` and `reported-loaded` never refuse a DELETE. The same value shows as `unassign` on each row of GET `/printers/{device}/tools`.

| printer state | tool's `reported` | answer |
|---|---|---|
| `IDLE`, `READY`, `FINISHED`, `STOPPED` | any (NFC tag, empty, `PETG`, `null`) | `204`, no body |
| `PRINTING`, `PAUSED` | any | `409` `printing` |
| `BUSY`, `MANIPULATING` | not `null` (NFC tag, empty, `PETG`) | `409` `busy` |
| `BUSY`, `MANIPULATING` | `null` | `204` |
| `ATTENTION`, `ERROR` | any | `409` `busy` |

The error body, exactly (`trace_id` left out):

```
DELETE /printers/{device}/tools/0   (state PRINTING)
→ 409 application/problem+json
  {"code":"materials/TOOL_REFUSED","detail":"the tool cannot be changed now: printing",
   "params":{"reason":"printing","state":"PRINTING"},"retryable":false,"status":409,
   "title":"the material on this tool cannot be changed now","type":"about:blank"}

DELETE /printers/{device}/tools/0   (state BUSY; ATTENTION gives "state":"ATTENTION")
→ 409 application/problem+json
  {"code":"materials/TOOL_REFUSED","detail":"the tool cannot be changed now: busy",
   "params":{"reason":"busy","state":"BUSY"},"retryable":false,"status":409,
   "title":"the material on this tool cannot be changed now","type":"about:blank"}
```

Observed in Connect Local (black box, 2026-12-05). Case files: the `*-q9-<state>-del-<tool>.json` cases `357-q9-idle-del-0.json` through `459-q9-error-del-3.json` (`401-q9-printing-del-0.json`, `423-q9-busy-del-0.json`, `445-q9-attention-del-0.json` for the bodies above). Offline is not in these cases.

The reported material stays on the tool — unassign only clears the person's assignment.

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

These answers hold only when Basic Black is in the module's catalogue, i.e. after the full catalogue import (cases 001–002 with the pinned ZIP, `CATALOGUE_ZIP=/tmp/opt-a28c37c.zip`). When a later case has replaced the catalogue with a small test ZIP (e.g. `123-edges-download.json`, 3 materials), Basic Black is not there and 036, 037 and 038 all answer `404 {"code":"materials/NOT_FOUND","detail":"not found","params":{},"retryable":false,"status":404,"title":"there is nothing here with that id","type":"about:blank"}` (the device id is right: GET `/printers/{device}/tools` on the same id answers 200, and a custom or edges-catalogue material on the same tool answers 200). Run after 001–002 (full catalogue): 036 → 200 `by:"person"`, `material_source:"catalogue"`, `brand_name:"Prusament Resin"`, `type:""`, `abbreviation:""`; 037 → 409 `reported-loaded` (state `IDLE`); 038 → 201 `{"added":1,"ids":[…]}`.

Observed in Connect Local (black box, 2026-12-05). Case files: `001-catalogue-download.json`, `002-catalogue-state.json`, `003-reported-variants.json`, `035-sla-00-detail.json` … `040-sla-05-tools.json`, run in that order on a demo whose catalogue was the edges ZIP before 001.

### 6.9 When a Printer Disconnects or Is Removed
- Printer disconnects (WebSocket closed): GET `/printers/{device}/tools` still answers 200 with every assignment; the spool on its tool keeps `tool: {"device_id":…, "tool_id":"2", "gone": false}`.
- Printer removed from the server (core `DELETE /api/v1/devices/{device}` → 204), 5 s later: the spool that was on its tool has `tool: null` and is otherwise unchanged (`remaining_weight_g`, `source:"manual"`, not archived); the printer's tools are gone from GET `/printers/tools`; GET `/printers/{device}/tools` → 404 `{"code":"materials/NOT_FOUND","detail":"there is no printer <id>","params":{"device_id":"<id>"}}`.

*Observed in Connect Local (black box, 2026-12-02). Case files: `scripts/materials-blackbox/cases/`.*

### 6.10 Tool rows as answered

GET `/printers/{device}/tools` → 200, an object:

| field | type | values seen | case |
|---|---|---|---|
| `id` | string | the device id (uuid) | `003-reported-variants.json` |
| `name` | string | `"7.1.0 BB-02"` (fake printer: `printer_type` + space + `sn`; meaning not checked for a real printer) | 003 |
| `model` | string | `"7.1.0"` (the `printer_type` the fake printer registered with; meaning not checked for a real printer) | 003 |
| `state` | string | `IDLE`, `READY`, `FINISHED`, `STOPPED`, `PRINTING`, `PAUSED`, `BUSY`, `MANIPULATING`, `ATTENTION`, `ERROR` (as the printer sent it) | 003, `350-q9-idle-tools.json` … `449-q9-error-tools.json` |
| `connected` | bool | `true` only (`false` not seen in these cases) | 003 |
| `may_operate` | bool | `true` only, with an `administer` credential (meaning not checked) | 003 |
| `tools` | array of tool rows, in tool-id order | | 003 |

A tool row:

| field | type | values seen | case |
|---|---|---|---|
| `id` | string | `"0"` … `"4"` | 003 |
| `kind` | string | `"head"` only (a feeder slot not in these cases) | 003 |
| `active` | bool | `true`/`false`, from telemetry `tools.<id>.active` | 003 |
| `nozzle` | object | `{"diameter_mm":0.4}` only (from INFO `features.nozzle_diameter`) | 003 |
| `reported` | object or `null` | see below; `null` = no report / unknown (6.3.1) | 003, `014-merge-10-report-tag-a.json` |
| `from_nfc` | bool | `true` when the report has an NFC instance `uuid` | 014 |
| `assign` | string | `""`, `"nfc"`, `"reported-empty"`, `"printing"`, `"busy"` on rows; `"reported-loaded"` appears only as a PUT answer, never on a row (it depends on the candidate) | 003, 014, `394-q9-printing-tools.json`, `416-q9-busy-tools.json` |
| `unassign` | string | `""`, `"printing"`, `"busy"` (6.6) | 394, 416 |
| `assignment` | object or `null` | see below | 003, `004-merge-00-unknown.json` |

No other field on a row was seen.

`reported` object: `abbreviation`, `type`, `color_rgba`, `instance_uuid`, `material_uuid`, `package_uuid` (all strings, `""` when not sent; always present), and `full_weight_g` (number, e.g. `1000`), present only when the tag sent `actual_netto_full_weight` (case 014; absent in 003). An explicit `material_package_instance: null` gives the object with every string `""` (003, tool 1).

`assignment` object: `device_id` (string), `tool_id` (string), `by` (`"printer"` or `"person"`), `material_uuid`, `material_name`, `material_source` (`"catalogue"`, `"custom"`, or `""` when the printer reported only an abbreviation), `brand_name`, `type`, `abbreviation`, `color_rgba` (strings, `""` when unknown), `updated_at` (string, RFC 3339 UTC with microseconds), and `spool_id` (number), present only when a spool is on the tool (004, 014). A person's assignment of a material copies the material's `type` and leaves `abbreviation` `""` (`036-sla-01-assign-unknown-tool.json`, `355-q9-idle-put-2-petg.json`); a printer's abbreviation-only report gives `abbreviation` set and `type` `""` (003, tool 2).

GET `/printers/tools` → 200 `{"tools":[…],"total":N}`. `total` is the number of printers, not of rows (7 printers, 22 rows; `461-q9-all-tools.json`). One flat row per tool of every printer, each with `device_id`, `tool_id` (string, e.g. `"0"`, `"0.3"`), `from_nfc` (bool) always; the other fields only when they have a value: `by`, `material_uuid`, `material_name`, `brand_name`, `type`, `abbreviation`, `color_rgba`, `color_family` (e.g. `"grey"`), `spool_id`, `spool_uuid`, `remaining_weight_g`, `full_weight_g`. A tool with no assignment has only the three fields. No `reported`, `assign`, `unassign`, `state` or `kind`.

`tool` on a spool (GET `/spools`, POST `…/tools/{tool}/spool`): `{"device_id":"<uuid>","tool_id":"0","gone":false}` while the spool is on a tool, `null` otherwise (`462-q9-spools.json`, `016-merge-12-spools.json`). `gone` was `false` in every case; when it is `true` is not checked (a removed printer gives `tool: null`, 6.9).

Observed in Connect Local (black box, 2026-12-05). Case files: `003-reported-variants.json`, `004-merge-00-unknown.json`, `014-merge-10-report-tag-a.json`, `016-merge-12-spools.json`, `036-sla-01-assign-unknown-tool.json`, and `349-q9-setup.json` … `462-q9-spools.json`.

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

No body, a JSON string, `{bad` or `null` → the same 400 (cases 189–190, 228–229): `filters are not a JSON object of at most 2048 bytes: invalid`.

Observed (cases 155–156): an account that never saved filters gets `{"filters":{}}`; a viewer's `PUT` → 403 (the core's, `operate_resource`).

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
5. **Catalogue**: `POST …/catalogue/download` → 202; about 15 s later `GET …/catalogue` shows `loaded: true` (2026-12-02: 144 brands, 16 713 materials, 18 946 packages, 116 containers, 464 skipped; the same on live `ae8b2bb0…` and on a28c37c `a78f16a5…`).
   **Pinned catalogue**: the module's settings `catalogue_url` (https only) and `catalogue_ca` (a PEM file it trusts beside the system roots) are set over the core API: `GET /api/v1/resources/sink/materials` (note its `ETag`), put both into its `config`, `PUT` the whole body back with `If-Match: <etag>`. The module restarts (503 for a moment). The ZIP is served over HTTPS on 127.0.0.1 with a self-signed certificate (`subjectAltName=IP:127.0.0.1`); nothing is installed system-wide. `bb.py --catalogue-zip` does all of it.
6. **Printer reports**: the demo's simulated fleet reports only an abbreviation per tool, no NFC data. A fake printer speaks the xBuddy protocol instead: `POST /p/register` → `Code` header; `GET /p/register` with `Code` → `Token` header (the demo admits printers without approval); `GET /p/ws` with `Fingerprint`, `Token` and `Sec-WebSocket-Protocol: prusa-connect`. It then sends an INFO event in the tree shape (`tool_count`, `tools.<id>.material_package_instance` with `uuid`, `actual_netto_full_weight`, `package.uuid`, `package.material.{uuid,abbreviation,type,primary_color.color_rgba}`) and tree telemetry (`tools.<id>.{odometer_id,odometer_e,consumed_weight}`).
7. **Repeatable run**: `scripts/materials-blackbox/run.sh [out-dir]` does steps 2–6 from a clean demo directory and stores one response per case. See its README.
8. **Run on the pinned data** (as done 2026-12-02, 110 cases, output in `/tmp/out-cl-a28c37c`):
   ```bash
   npm install --prefix /tmp/pnpm pnpm@11.3.0
   git -C reference/openprinttag-database archive --prefix=openprinttag-database-main/ -o /tmp/opt-a28c37c.zip a28c37c
   PATH=/tmp/pnpm/node_modules/.bin:$PATH CATALOGUE_ZIP=/tmp/opt-a28c37c.zip scripts/materials-blackbox/run.sh /tmp/out-cl-a28c37c
   ```
   Cases with `catalogue_files` (105–110) serve their own tiny ZIP the same way; they run last because they replace the catalogue.
   Other accounts (Q5): `POST /api/v1/auth/accounts` `{"username","password","role"}` with the demo account's cookie (role `viewer`/`operator`/`admin`, or none), then log in as that account and mint a credential.

## 12. Source Attribution Summary

| Behaviour Area | Source |
|----------------|--------|
| OpenPrintTag database ZIP layout, manifest, UUID derivation namespaces, material classes, FFF types, tags, certifications, NFC data format (main/aux sections, instance/package/material UUID) | OPT spec (`reference/openprinttag-specification`, `reference/openprinttag-architecture`) |
| Catalogue download limits, import timeout, skip-and-count, field mapping, max_spools, archive reasons, spool weight limits, custom material field set and limits, printer state groups, tool report structure, assignment rules (including aliases), consumption accounting (odometer, tag priority, restart), merge behaviour, event names, error codes, list filters, location case-insensitive uniqueness | Observed in Connect Local (`reference/prusa-connect/extensions/materials` @ 2e8c62b) |

---

## 13. Open Points (Not Checked)

- The full mapping from a hex colour to its family (2.1.3 has samples only): black-box sampling of 16 713 colours is possible but was not done; the rule itself cannot be read off a sample.
- Other spellings of a true flag (`t`, `True`, `yes`) for `favourites`, `custom`, `in_stock`, `assigned`, `desc` (cases 169–171 tried `1`, `TRUE`).
- `max_spools`: no 2001 spools were built (§5.1).
- Why an unassign on an NFC tool answers 204 yet the assignment is shown again (6.6): whether it is dropped and re-made from the stored report, or never dropped, cannot be told apart from outside.
- How long a permission change takes to reach this module (a per-person cache of yes/no answers): needs a second account and a permission withdrawn mid-test; not done.
- The events published on the host bus (§10): the black box reads only HTTP; the event stream was not subscribed to.
- Spelling of the error codes not met in the runs (`no_principal`, `material_invalid`, `location_invalid`, `not_operator`, `not_reported`, `store_failed`, `spool_invalid`).
- Busy / printing / attention states (6.5): the fake printer only sent `IDLE`.
- How the id of a package without `uuid` and `gtin` is formed from its slug (§1.4): two samples observed, rule not checked.
- Which rule dropped each of the 464 files skipped at a28c37c (§1.2).
- Starring another account's custom material by an account that may write (§3.4): the harness has only a viewer, refused by the core first (case 147).
- The body size between 2 049 and 10 000 bytes where `PUT /list-filters` turns from the module's detail to `invalid: http: request body too large` (§8).
- A custom material's text that is not valid UTF-8 (§3.1): JSON from the harness is always UTF-8.
- Whether a material with spools keeps its fields once a new catalogue no longer holds it (§1.6).
