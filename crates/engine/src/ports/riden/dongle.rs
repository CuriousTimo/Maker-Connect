//! riden-dongle's `RidenModbus`, as far as part 11 uses it.

use maker_connect_protocol::PsuReading;

/// `riden_modbus.h:14` `MODBUS_ADDRESS 1`.
pub const MODBUS_ADDRESS: u8 = 1;
/// `riden_modbus_registers.h`: the registers used.
pub const ID: u16 = 0;
/// `Firmware = 3` (`riden_modbus_registers.h:18`).
pub const FIRMWARE: u16 = 3;
pub const VOLTAGE_SET: u16 = 8;
pub const CURRENT_SET: u16 = 9;
pub const OUTPUT: u16 = 18;
/// `M0_V = 80`; `M0_OVP = 82`, `M0_OCP = 83` (`riden_modbus_registers.h:79-82`).
pub const M0_V: u16 = 80;
pub const M0_OVP: u16 = 82;
pub const M0_OCP: u16 = 83;
/// `riden_modbus_registers.h:47` `SUBSET_END = 42`: `get_all_values(.., subset)` reads 0..=42.
pub const SUBSET_END: u16 = 42;
/// `get_all_values`: "Reading all registers at once fails silently, so we read 20 registers at a time".
pub const CHUNK: u16 = 20;

/// The multipliers `begin` sets per model (`riden_modbus.cpp:62-106`, defaults `riden_modbus.h:299-302`).
#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    pub name: &'static str,
    pub v_multi: f64,
    pub i_multi: f64,
    pub p_multi: f64,
    pub v_in_multi: f64,
}

/// `begin`'s table from register 0. `None`: "Failed decoding power supply id". The RD6012P's current
/// ranges are not ported: it is refused.
pub fn model(id: u16) -> Option<Model> {
    let m = |name, v_multi, i_multi, p_multi| Model {
        name,
        v_multi,
        i_multi,
        p_multi,
        v_in_multi: 100.0,
    };
    Some(match id {
        60180..=60184 => m("RD6018", 100.0, 100.0, 100.0),
        60185..=60189 => m("RD6018P", 1000.0, 1000.0, 1000.0),
        60120..=60124 => m("RD6012", 100.0, 100.0, 100.0),
        60060..=60064 => m("RD6006", 100.0, 1000.0, 100.0),
        60065 => m("RD6006P", 1000.0, 10000.0, 1000.0),
        60301 => m("RD6030", 100.0, 100.0, 100.0),
        60241.. => m("RD6024", 100.0, 100.0, 100.0),
        _ => return None,
    })
}

impl Model {
    /// `voltage_to_value`: `uint16_t(voltage * v_multi)`, cut, not rounded.
    pub fn voltage_to_value(&self, v: f64) -> u16 {
        (v * self.v_multi) as u16
    }
    /// `current_to_value`: `uint16_t(current * i_multi)`.
    pub fn current_to_value(&self, a: f64) -> u16 {
        (a * self.i_multi) as u16
    }
}

/// The registers `get_all_values` reads with `subset`: `(first, count)` per request.
pub fn chunks() -> Vec<(u16, u16)> {
    let total = SUBSET_END + 1;
    (0..total)
        .step_by(CHUNK as usize)
        .map(|first| (first, CHUNK.min(total - first)))
        .collect()
}

/// `get_all_values`'s decoding of the fields part 11 sends (`riden_modbus.cpp:160-171`, 809-831).
/// `values` are registers 0..=42.
pub fn get_all_values(model: &Model, values: &[u16]) -> PsuReading {
    let r = |i: u16| values[i as usize];
    // `values_to_power`: `(values[0] << 16) + values[1]`
    let power = ((r(12) as u32) << 16) + r(13) as u32;
    PsuReading {
        voltage_set: r(8) as f64 / model.v_multi,
        current_set: r(9) as f64 / model.i_multi,
        voltage_out: r(10) as f64 / model.v_multi,
        current_out: r(11) as f64 / model.i_multi,
        power_out: power as f64 / model.p_multi,
        voltage_in: r(14) as f64 / model.v_in_multi,
        output_on: r(OUTPUT) != 0,
        output_mode: r(17),
        protection: r(16),
        over_voltage_protection: None,
        over_current_protection: None,
    }
}

/// The firmware as riden-dongle's web page shows it (`riden_http_server.cpp:708-716`):
/// `sprintf(.., "%u.%u", firmware_version / 100u, firmware_version % 100u)`.
pub fn firmware_version(values: &[u16]) -> String {
    let v = values[FIRMWARE as usize];
    format!("{}.{}", v / 100, v % 100)
}

/// `get_preset(0)`: `read_holding_registers(M0_V, values, 4)`, then `values_to_preset`
/// (`riden_modbus.cpp:548-560`, 900-906): OVP `value_to_voltage(values[2])`, OCP `value_to_current(values[3])`.
pub fn values_to_preset(model: &Model, p: &mut PsuReading, values: &[u16]) {
    p.over_voltage_protection = Some(values[2] as f64 / model.v_multi);
    p.over_current_protection = Some(values[3] as f64 / model.i_multi);
}

/// Part 11's `SET_VALUE` kwargs as riden-dongle's setters write them: register and value (`write_voltage`,
/// `write_current`, `write_boolean`: `b ? 1 : 0`).
pub fn set(model: &Model, key: &str, value: f64) -> Result<(u16, u16), String> {
    match key {
        "voltage_set" => Ok((VOLTAGE_SET, model.voltage_to_value(value))),
        "current_set" => Ok((CURRENT_SET, model.current_to_value(value))),
        "output_on" => Ok((OUTPUT, u16::from(value != 0.0))),
        // `set_over_voltage_protection` = `set_preset_over_voltage_protection(0, ..)`: `write_voltage(M0_OVP)`;
        // OCP the same with `write_current(M0_OCP)` (`riden_modbus.cpp:598-644`).
        "over_voltage_protection" => Ok((M0_OVP, model.voltage_to_value(value))),
        "over_current_protection" => Ok((M0_OCP, model.current_to_value(value))),
        _ => Err(format!("Can't set unknown value '{key}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_rd6006w_decodes_as_riden_dongle_does() {
        let rd = model(60062).unwrap();
        assert_eq!(rd.name, "RD6006");
        assert_eq!(chunks(), [(0, 20), (20, 20), (40, 3)]);
        let mut v = vec![0u16; 43];
        v[0] = 60062;
        v[8] = 500; // V-SET 5.00 V, as measured
        v[9] = 3000; // I-SET 3.000 A
        v[10] = 499;
        v[11] = 412;
        v[12] = 0;
        v[13] = 205;
        v[14] = 2415;
        v[17] = 0;
        v[18] = 1;
        let p = get_all_values(&rd, &v);
        assert_eq!((p.voltage_set, p.current_set), (5.0, 3.0));
        assert_eq!(
            (p.voltage_out, p.current_out, p.power_out),
            (4.99, 0.412, 2.05)
        );
        assert_eq!(p.voltage_in, 24.15);
        assert!(p.output_on);
        assert_eq!(set(&rd, "voltage_set", 5.0), Ok((8, 500)));
        // cut, as uint16_t(): 1.2345 A × 1000 = 1234.5 → 1234
        assert_eq!(set(&rd, "current_set", 1.2345), Ok((9, 1234)));
        assert_eq!(set(&rd, "output_on", 1.0), Ok((18, 1)));
        assert_eq!(set(&rd, "over_voltage_protection", 6.2), Ok((82, 620)));
        assert_eq!(set(&rd, "over_current_protection", 3.1), Ok((83, 3100)));
        let mut p = get_all_values(&rd, &v);
        values_to_preset(&rd, &mut p, &[500, 3000, 620, 3100]);
        assert_eq!(
            (p.over_voltage_protection, p.over_current_protection),
            (Some(6.2), Some(3.1))
        );
        assert!(set(&rd, "preset", 1.0).is_err());
        assert!(model(60125).is_none(), "RD6012P: current ranges not ported");
        v[3] = 136; // our RD6006W: 1.36
        assert_eq!(firmware_version(&v), "1.36");
        v[3] = 105; // "%u.%u": no leading zero
        assert_eq!(firmware_version(&v), "1.5");
    }
}
