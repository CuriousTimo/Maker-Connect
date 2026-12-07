//! `oepl-radio-v2.h` (OpenEPaperLink `fb76dc8`): the S3 <-> radio protocol v2, its constants,
//! message structs and framing. "On the wire every frame is COBS(header | payload | crc16) followed
//! by 0x00. All integers little-endian, all structs packed" (`oepl-radio-v2.h:4-5`).

// --- constants (oepl-radio-v2.h:22-35) -----------------------------------------------------------

pub const V2_PROTO_MAJOR: u8 = 2;
pub const V2_PROTO_MINOR: u8 = 1;

pub const V2_BAUD: u32 = 2_000_000;
/// "bytes after the header, before the CRC" (`:26`)
pub const V2_MAX_PAYLOAD: usize = 256;
pub const V2_MAX_FRAME_RAW: usize = 3 + V2_MAX_PAYLOAD + 2;
pub const V2_MAX_FRAME_COBS: usize = V2_MAX_FRAME_RAW + V2_MAX_FRAME_RAW / 254 + 1;
/// "data bytes in one DATA_CHUNK" (`:29`)
pub const V2_CHUNK_MAX: usize = 240;
/// "the tag's request unit" (`:30`)
pub const V2_BLOCK_SIZE: u32 = 4096;
pub const V2_ACK_TIMEOUT_MS: u32 = 30;
pub const V2_RETRIES: u8 = 3;
pub const V2_CHUNK_WINDOW: usize = 4;
pub const V2_HEARTBEAT_MS: u32 = 1000;
/// "after the ACK> to FRM1, before both sides change baud rate" (`:35`)
pub const V2_SWITCH_DELAY_MS: u32 = 20;

// --- frame header (:39-46) -----------------------------------------------------------------------

/// "ACK, NAK, HELLO_REPLY, STATUS" (`:39`)
pub const V2_FLAG_RESPONSE: u8 = 0x01;
/// "diagnostics only" (`:40`)
pub const V2_FLAG_RETRANSMIT: u8 = 0x02;

// --- message types, enum v2Type (:50-77) ---------------------------------------------------------

pub const V2_HELLO: u8 = 0x01;
pub const V2_HEARTBEAT: u8 = 0x02;
pub const V2_SET_CONFIG: u8 = 0x03;
pub const V2_SET_PENDING: u8 = 0x04;
pub const V2_CANCEL_PENDING: u8 = 0x05;
pub const V2_DATA_CHUNK: u8 = 0x06;
pub const V2_DATA_DROP: u8 = 0x07;
pub const V2_GET_STATS: u8 = 0x08;
pub const V2_ALLOW_CLEAR: u8 = 0x09;
pub const V2_ALLOW_ADD: u8 = 0x0A;
pub const V2_ALLOW_REMOVE: u8 = 0x0B;
pub const V2_CHECKIN: u8 = 0x40;
pub const V2_DATA_NEEDED: u8 = 0x41;
pub const V2_BLOCK_SERVED: u8 = 0x42;
pub const V2_XFER_COMPLETE: u8 = 0x43;
pub const V2_XFER_TIMEOUT: u8 = 0x44;
pub const V2_TAG_RETURN_DATA: u8 = 0x45;
pub const V2_LOG: u8 = 0x46;
pub const V2_ACK: u8 = 0x7E;
pub const V2_NAK: u8 = 0x7F;
pub const V2_HELLO_REPLY: u8 = 0x81;
pub const V2_STATUS: u8 = 0x82;

// --- enum v2NakCode (:79-86) ---------------------------------------------------------------------

pub const V2_NAK_UNKNOWN_TYPE: u8 = 1;
pub const V2_NAK_BAD_LENGTH: u8 = 2;
pub const V2_NAK_INVALID_PARAM: u8 = 3;
pub const V2_NAK_NO_SLOT: u8 = 4;
pub const V2_NAK_NO_CACHE_SPACE: u8 = 5;
pub const V2_NAK_BUSY: u8 = 6;

// --- capability bits (:89-98) --------------------------------------------------------------------

pub const V2_CAP_FRAMING: u16 = 1 << 0;
pub const V2_CAP_BLOCK_CACHE: u16 = 1 << 1;
pub const V2_CAP_SUBGHZ: u16 = 1 << 2;
pub const V2_CAP_TAG_RETURN_DATA: u16 = 1 << 3;
pub const V2_CAP_RESERVED_BAUD: u16 = 1 << 4;
pub const V2_CAP_LOG: u16 = 1 << 5;
pub const V2_CAP_ALLOW_LIST: u16 = 1 << 6;

pub const V2_RADIO_24GHZ: u8 = 0;
pub const V2_RADIO_SUBGHZ: u8 = 1;

// --- config, pending (:110-135, :167, :183, :203-204) --------------------------------------------

pub const V2_CFG_UNCHANGED_U8: u8 = 0xFF;
pub const V2_CFG_UNCHANGED_POWER: u8 = 0x7F;
pub const V2_CFG_LOG_FRAMES: u8 = 0x01;
pub const V2_CFG_LOCK_MASK: u8 = 0x06;
pub const V2_CFG_LOCK_SHIFT: u8 = 1;
pub const V2_LOCK_OFF: u8 = 0;
pub const V2_LOCK_LOCKED: u8 = 1;
pub const V2_LOCK_LEARNING: u8 = 2;
pub const V2_SUBGHZ_SPEED_250K: u8 = 0;
pub const V2_SUBGHZ_SPEED_38K: u8 = 1;
pub const V2_SET_CONFIG_MIN_LEN: usize = 5;
/// "the S3 sends the data as DATA_CHUNKs right away" (`:135`)
pub const V2_PENDING_DATA_FOLLOWS: u8 = 0x01;
pub const V2_ALLOW_MAX_MACS: usize = V2_CHUNK_MAX / 8;
pub const V2_NO_SUBGHZ_CHANNEL: u8 = 0xFF;
pub const V2_CHECKIN_FULL: u8 = 0;
pub const V2_CHECKIN_SHORT: u8 = 1;

// --- packed little-endian structs ----------------------------------------------------------------

/// One field of a packed struct, little-endian (`:5`).
pub trait Le: Sized {
    const SIZE: usize;
    fn put(&self, out: &mut Vec<u8>);
    fn get(b: &[u8], at: &mut usize) -> Self;
    /// For the checker: integers in decimal, byte arrays in hex.
    fn show(&self) -> String;
}

macro_rules! le_int {
    ($($t:ty),*) => {$(
        impl Le for $t {
            const SIZE: usize = size_of::<$t>();
            fn put(&self, out: &mut Vec<u8>) {
                out.extend_from_slice(&self.to_le_bytes());
            }
            fn get(b: &[u8], at: &mut usize) -> Self {
                let v = <$t>::from_le_bytes(b[*at..*at + Self::SIZE].try_into().unwrap());
                *at += Self::SIZE;
                v
            }
            fn show(&self) -> String {
                self.to_string()
            }
        }
    )*};
}
le_int!(u8, i8, u16, i16, u32, u64);

impl<const N: usize> Le for [u8; N] {
    const SIZE: usize = N;
    fn put(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(self);
    }
    fn get(b: &[u8], at: &mut usize) -> Self {
        let v = b[*at..*at + N].try_into().unwrap();
        *at += N;
        v
    }
    fn show(&self) -> String {
        self.iter().map(|x| format!("{x:02x}")).collect()
    }
}

/// A packed struct of the header, its fields in the reference's order and names. A flexible array
/// member (`bytes[]`, `data[]`, `text[]`) is not a field: it is the rest of the payload.
macro_rules! wire_struct {
    ($(#[$m:meta])* $name:ident { $($f:ident : $t:ty),* $(,)? }) => {
        $(#[$m])*
        #[allow(non_snake_case)]
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub struct $name { $(pub $f: $t),* }
        impl $name {
            /// `sizeof(struct ...)`
            pub const SIZE: usize = 0 $(+ <$t as Le>::SIZE)*;
            pub fn to_bytes(&self) -> Vec<u8> {
                let mut v = Vec::with_capacity(Self::SIZE);
                $(self.$f.put(&mut v);)*
                v
            }
            /// As the reference's `memcpy(&s, payload, sizeof(s))`: `None` if `b` is shorter.
            pub fn from_bytes(b: &[u8]) -> Option<Self> {
                if b.len() < Self::SIZE {
                    return None;
                }
                let mut at = 0;
                Some(Self { $($f: Le::get(b, &mut at)),* })
            }
            /// For the checker: `name@offset+size` per field, as `offsetof`/`sizeof` give them.
            #[allow(unused_assignments)]
            pub fn layout() -> Vec<String> {
                let mut at = 0;
                vec![$({
                    let s = format!("{}@{}+{}", stringify!($f).trim_start_matches("r#"), at, <$t as Le>::SIZE);
                    at += <$t as Le>::SIZE;
                    s
                }),*]
            }
            /// For the checker: `name=value` per field, in order.
            pub fn fields(&self) -> Vec<String> {
                vec![$(format!("{}={}", stringify!($f).trim_start_matches("r#"), self.$f.show())),*]
            }
        }
    };
}

wire_struct!(
    /// `struct v2Header` (`:42-46`)
    V2Header {
        r#type: u8,
        seq: u8,
        flags: u8
    }
);
wire_struct!(
    /// `struct v2Hello` (`:102-106`)
    V2Hello {
        protoMajor: u8,
        protoMinor: u8,
        wantedCaps: u16
    }
);
wire_struct!(
    /// `struct v2SetConfig` (`:124-131`)
    V2SetConfig {
        channel: u8,
        subghzChannel: u8,
        txPowerDbm: i8,
        flags: u8,
        ledBrightness: u8,
        subghzSpeed: u8
    }
);
wire_struct!(
    /// `struct v2SetPending` (`:138-147`)
    V2SetPending {
        mac: [u8; 8],
        dataVer: u64,
        dataSize: u32,
        dataType: u8,
        dataTypeArg: u8,
        nextCheckin: u16,
        ttlMin: u16,
        flags: u8,
    }
);
wire_struct!(
    /// `struct v2CancelPending` (`:149-151`)
    V2CancelPending { mac: [u8; 8] }
);
wire_struct!(
    /// `struct v2DataChunk` (`:153-158`), without `bytes[]`
    V2DataChunk {
        dataVer: u64,
        offset: u32,
        totalSize: u32
    }
);
wire_struct!(
    /// `struct v2DataDrop` (`:160-162`)
    V2DataDrop { dataVer: u64 }
);
wire_struct!(
    /// `struct v2HelloReply` (`:171-181`)
    V2HelloReply {
        protoMajor: u8,
        protoMinor: u8,
        fwVersion: u16,
        hwType: u8,
        mac: [u8; 8],
        caps: u16,
        maxPayload: u16,
        cacheKb: u16,
        pendingSlots: u16,
    }
);
wire_struct!(
    /// `struct v2Status` (`:185-201`)
    V2Status {
        uptimeMs: u32,
        channel: u8,
        subghzChannel: u8,
        txPowerDbm: i8,
        lastResetReason: u8,
        pending: u16,
        pendingIdle: u16,
        cacheUsedKb: u16,
        rxFrames: u32,
        txFrames: u32,
        lateRequestsSkipped: u16,
        serialCrcErrors: u16,
        serialOverflows: u16,
        retransmits: u16,
        eventsQueued: u8,
    }
);
wire_struct!(
    /// `struct v2Checkin` (`:208-220`); `adr` is `struct AvailDataReq`
    V2Checkin {
        mac: [u8; 8],
        timestampUs: u32,
        rssi: i8,
        lqi: u8,
        radio: u8,
        channel: u8,
        pan: u16,
        kind: u8,
        answeredVer: u64,
        answeredType: u8,
        adr: [u8; 21],
    }
);
wire_struct!(
    /// `struct v2DataNeeded` (`:224-230`)
    V2DataNeeded {
        mac: [u8; 8],
        dataVer: u64,
        offset: u32,
        length: u32,
        pleaseWaitMs: u16
    }
);
wire_struct!(
    /// `struct v2BlockServed` (`:233-240`)
    V2BlockServed {
        mac: [u8; 8],
        dataVer: u64,
        blockId: u8,
        partsRequested: u8,
        framesSent: u8,
        lateMs: i16
    }
);
wire_struct!(
    /// `struct v2XferEnd` (`:242-245`)
    V2XferEnd {
        mac: [u8; 8],
        dataVer: u64
    }
);
wire_struct!(
    /// `struct v2TagReturnData` (`:247-253`), without `data[]`
    V2TagReturnData {
        mac: [u8; 8],
        timestampUs: u32,
        rssi: i8,
        lqi: u8
    }
);
wire_struct!(
    /// `struct v2Log` (`:255-258`), without `text[]`
    V2Log { level: u8 }
);
wire_struct!(
    /// `struct v2Nak` (`:260-262`)
    V2Nak { code: u8 }
);

// The size checks (`:272-286`).
const _: () = {
    assert!(V2Header::SIZE == 3);
    assert!(V2Hello::SIZE == 4);
    assert!(V2SetConfig::SIZE == 6);
    assert!(V2SetPending::SIZE == 27);
    assert!(V2CancelPending::SIZE == 8);
    assert!(V2DataChunk::SIZE + V2_CHUNK_MAX <= V2_MAX_PAYLOAD);
    assert!(V2DataChunk::SIZE == 16);
    assert!(V2DataDrop::SIZE == 8);
    assert!(V2HelloReply::SIZE == 21);
    assert!(V2Status::SIZE == 31);
    assert!(V2Checkin::SIZE == 49);
    assert!(V2DataNeeded::SIZE == 26);
    assert!(V2BlockServed::SIZE == 21);
    assert!(V2XferEnd::SIZE == 16);
    assert!(V2TagReturnData::SIZE + 101 <= V2_MAX_PAYLOAD);
};

// --- framing (:288-365) --------------------------------------------------------------------------

/// `v2Crc16` (`:290-298`): "CRC-16/CCITT-FALSE: poly 0x1021, init 0xFFFF, no reflection, no final xor"
pub fn v2_crc16(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &d in data {
        crc ^= (d as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// `v2CobsEncode` (`:300-321`): COBS of `src`, without the 0x00 delimiter.
pub fn v2_cobs_encode(src: &[u8]) -> Vec<u8> {
    let mut dst = vec![0u8; src.len() + src.len() / 254 + 1];
    let (mut out, mut code_pos) = (1usize, 0usize);
    let mut code: u8 = 1;
    for &b in src {
        if b == 0 {
            dst[code_pos] = code;
            code_pos = out;
            out += 1;
            code = 1;
        } else {
            dst[out] = b;
            out += 1;
            code += 1;
            if code == 0xFF {
                dst[code_pos] = code;
                code_pos = out;
                out += 1;
                code = 1;
            }
        }
    }
    dst[code_pos] = code;
    dst.truncate(out);
    dst
}

/// `v2CobsDecode` (`:323-340`): a COBS frame (without its 0x00) into `dst`; the decoded length, or
/// `None` ("-1") "if the frame is malformed or does not fit in dstMax" (`dst.len()`).
pub fn v2_cobs_decode(src: &[u8], dst: &mut [u8]) -> Option<usize> {
    let (len, dst_max) = (src.len(), dst.len());
    let (mut i, mut out) = (0usize, 0usize);
    while i < len {
        let code = src[i];
        i += 1;
        if code == 0 {
            return None;
        }
        for _ in 1..code {
            if i >= len || out >= dst_max || src[i] == 0 {
                return None;
            }
            dst[out] = src[i];
            out += 1;
            i += 1;
        }
        if code != 0xFF && i < len {
            if out >= dst_max {
                return None;
            }
            dst[out] = 0;
            out += 1;
        }
    }
    Some(out)
}

/// `v2BuildFrame` (`:342-357`): the wire frame, COBS + 0x00; empty ("0") if the payload is too long.
pub fn v2_build_frame(r#type: u8, seq: u8, flags: u8, payload: &[u8]) -> Vec<u8> {
    let len = payload.len();
    if len > V2_MAX_PAYLOAD {
        return Vec::new();
    }
    let mut raw = Vec::with_capacity(len + 5);
    raw.extend_from_slice(&[r#type, seq, flags]);
    raw.extend_from_slice(payload);
    let crc = v2_crc16(&raw);
    raw.push((crc & 0xFF) as u8);
    raw.push((crc >> 8) as u8);
    let mut wire = v2_cobs_encode(&raw);
    wire.push(0x00);
    wire
}

/// `v2CheckFrame` (`:359-365`): a decoded frame (header | payload | crc16); true if the CRC matches.
pub fn v2_check_frame(raw: &[u8]) -> bool {
    let n = raw.len();
    if n < 5 {
        return false;
    }
    let crc = v2_crc16(&raw[..n - 2]);
    raw[n - 2] == (crc & 0xFF) as u8 && raw[n - 1] == (crc >> 8) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    // Expected bytes from the reference's own v2Crc16/v2BuildFrame, compiled by
    // scripts/oepl-audit-check.py (run 2026-12-07).
    #[test]
    fn crc_check_value() {
        // CRC-16/CCITT-FALSE's check value for "123456789"
        assert_eq!(v2_crc16(b"123456789"), 0x29B1);
    }

    #[test]
    fn frames_round_trip() {
        for payload in [
            &[][..],
            &[0, 0, 1, 0][..],
            &[0xAB; 240][..],
            &[0u8; 256][..],
        ] {
            let wire = v2_build_frame(V2_DATA_CHUNK, 7, V2_FLAG_RETRANSMIT, payload);
            assert_eq!(*wire.last().unwrap(), 0);
            assert!(!wire[..wire.len() - 1].contains(&0));
            let mut raw = [0u8; V2_MAX_FRAME_RAW];
            let n = v2_cobs_decode(&wire[..wire.len() - 1], &mut raw).unwrap();
            assert_eq!(n, payload.len() + 5);
            assert!(v2_check_frame(&raw[..n]));
            assert_eq!(&raw[3..n - 2], payload);
        }
        assert!(v2_build_frame(V2_DATA_CHUNK, 0, 0, &[1; 257]).is_empty());
        // the reference's v2BuildFrame on the same input (`build 126 5 1 -`, `build 1 0 0 02010d00`)
        assert_eq!(
            hex(&v2_build_frame(V2_ACK, 5, V2_FLAG_RESPONSE, &[])),
            "067e050141e000"
        );
        assert_eq!(
            hex(&v2_build_frame(V2_HELLO, 0, 0, &[2, 1, 0x0D, 0])),
            "0201010402010d03abe500"
        );
    }
}
