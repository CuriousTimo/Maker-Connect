//! The port's side of `scripts/oepl-audit-check.py`: the same script language and output as
//! `scripts/oepl/harness.cpp`, which runs OpenEPaperLink's own `v2transport.cpp`. The fake radio:
//! its answers are scheduled per frame we write; the clock moves only in `delay`.

use std::io::BufRead;

use mc_oepl::radio_v2::*;
use mc_oepl::v2transport::{Event, Io, V2Transport};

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
}

#[derive(Default)]
struct Fake {
    clk: u32,
    writes: usize,
    replies: Vec<Sched>,
    line: Vec<(u32, u8)>,
    line_at: usize,
}

impl Fake {
    fn schedule(&mut self, delay: u32, b: &[u8]) {
        let at = self.clk + delay;
        self.line.extend(b.iter().map(|&c| (at, c)));
    }
}

impl Io for Fake {
    fn write(&mut self, wire: &[u8]) {
        self.writes += 1;
        println!("w {} t={} {}", self.writes, self.clk, hex(wire));
        let mut raw = [0u8; V2_MAX_FRAME_RAW];
        let seq = match v2_cobs_decode(&wire[..wire.len() - 1], &mut raw) {
            Some(n) if n >= 3 => raw[1],
            _ => 0,
        };
        let due: Vec<(u32, Vec<u8>)> = self
            .replies
            .iter()
            .filter(|r| r.k == self.writes)
            .map(|r| {
                let b = match r.wait_seq {
                    Some((t, f)) => v2_build_frame(t, seq, f, &r.bytes),
                    None => r.bytes.clone(),
                };
                (r.delay, b)
            })
            .collect();
        for (d, b) in due {
            self.schedule(d, &b);
        }
    }
    fn available(&mut self) -> bool {
        self.line_at < self.line.len() && self.line[self.line_at].0 <= self.clk
    }
    fn read(&mut self) -> u8 {
        self.line_at += 1;
        self.line[self.line_at - 1].1
    }
    fn millis(&mut self) -> u32 {
        self.clk
    }
    fn delay(&mut self, ms: u32) {
        self.clk += ms;
    }
    fn log(&mut self, text: &[u8]) {
        let s = String::from_utf8_lossy(text)
            .replace('\r', "\\r")
            .replace('\n', "\\n");
        println!("log {s}");
    }
    fn add_rx_queue(&mut self, e: Event) {
        match e {
            Event::Adr { src, adr } => println!("ev ADR src={} adr={}", hex(&src), hex(&adr)),
            Event::Rqb { ver, block_id, src } => {
                println!("ev RQB ver={ver} blockId={block_id} src={}", hex(&src))
            }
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
        }
    }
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

fn fresh() -> V2Transport<Fake> {
    V2Transport::new(Fake {
        clk: 1000,
        ..Default::default()
    })
}

fn main() {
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
                t = fresh();
                println!("reset");
            }
            Some("reply") => {
                let (k, d, ty, f, p) = (
                    n(1) as usize,
                    n(2) as u32,
                    n(3) as u8,
                    n(5) as u8,
                    unhex(a[6]),
                );
                let s = if a[4] == "w" {
                    Sched {
                        k,
                        delay: d,
                        bytes: p,
                        wait_seq: Some((ty, f)),
                    }
                } else {
                    Sched {
                        k,
                        delay: d,
                        bytes: v2_build_frame(ty, n(4) as u8, f, &p),
                        wait_seq: None,
                    }
                };
                t.io.replies.push(s);
            }
            Some("replyraw") => {
                let s = Sched {
                    k: n(1) as usize,
                    delay: n(2) as u32,
                    bytes: unhex(a[3]),
                    wait_seq: None,
                };
                t.io.replies.push(s);
            }
            Some("feed") => {
                let w = v2_build_frame(n(2) as u8, n(3) as u8, n(4) as u8, &unhex(a[5]));
                t.io.schedule(n(1) as u32, &w);
            }
            Some("feedraw") => t.io.schedule(n(1) as u32, &unhex(a[2])),
            Some("idle") => {
                for _ in 0..n(1) {
                    t.io.delay(1);
                    t.poll();
                }
            }
            Some("request") => {
                let (ok, ty, resp) = t.request(n(1) as u8, &unhex(a[2]));
                println!("ret {} {ty} {} t={}", ok as u8, hex(&resp), t.io.clk);
            }
            Some("block") => {
                let c = t.send_block(&unhex(a[4]), n(1), n(2) as u32, n(3) as u32);
                println!("ret {c} t={}", t.io.clk);
            }
            _ => {}
        }
    }
}
