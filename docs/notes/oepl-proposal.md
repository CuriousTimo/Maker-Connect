# Proposal: OpenEPaperLink e-paper tags through the agent (for the owner to approve)

Status: proposal, 2026-12-07. Owner's choices made (below); no code yet.

## What

The owner's Hanshow e-paper tags (2× Stellar MN 2.13" black/white, 3× Stellar S3 1.54"
black/white/red, already on OpenEPaperLink firmware) shown from Maker Connect. The hub decides
what a tag shows; the agent drives the tags through an ESP32-C6 radio. No ESP32-S3 access point:
the agent takes the S3's role.

```
hub ── agent ── mc-oepl (own program) ── USB (CP2102N) ── ESP32-C6-DevKitC-1 (uart0 build) ── 802.15.4 ── tags
```

## The one reference

OpenEPaperLink (`github.com/OpenEPaperLink/OpenEPaperLink`, `fb76dc8`, 2026-12-04, to be put in
`reference/` at that commit). Read in the scratchpad on 2026-12-07:

- The radio: `ARM_Tag_FW/OpenEPaperLink_esp32_C6_AP`, flashed unchanged on an ESP32-C6-DevKitC-1 (OpenEPaperLink's
  own prebuilt `OpenEPaperLink_esp32_C6uart0.bin`, 4inchAP profile). Nothing of it is ported.
- The link: `oepl-radio-v2.h` describes it: ASCII at 115200 baud first (`RDY?`, `NFO?`), then
  `FRM1` and frames at 2 Mbaud (`COBS(header | payload | crc16)` + `0x00`), with
  `HELLO`, `HEARTBEAT`, `SET_CONFIG`, `SET_PENDING`, `DATA_CHUNK`, ack and retry rules. The C6
  speaks it on UART1; in the uart0 build on GPIO 16/17, which the DevKitC-1's CP2102N bridges to
  its "USB to UART" port (see Hardware).
- The tags: by their size and colours they are OpenEPaperLink's Telink types: 1.54" BWR 200×200 is
  type 57 `TLSR BWR 1.54"`; the 2.13" BW is type 58 (256×128) or 69 (250×136), seen when the tag
  checks in. Both use zlib compression (`"zlib_compression": "27"`), not G5. The name "Stellar" is
  not in the source; the seller ran them on OpenEPaperLink.

## Licence (the owner's decision)

OpenEPaperLink is **CC BY-NC-SA 4.0** (non-commercial, share-alike). It does not combine with our
AGPL-3.0: NC is an extra restriction the AGPL forbids, and Creative Commons' one-way move to GPLv3
exists for BY-SA 4.0 only. As with the Silhouette (`docs/rules/drivers.md`, "two separate
programs"), the port would be its own program:

- `mc-oepl` (`crates/oepl`), **CC BY-NC-SA 4.0**, OpenEPaperLink's copyright kept, no AGPL crate
  in it; the agent starts it and talks to it over stdin/stdout.
- Unlike GPL-2.0 for the Silhouette, NC forbids commercial use: `mc-oepl`, and any download that
  holds it, may not be used or distributed commercially.
- Other files: the G5 encoder (`src/g5`) is Business Source License 1.1 (no commercial product
  until 2028-10-01); not needed, these tags use zlib. miniz (`lib/miniz-oepl`) is MIT.
- The alternative: ask OpenEPaperLink's authors for the needed parts under AGPL.

## The S3 side's files (`ESP32_AP-Flasher/src`; what is ported from them: "Scope" below)

| File | Lines | Part |
|---|---|---|
| `v2transport.cpp` | 678 | the v2 framing, acks, retries, chunks |
| `serialap.cpp` | 808 | the link's start (`RDY?`, `NFO?`, `FRM1`), the radio's state (the flash, LED and display parts not) |
| `legacytransport.cpp` | 585 | the ASCII start only (the v1 protocol for old radios not) |
| `newproto.cpp` | 1,445 | the tags' messages: check-in, data available, block requests, pending data (the BLE parts not) |
| `tag_db.cpp` | 651 | the tags known, their type, state, pending image |
| `pendingupload.cpp` | 167 | what waits for a tag |
| `makeimage.cpp` | 479 | an image into a tag's buffer per tag type, zlib (G5 and the screen not) |
| `tagdata.cpp` | 151 | data a tag sends back |
| protocol headers | 893 | `oepl-radio-v2.h`, `oepl-proto.h`, `oepl-esp-ap-proto.h`, `oepl-definitions.h`, `tag_types.h` |
| `resources/tagtypes/*.json` | 116 files | the tag types, as data |

About **5,900 lines** of C++ in these files, of which about **4,500 to 5,000** are the parts above.
zlib: miniz (`lib/miniz-oepl`, 7,856 lines) itself is not ported line by line; proposed is
`miniz_oxide` (a Rust port of miniz), proved by comparing its output with miniz-oepl's on the same
images (the owner's choice).

Not ported: the web interface (`web.cpp`), Wi-Fi, OTA, BLE and OpenDisplay (`ble_*`, `od_*`), flashing
tags (`flasher.cpp`, `swd.cpp`, `zbs_interface.cpp`, `cc_interface.cpp`, `usbflasher.cpp`,
`webflasher.cpp`), the AP's own screen and LEDs, syncing between APs (`udp.cpp`), the content
generators (`contentmanager.cpp`: weather, clocks and so on; the hub makes the image).

## Proof

As for the other ports: OpenEPaperLink's own C++ compiled on the host for the comparison (as the
Star and DYMO drivers were compared with their C code), and ours given the same inputs: the frames
on the link for the same tag traffic, the bytes of an image per tag type. Then the C6 with the real
tags.

## Hardware

Owner, 2026-12-07: **ESP32-C6-DevKitC-1 with OpenEPaperLink's prebuilt
`binaries/ESP32-C6/OpenEPaperLink_esp32_C6uart0.bin`**, on the board's "USB to UART" port. One USB
cable, no adapter, radio firmware unchanged.

- The uart0 build (4inchAP profile) runs the protocol on UART1 at TX 16 / RX 17
  (`Kconfig.projbuild:41-48`, `second_uart.c:49`).
- DevKitC-1 schematic v1.4 (`dl.espressif.com/dl/schematics/esp32-c6-devkitc-1-schematics_v1.4.pdf`,
  sheet 2): J2 "USB to UART" goes through U3 `CP2102N-A02-GQFN28` to `UART_TXD`/`UART_RXD`; user guide
  J3: "TX | U0TXD, GPIO16", "RX | U0RXD, GPIO17"; "Single USB-to-UART bridge chip provides transfer
  rates up to 3 Mbps." So 2 Mbaud reaches the radio over that port. J4 "USB" is the C6's own USB
  (GPIO12/13); not used.
- Auto download (same sheet): DTR/RTS drive EN and GPIO9. Table: DTR 1 RTS 1 -> EN 1 IO9 1;
  0 0 -> 1 1; 1 0 -> 0 1; 0 1 -> 1 0. mc-oepl keeps DTR and RTS equal, or the radio resets / enters
  download mode.
- Upstream: "the 4inch AP's Uart0 build ...: built, not tested on hardware."
  (`reference/OpenEPaperLink/docs/design/radio-protocol-v2.md:179`). The ROM boot text arrives on the same line ("On
  shared-UART boards the ROM text and the protocol share one line pair.",
  `reference/OpenEPaperLink/docs/design/radio-selftest.md:27`); mc-oepl skips it, as the reference skips anything that is not
  a reply.

Not chosen: the XIAO ESP32-C6 (schematic v1.0: its USB-C goes to `ESP_USB_DP/DN`, the C6's own USB,
no bridge; D6/D7 = `U0TXD/U0RXD` need a separate adapter; GPIO3 "RF Switch Power" is not set by the
OEPL firmware, Seeed: "must first set GPIO3 to a low level, as this activates the RF switch
control") and the C6 SuperMini (OpenEPaperLink wiki: "the reset pin is only available at the
RST-button. Also there is an WS2812 connected to GPIO8...").

## Decided by the owner (2026-12-07)

1. Its own program, as the plotters: "eigen programma zoals de plotters, en miniz_oxide".
2. zlib with `miniz_oxide`, proved by comparing its output with miniz-oepl's.
3. Only what we need, not a complete port: "maar je gaat nu uit van een complete port? ipv alleen
   wat we nodig hebben".

## First use: machine status (the owner, 2026-12-07)

"mijn idee is dat we het gebruiken voor status van machines om mee te beginnen". The hub makes the
image (a machine's state) and the agent offers it to a tag; the tag fetches it at its next check-in.

Check-in timing in the reference (details and quotes in `oepl-reference-notes.md` §2):

- No instruction from the AP: the tag checks in "after about 40 seconds" (`newproto.cpp:765`; tag
  firmware `powermgt.h:28` `#define INTERVAL_BASE 40`).
- Idle offer: `NOUPDATE` with `nextCheckIn` in minutes, capped at `maxsleep`, default 10
  (`tag_db.cpp:392`), only from `contentRunner` (`contentmanager.cpp:109-129`).
- Image offer: the radio keeps it `attemptsLeft` = 20 minutes (`settings.h:16`, sent as `ttlMin`).
- Several items queued: `nextCheckIn` 5 seconds (`newproto.cpp:1362`).

## Scope: only what these tags and the v2 radio need

Read function by function in `docs/notes/oepl-reference-notes.md` (an upper bound: whole line
ranges are counted, the cut lines inside are named there):

| Part | Lines |
|---|---|
| `v2transport.cpp` | 445 |
| `serialap.cpp` (the start, heartbeat, queue of events) | 208 |
| `legacytransport.cpp` (the ASCII start only) | 233 |
| `newproto.cpp` (check-in, offer, blocks, complete/timeout, queue) | 404 |
| `tag_db.cpp` (find by MAC, defaults, tag type file) | 115 |
| `makeimage.cpp` | 157 |
| `colorquant.h` (the conversion to bit planes) | 258 |
| `contentmanager.cpp` (tag type to image parameters, the idle offer) | 90 |
| S3 headers | 109 |
| protocol headers | 335 |
| **Total** | **about 2,350** |

Plus 3 tag type files (57, 58, 69, read as hex: hwType 0x57, 0x58, 0x69). Optional, not in the
total: sending the image ahead to the radio's cache (preload, about 32 lines; the reference does
it). Open points: §5 of the notes (`RES>` at boot, `dither` when absent, miniz-oepl internals).
No reset wire needed: "The radio goes back to ASCII at 115200 baud when it has received no valid
frame for 5 s, so a restarted S3 finds it without a reset." (`reference/OpenEPaperLink/docs/design/radio-protocol-v2.md:47`;
`main.c:128` `#define V2_LINK_LOST_MS 5000`). A restarted mc-oepl waits 5 s and starts with `RDY?`.

## Next

Issue #316; `reference/OpenEPaperLink` at `fb76dc8` is in place (gitignored) and read function by
function (`oepl-reference-notes.md`).
