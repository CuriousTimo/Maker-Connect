# Handoff: where the work stands (2026-11-30)

For the next session, on either MacBook: read this before anything else, then `git pull`. It replaces
re-reading the issues and commits. The owner speaks Dutch: answer in Dutch. The working rules and
the subagents (`ref-scout`, `audit-runner`, `on-track`) are in `CLAUDE.md`; the driver rules in
`docs/rules/drivers.md`.

## Where we are

### The MINI (D-J, #87; the audit as a whole #3)

- **#212** (files from the hub to the MINI over the WebSocket): tried on the MINI and closed; the
  README and the hardware page say the MINI takes files from the hub.
- Closed since: #224 (a transfer to a Buddy printer shows its progress, from the printer's
  telemetry), #225 (upload from this computer straight to a printer's USB stick, in its Files tab),
  #226 (the hub logs a Buddy printer's state changes, with Buddy's reason and dialog).
- A printer counts as offline after **60 s** silent (`SILENT_SECONDS`, Prusa's server's number,
  `inbound.go:33`; D11, D12).
- The MINI's buttons cite the owner's #203 decision: they send what Prusa's own server sends.
- **Open:** #195 (the USB stick: built and tested, not yet tried on the MINI), #3, #87; later #215
  (Load/Unload filament), #213, #211.

### Hub extras: items 1, 2, 4-8 of the comparison (guest MacBook, 2026-12-08)

- **Branch `wip/hub-extras`** on GitHub, pushed with the owner's ok; PR open, not merged; based on
  `main` at `5a68dec`. Plan, the owner's choices and where the build differs:
  `docs/notes/hub-extras.md`. The owner's ask: "kunnen we nu 1,2,4,5,6,7,8 bouwen in een eigen
  branch?"; no issues for these (the owner did not want a load of new issues now).
- **Built:**
  - 1: Preheat for the loaded spool.
  - 2: one file to several printers.
  - 4: a laser's `ALARM:X` explained in words, from the gnea/grbl wiki at `86e8ecd`.
  - 5: jobs need approval, per machine group.
  - 6: hours per week, per machine group.
  - 7: training sessions that give a dated permission.
  - 8: laser sheets with settings per laser model.

  Only item 1 sends anything to a machine: Preheat PLA's `M104`/`M140`, with the spool's temperatures.
- **Checked:** `scripts/quick-check.sh` passes. The on-track watchdog found a grant-merge bug in item 7,
  fixed in `1eff70a`. **Not tried in a browser or on a machine yet.** Try it first: the Files page's
  "Several printers…", Approve/Refuse in a printer's queue, the Trainings card on Space → Permissions,
  Materials → Laser sheets, and a laser's Control tab.
- **Open, for the owner:**
  - Item 7: passing keeps an existing grant only if it has at least use and lasts at least as long;
    otherwise the training's grant replaces it, so an Operate grant that ends sooner becomes Use.
  - Item 8: every member may add and remove laser sheets and settings (`stock.use`, as for spools).
  - SSO: not now; maybe LDAP later.
- **Also on 2026-12-08** (on `main`, `2a8339a`): the OpenEPaperLink notes (`docs/notes/oepl-*.md`).
  Issue #316: the DevKitC-1 board ordered; the XIAO test is in a comment.

### More branches of 2026-12-08 (guest MacBook): review and merge at home

The owner: "dan is de beoordeling en merge voor de agent thuis". None is merged; each PR says what was
checked. Nothing was tried in a browser or on a machine.

| PR | Branch | What |
|---|---|---|
| #320 | `wip/hub-extras` | the hub extras above |
| #322 | `wip/spool-weighing` | #134: Weigh a spool on a scale in Materials (steady reading in g only; asks for the empty spool's weight when unknown, owner's choice) |
| #323 | `wip/m503-backup` | #150: Back up settings (M503) on a Marlin printer on the agent, sent as typed G-code, the output kept as the backup and downloadable; needs device manage (our UI choice). At most 200 output lines are kept per command (`OUTPUT_KEPT`) |
| #324 | `wip/cancel-objects` | #213: cancel and un-cancel a print's objects on a Buddy printer (MINI), Buddy 8.0.2 as the one reference; buddy audit rows identical. Not tried on a real MINI |
| #325 | `wip/scpi` | #319: the general SCPI framework on the agent, pyvisa-py `4a241ee` (+ pyvisa `a299772`) as the one reference (owner's choice), TCPIP SOCKET and serial; device `scpi.instrument`, machine kind "Test instrument" showing the `*IDN?` answer; SDK extension Part 14 (Part 9 was taken); audit `docs/audits/scpi.md`, checker `scripts/scpi-audit-check.py` (30/30 constants, 17/17 scenarios, 14/14 names identical). No instrument tried |

#325 open points:
- Read termination over TCP: with pyvisa's default (none) `*IDN?` over a socket always ends in a
  timeout, as pyvisa-py itself does; the person sets the termination from the instrument's manual.
- USBTMC, VXI-11/HiSLIP and GPIB are not covered; USBTMC must be ported before a USB instrument works.
- The SCPI checker needs a Python 3.13 venv with pyvisa-py: `reference/pyvisa-py/.venv`, made as the
  script's header says (on the guest MacBook it exists only in the agent's worktree). Run it as
  `reference/pyvisa-py/.venv/bin/python -I scripts/scpi-audit-check.py`.

**Merge order and conflicts.** Each PR merges cleanly onto `main` (`c4a8edf`) on its own and passes
`scripts/buddy-audit-check.py` on its own. Tried on the guest MacBook in this order:
**#320 → #322 → #323 → #324 → #325**. The later ones conflict only where both sides add lines:
- #322: `crates/hub/src/access.rs` (keep both `RULES` entries), `crates/hub/src/materials.rs` (keep
  `pub(crate) mod tools;`, `pub(crate) mod laser;`, `mod weigh;` and both `.merge(...routes())`),
  `crates/hub/tests/routes.txt` (take either side, then regenerate).
- #323: `access.rs`, `crates/hub/src/pages/machine_page.rs`, `crates/hub/src/web/machines.rs` (keep
  both) and `docs/audits/buddy.md` (see below).
- #324: `access.rs` only.
- #325: `docs/audits/buddy.md` only (see below; keep the `idn` row in "What we send or read that the
  firmware does not").
- After each merge, in `access.rs`: the exclusion list in test `actions_let_through_whom_the_roles_did`
  must hold every new route (each PR adds its own; keep them all).
- `routes.txt`: don't merge by hand; regenerate with
  `MAKER_CONNECT_REGENERATE_ROUTES=1 cargo test -p maker-connect-hub --locked --features pg-tests,cameras -- the_routes_are_as_checked_in`.
- `docs/audits/buddy.md`: its citations are `file.rs:N=text`, so every merge that adds lines to a cited
  hub file moves them. Take the branch's side, then move each citation to the line where its quoted
  text now stands, and run `python3 scripts/buddy-audit-check.py` (it needs `reference/`;
  `scripts/quick-check.sh` does not run it, so run it after each merge). That is how #320 (`544a52e`),
  #323 (`7b3310e`) and #325 (`8149448`) were fixed on their branches.
- Migration versions do not collide.

The combination of all five (guest MacBook, quiet database): routes regenerated; workspace tests 367
passed, 4 failed: `backup::` (3) and `updates::` (1), because `pg_dump` is not installed on the guest
MacBook (not the code); clippy `-D warnings` passes; the buddy checker and the SCPI checker pass. Not
run there: Windows clippy (no `zig`).

**Test databases: one test run at a time.** All sessions share the dev database (`scripts/dev-db.sh`,
`mc_test`). sqlx drops the test databases of other runs when a run starts, so two runs at once break
each other: "database … does not exist, it seems to have just been dropped", "deadlock detected",
`55006`, and failing `backup::` tests. That is not the code. Run the tests again when nothing else is
running.

Notes put straight on `main` (no PR, a note only): `docs/notes/spoolman-mapping.md` (#126, `35b2904`;
three gaps decide it: `use_length` needs an exact diameter and a density, Spoolman's ids are integers,
Moonraker needs the spool websocket) and `docs/notes/label-editor-glabels.md` (#6, #308, `c4a8edf`: a
proposal after glabels-qt; nothing built; the owner chooses the steps).

References fetched on the guest MacBook (`reference/`, gitignored): glabels-qt `203c72a`, Spoolman `aaeccd5`, moonraker
`73e8d79`, octoprint-spoolman `eceb053`, OrcaSlicer `69405de` (sparse), and pyvisa/pyvisa-py (#319).

### A1: a slicer uploads straight to a printer, as to OctoPrint (second MacBook, 2026-11-30)

- **Branch `wip/octoprint-upload`** on GitHub, pushed from the second MacBook with the owner's ok; not merged; based on `main` at `48e6b02`. Proposal:
  `docs/notes/prusaslicer-upload-a1.md`; audit: `docs/audits/octoprint-upload.md` (row 24 in
  `docs/audits/README.md`); code: `crates/hub/src/octoprint_upload.rs`, with
  `files::put_on_machine` (the Files page's Print, split out of `files::print`).
- **What it does:** PrusaSlicer's and OrcaSlicer's host type "OctoPrint", one per printer at
  `http://<hub>/octoprint/<machine id>/`, API key a space token (`mct_…`). Routes:
  `GET /api/version` (the Test button), `POST /api/files/local` (upload, and print now or in the
  printer's queue), `GET /api/files/local/<name>`, `GET /downloads/files/local/<name>`.
- **Reference:** OctoPrint 1.11.8 (`reference/OctoPrint-1.11.8`, `42be740`), the owner's rule:
  "niets zelf verzinnen maar octoprint volgen als standaard". The form is read as OctoPrint's
  `UploadStorageFallbackHandler` reads it (`server/util/tornado.py`). The owner's differences are
  O1-O12 in the audit; what rests on Flask, werkzeug, tornado or axum/multer is under Not covered.
- **The Test button** (PrusaSlicer 2.9.7 `src/slic3r/Utils/OctoPrint.cpp`, read from GitHub): one
  `GET api/version` with `X-Api-Key`; it needs a key `api`, and `text`, when given, must start with
  "OctoPrint" (`:241-273`, `:518-520`). An upload runs the same test first (`:437-442`). OrcaSlicer
  read at 2.3.1 only (the same code); 2.5.3 not read.
- **Checked on the second MacBook, 2026-11-30 (not recorded elsewhere in the repo):**
  `scripts/quick-check.sh` with Postgres passed; the `on-track` watchdog gave ON TRACK on the code
  and the audit after five rounds, opening every cited line.
- **Open, for home:**
  - done at home 2026-11-30: the case file made with OctoPrint 1.11.8 itself, pathvalidate 3.3.1's
    `sanitize_filename` ported (it was Not covered; the comparison differed on a tab and a line
    feed), `octoprint_itself_on_the_same_examples` no longer ignored; 302 hub tests passed;
  - a real try with PrusaSlicer (Test button, upload only, upload and print, a busy printer);
  - the owner merges the branch into `main`.
- `scripts/buddy-audit-check.py` was seen failing on `main` on the second MacBook on 2026-11-30
  (on home's work: `cells`, `output_on`, `prusa_connect.rs:1282`); this branch does not touch that
  audit.

### The design course: cutting plotters next (#297, 2026-11-30)

- The owner's course: people keep their own programs, Maker Connect takes their work to a machine.
  PrusaSlicer/OrcaSlicer to a 3D printer is A1 (above); Inkscape/Inkcut to a cutting plotter is
  **#297** (made from #234, which stays open and is linked); laser/CNC from e.g. SolidCraft later.
- #297 is only a plan: no code, no reference chosen. Its "Open" list (the reference per plotter,
  Inkcut and/or Inkscape, a Python plugin on the user's computer, how it talks to the hub, the
  first plotter) is the owner's to decide before anything is built.

### Done at home, 2026-11-24 to 2026-11-29 (closed unless named open)

- **Hub install and look:** a one-line install on Proxmox VE (#268, #269, #271); `hub-install.sh`
  restarts only what changed; a new shell (dark rail, the Now page, a compact machine head).
- **Storages on the agent (D-I):** the Connect SDK's `files.py` ported (#236); the agent's gcodes
  folder as a local storage (#237); the Marlin's SD card as an SD_CARD storage (#238); the hub shows
  a printer's storages, Local and SD Card (#274). **Open:** #239 (the SD card tried on the AtomX MK3).
- **Marlin:** the bed size from M115 (#152), names learnt from the chosen profile (#148), OctoPrint's
  `serial.log`, Stop of an SD print during heat-up; the old Marlin row audit removed (#8). Open:
  #185 (Marlin on a Windows machine, tried).
- **MK3 port (D-H, PrusaLink):** the fake MK3S harness (#240), constants and data (#242), the serial
  line and parser (#243), conditions (#244), the serial queue (#245); sections D to K ported, with
  PrusaLink's own tests passing on macOS and Linux, and D, E, E2, F2, F1 proven identical to
  PrusaLink by comparison drivers (#246-#258, 2026-12-01; handover in
  `docs/notes/mk3-port-notes.md`, "Handover in short"). **Open:** comparison drivers for G1, G2,
  I, H1, H2, J1/J2, K, L; the agent starting the MK3; the harness and a real print; #241
  (config.py on Windows).
- **Connect SDK:** `pyos` one codebase for Linux, macOS and Windows (#261).
- **Jobs:** the Jobs page and `GET /api/v1/jobs` (#71). Labels are printed once and never listed in
  Files (#74).
- **Label printers:** LabelWriter 320 (#25), 330/330 Turbo (#229), 400, where the print sits across
  the label (#233), the 320's rolls (#282), the turn from the roll (#283). **Open:** #216, #217, #230.
- **Materials:** Spoolman left Maker Connect (owner 2026-12-02); Materials is rebuilt on
  OpenPrintTag (#275, `docs/design/materials.md`).
- **Door controller (D-S):** the KC868-A6 on the hub (#123): the Access tab, Open, firmware over the
  hub, rights, times, the door log; verified on the bench with four cabinet locks (#124, firmware
  0.1.4).
- **Guides (#210, open):** `crates/guides`, the hub's guides pages, editor and photos.
- **Laser design:** the fork's canvas inside the hub's own page, in the house style. Files keeps a
  model or design (.stl, .3mf, .svg, .dxf, .jpg, .laserfoundry) as it is, never sent to a machine.
- **Riden RD6006 (PR #293, merged; SDK extension part 11):** the agent's power supply and its hub
  page (voltage, current limit, output, OVP/OCP); named "Bench power supply" (owner, 2026-11-29).
  OVP and OCP are built, not yet tried on the real supply.
- **MegaCell charger (SDK extension part 12):** the agent's port, the hub's live cells page,
  measurements kept and exported as Battery Data Format. **Open:** #296. Decision 20261129: an
  agent may poll a LAN-only device (the MegaCell) and connect to the hub; the hub still opens no
  connection to a device.

## Next steps

**Owner, 2026-11-30 (atlas decision:0001):** "mijn overall conclusie was dat wij te veel probeerden te
integreren in 1 keer. laserfoundry, sliceer enz. mensen zijn al gewend om met bepaalde software te werken.
die kennen ze al en werkt goed. onzo focus is voorlopig om de laag/drivers naar de machines te zijn." and
"guides blijft wel onderdeel." So: users keep their own programs; the hub takes their work as the server
they already know (A1: OctoPrint), to the letter. Laser design in the hub and Mica (#98) are frozen, not
removed. Guides (#210) stays. Order: (1) finish A1: port pathvalidate's `sanitize_filename` (the
comparison test differs on a tab and a line feed in a name), a real PrusaSlicer try, the owner merges;
(2) `scripts/buddy-audit-check.py` on `main`; (3) drivers: #195, #239, #241/#246, #296.

Not set since 2026-11-24: ask the owner. Candidates from the open issues: #195 tried on the MINI,
#239 (the SD card on the AtomX MK3), #241/#246 (the MK3 port), #296 (MegaCell).
Also open: #153 (a job stuck in `stopping`), the mentions of "Buddy 6.4" in code and docs (they move to 8.0.2 only once that code is checked).

## The owner's decisions of 2026-11-24 (binding; quoted in the code and the audit)

- Only Buddy 8.0.2 (`reference/buddy-8.0.2`, `b1043d6`). **Rule 1A**: no code of Prusa Connect
  Local's server in ours. **Rule 2**: Buddy decides what its data means; the server
  (`reference/prusa-connect`) is an explanation only. One reference per device: PrusaLink and its
  SDK for the agent's devices.
- #212: `START_CONNECT_DOWNLOAD`; the encrypted download is gone; no hub ping and no read deadline.
- Audit differences, `docs/audits/buddy.md`:
  - **D9**: an empty `T` frame on a refused segment request.
  - **D10** (B5, option A): a file already on the stick. The stick is looked at first; the hub's own unchanged copy is printed; a taken name waits for Replace; a queued job waits.
  - **D11**: a printer counts as online only while it was heard within 60 s (Prusa's server's number, `inbound.go:33`).
  - **D12**:
    - a newer socket of a printer ends the older one;
    - no command goes into a printer's socket after 60 s of silence;
    - a command that was never answered goes again, with the same id, on the new socket.
- No "Laat maar" button for a file waiting on Replace.
- `.bgcode` only to a Buddy printer, never to a Marlin printer or a PrusaLink device.
- No Python in the product. The agent speaks the Prusa Connect protocol through our Rust port of
  Prusa's Connect SDK (`crates/connect-sdk`, about two thirds of it). The Python scripts in
  `scripts/` are dev checks only.

## How the owner wants it done

- Propose first and wait for an explicit "ja"; then do only that. No issues, edits or comments of
  your own on the side.
- Explain clearly and simply.
- Answer the owner's questions first.
- Give an overview when asked.
- Run a critical review agent, following `.claude/agents/on-track.md`, before reporting work. Report its verdict honestly.
- One commit per piece of work, on `main`. Push only when the owner says so. `git fetch` first: the owner works on two MacBooks.
- **Before each commit:**
  - Run `scripts/quick-check.sh`; its hub tests need Postgres, see below.
  - After any change in `crates/hub/src/` run `python3 scripts/buddy-audit-follow.py`. Such a change shifts the hub lines the audit cites, and the script moves those citations.
  - Then run `python3 scripts/buddy-audit-check.py` and fix by hand what it still reports.

## Tools on the MacBooks

- **Postgres for the hub tests**:
  - `scripts/dev-db.sh up` starts it, through Colima and Docker; `scripts/quick-check.sh` starts it on its own.
  - `scripts/dev-db.sh down` stops it afterwards. The owner wants nothing left running.
  - On the second MacBook these were installed on 2026-11-24: Homebrew, `brew install colima docker`, and `cargo install sqlx-cli --version 0.9.1 --locked --no-default-features --features rustls,postgres`. No `brew services`.
- Running the hub tests by hand: `SQLX_OFFLINE=true`, `DATABASE_URL` from `scripts/dev-db.sh url`,
  and `export "$(scripts/dev-db.sh command)"`.
- `tests/routes.txt` (routes and asset hashes): regenerate it with Postgres,
  `MAKER_CONNECT_REGENERATE_ROUTES=1 cargo test -p maker-connect-hub --features pg-tests,cameras -- the_routes_are_as_checked_in`.
