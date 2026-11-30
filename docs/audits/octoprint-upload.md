# Audit: a slicer's upload to a printer, as OctoPrint answers it

**Reference:** OctoPrint 1.11.8, `reference/OctoPrint-1.11.8` at `42be740` (AGPL-3.0); paths below
are under `src/octoprint/`. **Ours:** `crates/hub/src/octoprint_upload.rs` (with
`crate::files::put_on_machine`). **Who talks to it:** PrusaSlicer's and OrcaSlicer's "OctoPrint" host
type (proposal `docs/notes/prusaslicer-upload-a1.md`, the owner's route A1, 2026-11-30).

**Proof:**
- Pure pieces: `scripts/octoprint-upload-cases.py` runs OctoPrint's own functions on a set of examples
  and writes `crates/hub/src/octoprint_upload_cases.json`; the test
  `octoprint_upload::tests::octoprint_itself_on_the_same_examples` runs ours on them. Run with
  `reference/.venv-octoprint-313/bin/python` (`--check` fails when the file is not what OctoPrint gives).
- The routes: `octoprint_upload::flow::a_slicer_sends_a_job_as_to_octoprint` (Postgres), a request
  as PrusaSlicer's OctoPrint host sends it (`print`, `path`, `file`, `X-Api-Key`).

## Rows

| Item | Reference | Ours | Result | Test |
|---|---|---|---|---|
| `GET /api/version` | `server/api/__init__.py:283-290`, `VERSION = "0.1"` `:66` | `version` | **identical** in shape: `server`, `api` `"0.1"`, `text` `"OctoPrint …"`; **differs O6**: the hub's build in the place of both `VERSION` (`server`) and `DISPLAY_VERSION` (`text`); **differs O9**: a guest's key may ask it; `Cache-Control: max-age=0`; **differs O11**: only for a 3D printer | `a_slicer_sends_a_job_as_to_octoprint` |
| the key | `server/util/__init__.py:320-361` (`get_api_key`) | `api_key` | **identical**: the request's `apikey`, then `X-Api-Key`, then `Authorization: Bearer` | `the_key_as_octoprint_reads_it`, `octoprint_itself_on_the_same_examples` |
| no key, an unknown key | `server/__init__.py:235-240`, `:258-261` (`abort(403)`) | `who` | **identical**: 403; the body is werkzeug's default description, not ported (Not covered); **differs O12**: a key in the form is not looked for, so an upload without one in the address or a header is 403 before its form is read; **differs O10**: unknown keys are limited as the hub's sign-in is (429) | `a_slicer_sends_a_job_as_to_octoprint` |
| uploading needs a permission | `server/api/files.py:537` (`FILES_UPLOAD.require(403)`) | `upload` | **differs O4**: the member role of a space API token; a guest gets 403 | `a_slicer_sends_a_job_as_to_octoprint` |
| no file | `files.py:842`, `server/__init__.py:1753-1757`, `server/util/flask.py:1758-1771` | `upload`, `api_error` | **identical**: 400 `{"error": "No file to upload and no folder to create"}` (`make_api_error`) | `a_slicer_sends_a_job_as_to_octoprint` |
| the target | `files.py:550-551` | `upload` | **differs O7**: `local` only; `sdcard` is 404 as an unknown target is | `a_slicer_sends_a_job_as_to_octoprint` |
| the form | `server/util/tornado.py:537-561`, `:589-593`, `:616-622`, `:648-691`, `:692-704`; `server/__init__.py:2282-2283`; `server/api/files.py:539-545`, `:549` | `upload`, `Part` | **identical** except O10 (the 64 KiB field limit, the 1 GiB file limit), O12 (the key checked before the form is read) and what Not covered lists (a part that is not `form-data`, `filename*`, an upload broken off, the temporary folder and name, a form axum can not read, tornado's parser): the whole form is read before the upload is checked; a part with a filename is a file, kept in a temporary file `octoprint-file-upload-….tmp`; of a name given twice the last part counts; the upload is the part named `file`; the temporary files are removed when the request is done. The folder of the temporary file is Python's `tempfile` default (Not covered) | `a_slicer_sends_a_job_as_to_octoprint` |
| reserved field names | `server/util/tornado.py:293-296`, `:333-340`, `:683`, `:706-731`; `server/__init__.py:2264-2267`; `schema/config/server.py:58-61` | `reserved` | **identical** for the names as read, on `/api/version`, `/api/files/…` and not on the download, except: the body of the 400 and a form that is not multipart (Not covered); a reserved name in the form with an unknown key, which OctoPrint answers 400 (`tornado.py:683`, before Flask) and ours 403 (O12, the key before the form). Which routes it covers is read from OctoPrint's route list: the API under the catch-all with `UploadStorageFallbackHandler` (`server/__init__.py:2269-2287`), the download with `LargeResponseHandler` (`:2107-2109`), which does not call `_deny_reserved_fields`; tornado's routing itself is not run (Not covered). A name in the address or in the form ending in `.name`, `.path`, `.content_type` or `.size` is 400, the address checked before anything else, the form once it is read; the body of that 400 is tornado's (Not covered; ours: none). `nameSuffix` and `pathSuffix` at their defaults | `a_slicer_sends_a_job_as_to_octoprint` |
| a part without a name | `tornado.py:480-482`, `:431-433`, `:422` | `upload` | **identical** for `name=` and a part with no `name`: skipped, no file kept for it; **differs** for `name=""`, which OctoPrint keeps as a part named empty (the quotes are kept when it checks, `:473`, `:752-754`, and stripped after, `:506`) and ours skips (Not covered) | `a_slicer_sends_a_job_as_to_octoprint` |
| `print`, `select`, `path`, `filename` | `files.py:581-590`, `:604-610`, `settings/__init__.py:98` | `value`, `given`, `is_true` | **identical**: read from `request.values`, the address's arguments then the form's, the whole form read first, so a field after the file counts too (`tornado.py:648-691`); `path` and `filename` only when not empty; true for `true`, `yes`, `y`, `1` in any case | `what_counts_as_true`, `octoprint_itself_on_the_same_examples`, `a_slicer_sends_a_job_as_to_octoprint` |
| a print that cannot start now | `files.py:592-600` (dropped) | `upload` + `files::put_on_machine` | **differs O1**: put on the printer as the Files page's Print does: now, or in its queue; `effectivePrint` true only when it started now | `a_slicer_sends_a_job_as_to_octoprint` |
| `select` | `files.py:581-585`, `:655-672` | `upload` | **differs O8**: the hub has no "selected" file: `effectiveSelect` is true only when the print started | none (PrusaSlicer sends no `select`) |
| the file's name | `files.py:604-622`, `filemanager/storage.py:1230-1256`, `util/files.py:35-77` | `canonicalize`, `sanitize_name`, `given` | **identical**, pathvalidate 3.3.1's `sanitize_filename` included (OctoPrint's `setup.py:63`, MIT; ported as `pathvalidate`, every default as OctoPrint calls it: universal platform, 255 bytes of UTF-8, a reserved name gets a trailing `_`): the upload's name split into folder and name, a non-empty `filename` instead of the name, a non-empty `path` instead of the folder; an invalid name or folder is 400 "Can not upload file, invalid file name" | `names_and_paths_as_octoprint_checks_them`, `octoprint_itself_on_the_same_examples` |
| `path` | `files.py:607-608`, `storage.py:1258-1282`, `:970-973` | `sanitize_path` | **differs O2**: the folder (from `path`, else from the upload's name) checked as OctoPrint checks it (400 when invalid); the file is kept flat in Files, no folder | `names_and_paths_as_octoprint_checks_them`, `a_slicer_sends_a_job_as_to_octoprint` |
| the file's type | `filemanager/__init__.py:28-32`, `:194-197`; `storage.py:952-956`; `files.py:1375-1381` | `valid_file_type`, `api_error` | **identical**: `gcode`, `gco`, `g`, `gc~`; else 415 `{"error": "Could not upload file, invalid type"}`; **differs O13**: a `.bgcode` is taken for a printer `files::takes_bgcode` lets print it (a Buddy printer on its own Connect, a virtual one), else 415; a `.gc~` is refused by the hub's Files after the check (Not covered) | `a_slicer_sends_a_job_as_to_octoprint`, `octoprint_itself_on_the_same_examples` |
| a file with the same name | `files.py:623-650`, `:697-703` (overwritten) | `upload` | **differs O3**: always a new file in Files; the 409s and the 403 for an existing file never happen | none |
| the answer | `files.py:738-759`, `:781-791`; `server/api/__init__.py:68`, `server/util/__init__.py:131-142`, `server/util/flask.py:1477-1499` | `upload`, `no_caching` | **identical** in shape: 201, `files.local` {`name`, `path`, `origin`, `refs` {`resource`, `download`}}, `done` true, `effectiveSelect`, `effectivePrint`, `Location`; `name` and `path` are the name as the hub keeps it (O2); `Cache-Control` (`no-store`, `no-cache`, `must-revalidate`, `post-check=0`, `pre-check=0`, `max-age=0`), `Pragma: no-cache`, `Expires: -1` | `a_slicer_sends_a_job_as_to_octoprint` |
| `GET /api/files/local/<name>` | `files.py:260-290`, `storage.py:1690-1701` | `read` | **differs O9**: a guest's key may read it; only one of the space's files, of a type OctoPrint's core knows, else 404; `Cache-Control: max-age=0` (`add_no_max_age_response_headers`); **identical** for the keys OctoPrint always gives (`name`, `display`, `path`, `type`, `typePath`, `origin`, `refs`) and `size`, `date`; `hash`, `gcodeAnalysis`, `prints`, `statistics` are not given (Not covered); **differs O3**: of several files by one name, the newest | `a_slicer_sends_a_job_as_to_octoprint` |
| `GET /downloads/files/local/<name>` | `server/__init__.py:1913-2001`, `:2107-2121`; `server/util/tornado.py` `set_extra_headers` | `download` | **differs O9**: the member role; **identical**: 404 for a hidden file or an unknown type; `Content-Type: text/plain`, `Content-Disposition: attachment; filename="…"; filename*=UTF-8''…`, `Cache-Control: max-age=0, must-revalidate, private`, `Expires: -1`, `X-Original-Content-Length` | `a_slicer_sends_a_job_as_to_octoprint` |
| the address | `server/util/flask.py:277-278` and the reverse proxy settings | `external` | **identical** for `X-Forwarded-Proto` / `X-Scheme` and `Host`; OctoPrint's other proxy headers and fallbacks are not ported (Not covered) | `a_slicer_sends_a_job_as_to_octoprint` |

## Differences (each the owner's, 2026-11-30; O7 to O10: "ja, zet de fouten recht en alle voorstellen ja"; O11, O12: "akkoord")

| # | OctoPrint 1.11.8 | Ours | Approved |
|---|---|---|---|
| O1 | A `print` the printer cannot start now is dropped; the file is only uploaded (`files.py:592-600`); OctoPrint has no queue | Put on the printer as the Files page's Print does: now when it is free and nothing waits, else at the back of its queue; a laser only loaded (HS7b); a print the hub refuses (times, PPE, rights) is kept as a file. `effectivePrint` is true only when it started now | "1 → b" |
| O2 | `path` places the file in a folder, made when missing (`storage.py:970-973`) | Checked as `sanitize_path` checks it (400 when invalid), then kept flat in Files, which has no folders | "a1" |
| O3 | A file with the same name and path is overwritten (`files.py:697-703`) | Every upload is a new file; `readGcodeFile` and the download take the newest by that name | "b1" |
| O4 | OctoPrint's users and permissions (`FILES_UPLOAD`, `PRINT`, …) | A space API token (`mct_…`); uploading needs the member role | point 4, 2026-11-30 |
| O5 | One OctoPrint is one printer at its own address | Each path starts with `/octoprint/<machine id>/`, one OctoPrint per printer of the space; an unknown machine is 404 | point 3, 2026-11-30 |
| O6 | `server` and `text` carry OctoPrint's version | The hub's build in that place | "6" |
| O7 | `sdcard` goes to the printer's SD card | Not served: 404, as an unknown target (the hub has no SD card of OctoPrint's) | "ja" (proposal O7) |
| O8 | `select` selects the file on the printer | The hub has no selected file; `effectiveSelect` is true only when the print started | "ja" (proposal O8) |
| O9 | `STATUS`, `FILES_LIST` and `FILES_DOWNLOAD` are separate permissions | A guest's key may ask the version and read a file's entry; downloading, like uploading, needs the member role | "ja" (the guest proposal) |
| O10 | No limit per form field in the reference tree (`server/util/tornado.py:573`: `part["data"] += data`; Flask/werkzeug read the rewritten form again, `:601-645`, outside the reference: not checked); a limit on unknown keys: not checked; an upload's whole request at most `server.uploads.maxSize`, 1 GiB (`schema/config/server.py:12`, `:54-56`, `server/__init__.py:2303-2310`), checked on its `Content-Length` before the body is read (`tornado.py:1206-1208`: `raise tornado.httputil.HTTPInputError("Content-Length too long")`) | Unknown keys limited as the hub's sign-in is: a pause after each, 429 after 10 from one address in a quarter of an hour (`crate::auth`); a form field other than the file at most 64 KiB, else 413; the file itself as the hub's Files take one: each file part at most 1 GiB (1024³ bytes, `files::MAX_BYTES`), counted while it is read, not the whole request and not on `Content-Length`; over it 400 "not kept: larger than 1 GB" (the hub's text), not a closed connection | "ja" (the safety proposal) |
| O11 | One OctoPrint drives one printer, whatever it is | Only a 3D printer (`MachineKind::Fdm`): what PrusaSlicer slices for; a laser or another machine is 404, as an unknown one | "akkoord" (C) |
| O12 | The key may also come in the form, read with the whole form (`get_api_key` on `request.values`) | Only from the address (`apikey`) or a header (`X-Api-Key`, `Bearer`): without one, 403 before the form is read | "akkoord" (A) |
| O13 | No `.bgcode` in the extension tree: 415 | A `.bgcode` is taken for a Buddy printer (`files::takes_bgcode`), 415 for any other | ".bgcode accepteren, de MINI kan daar direct wat mee" (2026-11-30) |

## Not covered

- The hub's own name rules for Files apply after OctoPrint's check (`files::clean_name`), so a `.gc~`
  file passes OctoPrint's check and is refused by the hub. pathvalidate's file system encoding is
  taken as UTF-8 (`sys.getfilesystemencoding()`; the hub runs on Linux and macOS).
- What lives outside the reference tree, in Flask, werkzeug or tornado: the default description an
  `abort(403)` or `abort(404)` carries (ours: no body); the Content-Type `flask.jsonify` sets (ours:
  `application/json`); the exact text werkzeug's `dump_header` makes of the `Cache-Control` list;
  whether the no-cache headers also go on error answers (ours: only on the answers that succeed);
  how `url_for` quotes the name in `refs.resource` and `Location` (ours: as `refs.download`,
  `urllib.parse.quote`).
- The download's `Range`, `ETag` and `Last-Modified` from tornado's handler (owner, B: not covered);
  the file is read whole.
- A path that leaves the storage and comes back into it by the storage folder's own name: OctoPrint
  accepts it after `realpath`; ours refuses it, as the folder's name is not known here.
- `hash`, `gcodeAnalysis`, `prints`, `statistics` in a file's entry; `userdata`, `noOverwrite`,
  `foldername` and the SD card branch of the upload.
- OctoPrint's other reverse-proxy headers and fallbacks for its addresses.
- OctoPrint's multipart parser itself: the form is read with axum's (multer 3.1.0). What is
  ported of `UploadStorageFallbackHandler` is in the rows "the form", "reserved field names" and
  "a part without a name". Not ported, as it rests on tornado outside the reference
  (`tornado.httputil.HTTPHeaders.parse`, `tornado.py:38-46`; `tornado.httputil._parseparam`,
  `:744`): a part whose disposition is not `form-data` is skipped by OctoPrint (`:475-479`), ours
  reads it; OctoPrint takes `filename*` before `filename` (`:484-503`, `_extended_header_value`
  `:776-788`) and answers 400 when it can not decode it, ours reads only `filename`.
- How Flask/werkzeug combine the address's arguments and the form into `request.values`, and which
  value counts for a name given twice in the address (ours: axum's `Query` map).
- A client that breaks off mid-upload: OctoPrint's handler has no `on_connection_close`, and its
  `on_finish` (`tornado.py:692-704`) removes only files of parts that were finished; ours removes
  its temporary files only when the handler runs to its end.
- An upload larger than `server.uploads.maxSize` (1 GiB): OctoPrint raises `HTTPInputError` on its
  `Content-Length` before reading (`tornado.py:1206-1208`); what the client then gets is tornado's
  handling, outside the reference. Ours reads the file and answers 400 as the hub's Files do at
  1 GiB (O10).
- The folder of OctoPrint's temporary upload files: `dir=self._path` with no path given
  (`tornado.py:283`, `:545`) is Python's `tempfile` default, outside the reference; ours is the
  system's temporary folder; the random part of the name is `tempfile`'s in OctoPrint, `random_id` in ours.
- Reserved names in a body that is not multipart: OctoPrint checks its fields too
  (`tornado.py:716-727`); ours reads only a multipart form, anything else is "no file" (400).
- That no route before OctoPrint's catch-all `r".*"` (`server/__init__.py:2269-2287`) serves
  `/api/version` or `/api/files/…`: read from the route list, not run.
- How the address is read into names: tornado's `query_arguments` (outside the reference) against
  axum's `Query` (serde_urlencoded): percent-encoding, `+`, a name without `=`, a name given twice
  and an address that can not be read are not compared; an address axum can not read is answered
  by axum before ours runs.
- `filename*`: multer 3.1.0 looks for `filename` and stops at the first one it finds
  (`multer-3.1.0/src/constants.rs:40-77`); when `filename*` comes first it finds no `=` after
  `filename` and gives no filename at all, so that part is read as a field. `filename=""` is a
  filename there, so that part is a file, as `filename is not None` in OctoPrint
  (`tornado.py:537`).
- A part with `name=""`: multer 3.1.0 gives `name=` and `name=""` alike as an empty name
  (`multer-3.1.0/src/constants.rs:40-77`), so ours can not tell them apart and skips both.
- The whole request: OctoPrint's 1 GiB limit is on the whole request (`tornado.py:1206-1208`); ours
  has no limit on the whole request nor on the number of parts, only 64 KiB per field and 1 GiB
  per file part (O10), so one request can hold several file parts of up to 1 GiB each on disk
  while it is read.
- A field's value that is not UTF-8: ours reads it with replacement characters
  (`String::from_utf8_lossy`); how Python decodes it is outside the reference.
- A form axum's parser can not read: ours answers 400 without a body; OctoPrint's parser and its
  answers (`tornado.py:499`, `:665-668`) are not ported.
