# Star TSP143IIILAN: our port against Star's own CUPS driver (#311)

**Status:** `rastertostar` and the PPD ported (`crates/engine/src/ports/star_cups/`). `scripts/star-tsp143-audit-check.py proof`
(Star's own `rastertostar.c` built here with clang on the system's libcups, against the port, same pages):
**10 of 10 cases identical** (stdout bytes, stderr lines, exit status) and **47 of 47 `PageSize` headers identical**
(libcups `cupsRasterInterpretPPD` vs the port). `check`: `ppd_tsp143.rs` is what tsp143.ppd gives; the port's 24 command
tables are rastertostar.c's byte for byte. Section 1 rows: **Result: identical** (by the proof). Section 3 (socket
backend): ported, one loopback test; **not compared** with CUPS's own `socket` backend yet. Section 5 (job messages to the hub, scheduler `update_job`): ported, tested; prefix→loglevel as `cupsdStatBufUpdate` (statbuf.c:212-214 `"ERROR:"` → `CUPSD_LOG_ERROR`, :217-219 `"WARNING:"` → `CUPSD_LOG_WARN`, :227-229 `"INFO:"` → `CUPSD_LOG_INFO`, :247-249 `"STATE:"` → `CUPSD_LOG_STATE`, anything else :267-270 `CUPSD_LOG_DEBUG`). Nothing sent to .154.

## The reference

- **Driver:** Star Micronics, Star CUPS Driver 3.16.0 for Linux (`reference/star-cups-driver-3.16.0`, see its
  `SOURCE.txt`: tarball sha256 `07ebeb4f3492eea6160aeb59038bbacf809f0c036e6a8e0a6665f738583fb1a2`, downloaded again
  2026-12-06 with the same bytes). Files: `src/Star_CUPS_Driver/src/rastertostar.c` (sha256 `2503cf4f…`) and
  `src/Star_CUPS_Driver/ppd/tsp143.ppd` (sha256 `09df7102…`), `*cupsModelNumber: 143` (tsp143.ppd:12),
  `*cupsFilter: "application/vnd.cups-raster 0 rastertostar"` (:13).
- **Runtime:** CUPS v2.4.20 (`reference/cups-2.4.20`, commit `ef80eea`), as for the DYMO LabelWriter: libcups's PPD
  marking and `cupsRasterInterpretPPD` (already ported in `ports/dymo_cups/cups`), and the **socket** backend
  (`backend/socket.c`, `network.c`, `runloop.c`, `snmp-supplies.c`; with `cups/http-addrlist.c`, `http-addr.c`,
  `snmp.c` for `httpAddrConnect`, `httpAddrGetList`, `_cupsSNMPOpen`, `_cupsSNMPDefaultCommunity`). Owner
  2026-12-06: "9100, begin maar".

## Licence

- `rastertostar.c:15-30`: "Copyright (C) 2004-2024 Star Micronics Co., Ltd." … "either version 2 of the License,
  or (at your option) any later version". Ported under GPL-2.0-or-later, taken as GPL-3 so it combines with our
  AGPL-3.0, worded as `ports/dymo_cups/mod.rs`; the notice is kept in each ported file (owner 2026-12-04: "ja,
  porten onder GPL-2.0-or-later").
- `SoftwareLicenseAgreementAppendix.pdf` (2017-09-12) lists `rastertostar`, `rastertostarlm`, `rastertostarm`,
  `*.ppd` as "CUPS under GNU General Public License version 2" and prints GPL-2 with "or (at your option) any
  later version" in its how-to.
- `SoftwareLicenseAgreement.pdf` (October 2021) §2(b) forbids "derivative works of the Software"; §12 "Third-party
  Software": "In no event shall any of the provisions of this Agreement be construed as a limitation on the right
  of the third party to enforce each and every terms and conditions of the license." The GPL notice in the source
  file itself is what we port under. **Owner question 1** (below) asks the owner to confirm this reading; it is
  the only point where the EULA's words go beyond the GPL header.

## 1. `rastertostar.c`, function by function (TSP143 path)

| Reference | Ours (planned) | What it sends for model 143 with the PPD's defaults | Result |
|---|---|---|---|
| `printerInitializeCommand` :274 | `rastertostar.rs` | `1b 40` | not checked |
| `dataTreatmentRecoverFromErrorCommand` :591-594, used :1034-1041, :1523-1530 | same | nothing (default `0NoUse`, tsp143.ppd:413) | not checked |
| `printableWidthCommand` :293-300, chosen :1094-1101 by `pageWidth` | same | `1b 1e 41 00` (72 mm) | not checked |
| `printDensityCommand` :328-335, :1166-1170 | same | `1b 1e 64 33` (index 3, `3ZERO`, :290) | not checked |
| `cashDrawer1PulseWidthCommand` :341-354, :1281-1284 | same | `1b 07 14 14` (index 2, `2Millis200`, :325) | not checked |
| `presenterAction`/`presenterTimeout`/`snout*`/`documentTopSound` :1286-1311 | same | nothing (options not in the PPD: -1) | not checked |
| melody speaker :1313-1335 | same | nothing (`0NoUse`, :344) | not checked |
| `takenSensorControlCommand` :504-506, :1337-1340 | same | `1b 16 13 01 1b 16 14 01` (`1Enable`, :405) | not checked |
| `rasterModeStartCommand` :600-601 | same | `1b 2a 72 52 1b 2a 72 41` | not checked |
| `printSpeedCommand` :606-610, :1344 | same | `1b 2a 72 51 30 00` (`0High`, :277) | not checked |
| `cashDrawerSettingCommand` :621-625, :1360-1363 | same | `1b 2a 72 44 30 00` (`0DoNotOpenDrawers`, :317) | not checked |
| `pageTypeCommand[PAGETYPE_RECEIPT]` :630-636, :1365 | same | `1b 2a 72 50 30 00` (always receipt) | not checked |
| `topSearchCommand` :641-643, :1367-1370 | same | nothing (`TopSearch` not in the PPD) | not checked |
| `pageCutTypeCommand` :648-652, :1372-1375 | same | `1b 2a 72 46 31 00` (`0NoCutPage`, :303) | not checked |
| `docCutTypeCommand` :657-663, :1377 | same | `1b 2a 72 45 31 33 00` (`1PartialCutDoc`, :309) | not checked |
| `pageSetup` / `startPageCommand` :668-669, :1380-1383 | same | `00` per page | not checked |
| raster lines `main` :1762-1819 | same | blank lines as `1b 2a 72 59 <decimal> 00`; a line as `62 n1 n2` + bytes up to the last non-zero one (width 72 bytes max, `TSP100_MAX_WIDTH` :180) | not checked |
| `endPage` / `endPageCommand` :674-675, :1385-1388 | same | `1b 2a 72 59 31 00 1b 0c` | not checked |
| `endJob` / `endJobCommand` :680-681, :1390-1554 | same | `04 1b 2a 72 42`; no dummy data for 143 (:1534-1550) | not checked |
| `getOptionChoiceIndex` :753-766 (`atoi` of the choice name) | same | — | not checked |
| `getPageWidthPageHeight` :768-880 (`X72MMY200MM` → 72.0, 200.0) | same | — | not checked |
| `initializeSettings` :882-1028 | same, over `cups::ppd` | — | not checked |
| `main` :1617-1837 (argv, `PAGE:`/`INFO:`/`ERROR:` lines, exit status) | same | — | not checked |
| `debugPrintSettings` :683-721 | same (`DEBUG:` lines to stderr) | — | not checked |

## 2. `tsp143.ppd`

Generated into `ports/star_cups/ppd_tsp143.rs` by `scripts/star-tsp143-audit-check.py gen`, checked by `check`,
as `ppd_lw450.rs` is. All options are `AnySetup` order 10 (no `*OrderDependency` except PageSize/PageRegion :30,
:97; `ppd.c:784-786`). Codes are `""` except PageSize/PageRegion. `*cupsSNMPSupplies: False` (:26).

## 3. The socket backend (CUPS 2.4.20), as it runs for this queue

| Reference | Ours (planned) | Note | Result |
|---|---|---|---|
| `socket.c:167-168` port 0 → 9100 | `socket_backend.rs` | URI `socket://192.168.60.154` | not checked |
| `socket.c:174-175` `waiteof=1`, `contimeout` 7 days; :177-254 URI options `waiteof`, `snmp`, `contimeout` | same | `snmp=off` the only switch (brief) | not checked |
| `network.c:49-` `backendLookup` (retry every 10 s) | same | | not checked |
| `socket.c:266-277` `_cupsSNMPOpen` + `backendSNMPSupplies` | same | `backend_init_supplies` (`snmp-supplies.c:438-`) returns before any packet: `*cupsSNMPSupplies: False` (tsp143.ppd:26) and `_cups_strcasecmp(value,"true")` (:516-522). So `num_supplies` stays -1, `have_supplies=0`, nothing is sent on UDP 161. **To confirm by the byte compare / a capture** | not checked |
| `runloop.c:418-` `backendWaitLoop` (print_fd 0) | same | | not checked |
| `socket.c:298-373` connect loop, delay 5 s +5 to 30 s, until `contimeout`; `httpAddrConnect` (`http-addrlist.c:36-`, 30000 ms; `SO_REUSEADDR`, `SO_REUSEPORT`, `SO_NOSIGPIPE`, `TCP_NODELAY`, non-blocking connect) | same | the socket options are CUPS's, kept | not checked |
| `runloop.c:129-409` `backendRunLoop(use_bc=1, update_state=0)`: 8192-byte reads, partial writes, back channel 1024 bytes to `cupsBackChannelWrite`, select 5 s; SNMP every 5 s (none here, see above) | same | | not checked |
| `socket.c:412-423` `waiteof`: `shutdown(fd,1)`, `wait_bc(fd,90)` until no data for 90 s | same | | not checked |
| `socket.c:429-449` page count, close | same | | not checked |

## 4. Ours

- `page.rs`: the hub's PNG made into the page CUPS would hand the filter (header by `cupsRasterInterpretPPD`, 1 bit
  `CUPS_CSPACE_K`: tsp143.ppd sets no colour space, so CUPS's default `cupsBitsPerColor 1`, `CUPS_CSPACE_K`,
  raster-interpret.c:155-185). The default page `X72MMY200MM` is 204×566 pt at 203 dpi = 575×1596 dots by
  `(right-left)*203/72+0.5` (to be checked against libcups). Black where gray < 128, as `ports/dymo_cups/page.rs`
  does for its 1-bit page: **ours**, mark it so.
- `port.rs`: the engine `Port`, the job flow, the agent kind `star.tsp143` (folder `star-tsp143`).
- `ports/reach.rs` (**ours, owner 2026-12-06**, "ja, bouw 1 t/m 3"): neither Star's driver nor CUPS asks an idle
  printer anything; while idle (and right after a job) a plain TCP connect to the URI's port (9100 unless given) every
  30 s (`reach::EVERY`), 2 s timeout, closed at once, no byte sent: unreachable is Gone, reachable again Back. Never
  during a job.
- The agent page: the IP address can be changed while on; saving starts the port again with it (UI only).

## Not covered

- Every PPD option other than its `*Default` (owner 2026-12-06: first step defaults only; no UI for drawer, buzzer, cut).
- Other models of `rastertostar.c` (only `TSP143`), `jobSetupForPromotion`/`endJobForPromotion`, the `__APPLE__`
  paths (`nsbRequestSettingCommand`), `RPMBUILD` dlopen, `rastertostarlm`/`rastertostarm`.
- Page sizes other than those whose page equals the PNG; A4/Letter/Legal (HWResolution 69/67); custom sizes.
- The side channel (`backendNetworkSideCB`, `CUPS_SC_FD`); `CLASS` requeue paths.
- SNMP supplies walk (unreachable for this PPD, see §3).
- The printer's status (the back channel is read and passed on only; the driver reads nothing).
- Whether .154 behaves as the driver expects: nothing has been sent to it.
- §5: how a stderr line's prefix becomes its `loglevel` (`cupsdStatBufUpdate`, `scheduler/statbuf.c`, not in
  `reference/`); `STATE: paused` (job.c:5288-5291); the `STATE:` side effects (`MaxJobTime`/`job-cancel-after`
  job.c:5297-5321, `paused` and `cups-waiting-for-job-completed` printers.c:2652-2656, :2688-2692);
  `job-printer-state-message` and its `status_level` (job.c:5507-5523, `update_job_attrs` :5592-); the sizes of
  `state_message`, `reason[255]` and `p->reasons` (cupsd.h); `ATTR:`, `PPD:`, `JOBSTATE:`, `PAGE:` lines (neither
  program writes the first three; `PAGE:` sets no message).

## 5. The job's messages to the hub: CUPS's scheduler (`scheduler/job.c`, `printers.c`, CUPS 2.4.20 `ef80eea`)

`port.rs` `Cupsd`: the filter's and the backend's stderr lines go, as they are written, into one scheduler state per
job, as both programs write the job's one status pipe (job.c:1217-1218 `cupsdStartProcess(command, argv, envp,
filterfds[slot ^ 1][0],` `filterfds[slot][1], job->status_pipes[1],` for the filters; :1278-1279 the same for the
backend). Each change goes out as telemetry: Busy, `problem` = the message, `state_reason` = the reasons joined by
`,` (**ours**). The agent sends a changed message as `STATE_CHANGED` `PRINTING` with it as `reason` (**ours**, as
the LabelWriter's part 3); the hub shows that reason as the label printer's problem (`prusa_connect.rs` `label_reason`).

| Reference | Ours | Note | Result |
|---|---|---|---|
| job.c:5481-5491 `if (!strncmp(message, "recoverable:", 12))` … `else if (!strncmp(message, "recovered:", 10))`, then `while (isspace(*ptr & 255))` | `Cupsd::line` | prefix and white space after it dropped | test `backend_lines_as_cupsd_keeps_them` |
| job.c:5499-5503 `if (loglevel < CUPSD_LOG_DEBUG &&` `strcmp(job->printer->state_message, ptr))` → `strlcpy(job->printer->state_message, ptr,` | same | `INFO:`, `WARNING:`, `ERROR:` (below `DEBUG` in `levels[]`, job.c:5177-5189) each replace the message when it differs: after `WARNING: The printer is unreachable at this time.` (socket.c) the next `INFO: Connected to printer.` replaces it. The level per prefix is statbuf.c's | test; prefix→level not checked |
| job.c:5293 `else if (message[0] && cupsdSetPrinterReasons(job->printer, message))` | same | an empty `STATE:` changes nothing | test |
| printers.c:2582-2588 `if (s[0] == '-' \|\| s[0] == '+')` … `sptr = s + 1;`; :2601-2602 `p->num_reasons = 0;` `changed        = 1;`; :2607-2608 `if (!strcmp(s, "none"))` `return (changed);`; :2620 `while (isspace(*sptr & 255) \|\| *sptr == ',')`; :2632-2663 remove, :2664-2697 add if not there | `Cupsd::set_reasons` | `+connecting-to-device` / `-connecting-to-device` (network.c, socket.c), `+cups-waiting-for-job-completed` (socket.c), `none` clears | test |
| job.c:3633-3634 `if (job->status_level > CUPSD_LOG_ERROR)` `job->printer->state_message[0] = '\0';` (end of job) | the agent's `Idle` at the job's end, no reason | **differs**: CUPS keeps an `ERROR:` message after the job; we clear it at the job's end and the job's own failure reason (`JobEnd`) carries the backend's first `ERROR:` instead | differs |

The backend's lines (socket.c:296,334,341,348,354,366,375,376,410; network.c:65,70,75,81,86) are `rastertostar`'s
`INFO: Printing page …`/`INFO: Ready to print.` and the socket backend's `INFO:`/`WARNING:`/`ERROR:`/`STATE:` above;
the test `a_refused_connect_is_told` runs the ported backend against a closed port: `The printer is in use.` reaches
the events while it retries.

## Owner answers (2026-12-06, journal star-tsp143 0016)

1. "ja porten" `rastertostar.c` despite the EULA's §2(b).
2. TakenSensorHoldPrint: the PPD's default kept ("zo laten"): `1b 16 13 01 1b 16 14 01` per job.
3. Paper: the standard 80 mm receipt roll; the PPD has no 80 mm size: its `X72MM…` sizes as the PPD gives them.

## Ours, page (`page.rs`)

No threshold: the PNG must be the page's exact dots and only pure black/white pixels (the hub's label PNG is one
pixel per dot, black or white); anything else fails the job.
