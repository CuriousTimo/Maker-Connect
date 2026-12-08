# Spoolman's API on our OpenPrintTag store: the field mapping (#126)

Owner, 2026-12-06 (#126): Spoolman "possible again as an API layer over the OpenPrintTag store; first a
field-by-field mapping of Spoolman's API onto OpenPrintTag". Owner, 2026-12-08: "ja, maak de
mapping-notitie". The aim, as agreed: the hub answers as a Spoolman server, so that Spoolman's clients
work against it without a Spoolman of their own, while the data stays in Materials.

This is a note, not a design: nothing is built or decided. By CLAUDE.md §2 the API would follow
Spoolman to the letter (paths, fields, status codes, behaviour); what is ours stays in our UI.

## Sources

| What | Tree | Commit | Licence |
|---|---|---|---|
| The server | `reference/Spoolman` (Donkie/Spoolman) | `aaeccd5` (2026-12-07) | MIT |
| Client: Klipper's Moonraker | `reference/moonraker` (Arksine/moonraker), `moonraker/components/spoolman.py` | `73e8d79` (2026-12-02) | GPL-3.0 |
| Client: OctoPrint-Spoolman | `reference/octoprint-spoolman` (mdziekon/octoprint-spoolman) | `eceb053` (2025-10-18) | AGPL-3.0 |
| Client: OrcaSlicer | `reference/OrcaSlicer` (SoftFever/OrcaSlicer, sparse: `src/slic3r/Utils`, `src/slic3r/GUI`) | `69405de` (2026-12-07) | AGPL-3.0 |
| Ours | `crates/hub/src/materials/migrations/*.sql`, `docs/notes/materials-behaviour.md` | this branch | — |

Read by two ref-scout passes (server; clients). Spoolman paths below are relative to
`reference/Spoolman/spoolman/`.

**OrcaSlicer does not talk to Spoolman**, neither directly nor through Moonraker's `/server/spoolman/*`;
its one mention is a comment (`MoonrakerPrinterAgent.cpp:1082`). It drops out of the client list.
Mainsail and Fluidd, which reach Spoolman through Moonraker's proxy, are **not checked** (not in
`reference/`).

## What the clients use

**Not leading** (owner, 2026-12-08: "moonraker en klipper is eigenlijk niet leading in deze. we zijn
met spoolman compatibility bezig niet met moonraker/klipper"). Spoolman itself is the one reference;
what a client uses decides neither scope nor behaviour. The clients are kept here as something to
test against.

| Spoolman API | Moonraker | OctoPrint-Spoolman |
|---|---|---|
| WS `/api/v1/spool`: event `resource`, `type == "deleted"`, `payload.id` | yes (`spoolman.py:87`, `:201-209`); the open socket is its "connected" state (`:161`); reconnects after 2 s (`:51`, `:175`) | no |
| `GET /api/v1/spool/{id}`: only the status (404 = gone) | yes (`:218-225`), on each connect | no |
| `GET /api/v1/spool`, no query | only through its proxy | yes (`SpoolmanConnector.py:104-113`) |
| `PUT /api/v1/spool/{id}/use` with `{"use_length": mm}` | yes, every `sync_rate` s, default 5 (`:44`, `:309-313`) | yes, on pause, done, failed, cancelled (`:173-180`, `PrinterHandler.py:31-37`) |
| `use_weight` | no | no |
| Any `/v1/...` passed through | yes: `POST /server/spoolman/proxy`, path must start `/v1/` (`:343-374`) | no |
| Error body `message` | read (`:258`, `:381`) | not read |
| Version check (`/info`, `/health`) | none | none |
| Auth | none sent | optional header, name and key from its settings (`SpoolmanConnector.py:35-36`) |

Spool fields OctoPrint-Spoolman reads: `id`, `remaining_weight` (its validity test,
`getSpoolmanSpools.js:64-67`), `used_weight`, `last_used`, `lot_nr`, `filament.name`,
`filament.material`, `filament.vendor.name`, `filament.weight`, `filament.color_hex`,
`filament.multi_color_hexes`, `filament.multi_color_direction`, `filament.diameter`,
`filament.density`. Moonraker reads no spool field. Both report consumption **as length in mm**,
never as weight.

**How a client is pointed at the hub:** Moonraker keeps the path of its `server` option
(`spoolman.py:78-87`: `host = url_match["host"].rstrip("/")`, then `f"{scheme}://{host}/api"`), so a
URL such as `http://<hub>/spoolman/<token>` would reach `/spoolman/<token>/api/v1/...`. OctoPrint-Spoolman
strips a trailing `/` and appends `/api/v1` (`SpoolmanConnector.py:16-30`) and can send a header. How the
hub would take a space token from either is ours to choose (our side of the wire, not checked further).

## Spool

Spoolman `Spool` (`api/v1/models.py:345-431`) against our `material_spool`
(`20261204000100_locations_spools.sql`).

| Spoolman | Ours | Fit |
|---|---|---|
| `id` int | `id` bigint | same |
| `registered` datetime | `created_at` (RFC 3339 text) | same, reformatted (Spoolman writes `Z`, `models.py:19-26`) |
| `first_used`, `last_used` | — | **missing**; `use` sets both (`database/spool.py:1121-1213`); OctoPrint shows `last_used` |
| `filament` (embedded) | `material_uuid` → catalogue material or custom material | see Filament |
| `initial_weight` (net) | `full_weight_g − empty_weight_g` | `full_weight_g` is the full spool **with** its spool (`materials.js:93-98`); remaining is net (behaviour §5.1, case 252: full 1000, empty 200, remaining 900 → 422). Without `empty_weight_g`: not derivable |
| `spool_weight` (tare) | `empty_weight_g` | same |
| `used_weight` | — (we keep `remaining_weight_g`) | derived: `initial − remaining`; without both weights none |
| `remaining_weight` | `remaining_weight_g` | same; Spoolman derives it as `max(initial − used, 0)` (`models.py:441-460`) |
| `used_length`, `remaining_length` | — | derived from weight, density, diameter (`math.py:8-39`); see the diameter gap |
| `location` (text) | `location_id` → `material_location.name` | same, by name |
| `lot_nr` | — | **missing** (OctoPrint shows it) |
| `comment` | `notes` | same |
| `archived` bool | `archived_at` not null | same |
| `price`, `extra`, `tags` | — | missing; `extra` would be `{}`, `tags` `[]` |

## Filament

Spoolman `Filament` (`models.py:213-314`) against an OpenPrintTag material (catalogue `body`, or
`material_custom.body`), its package and container (behaviour §1.3).

**Correction:** a Spoolman filament is not a material alone. `database/tag.py:341-342`: "A filament is
one product: vendor, name, material, color, diameter and nominal weight together." On our side that is
a material together with a package; see "Spoolman's own OpenPrintTag path" below.

| Spoolman | Ours | Fit |
|---|---|---|
| `id` **int** | material `uuid` **text** | **gap**: Spoolman's ids are integers; a uuid ↔ int table would be ours |
| `name` | `name` | same |
| `vendor` | `brand_name` / brand | see Vendor |
| `material` | `type` ("PLA") | same idea |
| `density` **required**, g/cm³ | `density` **optional** | **gap** when absent (behaviour §1.3 line 48: absent keys stay absent) |
| `diameter` **required**, mm | `diameter_um` | **gap**: behaviour §1.3 shows `1.75` → `diameter_um: 1` and `2.85` → `2` (whole mm), too coarse for `use_length` |
| `weight` (net, full spool) | package `net_weight_g` | per package, not per material |
| `spool_weight` | container `empty_weight` | via package → container |
| `color_hex` (6-8 hex, no `#`) | `color_rgba` (`#rrggbb[aa]`) | same, `#` stripped |
| `multi_color_hexes`, `multi_color_direction` | `secondary_colors` (custom materials) / — | colours partly; direction **missing** |
| `settings_extruder_temp` (one °C) | `min_print_temp`, `max_print_temp`, `preheat_temp` | **no one field**; which one would be a choice |
| `settings_bed_temp` (one °C) | `min_bed_temp`, `max_bed_temp` | same |
| `article_number`, `price`, `comment`, `external_id` | — (package `gtin` is not an article number) | missing |

## Vendor

| Spoolman | Ours | Fit |
|---|---|---|
| `id` **int** | brand `uuid` text | **gap**, as Filament |
| `name` | `catalogue_brand.name` | same |
| `empty_spool_weight` | — | missing (Spoolman falls back to it in `measure`, `database/spool.py:1231-1300`) |
| `comment`, `external_id`, `extra` | — | missing |

## Consumption: `PUT /spool/{id}/use`

Spoolman converts `use_length` to weight with `weight_from_length(length, diameter, density)` and adds it
to `used_weight`, at least 0 (`database/spool.py:1121-1213`). Both clients send only `use_length`. On
our store that means: `remaining_weight_g −= weight`, which needs the filament's **density and exact
diameter**: the two gaps above. Without them the hub could not answer `use` as Spoolman does.

## What else Spoolman has (not used by these clients)

Vendors and filaments with full CRUD, `/spool/group`, `/spool/field/{field}`, `/spool/{id}/measure`
(gross weight in, see #134), tags and `/tag/scan`, `/setting`, `/field` (extra fields), `/export`,
`/external/*` (SpoolmanDB), `/search`, `/backup`, `/info`, `/health`, `/metrics`, and WS on `/`,
`/vendor`, `/filament`, `/setting`. Mainsail and Fluidd may use some of them through Moonraker's proxy:
**not checked**.

## Spoolman's own OpenPrintTag path

Spoolman already reads OpenPrintTag tags and turns them into a vendor, a filament and a spool. Whether
this is in a released Spoolman version is **not checked** (the checkout's history is shallow). This is
the only Spoolman code that maps OpenPrintTag data onto its own objects, so it is the starting point
(owner, 2026-12-08: "vooral rekening houden met de bestaande spoolman openprinttag").

**Routes:**

| Route | Where |
|---|---|
| `POST /api/v1/tag/scan` | `api/v1/tag.py:126-232` |
| `GET /tag/reader` | `api/v1/tag.py:299-319` |
| WS `/tag/scan`, `/tag/scan/{reader_id}` | `api/v1/tag.py:322-356` |
| `POST /spool/{id}/tag`, `DELETE /spool/{id}/tag/{uid}` | `api/v1/spool.py:880`, `:916` |
| `POST /filament/{id}/tag`, `DELETE /filament/{id}/tag/{uid}` | `api/v1/filament.py:570`, `:606` |

- Scans are "ephemeral -- broadcast only, never stored" (`api/v1/tag.py:137`). Readers are kept in
  memory only (`:305`).
- The table `tag` (`migrations/versions/2026_08_13_1000-fe4970567bb3_tags.py:33-61`) keeps `uid`
  (unique), the target (spool or filament), `format` and `added`. Nothing decoded is stored on the tag.
- Only format `"openprinttag"` is decoded (`tags/decode.py:283-285`). "Only the fields Spoolman reads
  are decoded" (`tags/openprinttag.py:6`).

**Which OpenPrintTag key becomes which Spoolman field** (`tags/decode.py:303-323`,
`database/tag.py:399-476`):

| OpenPrintTag key | Spoolman field | Fallback or rule |
|---|---|---|
| 8 `material_class` | gate only | only `"FFF"` creates (`api/v1/tag.py:183`) |
| 10 `material_name` | `filament.name` | — |
| 9 `material_type` | `filament.material` | enum key → abbreviation (`openprinttag.py:28-73`); unknown → unset |
| 11 `brand_name` | `vendor.name` | — |
| 4 `gtin` | `filament.article_number` | `str(gtin)` (`decode.py:313`) |
| 19 `primary_color` | `filament.color_hex` | first 3 bytes, alpha dropped (`openprinttag.py:191-192`) |
| 29 `density` | `filament.density` | `density_or_fallback(material)` (`database/tag.py:401`): Spoolman's table (`decode.py:226-240`), else `1.24` (`:245`) |
| 30 `filament_diameter` | `filament.diameter` | `1.75` (`database/tag.py:402`) |
| 16 `nominal_netto_full_weight` | `filament.weight` | — |
| 18 `empty_container_weight` | `filament.spool_weight`, `spool.spool_weight` | — |
| 17 `actual_netto_full_weight` | `spool.initial_weight` | absent → `filament.weight` (`database/spool.py:89-91`) |
| 34/35 print temperatures | `settings_extruder_temp` | `max or min` (`decode.py:305`) |
| 37/38 bed temperatures | `settings_bed_temp` | `max or min` |

The density table is Spoolman's own, not the spec's per-type `default_properties.density`
(`material_type_enum.yaml` in `reference/buddy-8.0.2/lib/OpenPrintTag`); the two differ.

**Range checks** (`database/tag.py:294-310`): diameter 0.5–5.0, density 0.3–10.0, weights 1–50000.
Outside them nothing is created (`api/v1/tag.py:197-200`).

**Create or match** (only with `create: true` and an unlinked tag, `api/v1/tag.py:184`):
- Vendor: by exact name, else created (`database/tag.py:272-283`).
- Filament: reused when `name`, `material`, `vendor_id` and `color_hex` are equal, diameter within 0.01
  and weight within 1.0 (`:325-326`, `:348-361`). "Without a name or a material there is no product to
  match, so nothing is reused" (`:343`).
- Spool: always new (`:466-473`). The tag is linked; events go out only for rows actually created
  (`:475-486`).

## Our store through that path

Every input of the decoder exists in our store:

| Decoder input | Ours |
|---|---|
| name, type, colour, density, temperatures | catalogue `material` body (`materials.rs:1365-1385`) or `material_custom.body` |
| `brand_name` | catalogue brand name via `brand_slug`; custom `brand_name` |
| `gtin`, `nominal_netto_full_weight`, `filament_diameter` | package (`materials.rs:1388-1414`) |
| `empty_container_weight` | container `empty_weight_g` via the package |
| `actual_netto_full_weight` | the spool's `full_weight_g − empty_weight_g` |

The most faithful projection: Spoolman's state is what it would hold if each of our spools had gone
through that path, and its remaining weight then applied as `spool.create` does
(`database/spool.py:93-100`). Keys and fallbacks then all come from Spoolman. Catalogue materials
without a spool get no filament, as in Spoolman.

**Where it does not fit:**
- Spools entered by hand came from no tag; Spoolman uses the path only on a scan.
- SLA spools, and values outside the range checks, do not appear (`api/v1/tag.py:183`, `:197-200`).
- Our `type` is text; Spoolman's material comes from the enum. A `type` that is not one of its
  abbreviations gives no material, and then no filament is reused. Which values the catalogue holds:
  **not checked** (the openprinttag-database repo is not local).
- We keep `remaining_weight_g`, at least 0. Spoolman keeps `used_weight`, which `use` lets grow past
  the initial weight (`database/spool.py:1130-1137`); after over-use the wire differs.
- Spoolman refuses a remaining weight without an initial weight (`database/spool.py:95-99`).
- In Spoolman, vendor and filament are ordinary rows, editable and not changed by later data. A live
  projection from our catalogue changes after a re-import and has nowhere to write a `PATCH`.

## The three gaps, closed with Spoolman as the yardstick

1. **Diameter and density.**
   - The exact diameter is required: Spoolman reads and stores it as a float (`openprinttag.py:442`,
     `database/models.py:57`). Our import truncates it to whole mm (`materials.rs:1407-1410`, as Connect
     Local answers), so 1.75 becomes 1, which passes the 0.5–5 check and gives wrong weights. Keep the
     YAML value in a column of its own on `catalogue_package` (the `body` stays the Connect Local
     answer) and on `material_spool` (the package can disappear on re-import).
   - Absent diameter → 1.75; absent density → Spoolman's table, else 1.24; outside the ranges → not
     shown. All from Spoolman's path above.
   - The unit of a custom material's `diameter_um` (`materials.rs:593-599`): **not checked**.
2. **Integer ids.** Our spool ids are already integers (`material_spool.id bigint identity`). Vendors
   and filaments need stored ids, keyed as Spoolman matches them: the vendor by exact name, the filament
   by the product tuple with its tolerances. Per space (one token, one Spoolman), from one global
   identity as `material_spool.id` is.
3. **The websockets.** All of Spoolman's: root `/api/v1/` (`api/v1/router.py:92-107`), `/vendor`,
   `/filament`, `/spool`, `/setting` and each per id (`vendor.py:158`, `:194`; `filament.py:409`, `:445`;
   `spool.py:427-442`, `:746`; `setting.py:59`, `:151`), and `/tag/scan`. Each answers any text with
   `{"status":"healthy"}`. One event reaches root, resource and id subscribers (`ws.py:59-81`): `type`
   (`added`, `updated`, `deleted`), `resource`, `date`, `payload`, without null fields (`ws.py:76`). Spoolman
   stores no events, so a broadcast in memory per space, after commit. Changes made through our own UI
   or the Connect Local routes must send events too. Spoolman sends no pings; whether uvicorn does:
   **not checked**.

Further, as soon as `use` is served: `first_used` and `last_used` on the spool
(`database/spool.py:1205-1208`). Fields we lack (`price`, `lot_nr`, `extra`) are simply absent on read,
as Spoolman leaves out null fields (`api/v1/spool.py:191`, `ws.py:76`); writing them needs storage.

## Spoolman's full API and what our store would need

| Route(s) | Needs |
|---|---|
| `GET /info`, `/health` | `/info` reports Spoolman's version, dirs and `db_type` (`router.py:48-65`) |
| `POST /backup` | a SQLite backup with a path in the answer (`router.py:76-89`): no equivalent |
| `GET /metrics` | off unless `SPOOLMAN_METRICS_ENABLED` (`env.py:522-537`) |
| vendor, filament, spool: list and `/{id}` | the projection and the id stores |
| vendor, filament, spool: `POST`, `PATCH`, `DELETE` | stored rows |
| `PUT /spool/{id}/use` | exact diameter, density fallback, `used_weight`, `first_used`/`last_used` |
| `PUT /spool/{id}/measure` | `spool_weight`, and `vendor.empty_spool_weight` (missing) |
| `GET /spool/group`, `PATCH /spool/field/{field}` | the projection, extra fields |
| `/field/{entity_type}…` (4 routes) | a registry of extra fields and their values |
| `/setting` (3 routes) | a table with Spoolman's setting keys |
| `GET /material`, `/article-number`, `/lot-number`, `/location`; `PATCH /location/{location}` | derived lists; the rename touches `material_location` |
| `GET /search` | the projection; its grammar **not checked** |
| `GET /export/{vendors,filaments,spools}` | the projection |
| `GET /external/filament`, `/filament/search`, `/material` | SpoolmanDB, which conflicts with "Spoolman out, OpenPrintTag only" (`docs/design/materials.md:288`) |
| tag routes | a tag table (uid, target, format, added); our spools keep no NFC UID; a CBOR decoder ported from Spoolman (MIT) |

Spoolman has no authentication: "the boundary that protects a user's data is the network"
(`security.py:2-3`). A space token as a path segment fits its base path (`main.py:57`) and changes
nothing else on the wire.

## Where it stands

- **Can it be built:** yes. Spoolman's own OpenPrintTag path answers the density, diameter and id
  questions; nothing found in Spoolman blocks it.
- **For the owner:**
  1. Whether to build it: #126 is on the possible-feature list (`docs/design/materials.md:303`).
  2. Stored vendor and filament rows (as Spoolman does; brings back Spoolman-shaped tables that #275
     removed) or a live projection from the catalogue (smaller, read-only).
  3. Whether the path also applies to spools entered by hand.
  4. Scope: read plus `use`, or the full API; `/external/*`, `/backup` and the version `/info` reports.
  5. `used_weight` stored as Spoolman does, or `remaining_weight_g` only (the wire differs after
     over-use); both Spoolman's `use` and Connect Local's consumption draw on one spool.
- **Not checked:** the openprinttag-database values (`type` strings, missing densities, out-of-range
  values), the unit of a custom material's `diameter_um`, uvicorn pings, the `/search` grammar,
  Spoolman's tag UI, Mainsail and Fluidd.
