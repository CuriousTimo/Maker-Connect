//! The Riden port's pure parts, for `scripts/riden-audit-check.py`. Reads lines from stdin, one answer each:
//! `crc ADDR HEX` → the frame's two CRC bytes on the wire (hex); `model ID` → name and multipliers or `none`;
//! `conv ID VALUE HI LO DOUBLE` → `get_all_values` with VALUE in registers 8-11 and 14 and HI/LO in the power
//! registers 12/13: voltage_set, current_set, voltage_in, power_out as f64 bits (hex); then `set` of DOUBLE as voltage and current.

use maker_connect_engine::ports::riden::{dongle, modbus};
use std::io::BufRead;

fn main() {
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let w: Vec<&str> = line.split(' ').collect();
        match w[0] {
            "crc" => {
                let pdu: Vec<u8> = (0..w[2].len())
                    .step_by(2)
                    .map(|i| u8::from_str_radix(&w[2][i..i + 2], 16).unwrap())
                    .collect();
                let c = modbus::crc16(w[1].parse().unwrap(), &pdu);
                println!("{:02x}{:02x}", c[0], c[1]);
            }
            "model" => match dongle::model(w[1].parse().unwrap()) {
                Some(m) => println!(
                    "{} {} {} {} {}",
                    m.name, m.v_multi, m.i_multi, m.p_multi, m.v_in_multi
                ),
                None => println!("none"),
            },
            "conv" => {
                let m = dongle::model(w[1].parse().unwrap()).unwrap();
                let n = |i: usize| w[i].parse::<u16>().unwrap();
                let mut regs = vec![0u16; 43];
                for r in [8, 9, 10, 11, 14] {
                    regs[r] = n(2);
                }
                (regs[12], regs[13]) = (n(3), n(4));
                let p = dongle::get_all_values(&m, &regs);
                let d: f64 = w[5].parse().unwrap();
                println!(
                    "{:016x} {:016x} {:016x} {:016x} {} {}",
                    p.voltage_set.to_bits(),
                    p.current_set.to_bits(),
                    p.voltage_in.to_bits(),
                    p.power_out.to_bits(),
                    dongle::set(&m, "voltage_set", d).unwrap().1,
                    dongle::set(&m, "current_set", d).unwrap().1
                );
            }
            _ => panic!("{line}"),
        }
    }
}
