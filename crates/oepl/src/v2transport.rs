//! `ESP32_AP-Flasher/src/v2transport.cpp` (OpenEPaperLink `fb76dc8`): the framed protocol v2.
//! "COBS frames with CRC16, sequence numbers, and an answer to every request" (`v2transport.cpp:1-2`).
//!
//! Every function of the file is ported, as methods of [`Ap`] (the reference's `static V2Transport
//! v2Transport` and the file's statics are [`V2`], a field of it).
//!
//! Ours: one owner instead of FreeRTOS tasks. The reference's reader task (`rxSerialTask`,
//! `serialap.cpp:287-295`) runs inside every wait (`task_delay`). So `txStart`/`txEnd` and
//! `writeMutex` have nothing to guard and are left out.

use crate::radio_v2::*;
use crate::radiotransport::{DATATYPE_NOUPDATE, Event, Io, PendingData, SetChannelPower};
use crate::serialap::{Ap, RadioTransport};

// `RESP_WAIT`, `RESP_DONE` (`:19-20`)
const RESP_WAIT: u8 = 0;
const RESP_DONE: u8 = 1;

/// `struct v2Outstanding` (`:22-30`): "A request on the line, waiting for its response".
#[derive(Clone, Copy)]
pub(crate) struct V2Outstanding {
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

/// `sizeof(struct tagReturnData)` (`oepl-proto.h:141-147`: 1 + 1 + 8 + 1 + `TAG_RETURN_DATA_SIZE` 90)
const TAG_RETURN_DATA_SIZE_OF: usize = 101;
/// `PRELOAD_AGAIN_MS` (`:76`)
const PRELOAD_AGAIN_MS: u32 = 10 * 60 * 1000;
/// `MAX_ALLOW_CHANGES` (`:113`)
const MAX_ALLOW_CHANGES: usize = 256;

/// The members of `class V2Transport` (`:52-96`) and the file's statics (`:105-112`, `:447`).
pub struct V2 {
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
    // the radio's block cache, `:69-77`
    cache_kb: u16,
    cache_free_kb: i32,
    preloaded: [(u64, u32); 16],
    preloaded_next: u8,
    // `:80`
    last_crc_errors: u16,
    last_overflows: u16,
    last_retransmits: u16,
    // `:84-85`
    allow_list_ready: bool,
    allow_list_full: bool,
    // `allowChanges`, `allowListInUse`, `allowResend` (`:110-112`); `retryMs` of `syncAllowList` (`:447`)
    allow_changes: Vec<([u8; 8], bool)>,
    allow_list_in_use: bool,
    allow_resend: bool,
    sync_retry_ms: u32,
}

impl Default for V2 {
    fn default() -> Self {
        Self {
            rx_cobs: [0; V2_MAX_FRAME_COBS],
            rx_len: 0,
            rx_discard: false,
            last_byte_ms: 0,
            raw: [0; V2_MAX_FRAME_RAW],
            last_event_seq: -1,
            tx_seq: 0,
            out: [V2Outstanding::default(); V2_CHUNK_WINDOW],
            data_needed_ms: 0,
            cache_kb: 0,
            cache_free_kb: 0,
            preloaded: [(0, 0); 16],
            preloaded_next: 0,
            last_crc_errors: 0,
            last_overflows: 0,
            last_retransmits: 0,
            allow_list_ready: false,
            allow_list_full: false,
            allow_changes: Vec::new(),
            allow_list_in_use: false,
            allow_resend: false,
            sync_retry_ms: 0,
        }
    }
}

impl<I: Io> Ap<I> {
    /// `radioAllowListChanged` (`:115-128`): a MAC came into or left the tag database.
    pub fn radio_allow_list_changed(&mut self, mac: [u8; 8], added: bool) {
        let v = &mut self.v2;
        if !v.allow_list_in_use || v.allow_resend {
            return;
        }
        if v.allow_changes.len() >= MAX_ALLOW_CHANGES {
            v.allow_changes.clear();
            v.allow_resend = true;
            return;
        }
        v.allow_changes.push((mac, added));
    }

    /// `writeFrame` (`:138-145`)
    fn v2_write_frame(&mut self, r#type: u8, seq: u8, flags: u8, payload: &[u8]) {
        let wire = v2_build_frame(r#type, seq, flags, payload);
        if wire.is_empty() {
            return;
        }
        self.io.write(&wire);
    }

    /// `sendRequest` (`:147-161`): the slot index, `None` for `nullptr`.
    fn v2_send_request(
        &mut self,
        r#type: u8,
        payload: &[u8],
        seq: u8,
        retransmit: bool,
    ) -> Option<usize> {
        let out = &self.v2.out;
        let o = out
            .iter()
            .rposition(|s| s.used && s.seq == seq)
            .or_else(|| out.iter().position(|s| !s.used))?;
        let s = &mut self.v2.out[o];
        s.seq = seq;
        s.state = RESP_WAIT;
        // "before the frame goes out, so the reader can't miss a quick answer" (`:158`)
        s.used = true;
        self.v2_write_frame(
            r#type,
            seq,
            if retransmit { V2_FLAG_RETRANSMIT } else { 0 },
            payload,
        );
        Some(o)
    }

    /// `waitResponse` (`:163-167`)
    fn v2_wait_response(&mut self, o: usize, timeout_ms: u32) -> bool {
        let start = self.io.millis();
        while self.v2.out[o].state == RESP_WAIT && self.io.millis().wrapping_sub(start) < timeout_ms
        {
            self.task_delay(1);
        }
        self.v2.out[o].state == RESP_DONE
    }

    fn v2_free_slots(&mut self) {
        for s in &mut self.v2.out {
            s.used = false;
        }
    }

    /// `request` (`:169-193`): "Stop-and-wait with retransmissions; true on ACK or a typed reply,
    /// false on NAK or no answer". Returns (that, `*respType`, `resp[0..*respLen]`); with no answer
    /// the last two stay as the callers set them, 0 and empty.
    pub fn v2_request(&mut self, r#type: u8, payload: &[u8]) -> (bool, u8, Vec<u8>) {
        let seq = self.v2.tx_seq;
        self.v2.tx_seq = seq.wrapping_add(1);
        for attempt in 0..=V2_RETRIES {
            let Some(o) = self.v2_send_request(r#type, payload, seq, attempt > 0) else {
                return (false, 0, Vec::new());
            };
            if self.v2_wait_response(o, V2_ACK_TIMEOUT_MS) {
                self.v2.out[o].used = false;
                self.last_ap_activity = self.io.millis();
                let s = self.v2.out[o];
                let resp = s.data[..s.len as usize].to_vec();
                if s.r#type == V2_NAK {
                    let code = if s.len != 0 { s.data[0] } else { 0 };
                    log!(self, "v2: request {:02X} refused, code {code}\r\n", r#type);
                    return (false, s.r#type, resp);
                }
                return (true, s.r#type, resp);
            }
        }
        self.v2_free_slots();
        log!(self, "v2: no answer to request {:02X}\r\n", r#type);
        (false, 0, Vec::new())
    }

    /// `start` (`:195-250`): "HELLO at the new baud rate; true when the radio answered with a
    /// matching protocol version"
    pub fn v2_start(&mut self) -> bool {
        let v = &mut self.v2;
        v.rx_len = 0;
        v.rx_discard = false;
        v.last_event_seq = -1;
        v.tx_seq = 0;
        v.out.iter_mut().for_each(|s| s.used = false);
        v.preloaded = [(0, 0); 16];
        v.allow_list_in_use = false;
        v.allow_list_ready = false;
        v.allow_list_full = false;

        let hello = V2Hello {
            protoMajor: V2_PROTO_MAJOR,
            protoMinor: V2_PROTO_MINOR,
            wantedCaps: V2_CAP_FRAMING | V2_CAP_SUBGHZ | V2_CAP_TAG_RETURN_DATA | V2_CAP_ALLOW_LIST,
        }
        .to_bytes();
        let mut resp = Vec::new();
        let mut ok = false;
        // "three tries of 200 ms: the radio may still be switching its baud rate" (`:213`)
        let mut attempt = 0;
        while attempt < 3 && !ok {
            let seq = self.v2.tx_seq;
            self.v2.tx_seq = seq.wrapping_add(1);
            let o = self.v2_send_request(V2_HELLO, &hello, seq, false);
            if let Some(o) = o.filter(|&o| self.v2_wait_response(o, 200)) {
                let s = &mut self.v2.out[o];
                s.used = false;
                resp = s.data[..s.len as usize].to_vec();
                ok = s.r#type == V2_HELLO_REPLY && resp.len() >= V2HelloReply::SIZE;
            }
            self.v2_free_slots();
            attempt += 1;
        }
        if !ok {
            return false;
        }

        let hr = V2HelloReply::from_bytes(&resp).unwrap();
        if hr.protoMajor != V2_PROTO_MAJOR {
            log!(
                self,
                "v2: radio speaks protocol {}.{}\r\n",
                hr.protoMajor,
                hr.protoMinor
            );
            return false;
        }
        self.ap_info.r#type = hr.hwType;
        self.ap_info.version = hr.fwVersion;
        self.ap_info.mac = hr.mac;
        self.ap_info.caps = hr.caps;
        let v = &mut self.v2;
        v.cache_kb = if hr.caps & V2_CAP_BLOCK_CACHE != 0 {
            hr.cacheKb
        } else {
            0
        };
        v.cache_free_kb = v.cache_kb as i32;
        if hr.caps & V2_CAP_ALLOW_LIST != 0 {
            v.allow_changes.clear();
            v.allow_resend = true;
            v.allow_list_in_use = true;
        }
        self.last_ap_activity = self.io.millis();
        log!(
            self,
            "v2: protocol {}.{}, radio {:02X} version {:04X}, caps {:04X}, {} pending slots, {} KB block cache\r\n",
            hr.protoMajor,
            hr.protoMinor,
            hr.hwType,
            hr.fwVersion,
            hr.caps,
            hr.pendingSlots,
            self.v2.cache_kb
        );
        self.v2_request_info()
    }

    /// `sendChunks` (`:252-326`): "A block as DATA_CHUNKs, up to V2_CHUNK_WINDOW unanswered at a time"
    fn v2_send_chunks(&mut self, data: &[u8], ver: u64, offset: u32, total_size: u32) -> bool {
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
            f.o = t.v2_send_request(V2_DATA_CHUNK, &payload, f.seq, retransmit);
            f.sent_ms = t.io.millis();
        };

        self.v2_free_slots();
        while done < chunks && !failed {
            while in_flight_count < V2_CHUNK_WINDOW && next < chunks {
                let f = &mut flight[in_flight_count];
                in_flight_count += 1;
                f.chunk = next;
                next += 1;
                f.seq = self.v2.tx_seq;
                self.v2.tx_seq = self.v2.tx_seq.wrapping_add(1);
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
                let o = self.v2.out[f.o.unwrap()];
                if o.state == RESP_DONE {
                    if o.r#type == V2_NAK {
                        let at = offset.wrapping_add(f.chunk as u32 * V2_CHUNK_MAX as u32);
                        let code = if o.len != 0 { o.data[0] } else { 0 };
                        log!(self, "v2: chunk at {at} refused, code {code}\r\n");
                        failed = true;
                        break;
                    }
                    self.v2.out[f.o.unwrap()].used = false;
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
        self.v2_free_slots();
        if failed {
            log!(self, "v2: block at {offset} not sent\r\n");
            return false;
        }
        self.last_ap_activity = self.io.millis();
        true
    }

    /// `sendBlock` (`:328-339`): "Returns the block checksum (as the old protocol did), 0 on failure."
    pub fn v2_send_block(&mut self, data: &[u8], ver: u64, offset: u32, total_size: u32) -> u16 {
        let t = self.io.millis();
        if !self.v2_send_chunks(data, ver, offset, total_size) {
            return 0;
        }
        let chunks = data.len().div_ceil(V2_CHUNK_MAX);
        let checksum = data.iter().fold(0u16, |s, &b| s.wrapping_add(b as u16));
        let now = self.io.millis();
        log!(
            self,
            "v2: block at {offset}, {chunks} chunks in {} ms, {} ms after the request\r\n",
            now.wrapping_sub(t),
            now.wrapping_sub(self.v2.data_needed_ms)
        );
        checksum
    }

    /// `cacheBlock` (`:341-343`)
    pub fn v2_cache_block(&mut self, data: &[u8], ver: u64, offset: u32, total_size: u32) -> bool {
        self.v2.cache_kb != 0 && self.v2_send_chunks(data, ver, offset, total_size)
    }

    /// `wantPreload` (`:345-358`): "Send this item to the radio's cache? Only data, only once, and
    /// only what fits in the free space"
    fn v2_want_preload(&mut self, pending: &PendingData) -> bool {
        let adi = &pending.availdatainfo;
        if self.v2.cache_kb == 0 || adi.dataType == DATATYPE_NOUPDATE || adi.dataSize == 0 {
            return false;
        }
        let now = self.io.millis();
        if self.v2.preloaded.iter().any(|&(ver, ms)| {
            ver == adi.dataVer && ms != 0 && now.wrapping_sub(ms) < PRELOAD_AGAIN_MS
        }) {
            return false;
        }
        let need_kb = (adi.dataSize.wrapping_add(V2_BLOCK_SIZE - 1) / V2_BLOCK_SIZE
            * (V2_BLOCK_SIZE / 1024)) as i32;
        if need_kb > self.v2.cache_free_kb {
            return false;
        }
        let v = &mut self.v2;
        v.cache_free_kb -= need_kb;
        v.preloaded[v.preloaded_next as usize] = (adi.dataVer, self.io.millis() | 1);
        v.preloaded_next = (v.preloaded_next + 1) % v.preloaded.len() as u8;
        true
    }

    /// `sendDataAvail` (`:360-385`)
    pub fn v2_send_data_avail(&mut self, pending: &PendingData) -> bool {
        let adi = &pending.availdatainfo;
        let preload = self.v2_want_preload(pending);
        let sp = V2SetPending {
            mac: pending.targetMac,
            dataVer: adi.dataVer,
            dataSize: adi.dataSize,
            dataType: adi.dataType,
            dataTypeArg: adi.dataTypeArgument,
            nextCheckin: adi.nextCheckIn,
            ttlMin: if pending.attemptsLeft != 0 {
                pending.attemptsLeft
            } else {
                1
            },
            flags: if preload { V2_PENDING_DATA_FOLLOWS } else { 0 },
        };
        // "NAK NO_SLOT: the radio's table is full; the next check-in of the tag tries again" (`:372`)
        let (ok, ..) = self.v2_request(V2_SET_PENDING, &sp.to_bytes());
        if ok && preload {
            // "by rxCmdProcessor, which also answers DATA_NEEDED: this may be called from any task"
            self.io.add_rx_queue(Event::Preload {
                src: sp.mac,
                ver: sp.dataVer,
            });
        }
        ok
    }

    /// `cancelPending` (`:387-394`)
    pub fn v2_cancel_pending(&mut self, pending: &PendingData) -> bool {
        self.v2_request(
            V2_CANCEL_PENDING,
            &V2CancelPending {
                mac: pending.targetMac,
            }
            .to_bytes(),
        )
        .0
    }

    /// `setChannelPower` (`:396-413`), built without `HAS_SUBGHZ` (`:402-405`)
    pub fn v2_set_channel_power(&mut self, scp: SetChannelPower) -> bool {
        let sc = V2SetConfig {
            channel: if scp.channel != 0 {
                scp.channel
            } else {
                V2_CFG_UNCHANGED_U8
            },
            subghzChannel: V2_CFG_UNCHANGED_U8,
            txPowerDbm: scp.power as i8,
            flags: if self.v2.allow_list_ready {
                (self.config.lock << V2_CFG_LOCK_SHIFT) & V2_CFG_LOCK_MASK
            } else {
                0
            },
            // "the radio's activity LEDs follow the AP's LED setting" (`:408`)
            ledBrightness: self.config.led,
            subghzSpeed: V2_CFG_UNCHANGED_U8,
        };
        self.v2_request(V2_SET_CONFIG, &sc.to_bytes()).0
    }

    /// `allowRequest` (`:415-424`): "ALLOW_ADD or ALLOW_REMOVE for up to V2_ALLOW_MAX_MACS MACs, or
    /// ALLOW_CLEAR (count 0); true when the radio confirmed it. Sets allowListFull when the radio
    /// had no room."
    fn v2_allow_request(&mut self, r#type: u8, macs: &[u8]) -> bool {
        let (ok, resp_type, resp) = self.v2_request(r#type, macs);
        if !ok && resp_type == V2_NAK && !resp.is_empty() && resp[0] == V2_NAK_NO_SLOT {
            self.v2.allow_list_full = true;
        }
        ok
    }

    /// `sendAllowList` (`:426-444`): "The whole tag database to the radio's allow-list"
    fn v2_send_allow_list(&mut self) -> bool {
        let macs: Vec<u8> = self.io.allow_list_macs().concat();
        if !self.v2_allow_request(V2_ALLOW_CLEAR, &[]) {
            return false;
        }
        let count = macs.len() / 8;
        for chunk in macs.chunks(V2_ALLOW_MAX_MACS * 8) {
            if !self.v2_allow_request(V2_ALLOW_ADD, chunk) {
                return false;
            }
        }
        log!(self, "v2: allow-list of {count} tags sent to the radio\r\n");
        true
    }

    /// `syncAllowList` (`:446-498`)
    pub fn v2_sync_allow_list(&mut self) {
        let now = self.io.millis();
        if !self.v2.allow_list_in_use
            || (self.v2.sync_retry_ms != 0 && now.wrapping_sub(self.v2.sync_retry_ms) < 1000)
        {
            return;
        }
        self.v2.sync_retry_ms = 0;
        let changes = std::mem::take(&mut self.v2.allow_changes);
        let resend = std::mem::replace(&mut self.v2.allow_resend, false);
        if !resend && changes.is_empty() {
            return;
        }

        let mut ok = true;
        if resend {
            if self.v2.allow_list_ready {
                // "no lock while the list is incomplete, or known tags would go unanswered"
                self.v2.allow_list_ready = false;
                self.send_channel_power(self.cur_channel);
            }
            ok = self.v2_send_allow_list();
        } else {
            // "consecutive changes of the same kind in one request"
            let mut c = 0;
            while c < changes.len() && ok {
                let added = changes[c].1;
                let mut macs = Vec::new();
                while c < changes.len()
                    && changes[c].1 == added
                    && macs.len() < V2_ALLOW_MAX_MACS * 8
                {
                    macs.extend_from_slice(&changes[c].0);
                    c += 1;
                }
                ok = self
                    .v2_allow_request(if added { V2_ALLOW_ADD } else { V2_ALLOW_REMOVE }, &macs);
            }
        }

        if self.v2.allow_list_full {
            self.v2.allow_list_in_use = false;
            self.v2.allow_list_ready = false;
            self.io.ws_err(
                "The radio has no room for all tags: the tag inventory lock works on the AP only",
            );
            self.send_channel_power(self.cur_channel);
            return;
        }
        if !ok {
            // "the whole list again, after a second; a lost link is brought up again by APTask"
            self.v2.allow_changes.clear();
            self.v2.allow_resend = true;
            self.v2.sync_retry_ms = self.io.millis() | 1;
            return;
        }
        if !self.v2.allow_list_ready {
            self.v2.allow_list_ready = true;
            if self.config.lock != 0 {
                self.send_channel_power(self.cur_channel);
            }
        }
    }

    /// `applyStatus` (`:500-521`), built without `HAS_SUBGHZ` (`:511-514`)
    fn v2_apply_status(&mut self, payload: &[u8]) {
        let Some(st) = V2Status::from_bytes(payload) else {
            return;
        };
        self.ap_info.channel = st.channel;
        self.ap_info.power = st.txPowerDbm as u8;
        self.ap_info.pending_buffer = st.pending.min(255) as u8;
        self.ap_info.nop = st.pendingIdle.min(255) as u8;
        self.v2.cache_free_kb = self.v2.cache_kb as i32 - st.cacheUsedKb as i32;
        self.radio_tx_frames = st.txFrames;
        self.radio_rx_frames = st.rxFrames;
        let v = &mut self.v2;
        if st.serialCrcErrors != v.last_crc_errors
            || st.serialOverflows != v.last_overflows
            || st.retransmits != v.last_retransmits
        {
            v.last_crc_errors = st.serialCrcErrors;
            v.last_overflows = st.serialOverflows;
            v.last_retransmits = st.retransmits;
            log!(
                self,
                "v2 radio: {} CRC errors, {} overflows, {} retransmits\r\n",
                st.serialCrcErrors,
                st.serialOverflows,
                st.retransmits
            );
        }
    }

    /// `ping` (`:523-530`) and `requestInfo` (`:532-539`): the same but for the type sent
    fn v2_status_request(&mut self, r#type: u8) -> bool {
        let (ok, resp_type, resp) = self.v2_request(r#type, &[]);
        if ok && resp_type == V2_STATUS {
            self.v2_apply_status(&resp);
        }
        ok && resp_type == V2_STATUS
    }

    /// `ping` (`:523-530`): `V2_HEARTBEAT`, answered with `V2_STATUS`
    pub fn v2_ping(&mut self) -> bool {
        self.v2_status_request(V2_HEARTBEAT)
    }

    /// `requestInfo` (`:532-539`): `V2_GET_STATS`, answered with `V2_STATUS`
    pub fn v2_request_info(&mut self) -> bool {
        self.v2_status_request(V2_GET_STATS)
    }

    /// `onIdle` (`:541-547`): "a frame whose end never came: drop it rather than glue it to the next one"
    pub(crate) fn v2_on_idle(&mut self) {
        if self.v2.rx_len != 0
            && !self.io.available()
            && self.io.millis().wrapping_sub(self.v2.last_byte_ms) > 20
        {
            self.v2.rx_len = 0;
            self.v2.rx_discard = false;
        }
    }

    /// `onByte` (`:549-569`)
    pub(crate) fn v2_on_byte(&mut self, c: u8) {
        let v = &mut self.v2;
        v.last_byte_ms = self.io.millis();
        if c != 0x00 {
            if v.rx_len < v.rx_cobs.len() {
                v.rx_cobs[v.rx_len] = c;
                v.rx_len += 1;
            } else {
                v.rx_discard = true;
            }
            return;
        }
        if !v.rx_discard && v.rx_len != 0 {
            let mut raw = v.raw;
            match v2_cobs_decode(&v.rx_cobs[..v.rx_len], &mut raw) {
                Some(n) if n >= 5 && v2_check_frame(&raw[..n]) => self.v2_handle_frame(&raw[..n]),
                _ => log!(self, "v2: frame with bad CRC dropped\r\n"),
            }
            self.v2.raw = raw;
        }
        self.v2.rx_len = 0;
        self.v2.rx_discard = false;
    }

    /// `handleFrame` (`:571-601`)
    fn v2_handle_frame(&mut self, frame: &[u8]) {
        let h = V2Header::from_bytes(frame).unwrap();
        let payload = &frame[V2Header::SIZE..frame.len() - 2];
        self.last_ap_activity = self.io.millis();

        if h.flags & V2_FLAG_RESPONSE != 0 {
            for slot in &mut self.v2.out {
                if slot.used && slot.seq == h.seq && slot.state == RESP_WAIT {
                    slot.r#type = h.r#type;
                    slot.len = payload.len().min(slot.data.len()) as u8;
                    slot.data[..slot.len as usize].copy_from_slice(&payload[..slot.len as usize]);
                    slot.state = RESP_DONE;
                }
            }
            return;
        }

        // "an event: acknowledge at once (the radio sends the next one only then), handle it once"
        if !(V2_CHECKIN..=V2_LOG).contains(&h.r#type) {
            self.v2_write_frame(V2_NAK, h.seq, V2_FLAG_RESPONSE, &[V2_NAK_UNKNOWN_TYPE]);
            return;
        }
        if h.r#type != V2_LOG {
            self.v2_write_frame(V2_ACK, h.seq, V2_FLAG_RESPONSE, &[]);
        }
        if h.seq as i32 == self.v2.last_event_seq {
            return; // "a repeat: our ACK got lost"
        }
        self.v2.last_event_seq = h.seq as i32;
        self.v2_handle_event(h.r#type, payload);
    }

    /// `handleEvent` (`:603-670`)
    fn v2_handle_event(&mut self, r#type: u8, payload: &[u8]) {
        let len = payload.len();
        let ev = match r#type {
            V2_CHECKIN => V2Checkin::from_bytes(payload).map(|ci| Event::Adr {
                src: ci.mac,
                adr: ci.adr,
            }),
            V2_DATA_NEEDED => V2DataNeeded::from_bytes(payload).map(|dn| {
                self.v2.data_needed_ms = self.io.millis();
                // `br->blockId` is a uint8_t (`oepl-esp-ap-proto.h:8`)
                Event::Rqb {
                    ver: dn.dataVer,
                    block_id: (dn.offset / V2_BLOCK_SIZE) as u8,
                    src: dn.mac,
                }
            }),
            V2_XFER_COMPLETE => V2XferEnd::from_bytes(payload).map(|xe| Event::Xfc { src: xe.mac }),
            V2_XFER_TIMEOUT => V2XferEnd::from_bytes(payload).map(|xe| Event::Xto { src: xe.mac }),
            V2_TAG_RETURN_DATA if len > V2TagReturnData::SIZE => {
                let td = V2TagReturnData::from_bytes(payload).unwrap();
                let n = (len - V2TagReturnData::SIZE).min(TAG_RETURN_DATA_SIZE_OF);
                let data = payload[V2TagReturnData::SIZE..V2TagReturnData::SIZE + n].to_vec();
                Some(Event::Trd {
                    src: td.mac,
                    len: n as u8,
                    data,
                })
            }
            V2_BLOCK_SERVED => V2BlockServed::from_bytes(payload).map(Event::Bls),
            V2_LOG if len > 1 => {
                self.io.log(b"radio: ");
                self.io.log(&payload[1..]);
                self.io.log(b"\r\n");
                None
            }
            _ => None,
        };
        if let Some(ev) = ev {
            self.io.add_rx_queue(ev);
        }
    }

    /// `v2StartLink` (`:672-678`)
    pub fn v2_start_link(&mut self) -> bool {
        // "the reader hands bytes to radioTransport, so switch first; the HELLO_REPLY must reach v2"
        self.radio_transport = RadioTransport::V2;
        if self.v2_start() {
            return true;
        }
        self.radio_transport = RadioTransport::Legacy;
        false
    }
}
