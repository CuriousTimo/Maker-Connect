//! `mc-oepl <port>`: the port's own `ap_task` against an ESP32-C6 radio on a serial port, started
//! by the Maker Connect agent (`docs/design/prusa-sdk-extension.md`, part 15). CC BY-NC-SA 4.0, as
//! the crate.
//!
//! **Ours, between the agent and this program only** (nothing of it reaches the radio): stdout has
//! one JSON line per `setAPstate` (`{"ap_state": {"online": .., "state": ..}}`, `Io::ap_state`) and
//! per `addRXQueue` (`{"event": "<Debug>"}`), or `{"error": ".."}` when the serial port fails, after
//! which it exits 1. The AP's log goes to stderr. Its stdin closing (the agent gone) ends it.
//!
//! stdin: `{"image": {"mac": "<16 hex, as printed>", "w": .., "h": .., "px": "<hex, RGB565 LE>"}}`,
//! a picture for that tag. At its next check-in it is drawn (`drawNew`), offered
//! (`prepareDataAvail` `newproto.cpp:247-347`), its blocks sent (`processBlockRequest` `:467-513`),
//! as the test program `c6_image` that both 0x58 tags showed (commit 1db7637); then stdout
//! `{"xfer": {"mac": .., "ok": true}}` (`XFER_COMPLETE`), or `false` when its tag type is not known.
//! After `XFER_TIMEOUT` it is offered again at the next check-in.
//! The bytes to the radio are only the port's (`docs/audits/oepl-v2-link.md`).

/// The build's stamp, kept in the program's bytes, as `mc-silhouette`'s.
#[used]
static STAMP: &str = concat!(
    "MC-BUILD:",
    env!("MC_VERSION"),
    " ",
    env!("MC_COMMIT"),
    " ",
    env!("MC_BUILT"),
    "\n"
);

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, Read, Write};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use mc_oepl::contentmanager::draw_new;
use mc_oepl::makeimage::Sprite;
use mc_oepl::radio_v2::V2_BLOCK_SIZE;
use mc_oepl::radiotransport::{AvailDataInfo, Event, Io, PendingData};
use mc_oepl::serialap::Ap;
use mc_oepl::tag_db::TagRecord;

fn out(v: serde_json::Value) {
    let mut o = std::io::stdout().lock();
    let _ = writeln!(o, "{v}");
    let _ = o.flush();
}

/// A serial error ends the program: `{"error"}`, exit 1 (the agent starts it again).
fn fail(what: &str, e: impl std::fmt::Display) -> ! {
    out(serde_json::json!({ "error": format!("{what}: {e}") }));
    std::process::exit(1);
}

struct Port {
    port: Box<dyn serialport::SerialPort>,
    rx: VecDeque<u8>,
    t0: Instant,
    events: Rc<RefCell<VecDeque<Event>>>,
}

impl Io for Port {
    fn write(&mut self, wire: &[u8]) {
        if let Err(e) = self.port.write_all(wire) {
            fail("serial write", e);
        }
    }
    fn available(&mut self) -> bool {
        if self.rx.is_empty() {
            let n = self
                .port
                .bytes_to_read()
                .unwrap_or_else(|e| fail("serial", e)) as usize;
            if n > 0 {
                let mut b = vec![0; n];
                let got = self
                    .port
                    .read(&mut b)
                    .unwrap_or_else(|e| fail("serial read", e));
                self.rx.extend(&b[..got]);
            }
        }
        !self.rx.is_empty()
    }
    fn read(&mut self) -> u8 {
        self.rx
            .pop_front()
            .unwrap_or_else(|| fail("serial read", "no byte available"))
    }
    fn begin(&mut self, baud: u32) {
        self.set_baud(baud);
    }
    fn set_baud(&mut self, baud: u32) {
        if let Err(e) = self.port.set_baud_rate(baud) {
            fail("set baud", e);
        }
    }
    fn flush(&mut self) {
        if let Err(e) = self.port.flush() {
            fail("serial flush", e);
        }
    }
    fn millis(&mut self) -> u32 {
        self.t0.elapsed().as_millis() as u32
    }
    fn delay(&mut self, ms: u32) {
        std::thread::sleep(Duration::from_millis(ms.into()));
    }
    fn log(&mut self, text: &[u8]) {
        let _ = std::io::stderr().write_all(text);
    }
    fn add_rx_queue(&mut self, event: Event) {
        out(serde_json::json!({ "event": format!("{event:?}") }));
        self.events.borrow_mut().push_back(event);
    }
    fn ap_state(&mut self, is_online: bool, state: u8) {
        out(serde_json::json!({ "ap_state": { "online": is_online, "state": state } }));
    }
    // ponytail: no tags yet (part 15, step 1): nothing pending, an empty allow list; newproto and
    // tag_db come with the tags.
    fn refresh_all_pending(&mut self) {}
    fn allow_list_macs(&mut self) -> Vec<[u8; 8]> {
        Vec::new()
    }
    fn ws_err(&mut self, text: &str) {
        eprintln!("{text}");
    }
}

/// A picture from stdin, and once drawn, its file and offer.
struct Tag {
    sprite: Sprite,
    drawn: Option<(Vec<u8>, PendingData)>,
}

/// `{"image"}` into (mac, sprite); None when it is not one (ours, the agent's format).
fn image(v: &serde_json::Value) -> Option<([u8; 8], Sprite)> {
    let i = &v["image"];
    let hex = i["mac"].as_str()?;
    let (w, h) = (i["w"].as_u64()? as u16, i["h"].as_u64()? as u16);
    let px = i["px"].as_str()?;
    if hex.len() != 16 || px.len() != w as usize * h as usize * 4 {
        return None;
    }
    // "%02X" of mac[7]..mac[0] (`tag_db.cpp:120-123`): the printed MAC is the bytes reversed
    let mut mac = [0u8; 8];
    for (k, m) in mac.iter_mut().enumerate() {
        *m = u8::from_str_radix(hex.get(14 - k * 2..16 - k * 2)?, 16).ok()?;
    }
    let b = (0..px.len() / 2)
        .map(|k| u8::from_str_radix(px.get(k * 2..k * 2 + 2)?, 16).ok())
        .collect::<Option<Vec<u8>>>()?;
    let px = b
        .chunks(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    Some((
        mac,
        Sprite {
            width: w,
            height: h,
            px,
        },
    ))
}

fn mac_hex(mac: &[u8; 8]) -> String {
    mac.iter().rev().map(|b| format!("{b:02X}")).collect()
}

/// The events of one pass and the pictures that came in, handled as `c6_image` (1db7637).
fn each(
    ap: &mut Ap<Port>,
    events: &Rc<RefCell<VecDeque<Event>>>,
    images: &Receiver<serde_json::Value>,
    tags: &mut HashMap<[u8; 8], Tag>,
) {
    while let Ok(v) = images.try_recv() {
        match image(&v) {
            Some((mac, sprite)) => {
                tags.insert(
                    mac,
                    Tag {
                        sprite,
                        drawn: None,
                    },
                );
            }
            None => eprintln!(
                "not an image: {}",
                v.to_string().chars().take(200).collect::<String>()
            ),
        }
    }
    loop {
        // popped before handling: sending below queues more events (`add_rx_queue`)
        let next = events.borrow_mut().pop_front();
        let Some(ev) = next else { break };
        match ev {
            Event::Adr { src, adr } => {
                let Some(t) = tags.get_mut(&src) else {
                    continue;
                };
                if t.drawn.is_none() {
                    // `AvailDataReq` (`oepl-proto.h:74-85`): hwType at 6, tagSoftwareVersion at 9-10
                    let mut rec = TagRecord {
                        mac: src,
                        hw_type: adr[6].into(),
                        tag_software_version: u16::from_le_bytes([adr[9], adr[10]]),
                        ..Default::default()
                    };
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_secs() as i64);
                    let Some(d) = draw_new(&mut ap.io, &mut rec, &t.sprite, 0, now) else {
                        tags.remove(&src);
                        out(serde_json::json!({ "xfer": { "mac": mac_hex(&src), "ok": false } }));
                        continue;
                    };
                    // `pending.availdatainfo.dataVer = *((uint64_t*)md5bytes)` (`newproto.cpp:330`)
                    let md5: [u8; 16] = {
                        use md5::{Digest, Md5};
                        Md5::digest(&d.file).into()
                    };
                    let pending = PendingData {
                        availdatainfo: AvailDataInfo {
                            dataVer: u64::from_le_bytes(md5[..8].try_into().unwrap()),
                            dataSize: d.file.len() as u32,
                            dataType: d.data_type,
                            dataTypeArgument: d.data_type_arg,
                            nextCheckIn: 0,
                        },
                        attemptsLeft: 20, // MAX_XFER_ATTEMPTS (`settings.h:16`)
                        targetMac: src,
                    };
                    t.drawn = Some((d.file, pending));
                }
                let (_, p) = t.drawn.as_ref().unwrap();
                ap.v2_send_data_avail(p);
            }
            Event::Rqb { ver, block_id, src } => {
                let Some((file, _)) = tags.get(&src).and_then(|t| t.drawn.as_ref()) else {
                    continue;
                };
                // `processBlockRequest` (`newproto.cpp:497-504`)
                let total = file.len().div_ceil(V2_BLOCK_SIZE as usize);
                let b = (block_id as usize).min(total - 1);
                let off = b * V2_BLOCK_SIZE as usize;
                let len = (file.len() - off).min(V2_BLOCK_SIZE as usize);
                let file = file.clone();
                ap.v2_send_block(&file[off..off + len], ver, off as u32, file.len() as u32);
            }
            Event::Xfc { src } => {
                if tags.remove(&src).is_some() {
                    out(serde_json::json!({ "xfer": { "mac": mac_hex(&src), "ok": true } }));
                }
            }
            // ponytail: kept, offered again at the next check-in; the reference's queue, retry
            // counts and idle offers (newproto.rs) come later.
            Event::Xto { src } if tags.contains_key(&src) => {
                eprintln!(
                    "xfer timeout {}, offered again at its next check-in",
                    mac_hex(&src)
                );
            }
            _ => {}
        }
    }
}

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        fail("usage", "mc-oepl <serial port>");
    };
    // Ours: stdin's JSON lines to the AP loop; the agent gone (stdin closed) ends this program.
    let (tx, images) = channel();
    std::thread::spawn(move || {
        for l in std::io::stdin().lock().lines().map_while(Result::ok) {
            if let Ok(v) = serde_json::from_str(&l) {
                let _ = tx.send(v);
            }
        }
        std::process::exit(0);
    });
    // 115200: what every radio starts with (`serialap.cpp:320`), as `examples/c6_live.rs` opens it.
    let port = serialport::new(&path, 115200)
        .timeout(Duration::from_millis(10))
        .open()
        .unwrap_or_else(|e| fail(&path, e));
    let events = Rc::new(RefCell::new(VecDeque::new()));
    let mut tags = HashMap::new();
    let ev = events.clone();
    Ap::new(Port {
        port,
        rx: VecDeque::new(),
        t0: Instant::now(),
        events,
    })
    .ap_task_with(move |ap| each(ap, &ev, &images, &mut tags));
}
