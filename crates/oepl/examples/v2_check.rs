//! The port's side of `scripts/oepl-audit-check.py`: the same script language and output as
//! `scripts/oepl/harness.cpp`, which runs OpenEPaperLink's own `v2transport.cpp`,
//! `legacytransport.cpp` and `serialap.cpp`. The radio is a fake (scheduled answers, or the fake
//! C6 of op `c6`, line for line as the harness's); the clock moves only in `delay`.

use std::io::BufRead;

use mc_oepl::radio_v2::*;
use mc_oepl::radiotransport::{AvailDataInfo, Event, Io, PendingData, SetChannelPower};
use mc_oepl::serialap::{AP_STATE_ONLINE, Ap, RadioTransport};

fn hex(b: &[u8]) -> String {
    if b.is_empty() {
        return "-".into();
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}
fn unhex(h: &str) -> Vec<u8> {
    if h == "-" {
        return Vec::new();
    }
    (0..h.len() / 2)
        .map(|i| u8::from_str_radix(&h[2 * i..2 * i + 2], 16).unwrap())
        .collect()
}

struct Sched {
    k: usize,
    delay: u32,
    bytes: Vec<u8>,
    wait_seq: Option<(u8, u8)>,
    baud: u32,
}

/// The fake C6: `struct C6` of the harness, the same fields and steps.
struct C6 {
    on: bool,
    baud: u32,
    v2: bool,
    ascii: [u8; 4],
    switch_at: u32,
    last_frame_ms: u32,
    last_rx_seq: i32,
    last_reply: Vec<u8>,
    rx: Vec<u8>,
    caps: u16,
    channel: u8,
    power: u8,
    sch: bool,
    delay: u32,
    deaf_from: u32,
    deaf_to: u32,
    drop_hello: u32,
    crc_errors: u16,
    overflows: u16,
    retransmits: u16,
    cache_kb: u16,
}

impl Default for C6 {
    fn default() -> Self {
        Self {
            on: false,
            baud: 115200,
            v2: false,
            ascii: [0; 4],
            switch_at: 0,
            last_frame_ms: 0,
            last_rx_seq: -1,
            last_reply: Vec::new(),
            rx: Vec::new(),
            caps: V2_CAP_FRAMING | V2_CAP_BLOCK_CACHE | V2_CAP_TAG_RETURN_DATA | V2_CAP_ALLOW_LIST,
            channel: 25,
            power: 10,
            sch: true,
            delay: 1,
            deaf_from: 0,
            deaf_to: 0,
            drop_hello: 0,
            crc_errors: 0,
            overflows: 0,
            retransmits: 0,
            cache_kb: 64,
        }
    }
}
const C6_MAC: [u8; 8] = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];

struct Stop;

#[derive(Default)]
struct Fake {
    clk: u32,
    until: u32,
    writes: usize,
    port_baud: u32,
    radio_baud: u32,
    replies: Vec<Sched>,
    line: Vec<(u32, u8, u32)>,
    line_at: usize,
    c6: C6,
}

impl Fake {
    fn schedule(&mut self, delay: u32, b: &[u8], baud: u32) {
        let at = self.clk + delay;
        self.line.extend(b.iter().map(|&c| (at, c, baud)));
    }

    fn c6_send(&mut self, b: &[u8]) {
        println!(
            "r at={} b={} {}",
            self.clk + self.c6.delay,
            self.c6.baud,
            hex(b)
        );
        let (d, baud) = (self.c6.delay, self.c6.baud);
        self.schedule(d, b, baud);
    }

    fn c6_request(&mut self, ty: u8, p: &[u8]) -> (u8, Vec<u8>) {
        let len = p.len();
        let nak = |code: u8| (V2_NAK, vec![code]);
        let c6 = &mut self.c6;
        match ty {
            V2_HELLO => {
                if len < V2Hello::SIZE {
                    nak(V2_NAK_BAD_LENGTH)
                } else if p[0] != V2_PROTO_MAJOR {
                    nak(V2_NAK_INVALID_PARAM)
                } else {
                    let hr = V2HelloReply {
                        protoMajor: V2_PROTO_MAJOR,
                        protoMinor: V2_PROTO_MINOR,
                        fwVersion: 0x0025,
                        hwType: 0xC6,
                        mac: C6_MAC,
                        caps: c6.caps,
                        maxPayload: V2_MAX_PAYLOAD as u16,
                        cacheKb: c6.cache_kb,
                        pendingSlots: 250,
                    };
                    (V2_HELLO_REPLY, hr.to_bytes())
                }
            }
            V2_HEARTBEAT | V2_GET_STATS => {
                let st = V2Status {
                    uptimeMs: self.clk,
                    channel: c6.channel,
                    subghzChannel: V2_NO_SUBGHZ_CHANNEL,
                    txPowerDbm: c6.power as i8,
                    lastResetReason: 1,
                    serialCrcErrors: c6.crc_errors,
                    serialOverflows: c6.overflows,
                    retransmits: c6.retransmits,
                    ..Default::default()
                };
                (V2_STATUS, st.to_bytes())
            }
            V2_SET_CONFIG => {
                const CHANNEL_LIST: [u8; 6] = [11, 15, 20, 25, 26, 27];
                if len < V2_SET_CONFIG_MIN_LEN {
                    return nak(V2_NAK_BAD_LENGTH);
                }
                if p[0] != V2_CFG_UNCHANGED_U8 && !CHANNEL_LIST.contains(&p[0]) {
                    return nak(V2_NAK_INVALID_PARAM);
                }
                if p[0] != V2_CFG_UNCHANGED_U8 {
                    c6.channel = p[0];
                }
                if p[2] != V2_CFG_UNCHANGED_POWER {
                    c6.power = p[2];
                }
                (V2_ACK, Vec::new())
            }
            V2_SET_PENDING => {
                if len < V2SetPending::SIZE {
                    nak(V2_NAK_BAD_LENGTH)
                } else if V2SetPending::from_bytes(p).unwrap().ttlMin == 0 {
                    nak(V2_NAK_INVALID_PARAM)
                } else {
                    (V2_ACK, Vec::new())
                }
            }
            V2_CANCEL_PENDING if len < V2CancelPending::SIZE => nak(V2_NAK_BAD_LENGTH),
            V2_CANCEL_PENDING | V2_ALLOW_CLEAR => (V2_ACK, Vec::new()),
            V2_ALLOW_ADD | V2_ALLOW_REMOVE => {
                if len == 0 || !len.is_multiple_of(8) || len / 8 > V2_ALLOW_MAX_MACS {
                    nak(V2_NAK_BAD_LENGTH)
                } else {
                    (V2_ACK, Vec::new())
                }
            }
            _ => nak(V2_NAK_UNKNOWN_TYPE),
        }
    }

    fn c6_frame(&mut self, raw: &[u8]) {
        let (ty, seq, flags) = (raw[0], raw[1], raw[2]);
        if ty == V2_HELLO && self.c6.drop_hello > 0 {
            self.c6.drop_hello -= 1;
            return;
        }
        self.c6.last_frame_ms = self.clk;
        if flags & V2_FLAG_RESPONSE != 0 {
            return;
        }
        if ty != V2_HELLO && seq as i32 == self.c6.last_rx_seq {
            if !self.c6.last_reply.is_empty() {
                let r = self.c6.last_reply.clone();
                self.c6_send(&r);
            }
            return;
        }
        let (rtype, r) = self.c6_request(ty, &raw[3..raw.len() - 2]);
        self.c6.last_rx_seq = seq as i32;
        self.c6.last_reply = v2_build_frame(rtype, seq, V2_FLAG_RESPONSE, &r);
        let r = self.c6.last_reply.clone();
        self.c6_send(&r);
    }

    fn c6_rx(&mut self, p: &[u8]) {
        let clk = self.clk;
        let c6 = &mut self.c6;
        if c6.switch_at != 0 && clk >= c6.switch_at {
            c6.baud = V2_BAUD;
            c6.v2 = true;
            c6.last_frame_ms = c6.switch_at;
            c6.switch_at = 0;
            c6.rx.clear();
            c6.last_rx_seq = -1;
            c6.last_reply.clear();
        }
        if c6.v2 && clk.wrapping_sub(c6.last_frame_ms) > 5000 {
            c6.v2 = false;
            c6.baud = 115200;
        }
        if clk >= c6.deaf_from && clk < c6.deaf_to {
            return;
        }
        if self.port_baud != c6.baud {
            return;
        }
        for &c in p {
            if self.c6.v2 {
                if c != 0 {
                    self.c6.rx.push(c);
                    continue;
                }
                let mut raw = [0u8; V2_MAX_FRAME_RAW];
                let rx = std::mem::take(&mut self.c6.rx);
                let k = if rx.is_empty() {
                    None
                } else {
                    v2_cobs_decode(&rx, &mut raw)
                };
                if let Some(k) = k.filter(|&k| k >= 5 && v2_check_frame(&raw[..k])) {
                    self.c6_frame(&raw[..k]);
                }
                continue;
            }
            let a = &mut self.c6.ascii;
            a.copy_within(1..4, 0);
            a[3] = c;
            let cmd = *a;
            if &cmd == b"NFO?" {
                let c6 = &self.c6;
                let mut s = String::from("ACK>");
                s += &format!("TYP>{:02X}VER>{:04X}MAC>", 0xC6, 0x0025);
                for m in C6_MAC {
                    s += &format!("{m:02X}");
                }
                s += &format!("ZCH>{:02X}", c6.channel);
                if c6.sch {
                    s += &format!("SCH>{:03}", 255);
                }
                s += &format!(
                    "ZPW>{:02X}PEN>{:02X}NOP>{:02X}CAP>{:04X}",
                    c6.power, 0, 0, c6.caps
                );
                self.c6_send(s.as_bytes());
            }
            if &cmd == b"RDY?" {
                self.c6_send(b"ACK>");
            }
            if &cmd == b"FRM1" {
                self.c6.ascii = [0; 4];
                self.c6_send(b"ACK>");
                self.c6.switch_at = self.clk + self.c6.delay + V2_SWITCH_DELAY_MS;
                return;
            }
        }
    }
}

impl Io for Fake {
    fn write(&mut self, wire: &[u8]) {
        self.writes += 1;
        println!(
            "w {} t={} b={} {}",
            self.writes,
            self.clk,
            self.port_baud,
            hex(wire)
        );
        if self.c6.on {
            self.c6_rx(wire);
            return;
        }
        let mut raw = [0u8; V2_MAX_FRAME_RAW];
        let seq = match v2_cobs_decode(&wire[..wire.len() - 1], &mut raw) {
            Some(n) if n >= 3 => raw[1],
            _ => 0,
        };
        let due: Vec<(u32, Vec<u8>, u32)> = self
            .replies
            .iter()
            .filter(|r| r.k == self.writes)
            .map(|r| {
                let b = match r.wait_seq {
                    Some((t, f)) => v2_build_frame(t, seq, f, &r.bytes),
                    None => r.bytes.clone(),
                };
                (r.delay, b, r.baud)
            })
            .collect();
        for (d, b, baud) in due {
            self.schedule(d, &b, baud);
        }
    }
    fn available(&mut self) -> bool {
        while self.line_at < self.line.len()
            && self.line[self.line_at].0 <= self.clk
            && self.line[self.line_at].2 != self.port_baud
        {
            self.line_at += 1;
        }
        self.line_at < self.line.len() && self.line[self.line_at].0 <= self.clk
    }
    fn read(&mut self) -> u8 {
        self.line_at += 1;
        self.line[self.line_at - 1].1
    }
    fn begin(&mut self, baud: u32) {
        self.port_baud = baud;
        println!("begin {baud} t={}", self.clk);
    }
    fn set_baud(&mut self, baud: u32) {
        self.port_baud = baud;
        println!("baud {baud} t={}", self.clk);
    }
    fn flush(&mut self) {
        println!("flush t={}", self.clk);
    }
    fn millis(&mut self) -> u32 {
        self.clk
    }
    fn delay(&mut self, ms: u32) {
        self.clk += ms;
        if self.until != 0 && self.clk >= self.until {
            std::panic::panic_any(Stop);
        }
    }
    fn log(&mut self, text: &[u8]) {
        let mut e = String::new();
        for &c in text {
            match c {
                b'\r' => e += "\\r",
                b'\n' => e += "\\n",
                0x20..=0x7E if c != b'\\' => e.push(c as char),
                _ => e += &format!("\\x{c:02x}"),
            }
        }
        println!("log {e}");
    }
    fn add_rx_queue(&mut self, e: Event) {
        match e {
            Event::Adr { src, adr } => println!("ev ADR src={} adr={}", hex(&src), hex(&adr)),
            Event::Rqb { ver, block_id, src } => {
                println!("ev RQB ver={ver} blockId={block_id} src={}", hex(&src))
            }
            Event::Preload { src, ver } => println!("ev PRELOAD src={} ver={ver}", hex(&src)),
            Event::Xfc { src } => println!("ev XFC src={}", hex(&src)),
            Event::Xto { src } => println!("ev XTO src={}", hex(&src)),
            Event::Trd { src, len, data } => {
                println!("ev TRD src={} len={len} data={}", hex(&src), hex(&data))
            }
            Event::Bls(b) => println!(
                "ev BLS mac={} dataVer={} blockId={} partsRequested={} framesSent={} lateMs={}",
                hex(&b.mac),
                b.dataVer,
                b.blockId,
                b.partsRequested,
                b.framesSent,
                b.lateMs
            ),
            Event::Rdy => println!("ev RDY"),
            Event::Rset => println!("ev RSET"),
        }
    }
    fn ap_state(&mut self, is_online: bool, state: u8) {
        println!(
            "state online={} state={state} t={}",
            is_online as u8, self.clk
        );
    }
    fn refresh_all_pending(&mut self) {
        println!("refreshAllPending t={}", self.clk);
    }
    fn allow_list_macs(&mut self) -> Vec<[u8; 8]> {
        Vec::new() // the harness's tagDB is empty
    }
    fn ws_err(&mut self, _: &str) {}
}

fn layout() {
    macro_rules! s {
        ($($n:literal $t:ty),*) => {$(
            println!("{} {} {}", $n, <$t>::SIZE, <$t>::layout().join(" "));
        )*};
    }
    s!("v2Header" V2Header, "v2Hello" V2Hello, "v2SetConfig" V2SetConfig, "v2SetPending" V2SetPending,
       "v2CancelPending" V2CancelPending, "v2DataChunk" V2DataChunk, "v2DataDrop" V2DataDrop,
       "v2HelloReply" V2HelloReply, "v2Status" V2Status, "v2Checkin" V2Checkin, "v2DataNeeded" V2DataNeeded,
       "v2BlockServed" V2BlockServed, "v2XferEnd" V2XferEnd, "v2TagReturnData" V2TagReturnData,
       "v2Log" V2Log, "v2Nak" V2Nak);
}

fn consts() {
    macro_rules! c {
        ($($n:ident),*) => {$( println!("{}={}", stringify!($n), $n as i64); )*};
    }
    c!(
        V2_PROTO_MAJOR,
        V2_PROTO_MINOR,
        V2_BAUD,
        V2_MAX_PAYLOAD,
        V2_MAX_FRAME_RAW,
        V2_MAX_FRAME_COBS,
        V2_CHUNK_MAX,
        V2_BLOCK_SIZE,
        V2_ACK_TIMEOUT_MS,
        V2_RETRIES,
        V2_CHUNK_WINDOW,
        V2_HEARTBEAT_MS,
        V2_SWITCH_DELAY_MS,
        V2_FLAG_RESPONSE,
        V2_FLAG_RETRANSMIT,
        V2_HELLO,
        V2_HEARTBEAT,
        V2_SET_CONFIG,
        V2_SET_PENDING,
        V2_CANCEL_PENDING,
        V2_DATA_CHUNK,
        V2_DATA_DROP,
        V2_GET_STATS,
        V2_ALLOW_CLEAR,
        V2_ALLOW_ADD,
        V2_ALLOW_REMOVE,
        V2_CHECKIN,
        V2_DATA_NEEDED,
        V2_BLOCK_SERVED,
        V2_XFER_COMPLETE,
        V2_XFER_TIMEOUT,
        V2_TAG_RETURN_DATA,
        V2_LOG,
        V2_ACK,
        V2_NAK,
        V2_HELLO_REPLY,
        V2_STATUS,
        V2_NAK_UNKNOWN_TYPE,
        V2_NAK_BAD_LENGTH,
        V2_NAK_INVALID_PARAM,
        V2_NAK_NO_SLOT,
        V2_NAK_NO_CACHE_SPACE,
        V2_NAK_BUSY,
        V2_CAP_FRAMING,
        V2_CAP_BLOCK_CACHE,
        V2_CAP_SUBGHZ,
        V2_CAP_TAG_RETURN_DATA,
        V2_CAP_RESERVED_BAUD,
        V2_CAP_LOG,
        V2_CAP_ALLOW_LIST,
        V2_RADIO_24GHZ,
        V2_RADIO_SUBGHZ,
        V2_CFG_UNCHANGED_U8,
        V2_CFG_UNCHANGED_POWER,
        V2_CFG_LOG_FRAMES,
        V2_CFG_LOCK_MASK,
        V2_CFG_LOCK_SHIFT,
        V2_LOCK_OFF,
        V2_LOCK_LOCKED,
        V2_LOCK_LEARNING,
        V2_SUBGHZ_SPEED_250K,
        V2_SUBGHZ_SPEED_38K,
        V2_SET_CONFIG_MIN_LEN,
        V2_PENDING_DATA_FOLLOWS,
        V2_ALLOW_MAX_MACS,
        V2_NO_SUBGHZ_CHANNEL,
        V2_CHECKIN_FULL,
        V2_CHECKIN_SHORT
    );
}

fn fresh() -> Ap<Fake> {
    Ap::new(Fake {
        clk: 1000,
        radio_baud: 115200,
        ..Default::default()
    })
}

fn show_ap(t: &Ap<Fake>) {
    let a = &t.ap_info;
    println!(
        "ap online={} state={} type={:02x} version={:04x} channel={} mac={} power={} pending={} nop={} caps={:04x} link={} activity={} tx={} rx={}",
        a.is_online as u8,
        a.state,
        a.r#type,
        a.version,
        a.channel,
        hex(&a.mac),
        a.power,
        a.pending_buffer,
        a.nop,
        a.caps,
        if t.radio_transport == RadioTransport::V2 {
            "v2"
        } else {
            "legacy"
        },
        t.last_ap_activity,
        t.radio_tx_frames,
        t.radio_rx_frames
    );
}

fn main() {
    std::panic::set_hook(Box::new(|i| {
        if !i.payload().is::<Stop>() {
            eprintln!("{i}");
        }
    }));
    let mut t = fresh();
    for l in std::io::stdin().lock().lines() {
        let l = l.unwrap();
        let a: Vec<&str> = l.split_whitespace().collect();
        let n = |i: usize| a[i].parse::<u64>().unwrap();
        match a.first().copied() {
            Some("crc") => println!("{:04x}", v2_crc16(&unhex(a[1]))),
            Some("enc") => println!("{}", hex(&v2_cobs_encode(&unhex(a[1])))),
            Some("dec") => {
                let mut d = vec![0u8; n(2) as usize];
                match v2_cobs_decode(&unhex(a[1]), &mut d) {
                    Some(k) => println!("{k} {}", hex(&d[..k])),
                    None => println!("-1"),
                }
            }
            Some("build") => {
                let w = v2_build_frame(n(1) as u8, n(2) as u8, n(3) as u8, &unhex(a[4]));
                println!("{} {}", w.len(), hex(&w));
            }
            Some("check") => println!("{}", v2_check_frame(&unhex(a[1])) as u8),
            Some("layout") => layout(),
            Some("consts") => consts(),
            Some("reset") => {
                let c6 = std::mem::take(&mut t.io.c6);
                t = fresh();
                t.io.c6 = c6;
                t.radio_transport = RadioTransport::V2;
                t.reader_running = true;
                t.io.port_baud = V2_BAUD;
                t.io.radio_baud = V2_BAUD;
                println!("reset");
            }
            Some("boot") => println!("boot"),
            Some("rb") => t.io.radio_baud = n(1) as u32,
            Some("c6") => t.io.c6.on = true,
            Some("c6set") => {
                let c6 = &mut t.io.c6;
                let v = |i: usize| a.get(i).map_or(0, |s| s.parse::<u32>().unwrap());
                match a[1] {
                    "caps" => c6.caps = v(2) as u16,
                    "delay" => c6.delay = v(2),
                    "deaf" => (c6.deaf_from, c6.deaf_to) = (v(2), v(3)),
                    "drophello" => c6.drop_hello = v(2),
                    "crc" => (c6.crc_errors, c6.overflows) = (v(2) as u16, v(3) as u16),
                    "sch" => c6.sch = v(2) != 0,
                    "v2" => {
                        c6.v2 = true;
                        c6.baud = V2_BAUD;
                        c6.last_frame_ms = t.io.clk;
                    }
                    _ => {}
                }
            }
            Some("reply") => {
                let (k, d, ty, f, p) = (
                    n(1) as usize,
                    n(2) as u32,
                    n(3) as u8,
                    n(5) as u8,
                    unhex(a[6]),
                );
                let baud = t.io.radio_baud;
                let s = if a[4] == "w" {
                    Sched {
                        k,
                        delay: d,
                        bytes: p,
                        wait_seq: Some((ty, f)),
                        baud,
                    }
                } else {
                    Sched {
                        k,
                        delay: d,
                        bytes: v2_build_frame(ty, n(4) as u8, f, &p),
                        wait_seq: None,
                        baud,
                    }
                };
                t.io.replies.push(s);
            }
            Some("replyraw") => {
                let baud = t.io.radio_baud;
                t.io.replies.push(Sched {
                    k: n(1) as usize,
                    delay: n(2) as u32,
                    bytes: unhex(a[3]),
                    wait_seq: None,
                    baud,
                });
            }
            Some("feed") => {
                let w = v2_build_frame(n(2) as u8, n(3) as u8, n(4) as u8, &unhex(a[5]));
                let baud = t.io.radio_baud;
                t.io.schedule(n(1) as u32, &w, baud);
            }
            Some("feedraw") => {
                let baud = t.io.radio_baud;
                t.io.schedule(n(1) as u32, &unhex(a[2]), baud);
            }
            Some("idle") => {
                for _ in 0..n(1) {
                    t.task_delay(1);
                }
            }
            Some("request") => {
                let (ok, ty, resp) = t.v2_request(n(1) as u8, &unhex(a[2]));
                println!("ret {} {ty} {} t={}", ok as u8, hex(&resp), t.io.clk);
            }
            Some("block") => {
                let c = t.v2_send_block(&unhex(a[4]), n(1), n(2) as u32, n(3) as u32);
                println!("ret {c} t={}", t.io.clk);
            }
            Some("ping") => {
                let ok = t.v2_ping();
                println!("ret {} t={}", ok as u8, t.io.clk);
            }
            Some("info") => {
                let ok = t.v2_request_info();
                println!("ret {} t={}", ok as u8, t.io.clk);
            }
            Some("scp") => {
                let ok = t.v2_set_channel_power(SetChannelPower {
                    channel: n(1) as u8,
                    power: n(2) as u8,
                });
                println!("ret {} t={}", ok as u8, t.io.clk);
            }
            Some(op @ ("avail" | "cancel")) => {
                let mut pd = PendingData {
                    targetMac: unhex(a[1]).try_into().unwrap(),
                    ..Default::default()
                };
                let ok = if op == "avail" {
                    pd.availdatainfo = AvailDataInfo {
                        dataVer: n(2),
                        dataSize: n(3) as u32,
                        dataType: n(4) as u8,
                        dataTypeArgument: n(5) as u8,
                        nextCheckIn: n(6) as u16,
                    };
                    pd.attemptsLeft = n(7) as u16;
                    t.v2_send_data_avail(&pd)
                } else {
                    t.v2_cancel_pending(&pd)
                };
                println!("ret {} t={}", ok as u8, t.io.clk);
            }
            Some("online") => {
                let ok = t.bring_ap_online(AP_STATE_ONLINE);
                println!("ret {} t={}", ok as u8, t.io.clk);
            }
            Some("aptask") => {
                t.io.until = n(1) as u32;
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| t.ap_task()));
                assert!(r.is_err_and(|p| p.is::<Stop>()));
                t.io.until = 0;
                println!("stopped t={}", t.io.clk);
            }
            Some("ap") => show_ap(&t),
            _ => {}
        }
    }
}
