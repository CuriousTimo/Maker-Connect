# Audit: Spoolman's API over Materials (hub, `/spoolman/api/v1`; #126)

Reference: Spoolman (`aaeccd5`, Donkie/Spoolman, MIT, `version = "0.27.1"`), `reference/Spoolman`. Paths below are
relative to its `spoolman/`.
Ours: `crates/hub/src/materials/spoolman.rs`, migration `crates/hub/src/materials/migrations/20261208002000_spoolman_api.sql`.
Design: [`docs/design/spoolman-api.md`](../design/spoolman-api.md).
Checker: `scripts/spoolman-api-audit-check.py` (cuts Spoolman's own functions and tables out of `reference/` with `ast`,
runs them on the cases in `crates/hub/tests/spoolman-api-cases.json` and compares with the answers there; the hub's test
`the_cases_as_spoolman_answers_them` runs ours on the same file).

| Item | Reference | Ours | Result |
|---|---|---|---|
| Filter terms: commas, quoted terms, empty terms (11 cases) | `database/utils.py` `split_filter_terms` | `split_filter_terms` | identical (11/11) |
| Sort parameter and its errors (10 cases) | `database/utils.py` `parse_sort` | `parse_sort` | identical (10/10) |
| Density when absent: the table, else 1.24 (7 cases) | `tags/decode.py` `density_or_fallback`, `APPROXIMATE_DENSITY_BY_MATERIAL`, `_FALLBACK_DENSITY` | `density_or_fallback` | identical (7/7) |
| Length to weight and back (7 cases) | `math.py` `weight_from_length`, `length_from_weight` | the same names | identical (7/7, the doubles bit for bit) |
| A filament's match within tolerance (7 cases) | `database/tag.py` `_matches` | `matches` | identical (7/7) |
| Material types, ranges, tolerances (3 tables) | `tags/openprinttag.py` `MATERIAL_TYPE_MAP`; `database/tag.py` `_MIN_*`, `_MAX_*`, `*_MATCH_TOLERANCE_*` | `MATERIAL_TYPES`, `DIAMETER_MM`, `DENSITY_G_CM3`, `WEIGHT_G`, `*_TOLERANCE_*` | identical (3/3) |
| String filters: part, exact in quotes, empty | `database/utils.py` `add_where_clause_str`, `add_where_clause_str_opt` | `str_filter` | unit test `string_filters_match_as_spoolman_does` |
| Sort fields and their errors; nulls last | `database/utils.py` `parse_nested_field`, `order_by_clauses`; `database/spool.py:221-249` | `sort_path`, `compare`, `spool_sort_values` | unit test `sort_is_parsed_as_spoolman_parses_it` |
| OpenPrintTag fields to vendor, filament, spool; only FFF; the checks | `tags/decode.py:303-323`, `database/tag.py:399-476`, `database/spool.py:85-100` | `decode`, `product`, `project_in` | unit test `the_decoder_falls_back_as_spoolman_does`; route test `a_spool_answers_as_spoolman` |
| Answers: fields, null fields left out, `x-total-count`, 404 `message` | `api/v1/models.py` `Vendor`, `Filament`, `Spool.from_db`; `api/v1/router.py:40-44`; `api/v1/spool.py:417-423` | `project_in`, `answer_list`, `one` | route test `a_spool_answers_as_spoolman` |
| `PUT /spool/{id}/use`: the two 400s, length to weight, `used_weight` at least 0, `first_used`, `last_used` | `api/v1/spool.py:948-981`, `database/spool.py:1121-1213` | `use_spool` | route test `a_spool_answers_as_spoolman` |
| Websockets: `{"status":"healthy"}`, events to every level along the path, envelope | `ws.py`, `api/v1/router.py:92-107`, `api/v1/models.py:897-921`, `database/spool.py:1323-1333` | `session`, `events`, `reaches` | unit tests `events_go_to_every_level_along_the_path`, `a_changed_vendor_is_one_vendor_event`; route test `a_spool_answers_as_spoolman` (a socket on `/spool` gets `updated` after `use`) |

Run 2026-12-08: 45 of 45 cases identical, 0 differ.

Where ours differs (ours, storage only; design "How our store becomes Spoolman's"):
- Vendors and filaments are computed from Materials on each request; only their ids are stored. A filament's values come
  from its first spool. In Spoolman they are rows that stay as created. A vendor or filament no spool uses is not listed.
- Every spool goes through Spoolman's OpenPrintTag path, also one entered by hand; Spoolman runs it on a scan.
- A spool's initial weight: our full minus empty weight, else the full weight, else the package's net weight.
- `use` also lowers Connect Local's remaining weight (at least 0); Connect Local setting the remaining weight sets
  `used_weight` as Spoolman's update does.
- Events are found by comparing the projection after each committed transaction in the space (and after a catalogue
  import) with what the socket last sent.

Not covered:
- Writes to vendors, filaments and spools (`POST`, `PATCH`, `DELETE`), `measure`, `/info`, `/backup`, `/metrics`,
  `/spool/group`, `/spool/field/…`, `/field/…`, `/setting` (its sockets are served and stay silent), `/material`,
  `/article-number`, `/lot-number`, `/location`, `/search`, `/export/…`, `/external/…`, tags and scans: not served.
- The date filters (`first_used`, `last_used`, `registered`), `tag`, `color_hex` with `color_similarity_threshold`, and
  `extra.*` filters: not served. FastAPI's 422 bodies: not checked; ours answer 422 without a body.
- Sort by an extra field: none exist here, so the order stays.
- Whether uvicorn pings a socket: not checked; ours sends none.
- The catalogue's `type` strings against `MATERIAL_TYPE_MAP` (a type not in it gives no material): not checked.
- Not tried against Moonraker, OctoPrint-Spoolman or another real client.
