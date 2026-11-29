//! Modbus RTU as modbus-esp8266 4.1.1 sends and checks it (master side, functions 3 and 6 only).

/// `Modbus.h` `FC_READ_REGS`.
pub const FC_READ_REGS: u8 = 0x03;
/// `Modbus.h` `FC_WRITE_REG`.
pub const FC_WRITE_REG: u8 = 0x06;

/// `ModbusRTU.cpp` `crc16` (35-48): the table CRC, its first step the address (`i = 0xFF ^ address`), then
/// each PDU byte; the standard Modbus CRC-16 (polynomial 0xA001, start 0xFFFF) over address and PDU, here
/// bitwise. `rawSend` writes `newCrc >> 8` then `newCrc & 0xFF`, where the table form keeps the CRC's low
/// byte in its high half: on the wire low byte first.
pub fn crc16(address: u8, pdu: &[u8]) -> [u8; 2] {
    let mut crc: u16 = 0xFFFF;
    for &b in std::iter::once(&address).chain(pdu) {
        crc ^= b as u16;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xA001
            } else {
                crc >> 1
            };
        }
    }
    crc.to_le_bytes()
}

/// `readSlave` (`Modbus.cpp:644-656`): function, address high, low, count (or value) high, low.
pub fn request(function: u8, register: u16, count_or_value: u16) -> [u8; 5] {
    let [ah, al] = register.to_be_bytes();
    let [nh, nl] = count_or_value.to_be_bytes();
    [function, ah, al, nh, nl]
}

/// `rawSend` (`ModbusRTU.cpp:157-160`): slave id, the PDU, the CRC.
pub fn frame(slave: u8, pdu: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(pdu.len() + 3);
    out.push(slave);
    out.extend_from_slice(pdu);
    out.extend_from_slice(&crc16(slave, pdu));
    out
}

/// The length of the answer to `pdu` once its function byte is known (ours, owner's "a, op lengte"):
/// an exception (`fcode & 0x80`) 5; function 3: 5 + 2 × the registers asked; function 6: 8.
pub fn answer_len(pdu: &[u8; 5], function: u8) -> usize {
    if function & 0x80 != 0 {
        5
    } else if pdu[0] == FC_READ_REGS {
        5 + 2 * u16::from_be_bytes([pdu[3], pdu[4]]) as usize
    } else {
        8
    }
}

/// Why an answer is not taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// `task`: `address != _slaveId`, the frame is skipped.
    Address,
    /// `task`: `frameCrc != crc16(...)`.
    Crc,
    /// `masterPDU`: `(fcode & 0x80) != 0`, `_reply = frame[1]`.
    Exception(u8),
    /// `task`: `(_frame[0] & 0x7F) != _sentFrame[0]`; `masterPDU`: the byte count does not match
    /// (`EX_DATA_MISMACH`).
    Mismatch,
}

/// `task` and `masterPDU`: the registers of a function 3 answer (`__swap_16`, big endian on the wire), or
/// none for function 6 (`FC_WRITE_REG`: `break`, nothing checked of its echo).
pub fn answer(slave: u8, sent: &[u8; 5], got: &[u8]) -> Result<Vec<u16>, Refused> {
    if got.len() < 4 || got[0] != slave {
        return Err(Refused::Address);
    }
    let (body, crc) = got.split_at(got.len() - 2);
    if crc != crc16(slave, &body[1..]) {
        return Err(Refused::Crc);
    }
    let pdu = &body[1..];
    if pdu[0] & 0x7F != sent[0] {
        return Err(Refused::Mismatch);
    }
    if pdu[0] & 0x80 != 0 {
        return Err(Refused::Exception(pdu.get(1).copied().unwrap_or(0)));
    }
    if sent[0] != FC_READ_REGS {
        return Ok(Vec::new());
    }
    let count = u16::from_be_bytes([sent[3], sent[4]]) as usize;
    if pdu.len() < 2 || pdu[1] as usize != 2 * count || pdu.len() != 2 + 2 * count {
        return Err(Refused::Mismatch);
    }
    Ok(pdu[2..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|w| u16::from_be_bytes(*w))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_as_measured_on_the_rd6006() {
        // Read 5 registers from 0x0A, as sent to our RD6006W (fw 1.36) on 2026-11-29.
        let pdu = request(FC_READ_REGS, 0x000A, 5);
        assert_eq!(
            frame(1, &pdu),
            [0x01, 0x03, 0x00, 0x0A, 0x00, 0x05, 0xA5, 0xCB]
        );
        // The textbook example: 01 03 00 00 00 0A → CRC C5 CD.
        assert_eq!(frame(1, &request(FC_READ_REGS, 0, 10))[6..], [0xC5, 0xCD]);
        assert_eq!(answer_len(&pdu, 3), 15);
        assert_eq!(answer_len(&pdu, 0x83), 5);
        assert_eq!(answer_len(&request(FC_WRITE_REG, 0x12, 1), 6), 8);
    }

    #[test]
    fn answers_are_checked_as_task_and_master_pdu_do() {
        let sent = request(FC_READ_REGS, 0, 2);
        let mut got = vec![1, 3, 4, 0xEA, 0x9E, 0x00, 0x00];
        got.extend_from_slice(&crc16(1, &got[1..]));
        assert_eq!(answer(1, &sent, &got), Ok(vec![60062, 0]));
        let mut bad = got.clone();
        bad[4] ^= 1;
        assert_eq!(answer(1, &sent, &bad), Err(Refused::Crc));
        assert_eq!(answer(2, &sent, &got), Err(Refused::Address));
        let mut ex = vec![1, 0x83, 2];
        ex.extend_from_slice(&crc16(1, &ex[1..]));
        assert_eq!(answer(1, &sent, &ex), Err(Refused::Exception(2)));
        let write = request(FC_WRITE_REG, 0x12, 1);
        let echo = frame(1, &write);
        assert_eq!(answer(1, &write, &echo), Ok(vec![]));
    }
}
