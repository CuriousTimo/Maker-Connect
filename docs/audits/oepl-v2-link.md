# Audit: OpenEPaperLink radio link v2, the S3 side (`mc-oepl`, #316)

Reference: OpenEPaperLink (`github.com/OpenEPaperLink/OpenEPaperLink` `fb76dc8`, 2026-12-04, CC BY-NC-SA 4.0),
`reference/OpenEPaperLink`: `oepl-radio-v2.h`, `ESP32_AP-Flasher/src/v2transport.cpp`, `legacytransport.cpp`,
`serialap.cpp`; the radio's side read from `ARM_Tag_FW/OpenEPaperLink_esp32_C6_AP/main/main.c` and `v2link.c`.
Ours: `crates/oepl` (`mc-oepl`, CC BY-NC-SA 4.0, a separate program, no AGPL crate): `src/radio_v2.rs`
(the header), `src/v2transport.rs`, `src/legacytransport.rs`, `src/serialap.rs`, `src/radiotransport.rs`.
Checker: `scripts/oepl-audit-check.py`. It compiles the reference's own `oepl-radio-v2.h`, `v2transport.cpp`,
`legacytransport.cpp`, `serialap.cpp` and `addCRC` (`newproto.cpp:108-121`), unchanged, with the build flags of
`[env:ESP32_S3_16_8_4inch_AP]` (`platformio.ini:256-288`, without `HAS_SUBGHZ`), host stand-ins for
Arduino/FreeRTOS (`scripts/oepl/stub/`) and a fake radio and clock (`scripts/oepl/harness.cpp`,
`scripts/oepl/serialap_tu.cpp`), and runs `crates/oepl/examples/v2_check.rs` on the same scripts. Compared per
case: every write to the radio with its time and baud rate, every baud change and flush, every log line, every
AP state change, every message handed to `addRXQueue`, every return value, `apInfo` at the end.

The fake C6 (op `c6`, the same in both harnesses; what it sends is in the compared output as `r ...` lines):
ASCII as `processAscii` (`main.c:356-382`: `NFO?` -> `pr("ACK>"); espNotifyAPInfo();`, `RDY?` -> `pr("ACK>");`,
`FRM1` -> `pr("ACK>"); ... delay(V2_SWITCH_DELAY_MS); uart_switch_speed(V2_BAUD);`), the tokens of
`espNotifyAPInfo` (`main.c:327-343`; `SCH>%03d` with `CONFIG_OEPL_SUBGIG_SUPPORT=y`, `sdkconfig.defaults:9`),
v2 frames as `handleFrame` (`v2link.c:98-126`, a repeat answered with the last reply) and `v2HandleRequest`
(`main.c:514-583`: HELLO, HEARTBEAT/GET_STATS -> `fillStatus`, SET_CONFIG with `channelList`
`{11, 15, 20, 25, 26, 27}` (`main.c:40`), SET_PENDING, CANCEL_PENDING, ALLOW_*), and back to ASCII at 115200
after `V2_LINK_LOST_MS` 5000 without a frame (`main.c:128`, `:1028-1033`). Its answers come 1 ms after the S3's
write. Not from the source: its MAC, `cacheKb` (`blockcache.c:49`, heap dependent), `lastResetReason`. It also checks each `name` (file:lines) below names a line in that range.

| Item | Reference | Ours | Result |
|---|---|---|---|
| Constants, message types, NAK codes, capability bits, config and pending flags (68) | `oepl-radio-v2.h:22-35`, `:39-40`, `:50-98`, `:110-135`, `:167`, `:183`, `:203-204` | `radio_v2.rs` | identical (68/68 values) |
| Struct sizes and field offsets (16 structs: header, HELLO, SET_CONFIG, SET_PENDING, CANCEL_PENDING, DATA_CHUNK, DATA_DROP, HELLO_REPLY, STATUS, CHECKIN, DATA_NEEDED, BLOCK_SERVED, XFER_END, TAG_RETURN_DATA, LOG, NAK) | `v2Header` (`oepl-radio-v2.h:42-46`), `v2Status` (`oepl-radio-v2.h:185-201`), the rest `:102-262`; size checks `:272-286` | `wire_struct!` types, size asserts | identical (`sizeof`/`offsetof` of theirs vs ours) |
| CRC-16/CCITT-FALSE | `v2Crc16` (`oepl-radio-v2.h:290-298`) | `v2_crc16` | identical (6 inputs: empty, 0x00, "123456789", a header, 240 bytes with zeros, 300 x 0xFF) |
| COBS encode | `v2CobsEncode` (`oepl-radio-v2.h:300-321`) | `v2_cobs_encode` | identical (16: empty, zeros only, zeros at start/end, 253/254/255/508 non-zero bytes, a full raw frame) |
| COBS decode, malformed and too long | `v2CobsDecode` (`oepl-radio-v2.h:323-340`) | `v2_cobs_decode` | identical (16: valid, 0xFF code, exactly / one short of `dstMax`, a 0x00 inside, truncated) |
| Frame: type, seq, flags, payload, CRC16 LE, COBS, 0x00; payload > 256 refused | `v2BuildFrame` (`oepl-radio-v2.h:342-357`) | `v2_build_frame` | identical (8: empty payload, 256-byte payload, a 240-byte DATA_CHUNK, payloads with zeros, 257 refused) |
| Frame check (shorter than 5, CRC bytes wrong or swapped) | `v2CheckFrame` (`oepl-radio-v2.h:359-365`) | `v2_check_frame` | identical (9) |
| Response slots | `v2Outstanding` (`v2transport.cpp:22-30`), `sendRequest` (`v2transport.cpp:147-161`) | `V2Outstanding`, `send_request` | identical (in every request and block case) |
| Writing a frame | `writeFrame` (`v2transport.cpp:138-145`) | `write_frame` | identical |
| Waiting | `waitResponse` (`v2transport.cpp:163-167`) | `wait_response` | identical (times of every frame equal) |
| Stop-and-wait: same seq, RETRANSMIT after the first, `V2_RETRIES` + 1 tries of `V2_ACK_TIMEOUT_MS`; NAK; typed reply cut at 48 bytes; no answer; answer at 29/30/31 ms; reply with wrong seq or bad CRC ignored; seq wraps at 256 | `request` (`v2transport.cpp:169-193`) | `request` | identical (12 cases) |
| DATA_CHUNKs of `V2_CHUNK_MAX`, window `V2_CHUNK_WINDOW`, per chunk retry, NAK fails the block, no answer, ACKs out of order, slow ACKs | `sendChunks` (`v2transport.cpp:252-326`) | `send_chunks` | identical (9 cases: 1, 240, 705, 1500, 4096 bytes, empty) |
| Block checksum and log | `sendBlock` (`v2transport.cpp:328-339`) | `send_block` | identical |
| A frame whose end never came dropped after 20 ms | `onIdle` (`v2transport.cpp:541-547`) | `on_idle` | identical |
| Bytes to frames; bad CRC, truncated, too long dropped | `onByte` (`v2transport.cpp:549-569`) | `on_byte` | identical (3 cases) |
| Response to slot; event ACKed at once (LOG not), unknown type NAK 1, a repeated seq ACKed but handled once | `handleFrame` (`v2transport.cpp:571-601`) | `handle_frame` | identical (4 cases) |
| CHECKIN, DATA_NEEDED (`blockId = offset / 4096` as uint8_t), XFER_COMPLETE/TIMEOUT, TAG_RETURN_DATA (cut at 101), BLOCK_SERVED, LOG; short payloads ignored | `handleEvent` (`v2transport.cpp:603-670`) | `handle_event` | identical (7 cases) |
| Reader loop | `rxSerialTask` (`serialap.cpp:287-295`) | `poll`, run in every wait | identical (event during a request case) |
| HELLO: 3 tries of 200 ms, new seq each, `wantedCaps` 0x4D, HELLO_REPLY >= 21 bytes, major 2; `apInfo` from it; then GET_STATS | `start` (`v2transport.cpp:195-250`) | `v2_start` | identical (start cases; 2 and 3 HELLOs lost) |
| STATUS to `apInfo`; counters logged only when they change | `applyStatus` (`v2transport.cpp:500-521`) | `v2_apply_status` | identical (status_applied) |
| HEARTBEAT / GET_STATS answered with STATUS | `ping` (`v2transport.cpp:523-530`), `requestInfo` (`v2transport.cpp:532-539`) | `v2_ping`, `v2_request_info` | identical |
| SET_CONFIG {channel or 0xFF, 0xFF, power, lock bits only with the allow-list ready, `config.led`, 0xFF} | `setChannelPower` (`v2transport.cpp:396-413`) | `v2_set_channel_power` | identical (11/10; 12 refused with NAK 3; 0/127) |
| SET_PENDING (ttl 0 sent as 1), preload flag and PRELOAD event; CANCEL_PENDING | `sendDataAvail` (`v2transport.cpp:360-385`), `wantPreload` (`v2transport.cpp:345-358`), `cancelPending` (`v2transport.cpp:387-394`) | `v2_send_data_avail`, `v2_want_preload`, `v2_cancel_pending` | identical (data_avail_cancel: preload once, none for empty data) |
| Allow-list after HELLO: ALLOW_CLEAR, then ALLOW_ADD per 30 MACs | `syncAllowList` (`v2transport.cpp:446-498`), `sendAllowList` (`v2transport.cpp:426-444`), `allowRequest` (`v2transport.cpp:415-424`) | `v2_sync_allow_list`, `v2_send_allow_list`, `v2_allow_request` | identical with an empty tag database (heartbeat cases) |
| v2 first, back to legacy if HELLO fails | `v2StartLink` (`v2transport.cpp:672-678`) | `v2_start_link` | identical |
| ASCII commands: `RDY?` x3, `NFO?` x5, `FRM1` x3, `HSPD` x5, 200 ms each for `ACK>` | `waitCmdReply` (`legacytransport.cpp:63-89`), `ping` (`legacytransport.cpp:266-278`), `requestInfo` (`legacytransport.cpp:279-291`), `enableFastLink` (`legacytransport.cpp:292-304`), `enableFraming` (`legacytransport.cpp:307-319`) | `wait_cmd_reply`, `legacy_command` and the four | identical |
| `SCP>` + addCRC'ed 4 bytes (C6 >= 0x0019), 5 tries | `setChannelPower` (`legacytransport.cpp:241-265`) | `legacy_set_channel_power` | identical (start_cap_without_framing) |
| ASCII parser: echo, `ACK>`, `TYP>`/`VER>`/`MAC>`/`ZCH>`/`ZPW>`/`PEN>`/`NOP>`/`CAP>` (strtoul 16), `RES>`, `RDY>`; `SCH>` not parsed (no `HAS_SUBGHZ`) | `onByte` (`legacytransport.cpp:332-585`), `onIdle` (`legacytransport.cpp:321-330`) | `legacy_on_byte`, `legacy_on_idle` | identical (with and without `SCH>`; `RES>RDY>` and CC1101 log text on the line) |
| Start: reader, 500 ms, OFFLINE; per round 115200, `RDY?` (round 0 only), else 1000 ms then `RDY?` every 300 ms for 10 s; COMING_ONLINE, `NFO?`, 200 ms; CAP bit 0: FRM1, flush, 30 ms, 2 Mbaud, HELLO, SET_CONFIG; else SCP and HSPD; 200 ms, ONLINE; 3 rounds | `bringAPOnline` (`serialap.cpp:477-548`), `startFramedLink` (`serialap.cpp:466-474`), `startApReader` (`serialap.cpp:307-338`) | `bring_ap_online`, `start_framed_link`, `start_ap_reader` | identical (9 start cases), except `APTagReset`, below |
| `sendChannelPower`, `sendPing` ("ping ok, Nms" / " failed"), `sendGetInfo`, `sendHighspeed`, `setAPstate`, `ShowAPInfo` | `sendChannelPower` (`serialap.cpp:180-189`), `sendPing` (`serialap.cpp:190-201`), `setAPstate` (`serialap.cpp:102-126`), `ShowAPInfo` (`serialap.cpp:413-424`) | same names, snake case | identical |
| Supervision: HEARTBEAT every 1000 ms; 3 missed in a row -> WAIT_RESET, `bringAPOnline`, `refreshAllPending` | `APTask` (`serialap.cpp:573-808`), `maxMissedPings` (`v2transport.cpp:45-47`) | `ap_task` | identical (heartbeat ok; 2 missed recovers; 3 missed restarts, the radio back in ASCII after 5 s) |

Run 2026-12-07 (Apple clang 21, macOS): **56 of 56 cases identical**.

Where ours differs:
- One owner instead of FreeRTOS tasks: the reader task's pass (`onIdle`, `onByte` per byte) runs inside every
  `vTaskDelay`, as the harness does for theirs. So `txStart`/`txEnd` and `writeMutex` are not ported (nothing
  to guard); `__sync_synchronize` neither.
- `addRXQueue` gets an `Event` with the fields of the `esp*` struct; the 1-byte `addCRC` checksum (in-process,
  not on the wire) is not kept, and the harness's stand-in `addCRC` does nothing.
- Logs go through `Io::log` (theirs: `Serial.printf` to the AP's own console); same text.
- `APTagReset` (`serialap.cpp:129-148`, called at `:499` when `RDY?` gets no `ACK>`) is not ported: ours has
  no reset or power line, and at that point does nothing. The same waits follow (`:500-506`: 1000 ms, then
  `RDY?` every 300 ms for 10 s). The radio "goes back to ASCII at 115200 baud when it has received no valid
  frame for 5 s, so a restarted S3 finds it without a reset" (`docs/design/radio-protocol-v2.md:47`;
  `main.c:128` `#define V2_LINK_LOST_MS 5000`). For the comparison the harness skips the four waits inside
  theirs (50 + 300 + 100 + 100 ms) and its log line "Resetting tag"; everything else of theirs runs. So after
  a missed `RDY?` ours sends the next one 550 ms earlier than theirs does on an S3 board with a reset line.
- `bringAPOnline`'s `AP_STATE_NORADIO`/`AP_STATE_FLASHING`/`BLE_ONLY` checks, `APTask`'s `checkRadio`, flashing,
  segmented tags, modem reset (`rxSerialTask2`) and LEDs: not ported (never set here).

Not covered:
- The allow-list with tags in it, a radio without room (`NAK NO_SLOT`, `wsErr`), its retry after a second:
  ported, run only with an empty tag database (the tag database is not ported yet).
- ASCII `sendBlock`/`sendDataAvail`/`cancelPending` (`legacytransport.cpp:124-240`): not ported (a v1 radio's
  data path). The legacy packets `RQB>`/`ADR>`/`XFC>`/`XTO>`/`TRD>`: parser ported, not run (a v2 radio sends
  none).
- `HSPD` answered (`serialap.cpp:532-539`): not run; the C6 firmware at fb76dc8 has no `HSPD`, so the case sees
  5 tries without an answer.
- The legacy supervision (ping after 30 s of silence, 6 missed; `radiotransport.h:53-55`): ported, not run.
- `rxCmdProcessor` (`serialap.cpp:225-286`): the caller's, through `Io::add_rx_queue`.
- Real timing: the fake clock moves 1 ms per `vTaskDelay(1)`; transfer time on the wire, a FreeRTOS tick, how
  long `flush` takes: not modelled. Not tried against the C6 radio (no hardware).
- Concurrency of theirs (reader on another core while a request waits) is not reproduced by either side.
- The serial port itself (open, baud switch on the CP2102N): behind `Io`, not written yet.
