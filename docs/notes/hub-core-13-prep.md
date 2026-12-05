# #13 hub core: what the open steps still ask (2026-12-05)

Read-only prep. The items come from the open sub-issues (#16, #17, #19, #20; #18 is closed), the design text
from `docs/design/` and `docs/archive/plans/hub-core-v2.md`. Found by ref-scout; every code claim below was
checked again by grep. Status "open" means: not found in the code as the design asks it.

## #16 step 3: actions, events and history

| Item | Design | In the code | Status |
|---|---|---|---|
| Every route names its action | `docs/design/authz.md:234-236` (route guard; a route walk test fails on a route that names none) | `crates/hub/src/access.rs` `RULES`; `access::permit` in `crates/hub/src/web/router.rs` | guard there; the route walk test: not checked |
| List, count and SSE filtering tests per role | `docs/design/authz.md:180` "Lists, counts and the SSE filter join `device_access`; nothing filters after fetching." | an SSE route exists (`crates/hub/src/web/machines.rs:40`, `Sse`); `crates/hub/src/access/grants.rs` | tests per role: not found |
| Resume test (`Last-Event-ID`) | `docs/design/api.md:193-197` | no `Last-Event-ID` anywhere in `crates/hub/src` | open |
| The .67 numbers in the design | `docs/archive/plans/hub-core-v2.md:203-204` | `crates/hub/src/store/history.rs` (narrow history) | the measurement is not in the design |

## #17 step 4: durable command records

| Item | Design | In the code | Status |
|---|---|---|---|
| Restart test: an open command becomes "outcome unknown", nothing re-sent | `docs/archive/plans/hub-core-v2.md:134-138` | no commands table in `crates/hub/src/store/migrations/`; no "outcome unknown" in `crates/hub/src` | open |
| Agent on .67 drives the bench (Marlin, DYMO, laser framing only) | `docs/archive/plans/hub-core-v2.md:286` | the agent has those devices | a run on .67: not checked |

## #19 step 6: the API

| Item | Design | In the code | Status |
|---|---|---|---|
| OpenAPI spec checked in and in sync | `docs/archive/plans/hub-core-v2.md:246-249` (`utoipa`, `openapi.json`, a test) | no `utoipa` in `crates/hub/Cargo.toml`, no `openapi.json` | open |
| Tracking test against their server on the 3D-printer paths both serve | `docs/archive/plans/hub-core-v2.md:232-233`; the paths are not listed (`docs/design/api.md:132`, OQ-2) | none | open; needs OQ-2 first |
| Spoolman audit at `/spoolman/api/v1` | `docs/archive/plans/hub-core-v2.md:238-241` | Spoolman is out (owner 2026-12-02: Materials on OpenPrintTag alone) | the item is out of date: for the owner |

## #20 step 7: web UI on the API

| Item | Design | In the code | Status |
|---|---|---|---|
| No page route changes data | `docs/archive/plans/hub-core-v2.md:253-255` | page routes still take POSTs (e.g. `/machines/{id}/command`) | open |
| Each page's HTML in a template | `docs/archive/plans/hub-core-v2.md:258-260` (`askama`) | `askama` is a dependency; `crates/hub/templates/` has `bare.html`, `chrome.html` (`web/shell.rs`); the pages still build HTML in Rust (`pages/machine_page.rs`) | started, the shell only |
| Each page shows loading, empty, error, refused, partial | `docs/archive/plans/prusa-connect-ui-study.md:47-48` | per page, not checked | unclear |

## Not in the design

- Which 3D-printer REST paths to mirror (OQ-2, `docs/design/api.md:132`).
- The list of pages for #20 (only in the issue).
- The Spoolman item of #19 against the owner's ruling of 2026-12-02.
