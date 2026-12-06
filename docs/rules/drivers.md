# Driver-Specific References & Approved Exceptions

## Lasers (GRBL): the wiki, and LaserFoundry where the wiki is silent

Owner, 2026-11-21/22: "gnea-wiki als referentie", "als de wiki zwijgt dan moeten wij dat niet zien als hun 60s is fout", "we volgen laserfoundry".

- **The reference** is the gnea/grbl wiki at `86e8ecd` (://github.com) and `doc/script/stream.py` at gnea/grbl `bfb67f0`. LaserFoundry (our fork, at the rev pinned in `crates/engine/Cargo.toml`) is the library that sends it. Where the Ortur (grblHAL) differs, only what was measured on it counts, recorded in #165.
- **Where the wiki is silent, LaserFoundry's own choice stays** (time-outs, jog and feed bounds, line limits, reconnecting). Only where its code contradicts a wiki text, quoted, is it a difference, and the owner decides. The one so far: Set origin `G92 X0 Y0`, kept ("we volgen laserfoundry", "dit hoeft niet in EEPROM").
- **Nothing of our own on top** ("volg de wiki en ga geen zaken zelf verzinnen of invullen"): no defaults, fallbacks, bounds or state checks of ours in what goes to the laser. The hub's UI may limit what a person can press; that is all.
- **Nothing goes to StitchFoundry/laserfoundry** (no PR, issue or comment) unless the owner asks for that one item. Fixes we need go into the fork only.
- **Quotes are checked by a script, never by eye**: `scripts/quote-check.py` (laser code and Part 4 of `docs/design/prusa-sdk-extension.md`), before every commit that touches them.

---

## Stream Deck: our fork `deckhand`, an exception to "one reference"

Owner, 2026-11-23: "Ik wil 1 standaard implementatie in rust die ik keer op keer kan blijven gebruiken in allerlei projecten", and "Het kan zijn dat wij hem moeten tweaken en aanpassen voor ons gebruik" ([#190](https://github.com)).

- **The one reference** for the Elgato Stream Deck is **deckhand** (://github.com), our fork of the Rust crate `elgato-streamdeck` (://github.com, MPL-2.0; no file carries the "Incompatible With Secondary Licenses" notice, so it may be combined with our AGPL-3.0). It forked from upstream at `63770911` (v0.14.0). The same fork serves all the owner's projects.
- **The exception, decided by the owner:** upstream's README says it is "Heavily based on python-elgato-streamdeck ... and partially on rust-streamdeck", and it credits node-elgato-stream-deck for some models. That is fusing, which the most important rule forbids for a reference. For the Stream Deck the owner accepts it.
- **Used as a dependency, not ported**, pinned to a commit of the fork's `curioustimo` branch:
  `deckhand = { package = "elgato-streamdeck", git = "https://://github.com", rev = "<commit>" }`.
  No copy of its code here, and no second source (python-elgato-streamdeck or others) changes what we send; those may only be read to understand the crate.
- **The fork's branches** (its `FORK.md`): `main` is an exact copy of upstream, fast-forwarded daily by its `follow-upstream.yml`; `curioustimo` holds our changes. New upstream commits come as one pull request `main` -> `curioustimo` with a build check; the owner merges it, then the pinned `rev` here is updated.
- **Changes in the fork** only with the owner's approval, each listed with why in the fork's `FORK.md` ("Changes against upstream"). A change to what goes to the device counts as a change on the wire: it needs the owner's approval for that change, quoted in `FORK.md`. Offering one upstream is the owner's decision too. MPL-2.0: changed files stay MPL-2.0 and are published in the fork.
- **Nothing of our own on top / on the wire** outside the fork: what goes to the device is what deckhand sends. Our own choices (which keys, which images) are only in our UI, as everywhere else.
- **A key is not an emergency stop**: stopping stays the machine's own button.

---

## WireGuard inside the agent: onetun, with boringtun as a dependency

Owner, 2026-11-23 ([#194](https://github.com)): boringtun as a dependency ("cloudflare ontwikkelt daar actief aan"), the glue ported from onetun.

- **The one reference** is **onetun v0.3.10** (://github.com, `89c3b59`, MIT), ported file by file into `crates/wireguard` with its licence (`LICENSE-onetun`); every change against it is listed at the top of `crates/wireguard/src/lib.rs`.
- **The exception, decided by the owner:** the WireGuard protocol itself, **boringtun** (Cloudflare, BSD-3-Clause), is **used as a dependency, not ported**, pinned to `=0.7.1` in `crates/wireguard/Cargo.toml` (onetun has 0.6.0; that newer version is change 1 in `lib.rs`). smoltcp is a dependency as in onetun.

---

## Riden RD6006 (RD60xx power supplies): riden-dongle, OTP from the protocol PDF

Owner, 2026-11-29: "ja, riden-dongle als referentie, OTP uit de pdf". First over USB (CH340, 115200 8N1, Modbus RTU slave 1); the Wi-Fi dongle gets the Modbus firmware later.

- **The one reference** is **riden-dongle** (morgendagen/riden-dongle at `1ebbc76`, MIT, `reference/riden-dongle`): `include/riden_modbus/riden_modbus_registers.h` and `src/riden_modbus/riden_modbus.cpp`. Register table and comparison: `docs/notes/riden-rd6006-registers.md`.
- **The exception, decided by the owner:** the protection register (0x0010) value `3 = OTP` comes from the protocol PDF (Sillano, extended by UniSoft; `reference/riden-rd6006/RD60062_prtotocol_en.pdf`, page 4: "0 = OK, 1 = OVP, 2 = OCP, 3 = OTP"); riden-dongle's `value_to_protection()` maps it to None.
- **Always through an agent**, over USB now and over the Wi-Fi dongle (Modbus TCP) later: one driver, only the transport differs ([decision](../design/decisions/20261129-devices-connect-to-the-hub.md)).
- **Never sent by us:** `0x0100` (boot mode, `0x1601`), `0x0036` (store calibration to FRAM, `0x1501`), the calibration registers `0x0037`-`0x003E`, and the bootloader string `queryd`. Flashing and calibration stay outside Maker Connect.
- **The exception over USB, decided by the owner (2026-11-29: "a, op lengte"):** an answer ends at its length (function 3: 5 + 2 × the registers asked; function 6: 8; an exception, function | 0x80: 5), not at modbus-esp8266 4.1.1's silence of 1750 µs (`ModbusRTU.cpp` `begin`: `_t = 1750UL`; `task`: `if (micros() - t < _t) return;`). Measured over the CH340: every answer to a 20-register read came in two pieces 2.55-3.91 ms apart (100 of 100), so the 1750 µs rule cut all 200 of 200 short. riden-dongle's 500 ms (`riden_modbus.h:295`) still ends a wait with no answer.
- Measured on our RD6006W (stock firmware 1.36, signature 60062): registers 0x0000-0x0003 and 0x0008-0x0012 read as riden-dongle decodes them; output on/off (0x0012) and V-SET (0x0008) written with function 0x06, echoed.

---

## Prusa MK3 family: PrusaLink (#79)

Owner, 2026-11-12: the owner decided to port PrusaLink and its Connect SDK (then "Freeware" in `setup.py`). Since the pins below they carry real licences (owner, 2026-12-02): PrusaLink **GPL-3.0-only** (`setup.py:129`, `LICENSE`), the SDK **LGPL-3.0-only** (`setup.py:29`, `COPYING`, `COPYING.LESSER`); both fit our AGPL-3.0, and each ported file names its source and licence.

- **The one reference** is **PrusaLink** (`prusa3d/Prusa-Link`, branch `master`, at commit `3eb1917`) with the Connect SDK (`prusa3d/Prusa-Connect-SDK-Printer`, branch `master`, at commit `dea3ad5`), ported file by file and function by function in 19 planned steps (`#79`).
- **Scope & shared code:** Do not fuse PrusaLink behaviour with plain Marlin/OctoPrint behaviour. Only share low-level transport primitives where PrusaLink's own implementation is identical; any MK3/Einsy-specific serial quirk, baud rate, timeout, or state machine follows PrusaLink to the letter.
- **Mechanical proof:** Every step must have its side-by-side audit rows in `docs/audits/prusalink.md` verified by `scripts/*-audit-check.py` and `scripts/quote-check.py` before moving to the next step.

---

## Silhouette cutting plotters: inkscape-silhouette (#297)

Owner, 2026-12-01: inkscape-silhouette is the reference for the whole route to Silhouette and Craft Robo machines; Inkcut's Silhouette driver is not used. Licence: "prima dan houden wij ons bij ons plan" (two separate programs).

- **The one reference** is **inkscape-silhouette** (`fablabnbg/inkscape-silhouette` at `d3c97e4`, 2026-11-26, GPL-2.0, "Distribute under GPLv2 or ask", `silhouette/Graphtec.py:6`; `reference/inkscape-silhouette`). Machine side: `silhouette/Graphtec.py` and `silhouette/Transport.py`. Job side: `sendto_silhouette.py` up to `dev.setup()`/`dev.plot()`.
- **Licence:** GPL-2.0-only does not combine with our AGPL-3.0, so the port is its own program, `mc-silhouette` (`crates/silhouette`, GPL-2.0-only, no AGPL crate in it), started by the agent per job over stdin/stdout. The Inkscape extension is a GPL-2.0 copy of `sendto_silhouette.py` with their copyright kept (`crates/silhouette/inkscape`); it sends the job to the hub with an API token, and `scripts/silhouette-extension-check.py` checks that their extension and ours give the cutter the same bytes.
- **Their tests** run in `reference/inkscape-silhouette/.venv` (uv, Python 3.12, `requirements.txt` plus `inkex`, `libusb1`, `bleak` from `install_osx_stage2.py:16-17`, `pytest`): `.venv/bin/pytest -q test` gives 123 passed, 1 skipped (`test/test_umockdev.py:10`: "only runs on Linux").
- **First machine:** Silhouette Portrait 4 (`PRODUCT_ID_SILHOUETTE_PORTRAIT4 = 0x113f`, `Graphtec.py:152`; "Silhouette Portrait 4 (working confirmed)", `README.md:17`).
- **Not covered:** Bluetooth, registration marks, Curio, the multi-colour window. Windows: the cutter's driver is replaced once with Zadig (WinUSB), as inkscape-silhouette does.
