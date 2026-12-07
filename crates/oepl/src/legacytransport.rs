//! `ESP32_AP-Flasher/src/legacytransport.cpp` (OpenEPaperLink `fb76dc8`): "4-character ASCII
//! commands, fixed-size binary payloads and ACK>/NOK>/NOQ> replies" (`legacytransport.cpp:1-2`).
//! Every radio starts with it at 115200 baud (`serialap.cpp:491`).
//!
//! Ported: `waitCmdReply`, `setChannelPower`, `ping`, `requestInfo`, `enableFastLink`,
//! `enableFraming`, `onIdle`, `onByte` (all of it, but `SCH>`: built without `HAS_SUBGHZ`). Not
//! ported: `sendBlock`, `sendDataAvail`, `cancelPending` (`:124-240`, a v1 radio's data path).
//! `txStart`/`txEnd` (`:43-62`): one owner, nothing to guard.

use crate::radiotransport::{ESP32_C6, Event, Io};
use crate::serialap::{AP_STATE_COMING_ONLINE, AP_STATE_OFFLINE, AP_STATE_ONLINE, Ap};

// `CMD_REPLY_*` (`:16-19`)
const CMD_REPLY_WAIT: u8 = 0x00;
const CMD_REPLY_ACK: u8 = 0x01;
const CMD_REPLY_NOK: u8 = 0x02;
const CMD_REPLY_NOQ: u8 = 0x03;

// `ZBS_RX_*` (`:22-41`), the ones `onByte` uses
const ZBS_RX_WAIT_HEADER: u8 = 0;
const ZBS_RX_WAIT_VER: u8 = 6;
const ZBS_RX_BLOCK_REQUEST: u8 = 7;
const ZBS_RX_WAIT_XFERCOMPLETE: u8 = 8;
const ZBS_RX_WAIT_DATA_REQ: u8 = 9;
const ZBS_RX_WAIT_XFERTIMEOUT: u8 = 11;
const ZBS_RX_WAIT_MAC: u8 = 12;
const ZBS_RX_WAIT_CHANNEL: u8 = 13;
const ZBS_RX_WAIT_POWER: u8 = 14;
const ZBS_RX_WAIT_PENDING: u8 = 15;
const ZBS_RX_WAIT_NOP: u8 = 16;
const ZBS_RX_WAIT_TYPE: u8 = 17;
const ZBS_RX_WAIT_TAG_RETURN_DATA: u8 = 18;
const ZBS_RX_WAIT_CAP: u8 = 20;

// sizeof the `esp*` structs (`oepl-esp-ap-proto.h`)
const SIZEOF_ESP_BLOCK_REQUEST: usize = 18;
const SIZEOF_ESP_XFER_COMPLETE: usize = 9;
const SIZEOF_ESP_AVAIL_DATA_REQ: usize = 30;
/// `sizeof(struct tagReturnData)` (`oepl-proto.h:141-147`)
const SIZEOF_TAG_RETURN_DATA: u8 = 101;

/// `cmdReplyValue` (`:20`) and the parser members of `class LegacyTransport` (`:106-111`)
pub struct Legacy {
    cmd_reply_value: u8,
    cmdbuffer: [u8; 4],
    /// `packetp`: the calloc'ed packet, `None` for `nullptr`
    packet: Option<Vec<u8>>,
    pktindex: u8,
    rx_state: u8,
    charindex: u8,
    last_byte_ms: u32,
}

impl Default for Legacy {
    fn default() -> Self {
        Self {
            cmd_reply_value: CMD_REPLY_WAIT,
            cmdbuffer: [0; 4],
            packet: None,
            pktindex: 0,
            rx_state: ZBS_RX_WAIT_HEADER,
            charindex: 0,
            last_byte_ms: 0,
        }
    }
}

/// `strtoul(s, NULL, 16)` over a NUL-terminated `s` (or its end): leading white space, a sign, a
/// `0x` prefix, then hex digits up to the first other character.
fn strtoul16(s: &[u8]) -> u64 {
    let s = &s[..s.iter().position(|&c| c == 0).unwrap_or(s.len())];
    let mut i = s
        .iter()
        .take_while(|c| c.is_ascii_whitespace() || **c == 0x0B)
        .count();
    let neg = s.get(i) == Some(&b'-');
    if matches!(s.get(i), Some(b'+' | b'-')) {
        i += 1;
    }
    if s.get(i) == Some(&b'0')
        && matches!(s.get(i + 1), Some(b'x' | b'X'))
        && s.get(i + 2).is_some_and(u8::is_ascii_hexdigit)
    {
        i += 2;
    }
    let v = s[i..]
        .iter()
        .map_while(|&c| (c as char).to_digit(16))
        .fold(0u64, |v, d| v.wrapping_mul(16).wrapping_add(d as u64));
    if neg { v.wrapping_neg() } else { v }
}

/// `ownsPacket` (`:113-117`): "States that own the calloc'ed packetp until they hand it to addRXQueue()"
fn owns_packet(state: u8) -> bool {
    matches!(
        state,
        ZBS_RX_BLOCK_REQUEST
            | ZBS_RX_WAIT_XFERCOMPLETE
            | ZBS_RX_WAIT_XFERTIMEOUT
            | ZBS_RX_WAIT_DATA_REQ
            | ZBS_RX_WAIT_TAG_RETURN_DATA
    )
}

impl<I: Io> Ap<I> {
    /// `waitCmdReply` (`:63-89`), default `timeoutMs = 200`
    fn wait_cmd_reply(&mut self, timeout_ms: u32) -> bool {
        let val = self.io.millis();
        while self.io.millis().wrapping_sub(val) < timeout_ms {
            match self.legacy.cmd_reply_value {
                CMD_REPLY_ACK => {
                    self.last_ap_activity = self.io.millis();
                    // "Not while bringAPOnline() runs (OFFLINE, then COMING_ONLINE): that would let the
                    // command processor handle the radio's RES> in between, still on the old protocol"
                    let s = self.ap_info.state;
                    if !self.ap_info.is_online
                        && s != AP_STATE_OFFLINE
                        && s != AP_STATE_COMING_ONLINE
                    {
                        self.set_ap_state(true, AP_STATE_ONLINE);
                    }
                    return true;
                }
                CMD_REPLY_NOK | CMD_REPLY_NOQ => {
                    self.last_ap_activity = self.io.millis();
                    return false;
                }
                _ => {}
            }
            self.task_delay(1);
        }
        false
    }

    /// One command up to `tries` times, each waiting 200 ms for `ACK>` (`ping`, `requestInfo`,
    /// `enableFastLink`, `enableFraming`: `:266-319`, the same loop with another command)
    fn legacy_command(&mut self, cmd: &[u8; 4], tries: u8) -> bool {
        for _ in 0..tries {
            self.legacy.cmd_reply_value = CMD_REPLY_WAIT;
            self.io.write(cmd);
            if self.wait_cmd_reply(200) {
                return true;
            }
        }
        false
    }

    /// `ping` (`:266-278`): `RDY?` up to 3 times
    pub fn legacy_ping(&mut self) -> bool {
        self.legacy_command(b"RDY?", 3)
    }

    /// `requestInfo` (`:279-291`): `NFO?` up to 5 times
    pub fn legacy_request_info(&mut self) -> bool {
        self.legacy_command(b"NFO?", 5)
    }

    /// `enableFastLink` (`:292-304`): `HSPD` up to 5 times
    pub fn legacy_enable_fast_link(&mut self) -> bool {
        self.legacy_command(b"HSPD", 5)
    }

    /// `enableFraming` (`:306-319`): "Protocol v2 radios (CAP> in the NFO? answer) switch to
    /// framing on FRM1, after their ACK>"
    pub fn legacy_enable_framing(&mut self) -> bool {
        self.legacy_command(b"FRM1", 3)
    }

    /// `setChannelPower` (`:241-265`), built without `HAS_SUBGHZ` (`:247-249`)
    pub fn legacy_set_channel_power(&mut self, channel: u8, power: u8) -> bool {
        let mut wire = [0, channel, power, 0];
        // "C6/H2 firmware since 0x0019 always expects the sub-GHz channel byte, every other radio expects 3 bytes"
        let wire_len = if self.ap_info.r#type == ESP32_C6 && self.ap_info.version >= 0x0019 {
            4
        } else {
            3
        };
        // `addCRC(wire, wireLen)` (`newproto.cpp:108-114`): byte 0 = the sum of the others
        wire[0] = wire[1..wire_len]
            .iter()
            .fold(0u8, |s, &b| s.wrapping_add(b));
        for attempt in 0..5 {
            self.legacy.cmd_reply_value = CMD_REPLY_WAIT;
            self.io.write(b"SCP>");
            self.io.write(&wire[..wire_len]);
            if self.wait_cmd_reply(200) {
                return true;
            }
            log!(self, "SCP send failed in try {attempt}\r\n");
        }
        log!(self, "SCP failed to send...\r\n");
        false
    }

    /// `onIdle` (`:321-330`): "A message whose bytes stopped arriving (lost bytes) must not keep
    /// the parser in a payload state, where it would swallow the next messages as payload."
    pub(crate) fn legacy_on_idle(&mut self) {
        if self.legacy.rx_state != ZBS_RX_WAIT_HEADER
            && !self.io.available()
            && self.io.millis().wrapping_sub(self.legacy.last_byte_ms) > 100
        {
            self.legacy.packet = None;
            self.legacy.rx_state = ZBS_RX_WAIT_HEADER;
            log!(self, "AP serial: incomplete message dropped\r\n");
        }
    }

    /// The `"XXX>"` tokens that start a value or a packet (`:351-443`)
    fn legacy_token(&mut self, cmd: &[u8; 4]) {
        let l = &mut self.legacy;
        let state = match cmd {
            b"VER>" => {
                l.pktindex = 0;
                Some(ZBS_RX_WAIT_VER)
            }
            b"MAC>" => Some(ZBS_RX_WAIT_MAC),
            b"ZCH>" => Some(ZBS_RX_WAIT_CHANNEL),
            b"ZPW>" => Some(ZBS_RX_WAIT_POWER),
            b"PEN>" => Some(ZBS_RX_WAIT_PENDING),
            b"NOP>" => Some(ZBS_RX_WAIT_NOP),
            b"CAP>" => Some(ZBS_RX_WAIT_CAP),
            b"TYP>" => Some(ZBS_RX_WAIT_TYPE),
            _ => None,
        };
        if let Some(s) = state {
            l.rx_state = s;
            l.charindex = 0;
            l.cmdbuffer = [0; 4];
            return;
        }
        let packet = match cmd {
            b"RES>" => {
                self.io.add_rx_queue(Event::Rset);
                return;
            }
            b"RDY>" => {
                self.io.add_rx_queue(Event::Rdy);
                return;
            }
            b"RQB>" => (ZBS_RX_BLOCK_REQUEST, SIZEOF_ESP_BLOCK_REQUEST, true, true),
            b"ADR>" => (ZBS_RX_WAIT_DATA_REQ, SIZEOF_ESP_AVAIL_DATA_REQ, true, true),
            b"XFC>" => (
                ZBS_RX_WAIT_XFERCOMPLETE,
                SIZEOF_ESP_XFER_COMPLETE,
                false,
                false,
            ),
            b"XTO>" => (
                ZBS_RX_WAIT_XFERTIMEOUT,
                SIZEOF_ESP_XFER_COMPLETE,
                false,
                false,
            ),
            b"TRD>" => (
                ZBS_RX_WAIT_TAG_RETURN_DATA,
                1 + 8 + 1 + SIZEOF_TAG_RETURN_DATA as usize,
                false,
                true,
            ),
            _ => return,
        };
        let (state, size, charindex, activity) = packet;
        let l = &mut self.legacy;
        l.rx_state = state;
        if charindex {
            l.charindex = 0;
        }
        l.pktindex = 0;
        // `calloc(sizeof(struct ...) + 8, 1)`
        l.packet = Some(vec![0; size + 8]);
        l.cmdbuffer = [0; 4];
        if activity {
            self.last_ap_activity = self.io.millis();
        }
    }

    /// The packet states (`:445-493`): one byte in, the message out once it is complete
    fn legacy_packet_byte(&mut self, c: u8) {
        let l = &mut self.legacy;
        let p = l.packet.as_mut().unwrap();
        p[l.pktindex as usize] = c;
        l.pktindex = l.pktindex.wrapping_add(1);
        let n = l.pktindex as usize;
        let src = |p: &[u8], at: usize| -> [u8; 8] { p[at..at + 8].try_into().unwrap() };
        let ev = match l.rx_state {
            ZBS_RX_BLOCK_REQUEST if n == SIZEOF_ESP_BLOCK_REQUEST => Some(Event::Rqb {
                ver: u64::from_le_bytes(p[1..9].try_into().unwrap()),
                block_id: p[9],
                src: src(p, 10),
            }),
            ZBS_RX_WAIT_XFERCOMPLETE if n == SIZEOF_ESP_XFER_COMPLETE => {
                Some(Event::Xfc { src: src(p, 1) })
            }
            ZBS_RX_WAIT_XFERTIMEOUT if n == SIZEOF_ESP_XFER_COMPLETE => {
                Some(Event::Xto { src: src(p, 1) })
            }
            ZBS_RX_WAIT_DATA_REQ if n == SIZEOF_ESP_AVAIL_DATA_REQ => Some(Event::Adr {
                src: src(p, 1),
                adr: p[9..30].try_into().unwrap(),
            }),
            ZBS_RX_WAIT_TAG_RETURN_DATA => {
                // "byte 9 is the length of the tag data; an impossible value (corrupted or lost
                // bytes) would let pktindex run past the buffer and wrap around"
                if n == 10 && p[9] > SIZEOF_TAG_RETURN_DATA {
                    l.packet = None;
                    l.rx_state = ZBS_RX_WAIT_HEADER;
                    log!(self, "AP serial: TRD with invalid length dropped\r\n");
                    return;
                }
                if n > 10 && n >= p[9] as usize + 10 {
                    Some(Event::Trd {
                        src: src(p, 1),
                        len: p[9],
                        data: p[10..10 + p[9] as usize].to_vec(),
                    })
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some(ev) = ev {
            l.packet = None;
            l.rx_state = ZBS_RX_WAIT_HEADER;
            self.io.add_rx_queue(ev);
        }
    }

    /// `onByte` (`:332-585`)
    pub(crate) fn legacy_on_byte(&mut self, c: u8) {
        self.legacy.last_byte_ms = self.io.millis();
        // `:335` (calloc failed) cannot happen here: `packet` is always set in those states
        let l = &mut self.legacy;
        match l.rx_state {
            ZBS_RX_WAIT_HEADER => {
                self.io.log(&[c]);
                let l = &mut self.legacy;
                l.cmdbuffer.copy_within(1..4, 0);
                l.cmdbuffer[3] = c;
                let cmd = l.cmdbuffer;
                match &cmd {
                    b"ACK>" => l.cmd_reply_value = CMD_REPLY_ACK,
                    b"NOK>" => l.cmd_reply_value = CMD_REPLY_NOK,
                    b"NOQ>" => l.cmd_reply_value = CMD_REPLY_NOQ,
                    _ => self.legacy_token(&cmd),
                }
            }
            s if owns_packet(s) => self.legacy_packet_byte(c),
            ZBS_RX_WAIT_VER | ZBS_RX_WAIT_CAP => {
                l.cmdbuffer[l.charindex as usize] = c;
                l.charindex += 1;
                if l.charindex == 4 {
                    l.charindex = 0;
                    // "cmdbuffer holds exactly 4 characters and no terminator"
                    let v = strtoul16(&l.cmdbuffer) as u16;
                    if l.rx_state == ZBS_RX_WAIT_VER {
                        self.ap_info.version = v;
                    } else {
                        self.ap_info.caps = v;
                    }
                    self.legacy.rx_state = ZBS_RX_WAIT_HEADER;
                }
            }
            ZBS_RX_WAIT_MAC => {
                l.cmdbuffer[l.charindex as usize] = c;
                l.charindex += 1;
                if l.charindex == 2 {
                    l.charindex = 0;
                    self.ap_info.mac[l.pktindex as usize] = strtoul16(&l.cmdbuffer) as u8;
                    l.pktindex += 1;
                }
                if l.pktindex == 8 {
                    l.rx_state = ZBS_RX_WAIT_HEADER;
                }
            }
            ZBS_RX_WAIT_CHANNEL | ZBS_RX_WAIT_POWER | ZBS_RX_WAIT_PENDING | ZBS_RX_WAIT_NOP
            | ZBS_RX_WAIT_TYPE => {
                l.cmdbuffer[l.charindex as usize] = c;
                l.charindex += 1;
                if l.charindex == 2 {
                    let state = l.rx_state;
                    l.rx_state = ZBS_RX_WAIT_HEADER;
                    let v = strtoul16(&l.cmdbuffer) as u8;
                    let a = &mut self.ap_info;
                    match state {
                        ZBS_RX_WAIT_CHANNEL => a.channel = v,
                        ZBS_RX_WAIT_POWER => a.power = v,
                        ZBS_RX_WAIT_PENDING => a.pending_buffer = v,
                        ZBS_RX_WAIT_NOP => a.nop = v,
                        _ => a.r#type = v,
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::strtoul16;

    #[test]
    fn strtoul_as_libc() {
        assert_eq!(strtoul16(b"0025"), 0x25);
        assert_eq!(strtoul16(b"C6\0\0"), 0xC6);
        assert_eq!(strtoul16(b"4B"), 0x4B);
        assert_eq!(strtoul16(b"0x1F"), 0x1F);
        assert_eq!(strtoul16(b"0xZ"), 0);
        assert_eq!(strtoul16(b" -1") as u8, 0xFF);
        assert_eq!(strtoul16(b"G1"), 0);
    }
}
