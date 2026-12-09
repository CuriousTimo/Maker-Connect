//! `ESP32_AP-Flasher/src/serialap.cpp` and `include/serialap.h` (OpenEPaperLink `fb76dc8`): the
//! AP state, the start of the link (`bringAPOnline`) and its supervision (`APTask`).
//!
//! Ported: `setAPstate` (without LEDs, web: `Io::ap_state`), `sendChannelPower`, `sendPing`,
//! `sendGetInfo`, `sendHighspeed`, `rxSerialTask` (one pass: `poll`), `startApReader`,
//! `ShowAPInfo`, `apTypeName`, `startFramedLink`, `bringAPOnline`, `APTask`.
//! Not ported (`docs/notes/oepl-reference-notes.md` §1.2): `APTagReset` (no reset or power line:
//! the radio "goes back to ASCII at 115200 baud when it has received no valid frame for 5 s, so a
//! restarted S3 finds it without a reset", `docs/design/radio-protocol-v2.md:47`), flashing,
//! self-test, BLE, LEDs, the AP's screen, segmented tags, `rxSerialTask2` and the modem reset it
//! asks for, `rxCmdProcessor` (the caller's, through `Io::add_rx_queue`).

use crate::legacytransport::Legacy;
use crate::radio_v2::V2_BAUD;
use crate::radiotransport::{ESP32_C6, Io, SetChannelPower};
use crate::v2transport::V2;

// `AP_STATE_*` (`serialap.h:5-12`)
pub const AP_STATE_OFFLINE: u8 = 0;
pub const AP_STATE_ONLINE: u8 = 1;
pub const AP_STATE_FLASHING: u8 = 2;
pub const AP_STATE_WAIT_RESET: u8 = 3;
pub const AP_STATE_REQUIRED_POWER_CYCLE: u8 = 4;
pub const AP_STATE_FAILED: u8 = 5;
pub const AP_STATE_COMING_ONLINE: u8 = 6;
pub const AP_STATE_NORADIO: u8 = 7;

// `TLSR_ZIGBEE_AP`, `TLSR_GFSK_AP`, `SOLUM_SEG_UK` (`oepl-definitions.h:97-98`, `:8`)
const TLSR_ZIGBEE_AP: u8 = 0xF8;
const TLSR_GFSK_AP: u8 = 0xF9;
const SOLUM_SEG_UK: u8 = 0xF0;

/// `struct APInfoS` (`serialap.h:14-29`), built without `HAS_SUBGHZ`
#[derive(Clone, Copy, Debug, Default)]
pub struct ApInfo {
    pub is_online: bool,
    pub state: u8,
    pub r#type: u8,
    pub version: u16,
    pub channel: u8,
    pub mac: [u8; 8],
    pub power: u8,
    pub pending_buffer: u8,
    pub nop: u8,
    /// "protocol v2 capabilities (CAP> in the NFO? answer, HELLO_REPLY)"
    pub caps: u16,
}

/// The fields of `config` (`tag_db.h`) the link reads; defaults as `tag_db.cpp:389`, `:396`
/// without an `apconfig.json`.
#[derive(Clone, Copy, Debug)]
pub struct Config {
    pub led: u8,
    pub lock: u8,
}

impl Default for Config {
    fn default() -> Self {
        Self { led: 255, lock: 0 }
    }
}

/// `radioTransport` (`radiotransport.h:66`): which transport has the line
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RadioTransport {
    /// `legacyTransport` (`legacytransport.cpp:120`)
    Legacy,
    /// `v2Transport` (`v2transport.cpp:99`)
    V2,
}

/// The AP: `serialap.cpp`'s globals and both transports. One owner; the reader task's pass runs in
/// every wait (`task_delay`).
pub struct Ap<I: Io> {
    pub io: I,
    /// `apInfo` (`serialap.cpp:41`)
    pub ap_info: ApInfo,
    /// `curChannel` (`serialap.cpp:34`): `{0, 11, 10}`
    pub cur_channel: SetChannelPower,
    pub config: Config,
    /// `lastAPActivity` (`serialap.cpp:40`)
    pub last_ap_activity: u32,
    /// `radioTxFrames`, `radioRxFrames` (`serialap.cpp:49-50`)
    pub radio_tx_frames: u32,
    pub radio_rx_frames: u32,
    /// `radioLedBrightness`, `radioLock` (`serialap.cpp:35-36`): "config.led as last sent with the channel"
    pub radio_led_brightness: i16,
    pub radio_lock: i16,
    pub radio_transport: RadioTransport,
    /// `apReaderTask != nullptr` (`serialap.cpp:303`)
    pub reader_running: bool,
    pub(crate) legacy: Legacy,
    pub(crate) v2: V2,
}

impl<I: Io> Ap<I> {
    pub fn new(io: I) -> Self {
        Self {
            io,
            ap_info: ApInfo::default(),
            cur_channel: SetChannelPower {
                channel: 11,
                power: 10,
            },
            config: Config::default(),
            last_ap_activity: 0,
            radio_tx_frames: 0,
            radio_rx_frames: 0,
            radio_led_brightness: -1,
            radio_lock: -1,
            radio_transport: RadioTransport::Legacy,
            reader_running: false,
            legacy: Legacy::default(),
            v2: V2::default(),
        }
    }

    /// `vTaskDelay(ms)`; the reader task (`rxSerialTask`) runs its pass after it.
    pub fn task_delay(&mut self, ms: u32) {
        self.io.delay(ms);
        if self.reader_running {
            self.poll();
        }
    }

    /// One pass of `rxSerialTask` (`serialap.cpp:287-295`): `onIdle()`, then `onByte()` for every
    /// byte available.
    pub fn poll(&mut self) {
        match self.radio_transport {
            RadioTransport::Legacy => self.legacy_on_idle(),
            RadioTransport::V2 => self.v2_on_idle(),
        }
        while self.io.available() {
            let c = self.io.read();
            match self.radio_transport {
                RadioTransport::Legacy => self.legacy_on_byte(c),
                RadioTransport::V2 => self.v2_on_byte(c),
            }
        }
    }

    /// `setAPstate` (`serialap.cpp:102-126`) without the LED (`:105-120`)
    pub fn set_ap_state(&mut self, is_online: bool, state: u8) {
        self.ap_info.is_online = is_online;
        self.ap_info.state = state;
        self.io.ap_state(is_online, state);
    }

    // --- the transport behind `radioTransport->` (`radiotransport.h:30-64`) ---

    fn transport_name(&self) -> &'static str {
        match self.radio_transport {
            RadioTransport::Legacy => "legacy",
            RadioTransport::V2 => "v2",
        }
    }
    fn transport_ping(&mut self) -> bool {
        match self.radio_transport {
            RadioTransport::Legacy => self.legacy_ping(),
            RadioTransport::V2 => self.v2_ping(),
        }
    }
    /// `heartbeat()`, `pingIntervalMs()`, `maxMissedPings()`: `radiotransport.h:53-55` for legacy,
    /// `v2transport.cpp:45-47` for v2
    fn transport_supervision(&self) -> (bool, u32, u8) {
        match self.radio_transport {
            RadioTransport::Legacy => (false, 30 * 1000, 6),
            RadioTransport::V2 => (true, crate::radio_v2::V2_HEARTBEAT_MS, 3),
        }
    }

    /// `sendChannelPower` (`serialap.cpp:180-189`)
    pub fn send_channel_power(&mut self, scp: SetChannelPower) -> bool {
        let s = self.ap_info.state;
        if s != AP_STATE_ONLINE && s != AP_STATE_COMING_ONLINE {
            return false;
        }
        let ok = match self.radio_transport {
            RadioTransport::Legacy => self.legacy_set_channel_power(scp.channel, scp.power),
            RadioTransport::V2 => self.v2_set_channel_power(scp),
        };
        if !ok {
            return false;
        }
        self.radio_led_brightness = self.config.led as i16;
        self.radio_lock = self.config.lock as i16;
        self.ap_info.channel = scp.channel;
        self.ap_info.power = scp.power;
        true
    }

    /// `sendPing` (`serialap.cpp:190-201`)
    pub fn send_ping(&mut self) -> bool {
        self.io.log(b"ping");
        let t = self.io.millis();
        if self.transport_ping() {
            let ms = self.io.millis().wrapping_sub(t) as i32;
            log!(self, " ok, {ms}ms\r\n");
            return true;
        }
        self.io.log(b" failed\r\n");
        false
    }

    /// `sendGetInfo` (`serialap.cpp:202-205`)
    pub fn send_get_info(&mut self) -> bool {
        match self.radio_transport {
            RadioTransport::Legacy => self.legacy_request_info(),
            RadioTransport::V2 => self.v2_request_info(),
        }
    }

    /// `sendHighspeed` (`serialap.cpp:206-209`); `V2Transport::enableFastLink` is `true` (`v2transport.cpp:42`)
    pub fn send_highspeed(&mut self) -> bool {
        match self.radio_transport {
            RadioTransport::Legacy => self.legacy_enable_fast_link(),
            RadioTransport::V2 => true,
        }
    }

    /// `startApReader` (`serialap.cpp:307-338`): the port at 115200 8N1 (receive buffer 4096 is the
    /// port's business), then the reader.
    fn start_ap_reader(&mut self) -> bool {
        if self.reader_running {
            return true;
        }
        self.io.begin(115200);
        self.reader_running = true;
        true
    }

    /// `apTypeName` (`serialap.cpp:52-64`), built without `HAS_H2`
    fn ap_type_name(t: u8) -> &'static str {
        match t {
            ESP32_C6 => "ESP32-C6",
            TLSR_ZIGBEE_AP => "TLSR Zigbee 802.15.4",
            TLSR_GFSK_AP => "TLSR GFSK",
            SOLUM_SEG_UK => "Segmented tag",
            _ => "unknown",
        }
    }

    /// `ShowAPInfo` (`serialap.cpp:413-424`)
    pub fn show_ap_info(&mut self) {
        let a = self.ap_info;
        let type_name = Self::ap_type_name(a.r#type);
        if type_name == "unknown" {
            log!(self, "\r\n| AP Info - type {:02X}       |\r\n", a.r#type);
        } else {
            log!(self, "\r\n| AP Info - {type_name:<14}|\r\n");
        }
        log!(self, "| Ch   |             0x{:02X} |\r\n", a.channel);
        log!(self, "| Power|               {:02X} |\r\n", a.power);
        let m = a.mac;
        log!(
            self,
            "| MAC  | {:02X}{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}{:02X} |\r\n",
            m[7],
            m[6],
            m[5],
            m[4],
            m[3],
            m[2],
            m[1],
            m[0]
        );
        log!(self, "| Ver  |           0x{:04X} |\r\n", a.version);
        log!(self, "| Link | {:>16} |\r\n", self.transport_name());
    }

    /// `startFramedLink` (`serialap.cpp:464-475`): "FRM1, then both sides change to V2_BAUD and the
    /// S3 sends HELLO"
    fn start_framed_link(&mut self) -> bool {
        // `radioTransport->enableFraming()`: `RadioTransport::enableFraming` is `false` (`radiotransport.h:48`)
        if self.radio_transport != RadioTransport::Legacy || !self.legacy_enable_framing() {
            return false;
        }
        self.io.flush();
        self.task_delay(crate::radio_v2::V2_SWITCH_DELAY_MS + 10);
        self.io.set_baud(V2_BAUD);
        if !self.v2_start_link() {
            return false;
        }
        log!(self, "protocol v2 at {V2_BAUD} baud\r\n");
        true
    }

    /// `bringAPOnline` (`serialap.cpp:477-548`), without `BLE_ONLY`, `AP_STATE_NORADIO` and
    /// `AP_STATE_FLASHING` (never set here) and `APTagReset`.
    pub fn bring_ap_online(&mut self, new_state: u8) -> bool {
        if !self.reader_running {
            if !self.start_ap_reader() {
                return false;
            }
            self.task_delay(500);
        }
        self.set_ap_state(false, AP_STATE_OFFLINE);
        // "A radio that announces protocol v2 but does not start it is reset and tried again"
        for round in 0..3 {
            // "Every radio starts with the old protocol at 115200 baud"
            self.radio_transport = RadioTransport::Legacy;
            self.io.set_baud(115200);
            // "try without rebooting, the first time"
            let mut ap_rdy = round == 0 && self.send_ping();
            if !ap_rdy {
                // `APTagReset()` (`:499`): not ported. Ours has no reset line; the radio goes back to
                // ASCII by itself after 5 s without a valid frame (`main.c:128`, `:1028-1033`),
                // within the 10 s below.
                self.task_delay(1000);
                let boot_timeout = self.io.millis();
                while !ap_rdy && self.io.millis().wrapping_sub(boot_timeout) < 10 * 1000 {
                    ap_rdy = self.send_ping();
                    self.task_delay(300);
                }
            }
            if !ap_rdy {
                return false;
            }

            self.set_ap_state(false, AP_STATE_COMING_ONLINE);
            // "Info first: sendChannelPower() needs the radio's type and version for the payload size,
            // and CAP> tells whether it speaks protocol v2. The radio sends its tokens after its ACK>,
            // so give the parser a moment."
            self.ap_info.caps = 0;
            if !self.send_get_info() {
                self.set_ap_state(false, AP_STATE_OFFLINE);
                return false;
            }
            self.task_delay(200);
            if self.ap_info.caps & crate::radio_v2::V2_CAP_FRAMING != 0 {
                if !self.start_framed_link() {
                    self.io
                        .log(b"protocol v2 did not start, resetting the radio\r\n");
                    self.set_ap_state(false, AP_STATE_OFFLINE);
                    continue;
                }
                self.send_channel_power(self.cur_channel);
            } else {
                self.send_channel_power(self.cur_channel);
                if self.ap_info.r#type == ESP32_C6 && self.send_highspeed() {
                    self.io.flush();
                    self.task_delay(10);
                    self.io.set_baud(2_000_000);
                    self.io.log(b"switched to 2000000 baud\r\n");
                }
            }

            self.task_delay(200);
            self.set_ap_state(new_state == AP_STATE_ONLINE, new_state);
            return true;
        }
        self.radio_transport = RadioTransport::Legacy;
        false
    }

    /// `APTask` (`serialap.cpp:573-808`): bring the radio online, then supervise it for ever.
    /// Not ported: `checkRadio` (`:574-582`), flashing (`:591-604`, `:619-655`, `:680-750`),
    /// segmented tags (`:610-616`), the modem reset (`:756-775`), the LED (`:794-796`), and of the
    /// failure messages the one naming the board's pins (`:665`).
    pub fn ap_task(&mut self) -> ! {
        self.ap_task_with(|_| {})
    }

    /// `ap_task`, with `each` run after every pass's `vTaskDelay(100)`: where `mc-oepl` does what
    /// the reference's other tasks do (ours: one thread instead of FreeRTOS tasks).
    pub fn ap_task_with(&mut self, mut each: impl FnMut(&mut Self)) -> ! {
        self.bring_ap_online(AP_STATE_ONLINE);
        if self.ap_info.is_online {
            self.show_ap_info();
            self.io.refresh_all_pending();
        } else {
            log!(
                self,
                "I wasn't able to connect to the AP radio. Did you flash it?\r\n"
            );
            self.set_ap_state(false, AP_STATE_FAILED);
        }

        let mut attempts: u8 = 0;
        let mut last_ping_ms: u32 = 0;
        loop {
            // "Protocol v2 sends a heartbeat every second; the old protocol pings after 30 s of silence"
            let (heartbeat, ping_interval, max_missed) = self.transport_supervision();
            let now = self.io.millis();
            let ping_due = if heartbeat {
                now.wrapping_sub(last_ping_ms) >= ping_interval
            } else {
                now.wrapping_sub(self.last_ap_activity) > ping_interval
            };
            let s = self.ap_info.state;
            if (s == AP_STATE_ONLINE || s == AP_STATE_FAILED) && ping_due {
                last_ping_ms = self.io.millis();
                if !self.send_ping() {
                    attempts = attempts.wrapping_add(1);
                } else {
                    if !self.ap_info.is_online {
                        self.set_ap_state(true, AP_STATE_ONLINE);
                    }
                    attempts = 0;
                }
                if attempts >= max_missed {
                    self.set_ap_state(false, AP_STATE_WAIT_RESET);
                    if !self.bring_ap_online(AP_STATE_ONLINE) {
                        // "tried to reset the AP, but we failed... Maybe the AP-Tag died?"
                        self.set_ap_state(false, AP_STATE_FAILED);
                        // "we set this to retrigger a recovery in AP_ACTIVITY_MAX_INTERVAL seconds"
                        self.last_ap_activity = self.io.millis();
                    } else {
                        self.set_ap_state(true, AP_STATE_ONLINE);
                        attempts = 0;
                        self.io.refresh_all_pending();
                    }
                }
            }
            if self.ap_info.state == AP_STATE_ONLINE && self.radio_transport == RadioTransport::V2 {
                // `LegacyTransport` has no `syncAllowList` (`radiotransport.h:59`: does nothing)
                self.v2_sync_allow_list();
            }
            self.task_delay(100);
            each(self);
        }
    }
}
