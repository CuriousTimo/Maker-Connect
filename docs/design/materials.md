# Materials on OpenPrintTag (#275)

Status: **draft for the owner** (2026-12-02). Nothing here is built yet.

What the hub's Materials becomes: the OpenPrintTag database as its catalogue, and spools, locations,
custom materials and printer tools that behave **exactly** as Connect Local's Materials module does
from outside. This chapter says how we build that and in which order. It does not restate the
behaviour: every rule lives in [`docs/notes/materials-behaviour.md`](../notes/materials-behaviour.md)
(below: "behaviour §n"), and every rule there traces to an observed Connect Local answer or to the
OpenPrintTag spec.

## The rulings this builds on

| Ruling | Record |
|---|---|
| "ja, connect local als referentie, … https://database.openprinttag.org/ gebruiken" | `journal:issue-275-openprinttag:0018` |
| "niet commercieel, ga door met clean room": Connect Local is never ported as code; behaviour spec, our Rust from it, black-box proof | `journal:issue-275-openprinttag:0021` |
| "ik wil wel op het hart drukken dat je er geen compleet eigen richting aan gaat geven!" | `journal:issue-275-openprinttag:0023` |
| OpenPrintTag "in plaats van Spoolman": OpenPrintTag is the base | `journal:issue-275-openprinttag:0028` |
| "haal heel spoolman er uit en plan op openprinttag alleen" (2026-12-02): Spoolman leaves Maker Connect; it goes back to the list of possible features. Replaces 0018's "spoolman achter een flag" and 0029's "bevriezen" | this design |
| Spoolman "possible again as an API layer over the OpenPrintTag store" (2026-12-06, #126); "bouw het dan gewoon" (2026-12-08): Spoolman's API as a layer over this store, no Spoolman store | [spoolman-api.md](spoolman-api.md) |

## The sources

| What | Source | Pinned at |
|---|---|---|
| Behaviour of catalogue, materials, spools, locations, tools, consumption | Connect Local, observed from outside only: [`materials-behaviour.md`](../notes/materials-behaviour.md), cases in [`scripts/materials-blackbox/`](../../scripts/materials-blackbox/) | `reference/prusa-connect` `2e8c62b` (never read by whoever writes the Rust) |
| Catalogue data | `OpenPrintTag/openprinttag-database`, MIT | `a28c37c` (2026-12-01) |
| Field meanings, UUID derivation, FFF types, tags | `reference/openprinttag-specification`, `reference/openprinttag-architecture` | as checked out |
| What a Prusa printer sends about its tools and tags | Buddy 9.1.0 (`reference/buddy-9.1.0`, GPL-3.0), as the hub already reads it (`crates/hub/src/devices/buddy_tools.rs`) | `d63d016` |

The database as checked out: `data/brands` 144 files, `data/materials` 16 745, `data/material-packages`
19 375 (11 865 with a `gtin`), `data/material-containers` 119, `data/manifest.yaml` (`data_hash`,
`last_modified`), and `data/wash-media` (4, not in behaviour §1.2). The repository publishes no ZIP of
its own; Connect Local fetches GitHub's archive of the branch (behaviour §1.1).

## The whole picture

```mermaid
flowchart LR
    subgraph outside[Outside the hub]
        GH["GitHub: openprinttag-database<br/>branch archive (ZIP)"]
        P["Prusa printer (Buddy)<br/>tools, NFC tag, odometer"]
        A["Our agent's printers<br/>tools (no NFC)"]
    end
    subgraph hub[Hub]
        IMP["Catalogue import<br/>(behaviour §1)"]
        CAT[("Catalogue tables<br/>brand, material,<br/>package, container")]
        MAT["Materials module<br/>/materials /spools /locations<br/>/custom-materials /favourites<br/>/printers/…/tools /list-filters"]
        OWN[("Our tables<br/>custom materials, favourites,<br/>locations, spools, tool assignments,<br/>list filters")]
        LINK["Printer link<br/>prusa_connect.rs, buddy_tools.rs"]
        UI["Hub pages: Materials"]
    end
    GH -->|"HTTPS, on request"| IMP --> CAT
    P -->|"INFO, telemetry: tools"| LINK
    A -->|"telemetry"| LINK
    LINK -->|"tool reports"| MAT
    CAT --> MAT
    MAT <--> OWN
    UI --> MAT
```

There is one store for materials and spools: this one. Spoolman's own store is not in the picture (see
[Spoolman out](#spoolman-out)); Spoolman's API is a layer over this store ([spoolman-api.md](spoolman-api.md), #126).

## The parts we build

All of it in a new hub module, `crates/hub/src/materials/` with its own `migrations/`, as every hub
module is (`docs/design/README.md`, "Where the parts live").

| Part | Does | Behaviour | Issue |
|---|---|---|---|
| Catalogue import | Fetch the ZIP, read the YAML, derive missing UUIDs, swap the catalogue in one transaction, keep its state | §1 | #278 |
| Catalogue routes | `GET /catalogue`, `POST /catalogue/download`, `GET /catalogue/brands`, `GET /types` | §1.5, §1.6, §2.3 | #278 |
| Materials | List with `q`, filters, order, paging; detail; favourites; list filters | §2, §3.4, §8 | new step |
| Custom materials | Create, change (carried to its spools and tools), delete when unused | §3 | new step |
| Locations, spools | Locations; add 1–100, change, archive, delete, merge | §4, §5 | new step |
| Printer tools | Tool rows from the printer's reports, assign and unassign by the rules, add a reported spool | §6 | #284 |
| Consumption | Odometer and tag accounting into the spool | §7 | #284 |
| Errors | `application/problem+json`, codes `materials/…` | §9 | all |
| Pages | The Materials page on these routes | ours (UI) | new step |

## Catalogue import

```mermaid
flowchart TD
    R["POST /catalogue/download"] --> B{"An import running?"}
    B -->|yes| X["409 materials/IMPORT_RUNNING (§1.6)"]
    B -->|no| S["202; status = running, step = download"]
    S --> D["Download ZIP: HTTPS only, ≤10 redirects,<br/>5 min, ≤64 MiB, ≤50 000 entries, ≤1 MiB a file (§1.1)"]
    D -->|fails| F["status = failed, step = download;<br/>old catalogue stays"]
    D --> M["Read data/manifest.yaml: data_hash, last_modified"]
    M --> Y["For each YAML in brands, materials,<br/>material-packages, material-containers"]
    Y --> P{"Parses?"}
    P -->|no| K["skipped += 1"]
    P -->|yes| U{"Has uuid?"}
    U -->|yes| E["Map to the entity's fields (§1.3)"]
    U -->|no| V{"Derivable (§1.2, §1.4)?"}
    V -->|no| K
    V -->|yes| E
    E --> Y
    K --> Y
    Y -.->|"a failure here (§1.5: step = catalogue)"| F4["status = failed, step = catalogue;<br/>old catalogue stays"]
    Y -->|all read| T["step = store: one transaction replaces<br/>every catalogue row"]
    T -->|fails| F2["status = failed, step = store;<br/>old catalogue stays"]
    T --> OK["status = idle, loaded = true, counts"]
    S -.->|"10 min in all (§1.6)"| F3["status = failed"]
```

- The fields: the YAML holds `properties.min_print_temperature`, `primary_color.color_rgba`,
  `brand.slug`, `material.slug`, `container.slug`, `nominal_netto_full_weight`, `filament_diameter`,
  `gtin`; Connect Local answers with the names in behaviour §1.3 (`min_print_temp`, `color_rgba`,
  `brand_slug`, `net_weight_g`, `diameter_um`, …). Which YAML key fills which answer field is
  observed behaviour (§1.3): it comes from black-box cases only, one per field, written into the
  behaviour notes first. The architecture schema is not a second source for it.
- A YAML without `uuid` (behaviour §1.2, §1.4, observed on `a28c37c`): a brand, material or package
  with a GTIN gets the OpenPrintTag UUIDv5; a package without GTIN gets an id from its slug (how: not
  checked, behaviour §13); a container, or anything missing what its UUID needs, is skipped. All 7 499
  packages without `uuid` at `a28c37c` have no GTIN.
- The catalogue is one per hub, not per space: it is the same public database for everyone (ours,
  Q4).
- Files sharing a `uuid`: the first in ZIP order stays, the rest are skipped (behaviour §1.2, cases
  111–114); that is the 464 at `a28c37c`.
- Built (step 1): `crates/hub/src/materials.rs`, tables `catalogue_*`
  (`materials/migrations/20261203000000_catalogue.sql`), routes under `/api/v1/materials` (Q2 (a)).
  The URL and a CA to trust are `MC_CATALOGUE_URL` and `MC_CATALOGUE_CA` (ponytail: no settings page
  yet). A package without `uuid` and GTIN is stored without an id, as Connect Local's slug rule is not
  known (behaviour §1.4).
- The download URL is a setting with GitHub's archive of `main` as its default (behaviour §1.1). Our
  tests never reach the internet: they import a ZIP made from `reference/openprinttag-database` at
  `a28c37c`.

## Tables and where things live

Not observed (Connect Local's storage is not visible from outside); ours, to be checked against the
answers only.

- **Catalogue** (`brand`, `material`, `package`, `container`): one set per hub (Q4), so no
  `space_id` and no row-level security. The app role gets `SELECT` only, as `users` has it
  (`database.md`, roles). The import writes them through the admin pool: a new allowlist entry in
  `database.md`, "the catalogue import replaces the catalogue", nothing else.
- **No foreign key into the catalogue.** A spool, favourite, custom material or tool assignment keeps
  a catalogue `uuid` as plain data, so the swap can delete and insert every catalogue row in one
  transaction. What Connect Local shows for a spool whose material left the catalogue: not checked
  (Q7).
- **Our tables** (custom materials, favourites, list filters, locations, spools, tool assignments):
  `space_id` and row-level security as every tenant table; per person where the notes say "the
  caller's" (Q4).
- **The import's state** (`status`, `step`, counts, `data_hash`, `last_modified`): a row, so it is
  there after a restart. What Connect Local shows after its own restart: not checked.
- **Settings** (the download URL, `max_spools` of behaviour §5): where they live is ours; the old
  `setting` table left with Spoolman.
- **Size:** the YAML is about 8 MB of materials and 5 MB of packages at `a28c37c`; about 17 000
  materials need no search index for `q`. How Postgres folds case against Connect Local on
  non-ASCII names: a case per such name (Q7).

## New crates (owner)

The hub has `flate2` and `sha1`, no ZIP, YAML or UUID crate (`Cargo.lock`). Step 1 needs:

| What | Candidate | Why not by hand |
|---|---|---|
| Read the ZIP, with its limits | `zip` | central directory, deflate entries, sizes per entry |
| Read the YAML | a serde YAML crate (`serde_yaml` 0.9.34 is marked deprecated on crates.io; `serde_norway` is a fork of it) | nested maps and lists, quoting, anchors |
| UUIDv5 of behaviour §1.4 | `uuid` with `v5`, or `sha1` (already in) and 10 lines | the 10 lines are enough: `sha1` is there |

Each new crate only on the owner's word (Q13).

## A printer's tools into Materials (#284)

Where the report enters, as the hub works today: telemetry goes through `take_in`
(`devices/prusa_connect.rs:960-1101`) into the session's telemetry under the hub's lock
(`devices/connect_tools.rs:31-40`). `buddy_tools::read` keeps `consumed_weight` and the odometer
(`devices/buddy_tools.rs:26-35`); INFO keeps only the first non-empty abbreviation of all tools
(`prusa_connect.rs:1187-1196`) and loses "key absent" against `null`, which behaviour §7.2 needs.

The seam: after the lock is released, one report per tool (absent, `null`, or the instance with its
fields; the odometer) goes to the Materials module, which keeps the tool state in Postgres. One
writer per printer, so the assignment of §7.2 and the odometer of §7.1 never race. A printer that is
removed drops its tool rows (§6.9). What our agent's printers report per tool: not checked.

## Assigning a material or spool to a tool

The decision of behaviour §6.5, as one picture. The same reason is shown on every tool row as
`assign` (`""` when allowed).

```mermaid
flowchart TD
    A["PUT /printers/{device}/tools/{tool}<br/>material_uuid or spool_id"] --> G{"Printer state group (§6.2)"}
    G -->|Printing| R1["409 while-printing"]
    G -->|Offline or Standby| T
    G -->|"Busy or Other"| B{"Tool reports a material?"}
    B -->|yes| R2["409 while-busy"]
    B -->|no| T
    T{"Tool read from an NFC tag?"} -->|yes| R3["409 nfc"]
    T -->|no| E{"Tool reports empty?"}
    E -->|yes| R4["409 reported-empty"]
    E -->|no| K{"Tool reports anything?"}
    K -->|"no (unknown)"| OK["200, assignment by person"]
    K -->|yes| C{"A known FFF type (43, OPT spec)?"}
    C -->|"no: custom name"| OK
    C -->|yes| M{"Same type or abbreviation,<br/>or an alias (§6.4)?"}
    M -->|yes| OK
    M -->|no| R5["409 reported-loaded"]
```

This picture is the reasons of §6.5 side by side, **not an observed order**: the notes give no order
when more than one holds, and the drawn order is ours until cases decide it (Q9). §6.5 also says
"Standby → allowed" while its own example refuses `reported-loaded` in state `IDLE`; the drawing
follows the example. Q9 settles both by cases on Connect Local.

## A printer's report on a tool

What one report does to the tool's assignment (behaviour §7.2) and to the spool on it (§7.1).

```mermaid
flowchart TD
    I["Report for tool t"] --> N{"material_package_instance"}
    N -->|"key absent, or empty abbreviation"| U["reported = unknown:<br/>assignment kept"]
    N -->|"null"| EM["reported = empty:<br/>assignment dropped"]
    N -->|"an NFC instance (uuid …)"| NF{"A spool with that uuid?"}
    NF -->|yes| S1["assignment by printer, that spool"]
    NF -->|no| S2["assignment by printer, its material, no spool"]
    N -->|"an abbreviation or type"| SAME{"Matches the person's assignment?"}
    SAME -->|"same abbreviation (observed §7.2);<br/>an alias: not checked"| U
    SAME -->|no| S3["assignment by printer, that abbreviation"]
    U --> O
    EM --> O
    S1 --> O
    S2 --> O
    S3 --> O
    O{"Odometer reading"} -->|"new odometer_id, or E lower"| Z["restart: nothing charged<br/>(the tag on a restart: not checked, Q10)"]
    O -->|same as stored| TAG
    O -->|"E higher"| TAG{"Tool reads its own spool's tag<br/>(spool uuid = tag, source printer)?"}
    TAG -->|yes| W1["the tag's consumed_weight is the total consumed"]
    TAG -->|no| W2["grams = ΔE × π × (d/2)² × density<br/>d: spool's or material's default (§7.1);<br/>1.75 mm inferred in §7.1.2, not reported"]
    W1 --> REM["remaining_weight_g goes down by what was charged,<br/>never below 0 (§7.1)"]
    W2 --> REM
```

What the hub reads from a Prusa printer today: the tools and the odometer from telemetry
(`buddy_tools.rs`), and only the abbreviation from INFO (`prusa_connect.rs:1187-1191`). #284 adds the
rest of `material_package_instance` as Buddy 9.1.0 writes it (`uuid`, `package.uuid`,
`package.material.uuid`, `type`, `primary_color.color_rgba`, `actual_netto_full_weight`), from Buddy's
source, not from Connect Local. What our agent's printers report per tool is not checked here.

## How we prove it

```mermaid
flowchart LR
    C["scripts/materials-blackbox/cases/*.json<br/>(78 today, more per step)"] --> CL["run.sh: Connect Local demo<br/>(local, catalogue at a28c37c)"]
    C --> OURS["run against our hub<br/>(local, dev database, same ZIP)"]
    CL --> O1["out-cl/"]
    OURS --> O2["out-ours/"]
    O1 --> DIFF{"diff, ids and times masked"}
    O2 --> DIFF
    DIFF -->|equal| DONE["step done"]
    DIFF -->|different| FIX["our code is wrong:<br/>fix ours, never the case"]
```

- Each step is done when its cases give the same answers on both. A rule with no case is "not
  checked" and gets a case first, run on Connect Local, written into the behaviour notes.
- What the harness (`scripts/materials-blackbox/bb.py`) needs to run against us:
  - the mount path as an argument (now `MOUNT`, `bb.py:26`);
  - signing in: Connect Local's demo login (`/api/v1/auth/login`, `/api/v1/auth/credentials`,
    `bb.py:171-176`) against our `Authorization: Bearer mct_…`, a token of one space;
  - finding the fake printer: `bb.py:200` asks `/api/v1/devices?limit=200`, and case 075 deletes one
    with `DELETE /api/v1/devices/{id}`; our hub has neither;
  - pairing: Connect Local admits a printer without approval (behaviour §11, step 6); ours waits for
    its code to be entered in Space (`prusa_connect.rs:6-11`): the harness enters it;
  - every new route a row in `access.rs`, or the guard refuses it (`access.rs:146-148`).
- **The same data on both sides:** the notes were observed on the live database of 2026-12-01/02
  (`data_hash` `ae8b2bb0…`, 16 713 materials); `a28c37c` has 16 745. Connect Local takes only an
  HTTPS URL (behaviour §1.1), so the pinned ZIP is served to it over HTTPS on this computer, and the
  catalogue cases are run on it again before step 1 is compared.
- The person who writes the Rust reads only the behaviour notes, the OpenPrintTag repositories and
  Buddy, never `reference/prusa-connect` (ruling 0021).
- Unit tests beside the code for what the black box cannot reach (UUIDv5 derivation against the spec's
  examples, the size limits, the transaction on failure).

## Spoolman out

Everything Spoolman-shaped leaves the hub before Materials takes its place. What is there today
(counted 2026-12-02):

| What | Where | Goes |
|---|---|---|
| Spoolman's API, `/spoolman/api/v1/…`, its routing and gzip | `crates/hub/src/spoolman.rs` (3 982 lines), `spoolman/routing.rs`, `pydantic.rs`, `python_json.rs`, `search*.rs`, `audit.rs` and their fixtures | removed |
| SpoolmanDB as catalogue, `/external/…`, import from and export to a Spoolman | `crates/hub/src/spoolmandb.rs` (689 lines) | removed |
| Reading a tag as Spoolman does | `crates/hub/src/spoolman/openprinttag.rs` (#276) | removed; a tag is read as the OpenPrintTag spec says, when a step needs it (#284) |
| Spoolman-shaped tables `vendor`, `filament`, `spool`, `extra_field`, `setting`, `tag` | `crates/hub/src/stock/migrations/` | removed by `stock/migrations/20261202000000_spoolman_out.sql`, with their data (owner: "breaking tijdelijk") |
| Job end counts grams off the stock spool, and Spoolman's events | `crates/hub/src/store/pg_jobs.rs:635-789` (`count_off`, `spoolman_event`) | removed; consumption is §7's |
| Moonraker's `[spoolman]` snippet on the space page | `crates/hub/src/pages/space_page.rs:688` | removed |
| Routes in the access table | `crates/hub/src/access.rs` (`/spoolman`, `/api/stock/import/spoolman`, `/api/stock/export/spoolman`) | removed |
| Proof and tooling | the Spoolman audit (last at `99d5cf5`), `scripts/spoolman-audit-check.py`, `scripts/spoolman-openprinttag-corpus.py`, its venv in `scripts/venvs/make.sh`, `scripts/check.sh` | removed |
| Date helpers other pages borrow | `spoolman::iso`, `parse_iso` (`jobs_page.rs:75`, `:202`, `:208`; `space_page.rs:57-73`) | kept, moved out of `spoolman.rs` |

The stock page kept label tapes and cassettes for the label printers on the same `filament` and
`spool` tables; that stock went with them. The tape and label types stay in the machine profiles
(`profiles/*/…toml`, `media`) and the engine's port geometry; the dry box models in
`filaments/dryboxes.json`. OpenPrintTag and Connect Local know only
FFF and SLA. Where tapes go is Q12.

Issues: #285 (the Spoolman API to the letter) and #277 (Spoolman's codes) are closed or moved to the
possible-feature list; #126 is built as a layer over this store ([spoolman-api.md](spoolman-api.md)); #278 loses `/external/*`; #144's Materials
part is rewritten. Texts first to the owner.

## The order of the work

```mermaid
flowchart LR
    S0["0 Spoolman out"] --> S1["1 Catalogue<br/>#278"] --> S2["2 Materials list, detail,<br/>favourites, custom, filters"]
    S2 --> S3["3 Locations and spools"]
    S3 --> S4["4 Printer tools and<br/>consumption #284"]
    S4 --> S5["5 Materials page"]
```

Step 1 can be built and proved without the hub on .7 or a printer: the dev database and the local
Connect Local demo are enough (one download of the demo's build tools, `pnpm@11.3.0`). Step 4 needs a
Prusa printer with an NFC reader for its final check (Core One).

## Open questions for the owner

| # | Question | Options | Recommendation |
|---|---|---|---|
| Q2 | The mount path of the routes | (a) `/api/v1/materials/…` (ours); (b) Connect Local's `/api/v1/modules/com.github.aux.prusa3d.materials/…` | (a): the path is not behaviour, the harness takes it as an argument |
| Q3 (settled) | No route finds a package by GTIN on Connect Local (behaviour §1.6.2): out of step 1, #278's done-when follows | | |
| Q4 | Whose data is what | catalogue: (a) one per hub, (b) per space. Favourites, custom materials, list filters: per person as Connect Local has them (§2.1, §3, §8). Spools, locations, tool assignments: the notes do not say whose they are (one demo account): not checked | the owner decides; per person where the notes say "the caller's" |
| Q5 (settled) | Reading the catalogue: Connect Local's viewer and up; starting an import: operator and up (behaviour §1.6.1) | ours: read `stock.view`, import `stock.manage` (owner: map to `stock.*`) | |
| Q6 | The colour family of a hex colour (behaviour §13): the rule is not known | (a) sample all catalogue colours on Connect Local and keep the observed table; (b) leave the `color` filter out until known | ask: (a) is an observed table, not a rule, and misses colours not in the catalogue |
| Q9 | Assigning: the order of the refusals, and Standby with a reported other type (§6.5 text vs its example) | black-box cases on Connect Local | the cases decide |
| Q10 | Consumption: does a tag's `consumed_weight` count on a restart? Which diameter when the spool has none? | black-box cases on Connect Local | the cases decide |
| Q12 | Label tapes and cassettes (stock page, `kind` tape), not FFF or SLA | (a) stay on a small stock of their own, not Spoolman-shaped; (b) out until a later step; (c) other | the owner decides |
| Q13 | New crates for step 1 (see "New crates") | `zip`; a YAML crate (`serde_norway`); UUIDv5 by hand on `sha1` | as listed: two new crates, the UUID by hand |
| Q7 | The rest of behaviour §13 (abbreviation in `q`, `/spools` page cap, unassign on an NFC tool, rights cache, events, error spellings, busy states) | add cases before the step that needs them | as said |

## Not in this design

- The ESP32 reader with Prusa's OpenPrintTag board (#303): parked.
- Writing a tag: Connect Local's behaviour notes have no writing; not checked whether it writes.
- A Spoolman store, SpoolmanDB: not in this design (Spoolman's API over this store: [spoolman-api.md](spoolman-api.md)).
- The events Connect Local puts on its bus (behaviour §10): not observed; whether we need them is a
  later question.
