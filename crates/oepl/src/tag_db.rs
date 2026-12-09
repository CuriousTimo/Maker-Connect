//! `ESP32_AP-Flasher/src/tag_db.cpp` and `include/tag_db.h` (OpenEPaperLink `fb76dc8`): the tag
//! records and the tag types.
//!
//! Ported: `class tagRecord` (the fields this port reads), `struct HwType`, `struct Color`,
//! `findByMAC`, `addRecord`, `clearPending`, `mac2hex`, `getHwType`, and of `initAPconfig` the
//! defaults without an `apconfig.json` (`:389-397`).
//! Not ported: saving and loading the database, `deleteRecord`, the web UI's JSON, `varDB`.
//!
//! Ours: the tag type files are the reference's own `resources/tagtypes/{57,58,69}.json`, copied
//! unchanged into `crates/oepl/tagtypes` and built into the program, instead of a file system.

use crate::radiotransport::Io;

/// `struct Color` (`tag_db.h:154-158`)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

/// `struct HwType` (`tag_db.h:161-173`)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HwType {
    pub id: u16,
    pub width: u16,
    pub height: u16,
    pub rotatebuffer: u8,
    pub bpp: u8,
    pub shortlut: u8,
    pub zlib: u8,
    pub g5: u8,
    pub highlight_color: u16,
    pub colortable: Vec<Color>,
    /// "the colour each colortable entry stands for, when that differs (empty: the same)"
    pub nominal: Vec<Color>,
}

/// `class tagRecord` (`tag_db.h:18-65`), the fields newproto and drawNew use; `tagRecord()`
/// (`:20`) zeroes them all.
#[derive(Clone, Debug, Default)]
pub struct TagRecord {
    pub mac: [u8; 8],
    pub version: u8,
    pub lastseen: u32,
    pub nextupdate: u32,
    pub content_mode: u8,
    pub pending_count: u16,
    pub md5: [u8; 16],
    pub expected_next_checkin: u32,
    pub lqi: u8,
    pub rssi: i8,
    pub temperature: i8,
    pub battery_mv: u16,
    pub hw_type: u16,
    pub wakeup_reason: u8,
    pub capabilities: u8,
    pub lastfullupdate: u32,
    pub pending_idle: u16,
    pub rotate: u8,
    pub lut: u8,
    pub tag_software_version: u16,
    pub current_channel: u8,
    pub invert: u8,
    pub update_count: u32,
    pub update_last: u32,
    pub data_type: u8,
    pub image_data_type: u8,
    pub filename: String,
    pub data: Option<Vec<u8>>,
    pub len: u32,
}

/// The fields of `struct Config` (`tag_db.h:108-150`) newproto reads, with `initAPconfig`'s
/// defaults when there is no `apconfig.json` (`tag_db.cpp:385-397`)
#[derive(Clone, Copy, Debug)]
pub struct TagConfig {
    pub maxsleep: u8,
    pub stopsleep: u8,
    pub preview: u8,
}

impl Default for TagConfig {
    fn default() -> Self {
        Self {
            maxsleep: 10,
            stopsleep: 1,
            preview: 1,
        }
    }
}

/// `mac2hex` (`tag_db.cpp:120-123`)
pub fn mac2hex(mac: &[u8; 8]) -> String {
    mac.iter().rev().map(|b| format!("{b:02X}")).collect()
}

/// The tag type files (`/tagtypes/%02X.json`, `tag_db.cpp:484`)
fn tagtype_file(id: u16) -> Option<&'static str> {
    match id {
        0x57 => Some(include_str!("../tagtypes/57.json")),
        0x58 => Some(include_str!("../tagtypes/58.json")),
        0x69 => Some(include_str!("../tagtypes/69.json")),
        _ => None,
    }
}

/// An ArduinoJson `doc[key]` read into an unsigned integer type: 0 when absent or not such a number
fn as_uint<T: TryFrom<u64> + Default>(v: &serde_json::Value) -> T {
    v.as_u64()
        .and_then(|n| T::try_from(n).ok())
        .unwrap_or_default()
}

/// `strtol(s, nullptr, 16)` cast to `uint8_t`: the leading hex digits
fn strtol16_u8(s: &str) -> u8 {
    let s = s.trim_start();
    let digits: String = s.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
    i64::from_str_radix(&digits, 16).unwrap_or(0) as u8
}

/// `getHwType` (`tag_db.cpp:473-541`) without its cache: `{0, ...}` (bpp 0) when there is no file
/// or the JSON does not parse.
pub fn get_hw_type(io: &mut impl Io, id: u16) -> HwType {
    let filename = if id > 0xFF {
        format!("/tagtypes/{id:04X}.json")
    } else {
        format!("/tagtypes/{id:02X}.json")
    };
    io.log(format!("read {filename}\r\n").as_bytes());
    let Some(text) = tagtype_file(id) else {
        return HwType::default();
    };
    let doc: serde_json::Value = match serde_json::from_str(text) {
        Ok(d) => d,
        Err(e) => {
            io.log(format!("json error in {filename}\r\n{e}\r\n").as_bytes());
            return HwType::default();
        }
    };
    let hex = |k: &str| doc[k].as_str().map_or(0, strtol16_u8);
    let colortable = doc["colortable"]
        .as_object()
        .map(|t| {
            t.values()
                .map(|c| Color {
                    r: as_uint(&c[0]),
                    g: as_uint(&c[1]),
                    b: as_uint(&c[2]),
                })
                .collect()
        })
        .unwrap_or_default();
    HwType {
        id,
        width: as_uint(&doc["width"]),
        height: as_uint(&doc["height"]),
        rotatebuffer: as_uint(&doc["rotatebuffer"]),
        bpp: as_uint(&doc["bpp"]),
        shortlut: as_uint(&doc["shortlut"]),
        zlib: hex("zlib_compression"),
        g5: hex("g5_compression"),
        highlight_color: doc["highlight_color"]
            .as_u64()
            .and_then(|n| u16::try_from(n).ok())
            .unwrap_or(2),
        colortable,
        nominal: Vec::new(),
    }
}

/// `clearPending` (`tag_db.cpp:366-370`): the filename and the data go (`releaseData`, `:61-66`)
pub fn clear_pending(t: &mut TagRecord) {
    t.filename.clear();
    t.data = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_types() {
        struct N;
        impl Io for N {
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
            fn millis(&mut self) -> u32 {
                0
            }
            fn delay(&mut self, _: u32) {}
            fn log(&mut self, _: &[u8]) {}
            fn add_rx_queue(&mut self, _: crate::radiotransport::Event) {}
            fn ap_state(&mut self, _: bool, _: u8) {}
            fn refresh_all_pending(&mut self) {}
            fn ws_err(&mut self, _: &str) {}
            fn allow_list_macs(&mut self) -> Vec<[u8; 8]> {
                Vec::new()
            }
        }
        let t = get_hw_type(&mut N, 0x57);
        assert_eq!(
            (t.width, t.height, t.rotatebuffer, t.bpp, t.shortlut, t.zlib),
            (200, 200, 1, 2, 2, 0x27)
        );
        assert_eq!(t.colortable[2], Color { r: 255, g: 0, b: 0 });
        assert_eq!(t.highlight_color, 2);
        let t = get_hw_type(&mut N, 0x69);
        assert_eq!(
            (t.width, t.height, t.bpp, t.colortable.len()),
            (250, 136, 1, 2)
        );
        assert_eq!(get_hw_type(&mut N, 0x58).colortable.len(), 3);
        assert_eq!(get_hw_type(&mut N, 0x12).bpp, 0);
        assert_eq!(mac2hex(&[1, 2, 3, 4, 5, 6, 7, 8]), "0807060504030201");
    }
}
