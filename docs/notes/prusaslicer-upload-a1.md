# Proposal: upload from a slicer straight to a printer's queue (A1)

Status: **proposal**, written 2026-11-30 on the second MacBook. Not approved for building. The
owner chose route A1 ("ja, eerst A1"). Every point marked *owner decides* needs his "ja" before
any code. Facts carry their source; estimates are marked as such.

**Update 2026-11-30:** approved and built on branch `wip/octoprint-upload`; the owner's decisions
are O1-O12 in `docs/audits/octoprint-upload.md`, which replaces the open points below.

## What the owner wants

From the slicer, send a job **straight to one chosen printer** on the hub. The print **starts as
soon as that printer is free**. Several printers sit behind the hub's one address.

## How it works for a user

1. **Set up once, per printer.** In PrusaSlicer (or OrcaSlicer) add a *Physical printer*:
   - Host type **OctoPrint**.
   - Address: the hub's address plus that printer's path, for example
     `http://hub.local/<path>/mini/`. The path's name is an open point below.
   - API key: a key from the hub.
2. **Upload and print:** the hub puts the job in **that printer's queue**. The queue starts it
   when the printer is free, by the rules the queue has today (a bed to clear, and so on).
3. **Upload only:** the file goes to the space's Files, with that printer chosen. Nothing starts.
4. **Feedback** on availability, queue and progress is on the hub's pages, not in the slicer. The
   slicer only shows its upload's progress (see "What the slicer does").

## The reference: OctoPrint 1.11.8 (AGPL-3.0, `reference/OctoPrint-1.11.8`)

The hub ports the server side that PrusaSlicer's OctoPrint host talks to. Port, don't
paraphrase. Paths are under `reference/OctoPrint-1.11.8/src/octoprint/`:

- `GET /api/version`: `server/api/__init__.py:283-290`. It answers `server`, `api` (`VERSION =
  "0.1"`, `:66`) and `text = "OctoPrint …"`.
- **API key:**
  - `server/util/__init__.py:320-360` (`get_api_key`): the `apikey` parameter, `X-Api-Key`, or
    `Bearer`.
  - `:170-225` (`get_user_for_apikey`).
  - `server/__init__.py:235-240` (`load_user_from_request`).
- **Upload:** `POST /api/files/local`, `server/api/files.py:535-~843` (`uploadGcodeFile`).
  - `select` and `print` are read at `:581-589`.
  - The overwrite checks are at `:626-650`.
  - The `201` answer (`files`, `done`, `effectiveSelect`, `effectivePrint`, `Location`) is at
    `:781-791`.
- **Multipart:** the files come in through `server/util/tornado.py:214-742`
  (`UploadStorageFallbackHandler`). Whether the hub ports this or reads the multipart body with
  axum is *owner decides*: it is not on the wire to a machine.

## What the slicer does (facts from its own code)

**PrusaSlicer 2.9.7** (`src/slic3r/Utils/OctoPrint.cpp`; the same in 3.0.0-alpha15,
`src/slic3r-shared/PrintHostOctoPrint.cpp`):

- **Test:** `GET <address>/api/version` with `X-Api-Key` (`:241, 245-246, 523-525`). It needs
  an `api` key in the JSON (`:260`). `text` must be missing or start with "OctoPrint"
  (`:518-521`).
- **Upload:** a multipart `POST <address>/api/files/local` with three fields: `print`
  (`"true"` or `"false"`), `path` (the folder) and `file` (`:455, 479, 491-493`). It sends no
  `select`.
- **Answer:** only logged. Any answer that is not an error counts as success (`:494-500`).
- **Address:** `api/...` is added to whatever address the user typed (`:532-543`). So a path per
  printer on the hub works.
- **Status:** it never asks for status. There is no storage listing for this host type.

**OrcaSlicer 2.5.3:** the same wire (`src/slic3r/Utils/OctoPrint.cpp:214, 444, 481, 520`).

**Cura 5.14:** no OctoPrint built in. The fieldOfView "OctoPrint Connection" plugin (AGPL-3.0)
was last released in 2023, and whether it works with 5.14 is not checked. It uploads to
`api/files/<dest>` and also polls `printer`, `job`, `settings`, `version` and `printerprofiles`
(`OctoPrintOutputDevice.py:311, 494-508, 847-868`). So it needs more of the API than this
proposal gives: out of scope for A1.

## Our own choices, to be recorded in the audit with the owner's "ja"

1. **The print waits in the queue.** OctoPrint itself drops `print` when the printer is not
   operational and idle (`server/api/files.py:594-599`): it only uploads. The hub instead puts
   the job in that printer's queue and starts it when the printer is free. This is not on the
   wire to the machine. The machine still gets what the hub sends it today. PrusaSlicer does not
   read the answer (`OctoPrint.cpp:494-500`). *Owner decides.*
2. **The `201` answer's `effectivePrint`.** It has to say something true about "queued, not
   started". *Owner decides* what. The answer must stay a valid OctoPrint answer.
3. **One path per printer** behind the hub's one address. The path's name and form are
   *owner decides*. It must not collide with existing routes; `tests/routes.txt` lists them.
4. **Which key.** Use the existing space API tokens (`mct_…`, `docs/api/apps-api.md`), sent as
   `X-Api-Key` the way OctoPrint reads it (`get_api_key`). Or use a key per printer. *Owner
   decides.* A token's role keeps its meaning: a guest may not send.
5. **"Upload only" (`print=false`):** the file goes to Files with the printer chosen, the way
   `POST /api/apps/v1/files?machine=` does now. Nothing starts.

## What it does not do

- No status, queue or progress in the slicer. They are on the hub's pages.
- No storage choice from the slicer. The OctoPrint host has no storage listing.
- Not Cura (needs more of the OctoPrint API) and not Prusa Connect native (route B, below).

## Route B, later

Prusa Connect native for PrusaSlicer 3. It gives a printer list with state in the slicer,
refreshed every 30 s, and pairing.

- Only PrusaSlicer 3.0, still alpha (`version_3.0.0-alpha15`, 2026-11-24).
- Prusa's own server for it is the extension `prusaslicer3-connector` in prusa3d/prusa-connect
  at 494d3ddf, added 2026-11-23. It is under the OCL, so it may be read only. The hub could port
  only PrusaSlicer 3's client side (AGPL). That reference question is *owner decides*, before
  any work.
- Its README says there is no queue: an upload prints at once.

## Also to update

`docs/design/risks-and-open.md` OQ-2 is out of date:

- PrusaSlicer 3.0.0-alpha15 uploads to a self-hosted Prusa Connect.
- prusa-connect has had the `prusaslicer2-connector` and `prusaslicer3-connector` extensions
  since 2026-11-23 (tag `v0.1.0-beta.2`).
- prusa3d/prusa-connect#24 and #27 are still open (read 2026-11-30).

## Size (estimate, not fact)

About 400-450 lines of the reference to port: the version, the key and the upload handler, plus
the multipart handler if it is ported too. Then a path per printer, and the upload tied to the
existing queue (`crates/hub/src/queue.rs` `queue_add`) and to Files. **A few days**, with an
audit table, a checker script and a test per row, as for the other references.
