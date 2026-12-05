# #275 step 5: the Materials page, mockup against our routes (2026-12-05)

Read-only prep. Inputs: the mockups `docs/design/ui/mockups/materials.html` and `spool.html`, the behaviour notes
`docs/notes/materials-behaviour.md`, our routes in `crates/hub/src/materials.rs` and
`crates/hub/src/materials/spools.rs` (all under `MOUNT`, `/api/v1/materials`). Found by ref-scout, the routes and the
mockup lines checked again by grep. Connect Local's code was not read (clean room).

## The mockup's parts and the route that feeds each

| Mockup | Part | Our route | Behaviour |
|---|---|---|---|
| `materials.html:48` | Custom material | `POST custom-materials` | §3.1 |
| `materials.html:48` | Add a spool | `POST spools` | §5.1 |
| `materials.html:48` | Import, export… | `POST catalogue/download` | §1.6 |
| `materials.html:49` | In stock: kg on n spools · n on a printer | `GET materials` (`stock_g`, `stock_spools`) | §5.6; "on a printer" needs #284 |
| `materials.html:53-63` | Filament tab: search, sort, chips, rows with spools under them | `GET materials` (`q`, `order`, `desc`, filters), `GET materials/{uuid}/spools` | §2.1, §2.1.1-2.1.4, §4.1, §5.6 |
| `materials.html:66-70` | Assign a spool to a printer | none yet: `PUT printers/{device}/tools/{tool}` is step 4 (#284) | §6.5 |
| `materials.html:71-73` | Tapes, label rolls, laser materials | none: not FFF or SLA | Q12 in `docs/design/materials.md` |
| `materials.html:74` | Locations tab | `GET`/`POST locations`, `PATCH`/`DELETE locations/{id}` | §4.1-4.4 |
| `spool.html:48-54` | The spool, where it is, left and used | `GET spools/{id}` | §5.2 |
| `spool.html:55-57` | Weigh it on Scale-1 | not a Materials route: the scale's telemetry | not in the notes |
| `spool.html:59-61` | Grams used, with the annotation `PUT /spool/12/use` | no such route; `PATCH spools/{id}` sets the remaining weight | §5.3; the `use` route is not in the notes |
| `spool.html:63` | Facts: Filament, Where, Lot, Price | `GET spools/{id}`: no lot, no price | lot and price not in the notes |
| `spool.html:64` | Print a label | the label printers, not a Materials route | — |
| `spool.html:65-66` | Edit, Archive | `PATCH spools/{id}` | §5.3, §5.4 |

## Our routes the mockups do not use

`GET catalogue`, `GET catalogue/brands`, `GET types`, `GET materials/{uuid}`, `PATCH`/`DELETE custom-materials/{uuid}`,
`PUT`/`DELETE favourites/{uuid}`, `GET`/`PUT list-filters`, `POST spools/delete`, `POST spools/{id}/merge`.

## For the owner

- The mockups predate the OpenPrintTag ruling (2026-12-02): no favourites star, no custom-material form, no
  catalogue page, no merge; lot, price and `PUT /spool/12/use` are not in Connect Local's behaviour.
- Tapes, label rolls and laser materials hang on Q12.
- Today `/stock` (`crates/hub/src/stock.rs:28`) is the page; the mockup calls it Materials.
