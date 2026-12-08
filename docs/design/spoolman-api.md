# Spoolman's API over Materials (#126)

Status: **approved** (owner, 2026-12-08: "bouw het dan gewoon"); built on branch `wip/spoolman-api`. The four
places in [`materials.md`](materials.md) that ruled Spoolman out are changed for this layer.

The hub answers as a Spoolman server, so Spoolman's clients work against it without a Spoolman of their
own, while the data stays in Materials. It is a layer: no second store for materials or spools. The
field-by-field mapping and the evidence are in
[`docs/notes/spoolman-mapping.md`](../notes/spoolman-mapping.md) (below: "the note").

## The rulings this builds on

| Ruling | Where |
|---|---|
| "haal heel spoolman er uit en plan op openprinttag alleen" (2026-12-02) | [`materials.md`](materials.md), the rulings |
| Spoolman "possible again as an API layer over the OpenPrintTag store; first a field-by-field mapping" (2026-12-06, #126) | the note |
| "moonraker en klipper is eigenlijk niet leading in deze. we zijn met spoolman compatibility bezig niet met moonraker/klipper" (2026-12-08) | the note |
| "vooral rekening houden met de bestaande spoolman openprinttag" (2026-12-08) | the note |
| "bouw het in de/een eigen branch" (2026-12-08) | this design; branch `wip/spoolman-api` |
| "bouw het dan gewoon" (2026-12-08): the design approved, its open points decided below | this design |

## The reference

One reference, to the letter (CLAUDE.md §2): **Spoolman**, `reference/Spoolman` (Donkie/Spoolman),
`aaeccd5` (2026-12-07), MIT, `version = "0.27.1"` (`pyproject.toml:3`). Whether its OpenPrintTag code is in
a release: not checked; we pin the commit. Its code is ported, not paraphrased, with the source named at
the top of each module.

Moonraker, Klipper and OctoPrint-Spoolman are not a reference. They are used only to test against.

The Spoolman layer removed in #275 (`git show 592e652^`) is history, not a source: a part of it may be
taken back only where the audit shows it identical to Spoolman at `aaeccd5`.

## How our store becomes Spoolman's

Spoolman's own OpenPrintTag path (`spoolman/database/tag.py:399-476`, `spoolman/tags/decode.py:303-323`)
is its only code that turns OpenPrintTag fields into a vendor, a filament and a spool. Every one of our
spools, tagged or entered by hand, goes through that path; the inputs come from the catalogue or custom
material, the package, the container and the spool (the note, "Our store through that path"). So the
keys, the fallbacks (density table, else 1.24; diameter 1.75), the range checks and the rule that only
`FFF` appears all come from Spoolman. SLA spools and spools that fail a range check do not appear.

**Live, not stored.** Vendor and filament are computed from Materials on each request. Only their integer
ids are stored, per space, with Spoolman's matching key: the vendor by exact name
(`database/tag.py:272-283`), the filament by name, material, vendor, colour, diameter within 0.01 and
weight within 1.0 (`:325-326`, `:341-361`). A change in Materials (our UI, a custom material, a
catalogue import) sends Spoolman's `updated` event, as a change in Spoolman does
(`database/filament.py:326`). This holds as long as vendor and filament are read-only; writing them is a
new decision.

**Consumption: both weights.** Connect Local keeps a remaining weight, never below 0 (behaviour §7);
Spoolman keeps a used weight and derives the remaining (`database/spool.py:1130-1137`,
`api/v1/models.py:441-454`). The spool gets `used_weight_g` next to `remaining_weight_g`, and every write
updates both:

| Write | `remaining_weight_g` | `used_weight_g` |
|---|---|---|
| Spoolman `use(w)` | `max(remaining − w, 0)` | `used + w`, at least 0 |
| Connect Local consumption `w` (§7, #284) | `max(remaining − w, 0)` | `used + w` |
| Connect Local sets the remaining weight | as given | `max(initial − remaining, 0)` if the initial weight is known (Spoolman's rule, `database/spool.py:1083-1086`), else unchanged (ours, storage only) |

## What we build first

Branch `wip/spoolman-api`. Under `/spoolman/api/v1/`; Spoolman mounts its API at
`env.get_base_path() + "/api/v1"` (`main.py:57`) and has "no authentication by design" (`security.py:2-3`).
A client signs in with a space API token as every app does ([`links.md`](links.md) L4): `Authorization:
Bearer mct_…`, or, for a client that sends no header, in the address the hub already takes:
`http://<hub>/t/mct_…/spoolman` as Spoolman's address (`crate::auth::token_paths`).

| Part | What | Spoolman |
|---|---|---|
| Migrations (`crates/hub/src/materials/migrations/`) | `catalogue_package.filament_diameter` (the YAML value as written; `diameter_um` stays the Connect Local answer); on `material_spool`: `diameter_mm`, `used_weight_g` (filled as on create), `first_used`, `last_used`; tables `spoolman_vendor` and `spoolman_filament` (space, id, key, `registered`), row-level security per space | `openprinttag.py:442`, `database/models.py:57`, `database/spool.py:93-100`, `:1205-1208` |
| Projection (`materials/spoolman/project.rs`) | the field mapping, density table, range checks and matching, ported | `tags/decode.py`, `database/tag.py` |
| Read routes | `GET /vendor`, `/vendor/{id}`, `/filament`, `/filament/{id}`, `/spool`, `/spool/{id}`; their query parameters, `x-total-count`, 404 body, null fields left out | `api/v1/*.py`, `router.py:40-44`, `spool.py:191`, `:417-423` |
| `PUT /spool/{id}/use` | `use_length` and `use_weight`, the two 400s, length to weight | `spool.py:963-979`, `math.py:20-22` |
| Websockets | root `/api/v1/` and `/vendor`, `/filament`, `/spool`, `/setting`, each also per id; `{"status":"healthy"}` on any text; events `added`, `updated`, `deleted` to every level, after commit, from every writer (our UI, Connect Local routes, the import, `use`); a broadcast in memory per space, no pings | `router.py:92-107`, `ws.py:59-81`, `database/spool.py:1323-1333` |
| `GET /health` | as Spoolman | `router.py:68` |
| Audit | `docs/audits/spoolman-api.md` and `scripts/spoolman-audit-check.py`: Spoolman's code and ours on the same examples; a "not covered" list | CLAUDE.md §2 |

Order: migrations → projection with its audit rows → read routes → `use` → websockets → `/health`. Then
testing with Moonraker and OctoPrint-Spoolman.

**Not covered in this build** (not served; in the audit's list): `POST`, `PATCH` and `DELETE` on vendor,
filament and spool; `measure`; `/spool/group`, `/spool/field/…`; `/field/…`; `/setting` routes; the
derived lists (`/material`, `/article-number`, `/lot-number`, `/location`); `/search`; `/export/…`; the
tag routes and scan websockets; `/metrics`. Out: `/external/…` (SpoolmanDB, against "OpenPrintTag only")
and `/backup`.

## Decided when building

- The token: the space's API tokens (`mct_…`), in a header or in the address (`/t/<token>/`); reading needs
  `stock.view`, `use` needs `stock.use`, as Materials' spools.
- `/info`: not served. Spoolman's answer describes its own installation (`api/v1/models.py:847-861`); only
  `version` could be quoted.

To read before a later step (not checked): Spoolman's date and extra-field filters, FastAPI's 422 body, the
catalogue's `type` strings against Spoolman's abbreviations (`tags/openprinttag.py:30-72`), and the unit of
a custom material's `diameter_um`. Connect Local's consumption (§7, #284) is not built yet; its
`used_weight_g` update lands with #284.

## What this changes in `materials.md`

For this layer only (done):
- the rulings table gets the 2026-12-06 and 2026-12-08 rulings above;
- "Spoolman is not in the picture" becomes: Materials is the one store; Spoolman's API is a layer over it;
- "Issues: #126 … moved to the possible-feature list" becomes: #126 is built as this layer;
- "Not in this design: Spoolman in any form" becomes: no Spoolman store, no SpoolmanDB.
