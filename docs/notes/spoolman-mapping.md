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

## Where it stands

- **Fits:** spool id, weights, location, notes, archived; filament name, type, colour; vendor name.
- **Gaps that decide whether this works:**
  1. `use_length` needs the exact diameter and a density: our catalogue keeps the diameter in whole mm
     and the density only when the YAML has it.
  2. Spoolman's filament and vendor ids are integers; ours are uuids.
  3. Moonraker needs the websocket on `/api/v1/spool`; the hub has none for this yet.
- **Missing, shown by a client:** `last_used`, `lot_nr` (OctoPrint-Spoolman).
- **Not checked:** Mainsail and Fluidd; FastAPI's 422 body; Spoolman's filter grammar.
