//! Sends one test image to one tag through a real ESP32-C6 radio, as OpenEPaperLink's
//! `prepareDataAvail` (`newproto.cpp:247-347`) + `processBlockRequest` (`:467-513`) do, and logs
//! the transfer. `c6_image <port> <tag mac as printed, 16 hex> <hw type hex> <seconds>`
// ponytail: hardware test only; newproto.rs (queue, tag db, retries, idle offers) replaces it in
// the agent. Nothing here is sent that the reference would not send.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::rc::Rc;
use std::time::{Duration, Instant};

use mc_oepl::contentmanager::draw_new;
use mc_oepl::makeimage::Sprite;
use mc_oepl::radio_v2::V2_BLOCK_SIZE;
use mc_oepl::radiotransport::{AvailDataInfo, Event, Io, PendingData};
use mc_oepl::serialap::Ap;
use mc_oepl::tag_db::TagRecord;

struct Port {
    port: Box<dyn serialport::SerialPort>,
    rx: VecDeque<u8>,
    t0: Instant,
    events: Rc<RefCell<VecDeque<Event>>>,
}

impl Io for Port {
    fn write(&mut self, wire: &[u8]) {
        self.port.write_all(wire).expect("serial write");
    }
    fn available(&mut self) -> bool {
        if self.rx.is_empty() {
            let n = self.port.bytes_to_read().expect("bytes_to_read") as usize;
            if n > 0 {
                let mut b = vec![0; n];
                let got = self.port.read(&mut b).expect("serial read");
                self.rx.extend(&b[..got]);
            }
        }
        !self.rx.is_empty()
    }
    fn read(&mut self) -> u8 {
        self.rx.pop_front().expect("read without available")
    }
    fn begin(&mut self, baud: u32) {
        self.set_baud(baud);
    }
    fn set_baud(&mut self, baud: u32) {
        self.port.set_baud_rate(baud).expect("set baud");
    }
    fn flush(&mut self) {
        self.port.flush().expect("flush");
    }
    fn millis(&mut self) -> u32 {
        self.t0.elapsed().as_millis() as u32
    }
    fn delay(&mut self, ms: u32) {
        std::thread::sleep(Duration::from_millis(ms.into()));
    }
    fn log(&mut self, text: &[u8]) {
        print!("{}", String::from_utf8_lossy(text));
    }
    fn add_rx_queue(&mut self, event: Event) {
        self.events.borrow_mut().push_back(event);
    }
    fn ap_state(&mut self, _: bool, _: u8) {}
    fn refresh_all_pending(&mut self) {}
    fn allow_list_macs(&mut self) -> Vec<[u8; 8]> {
        Vec::new()
    }
    fn ws_err(&mut self, text: &str) {
        println!("ws_err {text}");
    }
}

/// A test card: a black frame, a black bar across the top, a checker block bottom right.
fn test_sprite(w: u16, h: u16) -> Sprite {
    let mut px = vec![0xFFFFu16; w as usize * h as usize];
    for y in 0..h {
        for x in 0..w {
            let frame = x < 4 || y < 4 || x >= w - 4 || y >= h - 4;
            let bar = y >= 16 && y < 40 && x >= 16 && x < w - 16;
            let checker = x >= w / 2
                && y >= h / 2 + 8
                && y < h - 12
                && x < w - 12
                && ((x / 8 + y / 8) % 2 == 0);
            if frame || bar || checker {
                px[y as usize * w as usize + x as usize] = 0x0000;
            }
        }
    }
    Sprite {
        width: w,
        height: h,
        px,
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (path, mac_hex, hw, secs) = (
        &a[0],
        &a[1],
        u16::from_str_radix(&a[2], 16).unwrap(),
        a[3].parse::<u64>().unwrap(),
    );
    // "%02X" of dst[7]..dst[0] (`newproto.cpp:338`): the printed MAC is the bytes reversed
    let mut mac = [0u8; 8];
    for i in 0..8 {
        mac[7 - i] = u8::from_str_radix(&mac_hex[i * 2..i * 2 + 2], 16).unwrap();
    }
    let events = Rc::new(RefCell::new(VecDeque::new()));
    let port = serialport::new(path, 115200)
        .timeout(Duration::from_millis(10))
        .open()
        .expect("open port");
    let mut ap = Ap::new(Port {
        port,
        rx: VecDeque::new(),
        t0: Instant::now(),
        events: events.clone(),
    });
    if !ap.bring_ap_online(mc_oepl::serialap::AP_STATE_ONLINE) {
        println!("radio not online");
        std::process::exit(1);
    }

    let mut tag = TagRecord {
        mac,
        hw_type: hw,
        ..Default::default()
    };
    let mut drawn: Option<(Vec<u8>, PendingData)> = None;
    let deadline = Instant::now() + Duration::from_secs(secs);
    let mut last_ping = Instant::now();
    while Instant::now() < deadline {
        if last_ping.elapsed() >= Duration::from_secs(1) {
            last_ping = Instant::now();
            ap.send_ping();
        }
        ap.task_delay(20);
        loop {
            let next = events.borrow_mut().pop_front();
            let Some(ev) = next else { break };
            match ev {
                Event::Adr { src, adr } if src == mac => {
                    // `AvailDataReq` (`oepl-proto.h:74-85`): tagSoftwareVersion at 10-11
                    tag.tag_software_version = u16::from_le_bytes([adr[10], adr[11]]);
                    println!(
                        "checkin hw 0x{:02X} sw 0x{:04X} bat {} mV",
                        adr[6],
                        tag.tag_software_version,
                        u16::from_le_bytes([adr[4], adr[5]])
                    );
                    if drawn.is_none() {
                        let hwd = mc_oepl::tag_db::get_hw_type(&mut ap.io, hw);
                        let now = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap()
                            .as_secs() as i64;
                        let d = draw_new(
                            &mut ap.io,
                            &mut tag,
                            &test_sprite(hwd.width, hwd.height),
                            0,
                            now,
                        )
                        .expect("tag type");
                        // `pending.availdatainfo.dataVer = *((uint64_t*)md5bytes)` (`:330`)
                        let md5 = md5_of(&d.file);
                        let pending = PendingData {
                            availdatainfo: AvailDataInfo {
                                dataVer: u64::from_le_bytes(md5[..8].try_into().unwrap()),
                                dataSize: d.file.len() as u32,
                                dataType: d.data_type,
                                dataTypeArgument: d.data_type_arg,
                                nextCheckIn: 0,
                            },
                            attemptsLeft: 20, // MAX_XFER_ATTEMPTS (`settings.h:16`)
                            targetMac: mac,
                        };
                        println!(
                            "image {} bytes, type 0x{:02X}, ver {:016X}",
                            d.file.len(),
                            d.data_type,
                            pending.availdatainfo.dataVer
                        );
                        drawn = Some((d.file, pending));
                    }
                    let (_, p) = drawn.as_ref().unwrap();
                    let ok = ap.v2_send_data_avail(p);
                    println!("SET_PENDING {}", if ok { "ok" } else { "refused" });
                }
                Event::Rqb { ver, block_id, src } if src == mac => {
                    let Some((file, _)) = drawn.as_ref() else {
                        continue;
                    };
                    // `processBlockRequest` (`:497-504`)
                    let total = file.len().div_ceil(V2_BLOCK_SIZE as usize);
                    let b = (block_id as usize).min(total - 1);
                    let off = b * V2_BLOCK_SIZE as usize;
                    let len = (file.len() - off).min(V2_BLOCK_SIZE as usize);
                    let file = file.clone();
                    let sum =
                        ap.v2_send_block(&file[off..off + len], ver, off as u32, file.len() as u32);
                    println!("block {b}/{total} len {len} checksum {sum}");
                }
                Event::Xfc { src } if src == mac => {
                    println!("XFER COMPLETE");
                    return;
                }
                Event::Xto { src } if src == mac => println!("xfer timeout"),
                _ => {}
            }
        }
    }
    println!("deadline");
}

fn md5_of(data: &[u8]) -> [u8; 16] {
    use md5::{Digest, Md5};
    Md5::digest(data).into()
}
