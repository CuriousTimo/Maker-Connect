//! `ESP32_AP-Flasher/include/radiotransport.h` (OpenEPaperLink `fb76dc8`): what the transports
//! hand to the rest of the AP, and the AP's side of the world behind `Io`.

/// The serial port, the clock, and the calls out of the ported files into parts of the AP that are
/// not ported here (web UI, `newproto.cpp`, `tag_db.cpp`).
pub trait Io {
    /// `AP_SERIAL_PORT.write` / `.print` (`radiotransport.h:13`)
    fn write(&mut self, wire: &[u8]);
    fn available(&mut self) -> bool;
    fn read(&mut self) -> u8;
    /// `AP_SERIAL_PORT.begin(baud, SERIAL_8N1, ...)` (`serialap.cpp:320`)
    fn begin(&mut self, baud: u32);
    /// `AP_SERIAL_PORT.updateBaudRate(baud)`
    fn set_baud(&mut self, baud: u32);
    /// `AP_SERIAL_PORT.flush()`: wait until everything written has left
    fn flush(&mut self);
    fn millis(&mut self) -> u32;
    /// One millisecond of `vTaskDelay`; the reader task's pass after it is the caller's
    fn delay(&mut self, ms: u32);
    /// `Serial.print`/`Serial.printf`/`Serial.write` (the AP's log port, not the radio).
    fn log(&mut self, text: &[u8]);
    /// `addRXQueue` (`serialap.cpp:212-222`): a message from the radio for `rxCmdProcessor`.
    fn add_rx_queue(&mut self, event: Event);
    /// `setAPstate` -> `wsSendSysteminfo()` (`serialap.cpp:125`): the AP state changed.
    fn ap_state(&mut self, is_online: bool, state: u8);
    /// `refreshAllPending()` (`newproto.cpp`, not ported here)
    fn refresh_all_pending(&mut self);
    /// The MACs `sendAllowList` takes from `tagDB`: every record with `version == 0`
    /// (`v2transport.cpp:430-435`; `tag_db.cpp`, not ported here).
    fn allow_list_macs(&mut self) -> Vec<[u8; 8]>;
    /// `wsErr(...)` (`web.cpp`, not ported here)
    fn ws_err(&mut self, text: &str);
}

/// What the transports hand to `addRXQueue`: the `RX_CMD_*` (`radiotransport.h:16-24`) with the
/// fields of its `esp*` struct (`oepl-esp-ap-proto.h`). The 1-byte `checksum` (`addCRC`) of those
/// structs is in-process only and not kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// `RX_CMD_RQB`, `struct espBlockRequest`: `ver`, `blockId`, `src`
    Rqb {
        ver: u64,
        block_id: u8,
        src: [u8; 8],
    },
    /// `RX_CMD_ADR`, `struct espAvailDataReq`: `src`, `adr` (`struct AvailDataReq`, 21 bytes)
    Adr { src: [u8; 8], adr: [u8; 21] },
    /// `RX_CMD_XFC`, `struct espXferComplete`
    Xfc { src: [u8; 8] },
    /// `RX_CMD_XTO`, `struct espXferComplete`
    Xto { src: [u8; 8] },
    /// `RX_CMD_RDY`, no data (`RDY>`, `legacytransport.cpp:434-436`)
    Rdy,
    /// `RX_CMD_RSET`, no data (`RES>`, `legacytransport.cpp:399-401`)
    Rset,
    /// `RX_CMD_TRD`, `struct espTagReturnData`: `src`, `len`, the first `len` bytes of `returnData`
    Trd {
        src: [u8; 8],
        len: u8,
        data: Vec<u8>,
    },
    /// `RX_CMD_PRELOAD`, `struct espBlockRequest`: `src`, `ver` (`v2transport.cpp:377-381`)
    Preload { src: [u8; 8], ver: u64 },
    /// `RX_CMD_BLS`, `struct v2BlockServed`
    Bls(crate::radio_v2::V2BlockServed),
}

/// `struct AvailDataInfo` (`oepl-proto.h:111-118`), the fields the transports read
#[allow(non_snake_case)]
#[derive(Clone, Copy, Debug, Default)]
pub struct AvailDataInfo {
    pub dataVer: u64,
    pub dataSize: u32,
    pub dataType: u8,
    pub dataTypeArgument: u8,
    pub nextCheckIn: u16,
}

/// `struct pendingData` (`oepl-proto.h:120-124`)
#[allow(non_snake_case)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PendingData {
    pub availdatainfo: AvailDataInfo,
    pub attemptsLeft: u16,
    pub targetMac: [u8; 8],
}

/// `struct espSetChannelPower` (`oepl-esp-ap-proto.h:17-24`), built without `HAS_SUBGHZ`
#[derive(Clone, Copy, Debug)]
pub struct SetChannelPower {
    pub channel: u8,
    pub power: u8,
}

/// `DATATYPE_NOUPDATE` (`oepl-definitions.h:129`)
pub const DATATYPE_NOUPDATE: u8 = 0;
/// `ESP32_C6` (`oepl-definitions.h:96`)
pub const ESP32_C6: u8 = 0xC6;
