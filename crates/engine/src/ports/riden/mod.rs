//! The Riden RD6006 bench power supply's port (`docs/design/prusa-sdk-extension.md`, part 11): a port of
//! **riden-dongle** (github.com/morgendagen/riden-dongle, commit `1ebbc768e0303b2bde5258b3f47f7cde4a374b1c`,
//! in `reference/riden-dongle`; MIT) and of the Modbus RTU master it uses, **modbus-esp8266** 4.1.1
//! (github.com/emelianov/modbus-esp8266, tag `4.1.1`, commit `299666307a052df52f757f3131e292c2513bb57f`,
//! in `reference/modbus-esp8266`; BSD-3-Clause; `platformio.ini:15` `emelianov/modbus-esp8266 @ ^4.1.0`).
//!
//! | reference | here |
//! |---|---|
//! | modbus-esp8266 `ModbusRTU.cpp` `crc16` (table `_auchCRC`, 35-48) | [`modbus::crc16`] |
//! | modbus-esp8266 `Modbus.cpp` `readSlave` (644-656), `ModbusAPI.h` `readHreg`/`writeHreg` (152, 174) | [`modbus::request`] |
//! | modbus-esp8266 `ModbusRTU.cpp` `rawSend` (157-160): address, PDU, CRC high byte then low | [`modbus::frame`] |
//! | modbus-esp8266 `ModbusRTU.cpp` `task` (address and CRC check) and `Modbus.cpp` `masterPDU` (743-774) | [`modbus::answer`] |
//! | riden-dongle `riden_modbus.cpp` `begin` (26-112): register 0, the model table | [`dongle::model`] |
//! | riden-dongle `riden_modbus.cpp` `get_all_values` (137-187, `subset`) | [`dongle::get_all_values`] |
//! | riden-dongle `riden_modbus.cpp` `value_to_*`, `voltage_to_value`, `current_to_value` (809-831) | [`dongle::Model`] |
//! | riden-dongle `riden_modbus.cpp` `set_voltage_set` (259), `set_current_set` (269), `set_output_on` (319), `write_*` (658-714) | [`dongle::set`] |
//! | riden-dongle `riden_modbus.cpp` `wait_for_inactive` (716-737): `timeout = 500` (`riden_modbus.h:295`) | [`port`] `TIMEOUT` |
//! | riden-dongle `main.cpp` (88-92): `begin()` again every 100 ms for 5 s | [`port`] |
//!
//! Where ours differs, decided by the owner (`docs/rules/drivers.md`, *Riden RD6006*):
//! - an answer ends at its length, not after 1750 µs of silence: the CH340 delivers an answer in two
//!   pieces 2.55-3.91 ms apart ("a, op lengte", 2026-11-29);
//! - `protection` 3 (OTP) is the protocol PDF's; riden-dongle's `value_to_protection` has no 3. The register
//!   is passed on as sent;
//! - the pace: one read a second (part 11, question 3). riden-dongle reads on demand.
//!
//! Not ported: the clock (riden-dongle sets it once after NTP, `main.cpp:182-193`: the dongle's own),
//! presets, calibration, the keypad lock, the RD6012P's current ranges, SCPI, the TCP bridge.
//! Never sent: anything but function 3 from register 0 and function 6 to `0x0008`, `0x0009`, `0x0012`.

pub mod dongle;
pub mod modbus;
pub mod port;

pub use port::Riden;
