//! The port's side of the image proof (`scripts/oepl-image-check.py`, `docs/audits/oepl-tags.md`):
//! the same input and output as `scripts/oepl/image.cpp`, which runs OpenEPaperLink's own
//! `makeimage.cpp` and miniz-oepl. CC BY-NC-SA 4.0, as the crate.

use std::io::Read;

use mc_oepl::contentmanager::draw_new;
use mc_oepl::makeimage::Sprite;
use mc_oepl::radiotransport::{Event, Io};
use mc_oepl::tag_db::TagRecord;

struct Log;

impl Io for Log {
    fn write(&mut self, _: &[u8]) {}
    fn available(&mut self) -> bool {
        false
    }
    fn read(&mut self) -> u8 {
        0
    }
    fn begin(&mut self, _: u32) {}
    fn set_baud(&mut self, _: u32) {}
    fn flush(&mut self) {}
    /// the harness's clock stands still
    fn millis(&mut self) -> u32 {
        0
    }
    fn delay(&mut self, _: u32) {}
    fn log(&mut self, text: &[u8]) {
        let mut e = String::new();
        for &c in text {
            match c {
                b'\r' => e.push_str("\\r"),
                b'\n' => e.push_str("\\n"),
                0x20..=0x7E if c != b'\\' => e.push(c as char),
                _ => e.push_str(&format!("\\x{c:02x}")),
            }
        }
        println!("log {e}");
    }
    fn add_rx_queue(&mut self, _: Event) {}
    fn ap_state(&mut self, _: bool, _: u8) {}
    fn refresh_all_pending(&mut self) {}
    fn allow_list_macs(&mut self) -> Vec<[u8; 8]> {
        Vec::new()
    }
    fn ws_err(&mut self, _: &str) {}
}

fn main() {
    let mut s = String::new();
    std::io::stdin().read_to_string(&mut s).unwrap();
    let a: Vec<&str> = s.split_whitespace().collect();
    let n = |i: usize| a[i].parse::<i64>().unwrap();
    let (w, h) = (n(7) as u16, n(8) as u16);
    let cfg: serde_json::Value = serde_json::from_str(a[9]).unwrap_or_default();
    let px = a[10..10 + w as usize * h as usize]
        .iter()
        .map(|p| u16::from_str_radix(p, 16).unwrap())
        .collect();
    let mut t = TagRecord {
        hw_type: n(0) as u16,
        tag_software_version: n(1) as u16,
        invert: n(2) as u8,
        rotate: n(3) as u8,
        lut: n(4) as u8,
        lastfullupdate: n(5) as u32,
        ..Default::default()
    };
    // `cfgobj["dither"]` as ArduinoJson 7.4.3 reads it into a uint8_t
    let dither = match &cfg["dither"] {
        serde_json::Value::Number(v) => v.as_u64().unwrap_or(0) as u8,
        serde_json::Value::String(v) => v.parse::<u8>().unwrap_or(0),
        _ => 0,
    };
    let spr = Sprite {
        width: w,
        height: h,
        px,
    };
    let mut file = Vec::new();
    if let Some(d) = draw_new(&mut Log, &mut t, &spr, dither, n(6)) {
        println!(
            "datatype {:02x} arg {:02x} nextupdate {} lastfullupdate {}",
            d.data_type, d.data_type_arg, t.nextupdate, t.lastfullupdate
        );
        file = d.file;
    }
    print!("file ");
    for b in file {
        print!("{b:02x}");
    }
    println!();
}
