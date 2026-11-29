# Audit: Riden RD6006 bench power supply (agent, Modbus RTU over USB)

Reference: riden-dongle (`1ebbc768e0303b2bde5258b3f47f7cde4a374b1c`, morgendagen/riden-dongle, MIT), `reference/riden-dongle`,
and the Modbus RTU master it uses, modbus-esp8266 4.1.1 (`299666307a052df52f757f3131e292c2513bb57f`, emelianov/modbus-esp8266,
BSD-3-Clause), `reference/modbus-esp8266`.
Ours: `crates/engine/src/ports/riden/` (`modbus.rs`, `dongle.rs`, `port.rs`), `crates/agent/src/psu.rs`.
Checker: `scripts/riden-audit-check.py` (cuts the reference's own C++ out of `reference/`, compiles it with a few lines of
glue, runs it and `crates/engine/examples/riden_check.rs` on the same inputs, compares line by line).

| Item | Reference | Ours | Result |
|---|---|---|---|
| CRC on the wire, 14 frames (all we send, answers measured on our RD6006W, an exception, other addresses) | modbus-esp8266 `ModbusRTU.cpp` `_auchCRC`, `crc16`; `rawSend` `newCrc >> 8`, `newCrc & 0xFF` | `modbus::crc16` | identical (14/14) |
| Model from register 0, 22 ids (every boundary) | riden-dongle `riden_modbus.cpp` `begin` (26-112), multipliers `riden_modbus.h:299-302` | `dongle::model` | identical (20/22); 60125 and 60129 (RD6012P) differ as documented below |
| Decoding of the read registers and the setters' values, 35 cases over 5 models | `value_to_voltage`, `value_to_current`, `value_to_voltage_in`, `values_to_power`, `voltage_to_value`, `current_to_value` (809-838) | `dongle::get_all_values`, `dongle::set` | identical (35/35, the doubles bit for bit) |
| Request PDU (function, register, count or value) | `Modbus.cpp` `readSlave` (644-656) | `modbus::request` | unit test `frames_as_measured_on_the_rd6006` (the frame sent to our RD6006W) |
| Answer check (address, CRC, function, exception, byte count) | `ModbusRTU.cpp` `task`, `Modbus.cpp` `masterPDU` (743-774) | `modbus::answer` | unit test `answers_are_checked_as_task_and_master_pdu_do` |
| Reads 0..=42 in requests of 20, then 80..=83; writes only `0x0008`, `0x0009`, `0x0012`, `0x0052`, `0x0053` | `get_all_values` (137-187, `subset`), `get_preset(0)` (548-560), `set_voltage_set`, `set_current_set`, `set_output_on`, `set_over_voltage_protection`, `set_over_current_protection` (636-644) | `port::read_all`, `port::handle` | unit test `reads_and_sets_our_rd6006w` (every frame sent checked) |

Run 2026-11-29: 69 of 71 identical, 2 differ as documented, 0 unexpected.

Where ours differs (owner's rulings, `docs/rules/drivers.md`, *Riden RD6006*):
- The RD6012P (ids 60125-60129): riden-dongle switches its current multiplier by range; not ported, ours refuses the
  model. The checker reports its ids in the inputs (60125, 60129) as differing as documented.
- An answer ends at its length, not after 1750 µs of silence ("a, op lengte"): the CH340 delivers an answer in two
  pieces 2.55-3.91 ms apart. Unit test with a supply that answers in two pieces.
- One read a second (part 11, question 3); riden-dongle reads on demand.
- Preset M0's OVP and OCP read after every subset read (owner, 2026-11-29); riden-dongle reads presets only in a
  full `get_all_values` or `get_preset`. As its README says, M0 does not show a preset chosen on the supply.
- `protection` passed on as the register holds it (riden-dongle's `value_to_protection` has no 3, OTP).

Not covered:
- The timing on the wire (`wait_for_inactive`'s 500 ms, `begin` every 100 ms for 5 s): ported by reading, ours by
  constants; not run against the dongle.
- The dongle's TCP bridge, SCPI, web UI, clock, presets M1-M9, calibration, keypad lock: not ported.
- Other Riden models on real hardware: only our RD6006W (fw 1.36) was seen.
