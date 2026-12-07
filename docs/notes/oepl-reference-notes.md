# OpenEPaperLink reference notes (read-only scout)

Reference: `reference/OpenEPaperLink` at `fb76dc8` (2026-12-04), CC BY-NC-SA 4.0. All paths below are
relative to it. `S3/` = `ESP32_AP-Flasher/`, `C6/` = `ARM_Tag_FW/OpenEPaperLink_esp32_C6_AP/main/`.
Scope: tag types 57/58/69, v2 radio only (proposal "Scope: only what these tags and the v2 radio need").
"Lines" = size of the range in the reference. A range counted in full may still hold cut lines: the
cut column says which. Totals are therefore an upper bound.

Tag type note: the tag types are read as `"/tagtypes/%04X.json" / "%02X.json"` (`S3/src/tag_db.cpp:484`:
`snprintf(filename, sizeof(filename), id > 0xFF ? "/tagtypes/%04X.json" : "/tagtypes/%02X.json", id);`).
So `57.json`, `58.json`, `69.json` are hwType 0x57, 0x58, 0x69 (the digits are hex). `tag_types.h` and
`oepl-definitions.h` do not name 0x57, 0x58 or 0x69: not stated.

## 1. Functions and structs for the flow

### 1.1 `S3/src/v2transport.cpp` (678 lines in file; 445 kept)

| Lines | N | What | Cut / note |
|---|---|---|---|
| 19-30 | 12 | `RESP_WAIT/DONE`, `struct v2Outstanding` (one request waiting for its answer) | none |
| 54-64 | 11 | `V2Transport` state: `rxCobs`, `rxLen`, `rxDiscard`, `lastByteMs`, `raw`, `lastEventSeq`, `txSeq`, `out[V2_CHUNK_WINDOW]`, `writeMutex` | rest of class 32-97 is declarations/cache/allow-list members; `dataNeededMs` (65) only for a log line |
| 130-136 | 7 | `txStart`/`txEnd`: one command on the line at a time (semaphore `txActive`) | none |
| 138-145 | 8 | `writeFrame`: `v2BuildFrame` then `AP_SERIAL_PORT.write(wire, n)` under `writeMutex` | none |
| 147-161 | 15 | `sendRequest`: pick slot for seq, set `used` before the frame goes out, write frame | none |
| 163-167 | 5 | `waitResponse` (poll `state` until timeout) | none |
| 170-193 | 24 | `request`: stop-and-wait, `V2_RETRIES`+1 tries of `V2_ACK_TIMEOUT_MS`, same seq, RETRANSMIT flag after the first; false on NAK or no answer | 177 `lastAPActivity`, 184 log |
| 196-250 | 55 | `start`: HELLO (3 tries x 200 ms), check `V2_HELLO_REPLY` and `protoMajor`, fill `apInfo`, then `requestInfo()` | 205-207 and 241-246 allow-list; 239-240 cache size (cut if no preload); 248 log |
| 253-326 | 74 | `sendChunks`: block as `V2_DATA_CHUNK`s of `V2_CHUNK_MAX`, window `V2_CHUNK_WINDOW`, per chunk timeout/retry, NAK = fail | 299, 321 logs; 324 `lastAPActivity` |
| 330-339 | 10 | `sendBlock`: `sendChunks`, returns byte-sum checksum (only printed/logged by the caller) | 331, 337 log/timing |
| 360-385 | 26 | `sendDataAvail`: fills `v2SetPending` from `pendingData`, `request(V2_SET_PENDING)` | 369-370 and 375-383 are the preload path (optional, 1.7) |
| 387-394 | 8 | `cancelPending`: `request(V2_CANCEL_PENDING)` | none |
| 396-413 | 18 | `setChannelPower`: `v2SetConfig` -> `V2_SET_CONFIG` | 399-402 sub-GHz; 407 lock bits (allow-list); 408 LED |
| 500-521 | 22 | `applyStatus`: `apInfo.channel`, `.power` from `v2Status` | 505-520 counters/logs (cache 508 only with preload) |
| 523-530 | 8 | `ping`: `V2_HEARTBEAT`, expects `V2_STATUS` | none |
| 532-539 | 8 | `requestInfo`: `V2_GET_STATS`, expects `V2_STATUS` | none |
| 541-547 | 7 | `onIdle`: drop a frame whose end never came (20 ms silence) | none |
| 549-569 | 21 | `onByte`: collect COBS bytes until 0x00, `v2CobsDecode`, `v2CheckFrame`, `handleFrame` | 564 log |
| 571-601 | 31 | `handleFrame`: response -> match slot by seq; event -> ACK at once, dedupe by `lastEventSeq`, `handleEvent` | none |
| 603-670 | 68 | `handleEvent` | keep `V2_CHECKIN` (605-615), `V2_DATA_NEEDED` (616-628), `V2_XFER_COMPLETE/TIMEOUT` (629-639); `V2_TAG_RETURN_DATA` 640-653, `V2_BLOCK_SERVED` 654-661, `V2_LOG` 662-668 cut (still ACKed, see 1.8) |
| 672-678 | 7 | `v2StartLink`: switch to v2, `start()`, else back to legacy | none |

Cut whole: allow-list `105-128` (`radioAllowListChanged`), `417-498` (`allowRequest`, `sendAllowList`,
`syncAllowList`). Optional preload: `341-343` `cacheBlock`, `346-358` `wantPreload` (16 lines).

### 1.2 `S3/src/serialap.cpp` (808 lines; 208 kept) and `include/serialap.h`

| Lines | N | What | Cut / note |
|---|---|---|---|
| 25-26 | 2 | `rxCmdQueue`, `txActive` | |
| 34 | 1 | `struct espSetChannelPower curChannel = {0, 11, 10};` | |
| 40-41 | 2 | `lastAPActivity`, `apInfo` | |
| 103-104 | 2 | of `setAPstate` (102-126): `apInfo.isOnline = isOnline; apInfo.state = state;` | 105-125 LED, web |
| 152-156 | 5 | `sendBlock` (AP state check, then transport) | |
| 168-173 | 6 | `sendDataAvail` | 170 BLE target |
| 174-179 | 6 | `sendCancelPending` | 176 BLE target |
| 180-189 | 10 | `sendChannelPower` | 184-185 LED/lock bookkeeping |
| 190-201 | 12 | `sendPing` | 193, 196, 198 prints |
| 202-205 | 4 | `sendGetInfo` | |
| 212-222 | 11 | `addRXQueue` | |
| 225-236, 241-243, 248-250, 254-257, 279-286 | 30 | `rxCmdProcessor`: queue loop, cases `RX_CMD_RQB` -> `processBlockRequest`, `RX_CMD_ADR` -> `processDataReq(..., true, ..., CHECKIN_VIA_RADIO)`, `RX_CMD_XFC`, `RX_CMD_XTO` | LED blinks 237-240, 244-247, 251-253; `RX_CMD_RSET` 258-268, `TRD` 269-272, `PRELOAD` 273-275, `BLS` 276-278 (see 5) |
| 287-301 | 15 | `rxSerialTask`: `onIdle()`, then every byte to `onByte()`, 1 ms delay | |
| 315-320 | 6 | open the port: RX buffer 4096, `begin(115200, SERIAL_8N1, ...)` | Arduino specific |
| 466-474 | 9 | `startFramedLink`: FRM1, flush, wait, `updateBaudRate(V2_BAUD)`, `v2StartLink` | |
| 477-548 | 72 | `bringAPOnline` | cut 478-480 BLE_ONLY, 482, 498 flashing, 528-540 legacy branch (HSPD); keep 54 |
| 589, 753-755, 776-793, 797-804, 806-808 | 33 | `APTask`: call `bringAPOnline`, heartbeat loop (`pingDue`, `sendPing`, `attempts`, re-bring-up) | 573-588 radio presence/tasks, 590-752 flashing/self-test/AP info, 756-775 modem reset (set only by `rxSerialTask2`), 794-796 LED, 805 `syncAllowList` |

Cut whole: `apTypeName` 52-64, `APEnterEarlyReset` 97-100, `APTagReset` 129-148 (reset pin and power pins of the
S3 board; used in `bringAPOnline` 499 and 762, see 5), `isBleTarget` 164-166, `startApReader`/`stopApReader`
beyond 315-320, `rxSerialTask2` 363-410, `ShowAPInfo`, segmented, `checkRadio` 550-571.

`serialap.h` kept (23): 3 `extern curChannel`; 5-6, 11-12 `AP_STATE_OFFLINE/ONLINE/COMING_ONLINE` (3 values; others
cut); 14-31 `struct APInfoS` (cut 25-28 sub-GHz and `caps` stays 24).

### 1.3 `S3/src/legacytransport.cpp` (585 lines; 233 kept; the ASCII start only)

| Lines | N | What | Cut / note |
|---|---|---|---|
| 15-20 | 6 | `CMD_REPLY_WAIT/ACK/NOK/NOQ`, `cmdReplyValue` | |
| 22, 27, 33-38, 41 | 9 | `ZBS_RX_WAIT_HEADER`, `_VER`, `_MAC`, `_CHANNEL`, `_POWER`, `_PENDING`, `_NOP`, `_TYPE`, `_CAP` | all other states (packet parsers for v1) |
| 63-89 | 27 | `waitCmdReply` (default 200 ms) | 71-74 `setAPstate(true, ...)` |
| 106, 108-111 | 5 | parser state: `cmdbuffer`, `pktindex`, `RXState`, `charindex`, `lastByteMs` | `packetp`, `ownsPacket` |
| 120-122 | 2 | `legacyTransport`, `radioTransport = &legacyTransport` | |
| 266-278 | 13 | `ping` = `RDY?` x3 | |
| 279-291 | 13 | `requestInfo` = `NFO?` x5 | |
| 307-319 | 13 | `enableFraming` = `FRM1` x3 | |
| 321-330 | 10 | `onIdle` | 325 `free(packetp)` |
| 332-336, 342-366, 374-401, 434-436, 494-533, 552-585 | 135 | `onByte`: shift into `cmdbuffer`; `ACK>`/`NOK>`/`NOQ>`; `VER>`, `MAC>`, `ZCH>`, `ZPW>`, `PEN>`, `NOP>`, `CAP>`, `TYP>`, `RES>`, `RDY>` and their value states | echo 339; `SCH>` 367-373, 535-551 (sub-GHz); `RQB>`, `ADR>`, `XFC>`, `XTO>`, `TRD>` 402-433, 437-493 |

Minimum for the start: only `ACK>` and `CAP>` decide the flow (`apInfo.caps & V2_CAP_FRAMING`, serialap.cpp:521);
`TYP>`, `VER>`, `MAC>`, `ZCH>`, `ZPW>`, `PEN>`, `NOP>` only fill `apInfo`.
Cut whole: `txStart/txEnd` 43-61 (v2 has its own), `sendBlock` 125-196, `sendDataAvail` 197-221,
`cancelPending` 222-240, `setChannelPower` 241-265, `enableFastLink` 292-304 (v1 / HSPD).

### 1.4 `S3/src/newproto.cpp` (1445 lines; 404 kept)

| Lines | N | What | Cut / note |
|---|---|---|---|
| 28 | 1 | `extern sendBlock` | 29 `cacheBlock` optional |
| 34-35 | 2 | `pendingQueue`, `queueMutex` | |
| 47-54 | 8 | `struct Announced`, `announced`, `offeredDataVer` (what the radio holds / what a tag was offered) | |
| 56-60 | 5 | `macKey` | |
| 63-70 | 8 | `setAnnounced` | |
| 75-98 | 24 | `recordOffered` (sleep the tag was told, counted down) | |
| 101-106 | 6 | `offeredMatches` | |
| 137-153 | 17 | `prepareCancelPending`: `sendCancelPending`, `setAnnounced(dst, nullptr)`, clear + dequeue | 145-146, 152 ws |
| 155-166 | 12 | `prepareIdleReq` (2) | 163 print |
| 243-245 | 3 | `isImageDataType` | |
| 247-249, 259-264, 283-301, 318-319, 324-337, 339, 347-348 | 47 | `prepareDataAvail(String&, ...)` (the image offer): clamp nextCheckin, find tag, MD5 over the data -> `dataVer`, same-image check, `pending` filled, `queueDataAvail` | file ops 266-281, 303-314; mirror 338; udp 340-345; `HAS_TFT` 250-257; ws 346 |
| 467, 477-505 | 30 | `processBlockRequest`: find item by `br->ver`, clamp `blockId`, `sendBlock(data + blockId*BLOCK_DATA_SIZE, len, ver, offset, total)` | 468-475 runStatus + CRC (only needed if `espBlockRequest` is kept), 506-510 logs |
| 548, 571-581, 605-609, 611-618, 636-650 | 40 | `processXferComplete`: clear `announced`, check `offeredMatches`, dequeue, update tag, `checkQueue` or `sendCancelPending` | file moves 565-604, 582-590 deep sleep, 619-635 contentMode, 651-652 ws/udp |
| 655, 671-680 | 11 | `processXferTimeout`: clear `announced`, `pendingIdle = 60`, `dequeueAllItems`, `checkQueue` | 659-670 logs, 681-683 |
| 711, 722-742, 758-780, 804-808, 836-844, 894-897, 931 | 64 | `processDataReq` (the check-in): find/add record, channel check, offered sleep, `expectedNextCheckin`, store LQI/RSSI/temp/battery/wakeupReason/capabilities/hwType/tagSoftwareVersion, `checkQueue` | BLE 717-720, 760-762, 838-840, 846-892; external AP 744-756; reboot handling 809-835 (see 5); deep sleep 899-922; ws/udp 925-930 |
| 975-978, 983-988, 1001-1008 | 15 | `setAPchannel` | udp autoselect 979-982; sub-GHz 989-1000 |
| 1212-1215 | 4 | `enqueueItem` | |
| 1248-1267 | 20 | `dequeueItem` x2 | |
| 1291, 1295-1305, 1309 | 13 | `dequeueAllItems` | file cleanup 1293, 1301, 1306-1308 |
| 1316-1323 | 8 | `countQueueItem` | |
| 1325-1338 | 14 | `getQueueItem` x2 | |
| 1353-1365 | 13 | `checkQueue`: announce the first queued item again (`sendDataAvail`) | 1357 print |
| 1368-1370 | 3 | `isPlainImage` | |
| 1372-1383, 1394-1397, 1413-1426, 1432-1433, 1442-1445 | 36 | `queueDataAvail`: a plain image replaces older queued plain images; `enqueueItem`; `checkQueue` | file read 1384-1393 / 1398-1409, file removal 1414, 1427-1429 |

Cut whole: `addCRC/checkCRC` 108-121 (14, only for the internal `esp*` structs), `getDataForFile` 123-135,
`prepareDataAvail(dst)` 168-194 and `(data,len,...)` 196-241 (no caller for the first: contentmanager.cpp:433 is
commented out), `prepareExternalDataAvail` 350-465 (udp), `processPreload` 516-531 (optional), `processBlockServed`
536-546, `crc16Ccitt` 690-698 (BLE only), `processTagReturnData` 933-950, `refreshAllPending` 952-960 (see 5),
`updateContent` 962-970, segmented/tag command/tag mac/`updateTaginfoitem` 1010-1148, `checkMirror` 1152-1210,
retired items 36-41, 1218-1246 (cross-task lifetime, source comment 31-33), `keepUnusedPendingFiles`/`removeFiles`
1269-1289, `queueSize` 1311-1314, `loadQueueItemData` 1340-1351.

### 1.5 `S3/src/tag_db.cpp` (651 lines; 115 kept) and `include/tag_db.h`

| Lines | N | What | Cut / note |
|---|---|---|---|
| 19, 21, 23 | 3 | `tagDB`, `hwdata` cache, `config` | |
| 26-34 | 9 | `TagDBLock` (recursive mutex) | optional, single thread |
| 45-48 | 4 | `tagDBSnapshot` | optional |
| 69-77 | 9 | `tagRecord::findByMAC` (`memcmp(tag->mac, mac, 8) == 0 && tag->version == 0`) | |
| 79-89 | 11 | `addRecord` | 86 `radioAllowListChanged` |
| 366-370 | 5 | `clearPending` | |
| 385, 389, 392, 393, 396 | 5 | of `initAPconfig` (372-425): the defaults used (see 2) | file read, all other keys |
| 473-541 | 69 | `getHwType`: read tag type file, `width`, `height`, `rotatebuffer`, `bpp`, `shortlut`, `zlib_compression` (hex `strtol`), `colortable` | 465-471 mutex/forget; 495 `g5_compression`; 523 highlight |

Cut whole: `isDataShared`, `releaseData` 51-67, `deleteRecord`, `freeDeletedRecords`, `mac2hex`/`hex2mac`,
`tagDBtoJson`, `fillNode`, `saveDB`, `loadDB`, `destroyDB`, counts, `saveAPconfig`, `forgetHwType`, `setVarDB`,
`cleanupCurrent`, `pushTagInfo`, `popTagInfo`.
`tag_db.h` kept (50): `tagRecord` fields (22, 25-26, 28-30, 32-39, 43-46, 53-54, 58-62, 64 = 27), `Config` fields
`channel`, `led`, `maxsleep`, `stopsleep`, `lock` (109, 113, 116, 117, 121 + 108, 148 = 7), `struct Color` 150-155
(6), `struct HwType` 161-168, 171, 173 (10).

### 1.6 Image path

| File:lines | N | What | Cut / note |
|---|---|---|---|
| `S3/src/makeimage.cpp:94-134` | 41 | `spr2color`: rotation, palette from `colortable`, `invert`, `quantizeImage` | 116-118 `nominal` (empty for these types: `getHwType` never fills it); `BPP_PACKED_2BIT` |
| `makeimage.cpp:136-156` | 21 | `prepareHeader` | 144-146 bpp 3/4 |
| `makeimage.cpp:158-172` | 15 | `initializeCompressor`, `compressAndWrite` (miniz-oepl calls) | logs |
| `makeimage.cpp:174-185` | 12 | `rewriteHeader` (zlib header bytes) | |
| `makeimage.cpp:307-313, 327-377, 442-450, 477` | 68 | of `spr2buffer` (263-479): buffer size, planes, zlib branch, raw branch, close | 266 timestamp, 267-302 TFT, 316-326 alloc/PSRAM, 353-365 compressor-failure fallback, 378-441 G5, 452-475 bpp 3/4/16 |
| `S3/include/colorquant.h:12-14, 16-30, 32-101, 103-272` | 258 | `quantizeImage`, `orderedMix`, `distance` (dither 0/1/2, rotate 0..3, bit planes) | 224-239 packed indices; dither 1 (Burkes) 124-131, 199-221, 248-265 if the hub dithers itself |
| `S3/include/makeimage.h:10-12, 14-43` | 25 | `SHORTLUT_*`, `struct imgParam` | 22, 29-30, 36-38, 41-42 |
| `S3/src/contentmanager.cpp:216-221, 267-287, 303-311, 393-422, 109-132` | 90 | where `drawNew` sets `imgParam` from the tag type, the LUT, `dataType`, `arg`, the offer; and the idle block (2) | not in the proposal's file list; all other contentmanager code cut |

Cut whole: all of JPG (`makeimage.cpp:30-89`), `g5Compress` 188-231, `doTimestamp` 232-261, `colorquant` packed paths.

### 1.7 Headers

| File:lines | N | Kept |
|---|---|---|
| `oepl-radio-v2.h:22-35, 39-46, 50-86, 89-95, 102-106, 110-117, 124-133, 135-147, 149-158, 171-181, 183-201, 203-220, 224-230, 242-245, 290-365` | 245 | consts, `v2Header`, `v2Type`, NAK codes, caps, `v2Hello`, `v2SetConfig`, `v2SetPending`, `v2CancelPending`, `v2DataChunk`, `v2HelloReply`, `v2Status`, `v2Checkin`, `v2DataNeeded`, `v2XferEnd`, `v2Crc16`, `v2CobsEncode`, `v2CobsDecode`, `v2BuildFrame`, `v2CheckFrame`. Cut: `v2DataDrop`, `V2_ALLOW_*`, `v2BlockServed` (233-240, optional 8), `v2TagReturnData`, `v2Log`, `v2Nak`, static asserts 272-286 |
| `oepl-proto.h:2-4, 74-98, 111-124, 151, 202-206` | 47 | `__packed`, `AvailDataReq` (21 bytes), `AvailDataInfo`, `pendingData`, `BLOCK_DATA_SIZE 4096UL`, `imageDataTypeArgStruct`. Cut: MAC frame structs, `PKT_*`, `blockPart`, `blockRequest`, `tagReturnData`, `tagsettings`, `ledFlash`, `oldAvailDataReq` |
| `oepl-esp-ap-proto.h:5-20, 24-30` | 23 | `espBlockRequest`, `espXferComplete`, `espSetChannelPower` (21-23 sub-GHz cut), `espAvailDataReq`; only if the `esp*` shapes are kept. Cut: `espTagReturnData` |
| `oepl-definitions.h:129, 133-134, 137-139, 168-177, 179-182` | 20 | `DATATYPE_NOUPDATE`, `_IMG_RAW_1BPP`, `_RAW_2BPP`, `_IMG_ZLIB` (+ format comment), `WAKEUP_REASON_*`, `EPD_LUT_*` |
| `tag_types.h` | 0 | not included by the S3 code (`grep tag_types.h`: only the TLSR tag firmware `src/proto.h:5` and a README); `oepl-definitions.h` is what `commstructs.h:7-9` includes |
| `S3/include/radiotransport.h:16-19` | 4 | `RX_CMD_RQB/ADR/XFC/XTO`; the `RadioTransport` class (30-64) is the interface the v2/legacy pair share |
| `S3/include/newproto.h:8-13` | 6 | `struct PendingItem` |
| `S3/include/settings.h:16` | 1 | `#define MAX_XFER_ATTEMPTS 20` |
| `S3/include/commstructs.h` | 0 | only includes (UDP structs cut) |

### 1.8 Total

| Group | Lines |
|---|---|
| `v2transport.cpp` | 445 |
| `serialap.cpp` | 208 |
| `legacytransport.cpp` | 233 |
| `newproto.cpp` | 404 |
| `tag_db.cpp` | 115 |
| `makeimage.cpp` | 157 |
| `contentmanager.cpp` (decision parts) | 90 |
| `colorquant.h` | 258 |
| S3 headers (`serialap.h` 23, `radiotransport.h` 4, `newproto.h` 6, `tag_db.h` 50, `makeimage.h` 25, `settings.h` 1) | 109 |
| protocol headers (`oepl-radio-v2.h` 245, `oepl-proto.h` 47, `oepl-esp-ap-proto.h` 23, `oepl-definitions.h` 20, `tag_types.h` 0) | 335 |
| **Total (upper bound)** | **2,354** |

Not in the total: preload (optional: `cacheBlock` 3 + `wantPreload` 13 + `processPreload` 16 + `RX_CMD_PRELOAD`
handling, 32+ lines). Events the radio sends that are cut are still acknowledged by `handleFrame`
(v2transport.cpp:597 `if (h->type != V2_LOG) writeFrame(V2_ACK, h->seq, V2_FLAG_RESPONSE, nullptr, 0);`).
Not counted: miniz (`lib/miniz-oepl`, replaced by `miniz_oxide` per the owner's decision) and the 3 tag type files.

## 2. Check-in timing the AP gives tags

`nextCheckIn` is `AvailDataInfo.nextCheckIn` (oepl-proto.h:117 `uint16_t nextCheckIn;      // when should the tag check-in again? Measured in minutes`);
in `v2SetPending` (oepl-radio-v2.h:144): `uint16_t nextCheckin;  // as AvailDataInfo.nextCheckIn: minutes, bit 15 = seconds`.
The radio answers a check-in from its table; nothing there: `C6/main.c:725` `if (!haveData) availDataInfo->dataType = DATATYPE_NOUPDATE;`
on a buffer cleared at 706 (`memset(radiotxbuffer, 0, ...)`), so `nextCheckIn` is 0 then.

| Where it is set | Value | Source |
|---|---|---|
| default `maxsleep` | 10 (minutes) | `S3/src/tag_db.cpp:392` `config.maxsleep = APconfig["maxsleep"].is<uint8_t>() ? APconfig["maxsleep"] : 10;` (field `tag_db.h:116`; web setter `web.cpp:709-710`, cut) |
| default `stopsleep` | 1 | `tag_db.cpp:393` `config.stopsleep = ... : 1;` (`tag_db.h:117`) |
| default `lock` | 0 | `tag_db.cpp:396` |
| idle offer (no image queued) | `NOUPDATE` with `nextCheckIn = minutesUntilNextUpdate`, `attemptsLeft = 10 + config.maxsleep` (= 20 with the default) | `newproto.cpp:155-165` `if (nextCheckin > 0 && countQueueItem(dst) == 0) { ... pending.availdatainfo.dataType = DATATYPE_NOUPDATE; pending.availdatainfo.nextCheckIn = nextCheckin; pending.attemptsLeft = 10 + config.maxsleep;` then `if (sendDataAvail(&pending)) setAnnounced(dst, &pending);` |
| caller of `prepareIdleReq` | only `contentRunner` | `contentmanager.cpp:109` `if (taginfo->expectedNextCheckin > now - 10 && taginfo->expectedNextCheckin < now + 30 && taginfo->pendingIdle == 0 && taginfo->pendingCount == 0 && !isAp) {`; 110-113 `minutesUntilNextUpdate = (taginfo->nextupdate - now) / 60;` capped `if (minutesUntilNextUpdate > config.maxsleep) { minutesUntilNextUpdate = config.maxsleep; }`; 125 `if (minutesUntilNextUpdate > 1 && (wsClientCount() == 0 || config.stopsleep == 0)) {`; 126-129 `taginfo->pendingIdle = minutesUntilNextUpdate * 60; taginfo->expectedNextCheckin = now + taginfo->pendingIdle; ... prepareIdleReq(taginfo->mac, minutesUntilNextUpdate);` (with a sleep window 114-124, cut) |
| image offer | `nextCheckin` argument; clamped to `maxsleep` unless bit 15 | `newproto.cpp:248` `if ((nextCheckin & 0x8000) == 0 && nextCheckin > config.maxsleep) nextCheckin = config.maxsleep;` and 249 `if ((nextCheckin & 0x8000) == 0 && wsClientCount() && (config.stopsleep == 1)) nextCheckin = 0;` (no web client for us: wsClientCount() is not stated for our case) |
| argument passed by the image path | `cfgobj["timetolive"].as<int>()` (config key; absent: not stated) | `contentmanager.cpp:422`; via `updateTagImage` `733` `if (nextCheckin > 0x7fff) nextCheckin = 0;` |
| `pendingIdle` after an offer | `(nextCheckin & 0x8000) ? (nextCheckin & 0x7FFF) + 5 : (nextCheckin * 60) + 60` | `newproto.cpp:318` |
| several items queued | `5 \| 0x8000` = 5 seconds | `newproto.cpp:1362` `if (queueCount > 1) queueItem->pendingdata.availdatainfo.nextCheckIn = 5 | 0x8000;` |
| `attemptsLeft` of an image | 20 | `settings.h:16` `#define MAX_XFER_ATTEMPTS 20`, `newproto.cpp:337`; sent as `ttlMin`: `v2transport.cpp:368` `sp.ttlMin = pending->attemptsLeft ? pending->attemptsLeft : 1;` ("minutes until the radio drops the entry and reports XFER_TIMEOUT", oepl-radio-v2.h:145) |
| after a timeout | `taginfo->pendingIdle = 60;` | `newproto.cpp:674` |
| every check-in with queued data | `SET_PENDING` repeated | `checkQueue` 1353-1365 via `processDataReq` 897 `checkQueue(eadr->src);`; comment `v2transport.cpp:67-68` "Every check-in of a tag with queued data repeats its SET_PENDING" |
| radio countdown | once a minute `attemptsLeft--` and, for minutes, `nextCheckIn--`; `attemptsLeft == 1` -> `XFER_TIMEOUT` | `C6/main.c:1079-1090`; `#define HOUSEKEEPING_INTERVAL 60UL` (`main.c`, `grep`), `setPending` `main.c:476-498` (`ttlMin == 0` -> NAK `V2_NAK_INVALID_PARAM`) |
| no instruction | tag checks in about every 40 s | AP comment `newproto.cpp:765` "Without an instruction it checks in again after about 40 seconds."; tag side `ARM_Tag_FW/OpenEPaperLink_TLSR/src/powermgt.h:28` `#define INTERVAL_BASE 40`, `:29` `#define INTERVAL_AT_MAX_ATTEMPTS 600` (tag firmware not traced further) |
| expected check-in kept by the AP | `now + (offeredSleep > 60 ? offeredSleep : 60)` | `newproto.cpp:766` |

Other defaults the radio gets: `curChannel = {0, 11, 10}` (`serialap.cpp:34`: channel 11, power 10); sent with
`sc.channel = scp->channel ? scp->channel : V2_CFG_UNCHANGED_U8;` (`v2transport.cpp:398`). The radio starts on
channel 25 (`C6/main.c:133` `uint8_t curChannel = 25;`) and accepts `{11, 15, 20, 25, 26, 27}` (`main.c:40`), else NAK
`V2_NAK_INVALID_PARAM` (`main.c:438-440`). `config.channel` default 0 (`tag_db.cpp:385`); `autoselect`
(`udp.cpp:134-149`, AP sync, cut) picks the first of `{11, 15, 20, 25, 26, 27}` not used by another AP, else 11.

## 3. Start sequence with a v2 radio

Radio side (`C6/main.c`): at boot `933 pr("RES>");  934 pr("RDY>");` at 115200. In ASCII mode (`processAscii`, 356-382):

```
363  if (isSame(cmdbuffer, "NFO?", 4)) { pr("ACK>"); espNotifyAPInfo(); }
367  if (isSame(cmdbuffer, "RDY?", 4)) { pr("ACK>"); }
370  if (isSame(cmdbuffer, "FRM1", 4)) { ... pr("ACK>"); uart_wait_tx_done(1, pdMS_TO_TICKS(20)); delay(V2_SWITCH_DELAY_MS); uart_switch_speed(V2_BAUD); uartFlushInput(); v2Start();
```

`espNotifyAPInfo` (327-343) prints `TYP>%02X`, `VER>%04X`, `MAC>` (16 hex), `ZCH>%02X`, [`SCH>%03d`], `ZPW>%02X`, `PEN>%02X`, `NOP>%02X`, `CAP>%04X`.
`radioCaps` (312-318): `V2_CAP_FRAMING | V2_CAP_BLOCK_CACHE | V2_CAP_TAG_RETURN_DATA | V2_CAP_ALLOW_LIST` (+ `V2_CAP_SUBGHZ` with sub-GHz).

S3 side, in order (`bringAPOnline`, serialap.cpp:477-548):

| Step | S3 does | Quote / source |
|---|---|---|
| 1 | open port 115200 8N1, RX buffer 4096; wait 500 ms | `serialap.cpp:318` `AP_SERIAL_PORT.setRxBufferSize(4096);` `:320` `AP_SERIAL_PORT.begin(115200, SERIAL_8N1, FLASHER_AP_RXD, FLASHER_AP_TXD);` `:486` `vTaskDelay(500 / portTICK_PERIOD_MS);` (pins: board define, not stated for our adapter) |
| 2 | each round: legacy transport, 115200 | `:491-493` `// Every radio starts with the old protocol at 115200 baud` `radioTransport = legacyRadioTransport(); AP_SERIAL_PORT.updateBaudRate(115200);` (max 3 rounds, `:490`) |
| 3 | `RDY?` up to 3 times, each waits 200 ms for `ACK>` (round 0 only; otherwise reset first) | `legacytransport.cpp:266-278` `AP_SERIAL_PORT.print("RDY?");` `waitCmdReply()` default `timeoutMs = 200`; `serialap.cpp:496` `bool APrdy = (round == 0) && sendPing();` |
| 3b | no `ACK>`: `APTagReset()` (reset/power pins), wait 1000 ms, then `sendPing()` every 300 ms for up to 10 s | `:499-506` `vTaskDelay(1000 ...)`, `millis() - bootTimeout < 10 * 1000`, `vTaskDelay(300 ...)` |
| 4 | `NFO?` up to 5 times, 200 ms each; then wait 200 ms for the tokens | `legacytransport.cpp:279-291` `AP_SERIAL_PORT.print("NFO?");`; `serialap.cpp:514-519` `apInfo.caps = 0; if (!sendGetInfo()) {...} vTaskDelay(200 / portTICK_PERIOD_MS);` (comment 511-513 "The radio sends its tokens after its ACK>, so give the parser a moment.") |
| 5 | `CAP>` has `V2_CAP_FRAMING` (bit 0): `FRM1` up to 3 times, 200 ms each for `ACK>` | `serialap.cpp:521`; `legacytransport.cpp:307-319` `AP_SERIAL_PORT.print("FRM1");` |
| 6 | baud switch | `serialap.cpp:466-474` `AP_SERIAL_PORT.flush(); vTaskDelay((V2_SWITCH_DELAY_MS + 10) / portTICK_PERIOD_MS); AP_SERIAL_PORT.updateBaudRate(V2_BAUD);` = flush, 30 ms, 2000000 baud (`oepl-radio-v2.h:25,35`) |
| 7 | HELLO at 2 Mbaud: 3 tries, 200 ms each, new seq each try | `v2transport.cpp:209` `struct v2Hello hello = {V2_PROTO_MAJOR, V2_PROTO_MINOR, V2_CAP_FRAMING \| V2_CAP_SUBGHZ \| V2_CAP_TAG_RETURN_DATA \| V2_CAP_ALLOW_LIST};` (2, 1, caps = 0x4D); `:213-225`; success `:222` `respType == V2_HELLO_REPLY && respLen >= sizeof(struct v2HelloReply)` (21); `protoMajor` must be 2 (`:231`). The C6 does not read `wantedCaps` (`grep wantedCaps C6/main/*.c`: no hit); it NAKs a wrong major (`main.c:519`) |
| 8 | `GET_STATS` -> `STATUS` | `v2transport.cpp:249` `return requestInfo();` -> `request(V2_GET_STATS, ...)`, expects `V2_STATUS` |
| 9 | `SET_CONFIG` {channel 11, power 10, ...} | `serialap.cpp:527` `sendChannelPower(&curChannel);` -> `v2transport.cpp:396-412` `v2SetConfig`: channel, `subghzChannel` `V2_CFG_UNCHANGED_U8` (unless `HAS_SUBGHZ` build: not stated), `txPowerDbm`, `flags` 0 while the allow-list is not ready, `ledBrightness = config.led` (default 255, `tag_db.cpp:389`) |
| 10 | wait 200 ms, online | `serialap.cpp:542-543` `vTaskDelay(200 ...); setAPstate(newState == AP_STATE_ONLINE ? true : false, newState);` |
| fail | v2 did not start: reset and next round | `:522-526` `Serial.println("protocol v2 did not start, resetting the radio"); ... continue;` |

Framing: `COBS(type | seq | flags | payload | crc16 LE)` + `0x00`, CRC-16/CCITT-FALSE (`oepl-radio-v2.h:290-298, 344-357`).
Timing: `V2_ACK_TIMEOUT_MS 30`, `V2_RETRIES 3`, `V2_CHUNK_WINDOW 4`, `V2_CHUNK_MAX 240`, `V2_BLOCK_SIZE 4096`, `V2_HEARTBEAT_MS 1000` (`oepl-radio-v2.h:29-35`).
Supervision: `APTask` 776-793: `HEARTBEAT` every `pingIntervalMs()` = `V2_HEARTBEAT_MS`; `maxMissedPings()` = 3 (`v2transport.cpp:46-47`); then `bringAPOnline()` again.
Events the S3 must ACK at once, handle a repeated seq once (`v2transport.cpp:590-600`). `V2_CHECKIN` (0x40) -> `espAvailDataReq` -> `processDataReq`; `V2_DATA_NEEDED` (0x41) -> `br->blockId = dn->offset / V2_BLOCK_SIZE` -> `processBlockRequest`; `V2_XFER_COMPLETE` 0x43 / `V2_XFER_TIMEOUT` 0x44.

## 4. Image to tag data for types 57/58/69

Tag type files (`resources/tagtypes/`), as read by `getHwType` (tag_db.cpp:506-532):

| | 57 (`TLSR BWR 1.54"`) | 58 (`TLSR BW 2.13"`) | 69 (`TLSR BW 2.13"`) |
|---|---|---|---|
| width x height | 200 x 200 | 256 x 128 | 250 x 136 |
| rotatebuffer | 1 | 1 | 1 |
| bpp | 2 | 1 | 1 |
| colortable | white, black, red | white, black, red | white, black |
| shortlut | 2 | 0 | 0 |
| zlib_compression | "27" | "27" | "27" |
| g5_compression | none | none | none |
| `"colors": 2` | no | present but not read by `getHwType` (filter 492-498) | no |

Flow (`drawNew`, contentmanager.cpp, then `jpg2buffer` -> `spr2buffer`):

| What | Source |
|---|---|
| `imageParams.width/height/bpp/rotatebuffer/shortlut` from the type | `contentmanager.cpp:269-273` `imageParams.width = hwdata.width; ... imageParams.bpp = hwdata.bpp; imageParams.rotatebuffer = hwdata.rotatebuffer;` |
| start values | `:276-278` `imageParams.hasRed = false; imageParams.dataType = DATATYPE_IMG_RAW_1BPP; imageParams.dither = 2;` ; `:280-282` `invert = taginfo->invert`, `rotate = taginfo->rotate` (both 0 in `tagRecord()`, `tag_db.h:20`) |
| zlib is used only for tags new enough | `:283-287` `if (hwdata.zlib != 0 && taginfo->tagSoftwareVersion >= hwdata.zlib) { imageParams.zlib = 1; }`; `"27"` is read as hex (`tag_db.cpp:514` `strtol(doc["zlib_compression"], nullptr, 16)`) = 0x27 = 39 |
| LUT | `:303-311` default `EPD_LUT_NO_REPEATS` (1); `EPD_LUT_DEFAULT` (0) when `imageParams.shortlut == SHORTLUT_DISABLED \|\| taginfo->lastfullupdate < last_midnight \|\| taginfo->lut == 1`; 57 has shortlut 2, 58/69 shortlut 0 (always 0); `:389-391` `hasRed && lut == EPD_LUT_NO_REPEATS && shortlut == SHORTLUT_ONLY_BLACK` -> default |
| source image | `makeimage.cpp:48-60` sprite `w x h` of the source image, `spr.fillSprite(TFT_WHITE); draw();` then `spr2buffer`; colour depth 16 (RGB565) with PSRAM, else 8 |
| data type | `contentmanager.cpp:393-410`: `bpp == 3` / `4` raw; `else if (imageParams.zlib) { imageParams.dataType = DATATYPE_IMG_ZLIB; }` (0x30); `else if (imageParams.g5)`; `else if (imageParams.hasRed) DATATYPE_IMG_RAW_2BPP` (0x21); else stays `DATATYPE_IMG_RAW_1BPP` (0x20) |
| `dataTypeArgument` | `:412-420` `struct imageDataTypeArgStruct arg = {0}; ... arg.lut = imageParams.lut & 0x03;` -> `*((uint8_t *)&arg)` (`oepl-proto.h:202-206`: `lut : 2`, `preloadImage : 1`, `specialType : 5`) |

Conversion (`spr2color`, makeimage.cpp:94-134; `quantizeImage`, colorquant.h:103-272):

- Rotation: `makeimage.cpp:99-108`
  `if (imageParams.rotatebuffer % 2) { // turn the image 90 or 270  params.rotate = (params.rotate + 3) % 4; params.rotate = (params.rotate + (imageParams.rotatebuffer - 1)) % 4; params.bufw = spr.height(); params.bufh = spr.width(); } else { // rotate 180 ...`.
  For 57/58/69 (`rotatebuffer` 1, `rotate` 0): `params.rotate` = 3, `bufw = spr.height()`, `bufh = spr.width()`; `case 3: v = readPixel(bufh - 1 - y, x);` (colorquant.h:157-158).
  Output is `bufh` rows of `(bufw + 7) / 8` bytes, MSB first (`const uint8_t mask = 1 << (7 - (x % 8)); const uint32_t byteIndex = y * rowBytes + x / 8;`, 241-242).
- Planes: `if (plane0 && (best == 1 || best == 3)) plane0[byteIndex] |= mask;` black = palette index 1; `if (plane1 && (best == 2 || best == 3)) plane1[byteIndex] |= mask;` red = index 2 (244-245). `if (best >= 2) hasRed = true;`.
  Palette order = order of keys in `colortable` (white 0, black 1, red 2), `params.numColors = imageParams.bufferbpp == 1 ? 2 : palette.size()` (126; `bufferbpp = 8`, makeimage.h:20); `invert == 1` swaps entries 0 and 1 (119-122).
- Plane buffers: `makeimage.cpp:313` `size_t buffer_size = (size_t)((bufw + 7) / 8) * bufh;` with `bufw = spr.width(), bufh = spr.height()` (310) = the unrotated size; `imageParams.bpp == 2` allocates `2 * buffer_size` (317/321), so red is only made for bpp 2. For bpp 1, red pixels (type 58: colortable has red; 69 has none) fall on index 2 and are written in no plane (white); `hasRed` may become true but the header and planes use `imageParams.bpp > 1` (147, 360).
  Sizes: 57: 200x200 -> `buffer_size` 5000, rotated rows 25 bytes x 200 = 5000. 58: 256x128 -> 4096; rotated 128 wide = 16 bytes x 256 rows = 4096. 69: 250x136 -> `(250+7)/8 = 32`, 32 x 136 = 4352; rotated 136 wide = 17 bytes x 250 rows = 4250 (my arithmetic from lines 313 and colorquant.h:117): the plane is 4352 bytes, the last 102 are the `memset(plane0, 0, buffer_size)` zeros (110).
- Header (`prepareHeader`, 136-156): `uint8_t headersize = 6; headerbuf[0] = headersize; memcpy(headerbuf + (imageParams.rotatebuffer % 2 == 1 ? 3 : 1), &bufw, sizeof(uint16_t)); memcpy(headerbuf + (imageParams.rotatebuffer % 2 == 1 ? 1 : 3), &bufh, sizeof(uint16_t));` With `rotatebuffer` 1: bytes 1-2 = `bufh`, bytes 3-4 = `bufw` (16-bit little endian on ESP32; `memcpy` of a `uint16_t`). Byte 5: `else if (imageParams.hasRed && imageParams.bpp > 1) { totalbytes = buffer_size * 2 + headersize; headerbuf[5] = 2; } else { totalbytes = buffer_size + headersize; headerbuf[5] = 1; }`. Format comment `oepl-definitions.h:138-139`: `[uint32_t uncompressed size][2 byte zlib header][zlib compressed image]` / `image format: [uint8_t header length][uint16_t width][uint16_t height][uint8_t bpp (lower 4)][img data]`.
- zlib file (`makeimage.cpp:341-377`): `f_out.write(reinterpret_cast<uint8_t *>(&totalbytes), sizeof(uint32_t));` (4 bytes), then a deflate stream made with `initializeCompressor(comp, Miniz::TDEFL_WRITE_ZLIB_HEADER | 1500)` (comment 351: `// 768 = compression level 9, 1500 = unofficial level 10`). Calls, in this order, into one stream:
  `compressAndWrite(comp, headerbuf, sizeof(headerbuf), zlibbuf, buffer_size, totalbytes, f_out, Miniz::TDEFL_NO_FLUSH);`
  `compressAndWrite(comp, buffer, buffer_size, zlibbuf + bufferstart, buffer_size, buffer_size, f_out, (headerbuf[5] == 2 ? Miniz::TDEFL_SYNC_FLUSH : Miniz::TDEFL_FINISH));`
  and if `headerbuf[5] == 2`: `compressAndWrite(comp, getRedPlane(), buffer_size, zlibbuf, buffer_size, buffer_size, f_out, Miniz::TDEFL_FINISH);`
  i.e. stream = header(6) + black plane (+ SYNC_FLUSH) + red plane (FINISH). `totalbytes` = 6 + planes (the "uncompressed size").
  Then `rewriteHeader(f_out)` (174-185): `const uint8_t cmf = 0x48;  // 4096` ... `uint16_t header = cmf << 8 | (flevel << 6); header += 31 - (header % 31);` with `flevel = 3`, `f_out.seek(4); f_out.write(cmf); f_out.write(flg);` = overwrites the 2 zlib header bytes at file offset 4: 0x48 and `flg` (by my arithmetic 0x48C0 + 7 = 0x48C7, flg 0xC7).
  `imageParams.zlib = 0` for non-PSRAM builds (324): not stated which build we mirror.
- Raw file (no zlib, 442-447): black plane, then (hasRed && bpp > 1) the red plane; no header, no length.
- Offer: `dataVer` = first 8 bytes of MD5 of the whole file (length prefix + stream): `newproto.cpp:283-290` `md5.addStream(file, filesize);`, 333 `pending.availdatainfo.dataVer = *((uint64_t*)md5bytes);`, 334 `dataSize = filesize`, 332 `dataType`, 335 `dataTypeArgument`, 336 `nextCheckIn`, 337 `attemptsLeft = MAX_XFER_ATTEMPTS`. Same MD5 as `taginfo->md5` -> no update (294-301).
- Serving: `processBlockRequest` 498-505 `totalblocks = (queueItem->len / BLOCK_DATA_SIZE)` (+1 if remainder), `len = queueItem->len - (BLOCK_DATA_SIZE * br->blockId)` clamped to 4096, `sendBlock(queueItem->data + (br->blockId * BLOCK_DATA_SIZE), len, br->ver, br->blockId * BLOCK_DATA_SIZE, queueItem->len)`; `sendChunks` splits into `DATA_CHUNK`s of 240 (v2transport.cpp:253-326). `DATA_CHUNK` = `v2DataChunk` {dataVer 8, offset 4, totalSize 4, bytes} (oepl-radio-v2.h:153-158).
- Cancel: `prepareCancelPending` 137-153 -> `V2_CANCEL_PENDING` {mac}; "removes every entry for this MAC; no XFER_TIMEOUT" (oepl-radio-v2.h:150).

## 5. Not covered / unclear

- hwType numbers: whether the owner's tags report 0x57/0x58/0x69: "not stated" (tag type files are named in hex; `tag_types.h`/`oepl-definitions.h` do not name them). Only a real check-in shows it.
- Palette for 58: `"colors": 2` is not read; `colortable` has 3 entries, so index 2 (red) exists and is dropped for bpp 1 (see 4). Whether that is wanted: not stated.
- `dither`: set to 2 at `contentmanager.cpp:278`, then `imageParams.dither = cfgobj["dither"];` (376) for image modes. The value when the key is absent is not stated in the source; the web UI / hub decides.
- Image source size: `jpg2buffer` makes the sprite from the JPG's own `w x h` (`makeimage.cpp:48`); nothing there checks it against `hwdata.width/height`. `spr2buffer` sizes buffers from the sprite. Whether other sizes are rejected: not traced.
- `HAS_SUBGHZ` (SET_CONFIG `subghzChannel`/`subghzSpeed`, `espSetChannelPower.subghzchannel`): which build defines it is not stated here; for 802.15.4 tags only the `V2_CFG_UNCHANGED_U8` values matter.
- `RES>` at boot: the legacy parser queues `RX_CMD_RSET` (legacytransport.cpp:399-401); `rxCmdProcessor` only runs when `apInfo.isOnline` (serialap.cpp:230), so it is handled after the link is up: `refreshAllPending(); ... sendChannelPower(&curChannel);` (258-268). Whether our program should repeat this: not decided by the source; no `RES>` exists in v2 frames.
- `APTagReset` (129-148) toggles the S3's reset/power pins. Not needed for us: the radio falls back to ASCII after 5 s without a valid frame, "so a restarted S3 finds it without a reset" (`reference/OpenEPaperLink/docs/design/radio-protocol-v2.md:47`, `main.c:128` `V2_LINK_LOST_MS 5000`).
- `refreshAllPending` (952-960) / `contentRunner` re-draw (`nextupdate = 0`) after a radio reset or tag reboot (`processDataReq` 816-835: `FIRSTBOOT`/`WDT_RESET` -> `nextupdate = 0`, `expectedNextCheckin = now + 60`): scheduling belongs to the hub; the C6's pending table is empty after its reset (not traced beyond `main.c:476-498`).
- `contentRunner` scheduling (`nextupdate`, `isSleeping`, `now` from `time()`) not traced; only the idle block (109-132) is quoted.
- `wsClientCount()` (web) feeds two timing rules (`newproto.cpp:249`, `contentmanager.cpp:125`): without a web client both are false.
- Optional block preload: the S3 sends the whole image to the radio's cache after `SET_PENDING` when the radio reports `V2_CAP_BLOCK_CACHE` (C6 does: `main.c:313`), flag `V2_PENDING_DATA_FOLLOWS`, `processPreload`. Without it the radio asks per block (`DATA_NEEDED`). Whether to port it: the owner's decision; the reference does it.
- Internal `esp*` structs with a 1-byte sum (`addCRC`/`checkCRC`) are an in-process detail between `v2transport.cpp` and `newproto.cpp`; not on the wire in v2.
- miniz-oepl internals (`tdefl_initOEPL`, `m_max_dist`, adler32 trailer, the `1500` flag value) not read (`lib/miniz-oepl`, header only: `miniz-oepl.h:775, 803, 806`). The byte-for-byte comparison in the proposal covers it.
- `processDataReq` caveat: a tag not in the DB is added unless `config.lock` (default 0) forbids; `Tag %s reports illegal channel` rejects a check-in whose `currentChannel != apInfo.channel` (`newproto.cpp:733-736`), `apInfo.channel` comes from `STATUS` (`v2transport.cpp:504`).
- C6 behaviour beyond what is quoted (block bursts, cache, lock modes, allow-list) was not read; only `main.c` lines named above.
- Serial pins and the adapter: S3 pins are board defines (`FLASHER_AP_RXD/TXD`), not stated for us; the C6 side (`second_uart.h`) is in the proposal.
