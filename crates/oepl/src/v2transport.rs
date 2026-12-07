//! `ESP32_AP-Flasher/src/v2transport.cpp` (OpenEPaperLink `fb76dc8`): the link layer of the
//! framed protocol v2. "COBS frames with CRC16, sequence numbers, and an answer to every request"
//! (`v2transport.cpp:1-2`).
//!
//! Ported now: the slots, `writeFrame`, `sendRequest`, `waitResponse`, `request`, `sendChunks`,
//! `sendBlock`, `onIdle`, `onByte`, `handleFrame`, `handleEvent`. Not yet: `start`, `sendDataAvail`,
//! `cancelPending`, `setChannelPower`, `applyStatus`, `ping`, `requestInfo` (they need `apInfo`,
//! `config` and `pendingData`; next step). Not ported: the allow-list (`:102-128`, `:415-498`) and
//! the preload (`:341-358`), as `docs/notes/oepl-reference-notes.md` §1.1.
//!
//! Ours: one owner instead of FreeRTOS tasks. The reference's reader task (`rxSerialTask`,
//! `serialap.cpp:287-295`: `onIdle()`, then `onByte()` for every byte available, then
//! `vTaskDelay(1)`) runs here inside every wait (`task_delay`) and in `poll`. So `txStart`/`txEnd`
//! and `writeMutex` have nothing to guard and are left out.

use crate::radio_v2::*;

macro_rules! log {
    ($t:expr, $($a:tt)*) => { $t.io.log(format!($($a)*).as_bytes()) };
}

/// The serial port and the clock: `AP_SERIAL_PORT` (`radiotransport.h:13`), `millis()`,
/// `vTaskDelay()`.
pub trait Io {
    fn write(&mut self, wire: &[u8]);
    fn available(&mut self) -> bool;
    fn read(&mut self) -> u8;
    fn millis(&mut self) -> u32;
    fn delay(&mut self, ms: u32);
    /// `Serial.print`/`Serial.printf`/`Serial.write` (the AP's log port, not the radio).
    fn log(&mut self, text: &[u8]);
    /// `addRXQueue` (`serialap.cpp:212-222`): a message from the radio for `rxCmdProcessor`.
    fn add_rx_queue(&mut self, event: Event);
}

// `RESP_WAIT`, `RESP_DONE` (`:19-20`)
const RESP_WAIT: u8 = 0;
const RESP_DONE: u8 = 1;

/// `struct v2Outstanding` (`:22-30`): "A request on the line, waiting for its response".
#[derive(Clone, Copy)]
struct V2Outstanding {
    used: bool,
    seq: u8,
    state: u8,
    r#type: u8,
    len: u8,
    data: [u8; 48],
}

impl Default for V2Outstanding {
    fn default() -> Self {
        Self {
            used: false,
            seq: 0,
            state: RESP_WAIT,
            r#type: 0,
            len: 0,
            data: [0; 48],
        }
    }
}

/// What `handleEvent` hands to `addRXQueue` (`:603-670`): the `RX_CMD_*` (`radiotransport.h:16-24`)
/// with the fields of its `esp*` struct (`oepl-esp-ap-proto.h`). The 1-byte `checksum` (`addCRC`) of
/// those structs is in-process only and not kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// `RX_CMD_ADR`, `struct espAvailDataReq`: `src`, `adr` (`struct AvailDataReq`, 21 bytes)
    Adr { src: [u8; 8], adr: [u8; 21] },
    /// `RX_CMD_RQB`, `struct espBlockRequest`: `ver`, `blockId`, `src`
    Rqb {
        ver: u64,
        block_id: u8,
        src: [u8; 8],
    },
    /// `RX_CMD_XFC`, `struct espXferComplete`
    Xfc { src: [u8; 8] },
    /// `RX_CMD_XTO`, `struct espXferComplete`
    Xto { src: [u8; 8] },
    /// `RX_CMD_TRD`, `struct espTagReturnData`: `src`, `len`, the first `len` bytes of `returnData`
    Trd {
        src: [u8; 8],
        len: u8,
        data: Vec<u8>,
    },
    /// `RX_CMD_BLS`, `struct v2BlockServed`
    Bls(V2BlockServed),
}

/// `sizeof(struct tagReturnData)` (`oepl-proto.h:141-147`: 1 + 1 + 8 + 1 + `TAG_RETURN_DATA_SIZE` 90)
const TAG_RETURN_DATA_SIZE_OF: usize = 101;

/// `class V2Transport` (`:32-97`), the link part.
pub struct V2Transport<I: Io> {
    pub io: I,
    // reception (reader task), `:53-59`
    rx_cobs: [u8; V2_MAX_FRAME_COBS],
    rx_len: usize,
    rx_discard: bool,
    last_byte_ms: u32,
    raw: [u8; V2_MAX_FRAME_RAW],
    /// "the last event from the radio handled; a repeat is only acknowledged" (`:59`)
    last_event_seq: i32,
    // requests, `:61-65`
    pub tx_seq: u8,
    out: [V2Outstanding; V2_CHUNK_WINDOW],
    data_needed_ms: u32,
    /// `lastAPActivity` (`serialap.cpp:40`): "last time the radio said something"
    pub last_ap_activity: u32,
}

impl<I: Io> V2Transport<I> {
    pub fn new(io: I) -> Self {
        Self {
            io,
            rx_cobs: [0; V2_MAX_FRAME_COBS],
            rx_len: 0,
            rx_discard: false,
            last_byte_ms: 0,
            raw: [0; V2_MAX_FRAME_RAW],
            last_event_seq: -1,
            tx_seq: 0,
            out: [V2Outstanding::default(); V2_CHUNK_WINDOW],
            data_needed_ms: 0,
            last_ap_activity: 0,
        }
    }

    /// `vTaskDelay(ms)` with the reader task's pass after it (`serialap.cpp:290-294`).
    fn task_delay(&mut self, ms: u32) {
        self.io.delay(ms);
        self.poll();
    }

    /// One pass of `rxSerialTask` (`serialap.cpp:290-293`): `onIdle()`, then `onByte()` for every
    /// byte available.
    pub fn poll(&mut self) {
        self.on_idle();
        while self.io.available() {
            let c = self.io.read();
            self.on_byte(c);
        }
    }

    /// `writeFrame` (`:138-145`)
    fn write_frame(&mut self, r#type: u8, seq: u8, flags: u8, payload: &[u8]) {
        let wire = v2_build_frame(r#type, seq, flags, payload);
        if wire.is_empty() {
            return;
        }
        self.io.write(&wire);
    }

    /// `sendRequest` (`:147-161`): the slot index, `None` for `nullptr`.
    fn send_request(
        &mut self,
        r#type: u8,
        payload: &[u8],
        seq: u8,
        retransmit: bool,
    ) -> Option<usize> {
        let mut o = None;
        for (i, slot) in self.out.iter().enumerate() {
            if slot.used && slot.seq == seq {
                o = Some(i);
            }
        }
        for (i, slot) in self.out.iter().enumerate() {
            if o.is_none() && !slot.used {
                o = Some(i);
            }
        }
        let o = o?;
        self.out[o].seq = seq;
        self.out[o].state = RESP_WAIT;
        // "before the frame goes out, so the reader can't miss a quick answer" (`:158`)
        self.out[o].used = true;
        self.write_frame(
            r#type,
            seq,
            if retransmit { V2_FLAG_RETRANSMIT } else { 0 },
            payload,
        );
        Some(o)
    }

    /// `waitResponse` (`:163-167`)
    fn wait_response(&mut self, o: usize, timeout_ms: u32) -> bool {
        let start = self.io.millis();
        while self.out[o].state == RESP_WAIT && self.io.millis().wrapping_sub(start) < timeout_ms {
            self.task_delay(1);
        }
        self.out[o].state == RESP_DONE
    }

    /// `request` (`:169-193`): "Stop-and-wait with retransmissions; true on ACK or a typed reply,
    /// false on NAK or no answer". Returns (that, `*respType`, `resp[0..*respLen]`); with no answer
    /// the last two stay as the caller set them, here 0 and empty.
    pub fn request(&mut self, r#type: u8, payload: &[u8]) -> (bool, u8, Vec<u8>) {
        let seq = self.tx_seq;
        self.tx_seq = self.tx_seq.wrapping_add(1);
        for attempt in 0..=V2_RETRIES {
            let Some(o) = self.send_request(r#type, payload, seq, attempt > 0) else {
                return (false, 0, Vec::new());
            };
            if self.wait_response(o, V2_ACK_TIMEOUT_MS) {
                self.out[o].used = false;
                self.last_ap_activity = self.io.millis();
                let s = self.out[o];
                let resp = s.data[..s.len as usize].to_vec();
                if s.r#type == V2_NAK {
                    log!(
                        self,
                        "v2: request {:02X} refused, code {}\r\n",
                        r#type,
                        if s.len != 0 { s.data[0] } else { 0 }
                    );
                    return (false, s.r#type, resp);
                }
                return (true, s.r#type, resp);
            }
        }
        for slot in &mut self.out {
            slot.used = false;
        }
        log!(self, "v2: no answer to request {:02X}\r\n", r#type);
        (false, 0, Vec::new())
    }

    /// `sendChunks` (`:252-326`): "A block as DATA_CHUNKs, up to V2_CHUNK_WINDOW unanswered at a time"
    pub fn send_chunks(&mut self, data: &[u8], ver: u64, offset: u32, total_size: u32) -> bool {
        let len = data.len() as u16;
        let chunks: u16 = (len as u32).div_ceil(V2_CHUNK_MAX as u32) as u16;

        #[derive(Clone, Copy, Default)]
        struct InFlight {
            chunk: u16,
            seq: u8,
            tries: u8,
            sent_ms: u32,
            o: Option<usize>,
        }
        let mut flight = [InFlight::default(); V2_CHUNK_WINDOW];
        let mut in_flight_count: usize = 0;
        let (mut next, mut done): (u16, u16) = (0, 0);
        let mut failed = false;

        // the lambda `send` (`:272-278`)
        let send = |t: &mut Self, f: &mut InFlight, retransmit: bool| {
            let n = if f.chunk == chunks - 1 {
                len - f.chunk * V2_CHUNK_MAX as u16
            } else {
                V2_CHUNK_MAX as u16
            };
            let start = f.chunk as usize * V2_CHUNK_MAX;
            let dc = V2DataChunk {
                dataVer: ver,
                offset: offset.wrapping_add(f.chunk as u32 * V2_CHUNK_MAX as u32),
                totalSize: total_size,
            };
            let mut payload = dc.to_bytes();
            payload.extend_from_slice(&data[start..start + n as usize]);
            f.o = t.send_request(V2_DATA_CHUNK, &payload, f.seq, retransmit);
            f.sent_ms = t.io.millis();
        };

        for slot in &mut self.out {
            slot.used = false;
        }
        while done < chunks && !failed {
            while in_flight_count < V2_CHUNK_WINDOW && next < chunks {
                let f = &mut flight[in_flight_count];
                in_flight_count += 1;
                f.chunk = next;
                next += 1;
                f.seq = self.tx_seq;
                self.tx_seq = self.tx_seq.wrapping_add(1);
                f.tries = 0;
                send(self, f, false);
                if f.o.is_none() {
                    in_flight_count -= 1;
                    failed = true;
                }
            }
            self.task_delay(1);
            let mut i = 0;
            while i < in_flight_count && !failed {
                let f = flight[i];
                let o = self.out[f.o.unwrap()];
                if o.state == RESP_DONE {
                    if o.r#type == V2_NAK {
                        log!(
                            self,
                            "v2: chunk at {} refused, code {}\r\n",
                            offset.wrapping_add(f.chunk as u32 * V2_CHUNK_MAX as u32),
                            if o.len != 0 { o.data[0] } else { 0 }
                        );
                        failed = true;
                        break;
                    }
                    self.out[f.o.unwrap()].used = false;
                    done += 1;
                    in_flight_count -= 1;
                    flight[i] = flight[in_flight_count];
                    continue;
                }
                if self.io.millis().wrapping_sub(f.sent_ms) >= V2_ACK_TIMEOUT_MS {
                    flight[i].tries += 1;
                    if flight[i].tries > V2_RETRIES {
                        failed = true;
                        break;
                    }
                    let mut f = flight[i];
                    send(self, &mut f, true);
                    flight[i] = f;
                }
                i += 1;
            }
        }
        for slot in &mut self.out {
            slot.used = false;
        }
        if failed {
            log!(self, "v2: block at {offset} not sent\r\n");
            return false;
        }
        self.last_ap_activity = self.io.millis();
        true
    }

    /// `sendBlock` (`:328-339`): "Returns the block checksum (as the old protocol did), 0 on failure."
    pub fn send_block(&mut self, data: &[u8], ver: u64, offset: u32, total_size: u32) -> u16 {
        let t = self.io.millis();
        if !self.send_chunks(data, ver, offset, total_size) {
            return 0;
        }
        let chunks = data.len().div_ceil(V2_CHUNK_MAX);
        let checksum = data.iter().fold(0u16, |s, &b| s.wrapping_add(b as u16));
        let now = self.io.millis();
        log!(
            self,
            "v2: block at {offset}, {chunks} chunks in {} ms, {} ms after the request\r\n",
            now.wrapping_sub(t),
            now.wrapping_sub(self.data_needed_ms)
        );
        checksum
    }

    /// `onIdle` (`:541-547`): "a frame whose end never came: drop it rather than glue it to the next one"
    pub fn on_idle(&mut self) {
        if self.rx_len != 0
            && !self.io.available()
            && self.io.millis().wrapping_sub(self.last_byte_ms) > 20
        {
            self.rx_len = 0;
            self.rx_discard = false;
        }
    }

    /// `onByte` (`:549-569`)
    pub fn on_byte(&mut self, c: u8) {
        self.last_byte_ms = self.io.millis();
        if c != 0x00 {
            if self.rx_len < self.rx_cobs.len() {
                self.rx_cobs[self.rx_len] = c;
                self.rx_len += 1;
            } else {
                self.rx_discard = true;
            }
            return;
        }
        if !self.rx_discard && self.rx_len != 0 {
            let mut raw = self.raw;
            match v2_cobs_decode(&self.rx_cobs[..self.rx_len], &mut raw) {
                Some(n) if n >= 5 && v2_check_frame(&raw[..n]) => self.handle_frame(&raw[..n]),
                _ => log!(self, "v2: frame with bad CRC dropped\r\n"),
            }
            self.raw = raw;
        }
        self.rx_len = 0;
        self.rx_discard = false;
    }

    /// `handleFrame` (`:571-601`)
    fn handle_frame(&mut self, frame: &[u8]) {
        let h = V2Header::from_bytes(frame).unwrap();
        let payload = &frame[V2Header::SIZE..frame.len() - 2];
        let len = payload.len();
        self.last_ap_activity = self.io.millis();

        if h.flags & V2_FLAG_RESPONSE != 0 {
            for slot in &mut self.out {
                if slot.used && slot.seq == h.seq && slot.state == RESP_WAIT {
                    slot.r#type = h.r#type;
                    slot.len = len.min(slot.data.len()) as u8;
                    slot.data[..slot.len as usize].copy_from_slice(&payload[..slot.len as usize]);
                    slot.state = RESP_DONE;
                }
            }
            return;
        }

        // "an event: acknowledge at once (the radio sends the next one only then), handle it once"
        let known = (V2_CHECKIN..=V2_LOG).contains(&h.r#type);
        if !known {
            self.write_frame(V2_NAK, h.seq, V2_FLAG_RESPONSE, &[V2_NAK_UNKNOWN_TYPE]);
            return;
        }
        if h.r#type != V2_LOG {
            self.write_frame(V2_ACK, h.seq, V2_FLAG_RESPONSE, &[]);
        }
        if h.seq as i32 == self.last_event_seq {
            return; // "a repeat: our ACK got lost"
        }
        self.last_event_seq = h.seq as i32;
        self.handle_event(h.r#type, payload);
    }

    /// `handleEvent` (`:603-670`)
    fn handle_event(&mut self, r#type: u8, payload: &[u8]) {
        let len = payload.len();
        match r#type {
            V2_CHECKIN => {
                let Some(ci) = V2Checkin::from_bytes(payload) else {
                    return;
                };
                self.io.add_rx_queue(Event::Adr {
                    src: ci.mac,
                    adr: ci.adr,
                });
            }
            V2_DATA_NEEDED => {
                let Some(dn) = V2DataNeeded::from_bytes(payload) else {
                    return;
                };
                self.data_needed_ms = self.io.millis();
                // `br->blockId` is a uint8_t (`oepl-esp-ap-proto.h:8`)
                self.io.add_rx_queue(Event::Rqb {
                    ver: dn.dataVer,
                    block_id: (dn.offset / V2_BLOCK_SIZE) as u8,
                    src: dn.mac,
                });
            }
            V2_XFER_COMPLETE | V2_XFER_TIMEOUT => {
                let Some(xe) = V2XferEnd::from_bytes(payload) else {
                    return;
                };
                self.io.add_rx_queue(if r#type == V2_XFER_COMPLETE {
                    Event::Xfc { src: xe.mac }
                } else {
                    Event::Xto { src: xe.mac }
                });
            }
            V2_TAG_RETURN_DATA => {
                if len <= V2TagReturnData::SIZE {
                    return;
                }
                let td = V2TagReturnData::from_bytes(payload).unwrap();
                let n = (len - V2TagReturnData::SIZE).min(TAG_RETURN_DATA_SIZE_OF);
                let data = payload[V2TagReturnData::SIZE..V2TagReturnData::SIZE + n].to_vec();
                self.io.add_rx_queue(Event::Trd {
                    src: td.mac,
                    len: n as u8,
                    data,
                });
            }
            V2_BLOCK_SERVED => {
                let Some(bs) = V2BlockServed::from_bytes(payload) else {
                    return;
                };
                self.io.add_rx_queue(Event::Bls(bs));
            }
            V2_LOG if len > 1 => {
                self.io.log(b"radio: ");
                self.io.log(&payload[1..]);
                self.io.log(b"\r\n");
            }
            _ => {}
        }
    }
}
