# Audit: OpenEPaperLink radio link v2, the S3 side (`mc-oepl`, #316)

Reference: OpenEPaperLink (`github.com/OpenEPaperLink/OpenEPaperLink` `fb76dc8`, 2026-12-04, CC BY-NC-SA 4.0),
`reference/OpenEPaperLink`: `oepl-radio-v2.h` and `ESP32_AP-Flasher/src/v2transport.cpp`.
Ours: `crates/oepl` (`mc-oepl`, CC BY-NC-SA 4.0, a separate program, no AGPL crate): `src/radio_v2.rs`
(the header), `src/v2transport.rs` (the link).
Checker: `scripts/oepl-audit-check.py`. It compiles the reference's own `oepl-radio-v2.h` and `v2transport.cpp`,
unchanged, with host stand-ins for Arduino/FreeRTOS (`scripts/oepl/stub/`) and a fake radio and clock
(`scripts/oepl/harness.cpp`), and runs `crates/oepl/examples/v2_check.rs` on the same scripts. Compared per
case: every frame written to the radio with its time, every log line, every message handed to `addRXQueue`,
every return value. It also checks each `name` (file:lines) below names a line in that range.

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

Run 2026-12-07 (Apple clang 21, macOS): **41 of 41 cases identical**.

Where ours differs:
- One owner instead of FreeRTOS tasks: the reader task's pass (`onIdle`, `onByte` per byte) runs inside every
  `vTaskDelay`, as the harness does for theirs. So `txStart`/`txEnd` and `writeMutex` are not ported (nothing
  to guard); `__sync_synchronize` neither.
- `addRXQueue` gets an `Event` with the fields of the `esp*` struct; the 1-byte `addCRC` checksum (in-process,
  not on the wire) is not kept, and the harness's stand-in `addCRC` does nothing.
- Logs go through `Io::log` (theirs: `Serial.printf` to the AP's own console); same text.

Not covered:
- `start` (HELLO), `sendDataAvail`, `cancelPending`, `setChannelPower`, `applyStatus`, `ping`, `requestInfo`,
  `v2StartLink`: not ported yet (need `apInfo`, `config`, `pendingData`; next step).
- The allow-list (`radioAllowListChanged`, `allowRequest`, `sendAllowList`, `syncAllowList`) and the preload
  (`cacheBlock`, `wantPreload`): not ported (`docs/notes/oepl-reference-notes.md` §1.1).
- The ASCII start at 115200 (`RDY?`, `NFO?`, `FRM1`, `legacytransport.cpp`), the baud switch, the serial port.
- Real timing: the fake clock moves 1 ms per `vTaskDelay(1)`; on the ESP32 a tick, and serial transfer time, are
  not modelled. Not tried against the C6 radio (no hardware).
- Concurrency of theirs (reader on another core while a request waits) is not reproduced by either side.
