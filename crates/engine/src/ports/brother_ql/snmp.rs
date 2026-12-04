//! **Ours**, not brother_ql's (#309; owner 2026-12-04: "voor de netwerk versies van de brother dus
//! een bewuste keuze maken om snmp als aanvulling te gebruiken"). A network Brother QL answers no
//! `ESC i S` on TCP 9100, but it does answer SNMP: one SNMP v1 GetRequest (RFC 1157) of five
//! objects from the Printer MIB v2 (RFC 3805) and the Host Resources MIB (RFC 2790), read only.
//! The request is the one net-snmp's `snmpget -v1 -c public` sends for them, byte for byte.

use std::net::UdpSocket;
use std::time::Duration;

/// `prtInputMediaName` (RFC 3805): "A description of the media contained in this input sub-unit".
pub const MEDIA_NAME: &str = "1.3.6.1.2.1.43.8.2.1.12.1.1";
/// `hrPrinterDetectedErrorState` (RFC 2790): the error conditions as bits.
pub const ERRORS: &str = "1.3.6.1.2.1.25.3.5.1.2.1";
/// `prtCoverStatus` (RFC 3805): `coverOpen(3)`, `coverClosed(4)`, ...
pub const COVER: &str = "1.3.6.1.2.1.43.6.1.1.3.1.1";
/// `hrPrinterStatus` (RFC 2790): `other(1)`, `unknown(2)`, `idle(3)`, `printing(4)`, `warmup(5)`.
pub const PRINTER_STATUS: &str = "1.3.6.1.2.1.25.3.5.1.1.1";
/// `prtConsoleDisplayBufferText` (RFC 3805): the text on the printer's display.
pub const DISPLAY: &str = "1.3.6.1.2.1.43.16.5.1.2.1.1";

/// The objects asked, in order.
pub const OIDS: [&str; 5] = [MEDIA_NAME, ERRORS, COVER, PRINTER_STATUS, DISPLAY];

/// What the printer is, asked once (#309, owner 2026-12-04 "ja, bouw dat"), by the name shown:
/// `hrDeviceDescr` (RFC 2790), `prtGeneralSerialNumber` (RFC 3805), `sysDescr`, `sysName` and
/// `ifPhysAddress` (RFC 1213). A separate request: a v1 GetRequest fails whole on one missing
/// object.
pub const ABOUT: [(&str, &str); 5] = [
    ("Model", "1.3.6.1.2.1.25.3.2.1.3.1"),
    ("Serial number", "1.3.6.1.2.1.43.5.1.1.17.1"),
    ("Print server", "1.3.6.1.2.1.1.1.0"),
    ("Network name", "1.3.6.1.2.1.1.5.0"),
    ("MAC address", "1.3.6.1.2.1.2.2.1.6.1"),
];

/// `hrPrinterDetectedErrorState`'s conditions by bit (RFC 2790: "Bits are numbered starting
/// with the most significant bit of the first byte being bit 0").
const CONDITIONS: [&str; 15] = [
    "lowPaper",
    "noPaper",
    "lowToner",
    "noToner",
    "doorOpen",
    "jammed",
    "offline",
    "serviceRequested",
    "inputTrayMissing",
    "outputTrayMissing",
    "markerSupplyMissing",
    "outputNearFull",
    "outputFull",
    "inputTrayEmpty",
    "overduePreventMaint",
];

/// A value in a reply.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Integer(i64),
    Octets(Vec<u8>),
    /// NULL, noSuchObject and the like: no value.
    None,
}

/// What a network Brother QL said.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Status {
    /// The roll, as the printer names it ("38mm x 90mm / 1-1/2\" x 3-1/2\"").
    pub media: Option<String>,
    /// The conditions set in `hrPrinterDetectedErrorState`, in RFC 2790's words.
    pub errors: Vec<&'static str>,
    pub cover: Option<i64>,
    pub printer_status: Option<i64>,
    pub display: Option<String>,
}

impl Status {
    /// Whether a roll is in: not when the printer says `noPaper`.
    pub fn roll_in(&self) -> bool {
        !self.errors.contains(&"noPaper")
    }

    /// The cover open (`coverOpen(3)`, RFC 3805).
    pub fn cover_open(&self) -> bool {
        self.cover == Some(3)
    }
}

/// The conditions set in an `hrPrinterDetectedErrorState` octet string.
pub fn conditions(bits: &[u8]) -> Vec<&'static str> {
    CONDITIONS
        .iter()
        .enumerate()
        .filter(|(i, _)| bits.get(i / 8).is_some_and(|b| b & (0x80 >> (i % 8)) != 0))
        .map(|(_, c)| *c)
        .collect()
}

fn ber_len(out: &mut Vec<u8>, len: usize) {
    if len < 0x80 {
        out.push(len as u8);
    } else {
        let bytes: Vec<u8> = len
            .to_be_bytes()
            .into_iter()
            .skip_while(|b| *b == 0)
            .collect();
        out.push(0x80 | bytes.len() as u8);
        out.extend(bytes);
    }
}

fn tlv(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    ber_len(&mut out, body.len());
    out.extend_from_slice(body);
    out
}

fn ber_int(v: i64) -> Vec<u8> {
    let bytes = v.to_be_bytes();
    let mut start = 0;
    while start < 7
        && ((bytes[start] == 0 && bytes[start + 1] & 0x80 == 0)
            || (bytes[start] == 0xff && bytes[start + 1] & 0x80 != 0))
    {
        start += 1;
    }
    tlv(0x02, &bytes[start..])
}

fn ber_oid(oid: &str) -> Vec<u8> {
    let arcs: Vec<u64> = oid.split('.').filter_map(|a| a.parse().ok()).collect();
    let mut body = vec![(arcs[0] * 40 + arcs[1]) as u8];
    for &arc in &arcs[2..] {
        let mut groups = vec![(arc & 0x7f) as u8];
        let mut rest = arc >> 7;
        while rest > 0 {
            groups.push(0x80 | (rest & 0x7f) as u8);
            rest >>= 7;
        }
        body.extend(groups.into_iter().rev());
    }
    tlv(0x06, &body)
}

/// An SNMP v1 GetRequest (RFC 1157) for `oids`, each with a NULL value.
pub fn get_request(community: &str, request_id: i32, oids: &[&str]) -> Vec<u8> {
    let bindings: Vec<u8> = oids
        .iter()
        .flat_map(|o| tlv(0x30, &[ber_oid(o), vec![0x05, 0x00]].concat()))
        .collect();
    let pdu = [
        ber_int(request_id as i64),
        ber_int(0), // error-status
        ber_int(0), // error-index
        tlv(0x30, &bindings),
    ]
    .concat();
    tlv(
        0x30,
        &[
            ber_int(0), // version-1
            tlv(0x04, community.as_bytes()),
            tlv(0xa0, &pdu),
        ]
        .concat(),
    )
}

/// One BER element: its tag, its body, and what follows it.
fn read_tlv(data: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = data.split_first()?;
    let (&first, rest) = rest.split_first()?;
    let (len, rest) = if first & 0x80 == 0 {
        (first as usize, rest)
    } else {
        let n = (first & 0x7f) as usize;
        if n == 0 || n > 4 || rest.len() < n {
            return None;
        }
        let len = rest[..n].iter().fold(0usize, |l, b| l << 8 | *b as usize);
        (len, &rest[n..])
    };
    (rest.len() >= len).then(|| (tag, &rest[..len], &rest[len..]))
}

fn read_int(body: &[u8]) -> i64 {
    body.iter().fold(
        if body.first().is_some_and(|b| b & 0x80 != 0) {
            -1
        } else {
            0
        },
        |v, b| v << 8 | *b as i64,
    )
}

fn read_oid(body: &[u8]) -> String {
    let Some((&first, rest)) = body.split_first() else {
        return String::new();
    };
    let mut arcs = vec![(first / 40) as u64, (first % 40) as u64];
    let mut arc = 0u64;
    for b in rest {
        arc = arc << 7 | (b & 0x7f) as u64;
        if b & 0x80 == 0 {
            arcs.push(arc);
            arc = 0;
        }
    }
    arcs.iter()
        .map(u64::to_string)
        .collect::<Vec<_>>()
        .join(".")
}

/// A GetResponse's variable bindings, for `request_id`: an error when it is not one, or the
/// printer reports an error-status.
pub fn parse_response(data: &[u8], request_id: i32) -> Result<Vec<(String, Value)>, String> {
    let bad = || "not an SNMP v1 GetResponse".to_owned();
    let (0x30, message, _) = read_tlv(data).ok_or_else(bad)? else {
        return Err(bad());
    };
    let (0x02, _version, rest) = read_tlv(message).ok_or_else(bad)? else {
        return Err(bad());
    };
    let (0x04, _community, rest) = read_tlv(rest).ok_or_else(bad)? else {
        return Err(bad());
    };
    let (0xa2, pdu, _) = read_tlv(rest).ok_or_else(bad)? else {
        return Err(bad());
    };
    let (0x02, id, rest) = read_tlv(pdu).ok_or_else(bad)? else {
        return Err(bad());
    };
    if read_int(id) != request_id as i64 {
        return Err("another request's response".to_owned());
    }
    let (0x02, status, rest) = read_tlv(rest).ok_or_else(bad)? else {
        return Err(bad());
    };
    let (0x02, _index, rest) = read_tlv(rest).ok_or_else(bad)? else {
        return Err(bad());
    };
    if read_int(status) != 0 {
        return Err(format!("SNMP error-status {}", read_int(status)));
    }
    let (0x30, mut bindings, _) = read_tlv(rest).ok_or_else(bad)? else {
        return Err(bad());
    };
    let mut out = Vec::new();
    while !bindings.is_empty() {
        let (0x30, binding, rest) = read_tlv(bindings).ok_or_else(bad)? else {
            return Err(bad());
        };
        bindings = rest;
        let (0x06, oid, value) = read_tlv(binding).ok_or_else(bad)? else {
            return Err(bad());
        };
        let (tag, body, _) = read_tlv(value).ok_or_else(bad)?;
        let value = match tag {
            0x02 => Value::Integer(read_int(body)),
            0x04 => Value::Octets(body.to_vec()),
            _ => Value::None,
        };
        out.push((read_oid(oid), value));
    }
    Ok(out)
}

/// The five objects' values as a [`Status`].
pub fn status(bindings: &[(String, Value)]) -> Status {
    let text = |oid: &str| {
        bindings
            .iter()
            .find(|(o, _)| o == oid)
            .and_then(|(_, v)| match v {
                Value::Octets(b) => Some(String::from_utf8_lossy(b).trim_end().to_owned()),
                _ => None,
            })
    };
    let int = |oid: &str| {
        bindings
            .iter()
            .find(|(o, _)| o == oid)
            .and_then(|(_, v)| match v {
                Value::Integer(i) => Some(*i),
                _ => None,
            })
    };
    let errors = bindings
        .iter()
        .find(|(o, _)| o == ERRORS)
        .map(|(_, v)| match v {
            Value::Octets(b) => conditions(b),
            _ => Vec::new(),
        })
        .unwrap_or_default();
    Status {
        media: text(MEDIA_NAME).filter(|m| !m.is_empty()),
        errors,
        cover: int(COVER),
        printer_status: int(PRINTER_STATUS),
        display: text(DISPLAY).filter(|d| !d.is_empty()),
    }
}

/// [`ABOUT`]'s answers, by name: text as given, the MAC address as hex pairs with colons.
pub fn about(bindings: &[(String, Value)]) -> Vec<(&'static str, String)> {
    ABOUT
        .iter()
        .filter_map(|(name, oid)| {
            let (_, Value::Octets(b)) = bindings.iter().find(|(o, _)| o == oid)? else {
                return None;
            };
            let text = if *name == "MAC address" {
                b.iter()
                    .map(|x| format!("{x:02x}"))
                    .collect::<Vec<_>>()
                    .join(":")
            } else {
                String::from_utf8_lossy(b).trim().to_owned()
            };
            (!text.is_empty()).then_some((*name, text))
        })
        .collect()
}

/// Asks a network Brother QL what it is ([`ABOUT`]), as [`ask`] asks.
pub fn ask_about(host: &str, timeout: Duration) -> Result<Vec<(&'static str, String)>, String> {
    let oids: Vec<&str> = ABOUT.iter().map(|(_, o)| *o).collect();
    get(host, &oids, timeout).map(|b| about(&b))
}

/// Asks a network Brother QL (`host`, without a port) its status: one GetRequest to UDP 161,
/// community `public`, one answer awaited for `timeout`.
pub fn ask(host: &str, timeout: Duration) -> Result<Status, String> {
    get(host, &OIDS, timeout).map(|b| status(&b))
}

fn get(host: &str, oids: &[&str], timeout: Duration) -> Result<Vec<(String, Value)>, String> {
    let socket = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    socket
        .set_read_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    let request_id = (std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| d.as_nanos() as i32))
        & 0x7fff_ffff;
    socket
        .send_to(&get_request("public", request_id, oids), (host, 161))
        .map_err(|e| e.to_string())?;
    let mut buf = [0u8; 1500];
    loop {
        let n = socket.recv(&mut buf).map_err(|e| e.to_string())?;
        match parse_response(&buf[..n], request_id) {
            Err(e) if e == "another request's response" => continue,
            r => return r,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        let s: String = s.split_whitespace().collect();
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    /// The request is net-snmp's (`snmpget -d -v1 -c public` of the five objects, request-id
    /// 0x5acd5807), byte for byte.
    #[test]
    fn the_request_is_net_snmps() {
        let want = hex(
            "30 73 02 01 00 04 06 70 75 62 6C 69 63 A0 66 02 04 5A CD 58 07 02 01 00 02 01 00 30
             58 30 10 06 0C 2B 06 01 02 01 2B 08 02 01 0C 01 01 05 00 30 0F 06 0B 2B 06 01 02 01
             19 03 05 01 02 01 05 00 30 10 06 0C 2B 06 01 02 01 2B 06 01 01 03 01 01 05 00 30 0F
             06 0B 2B 06 01 02 01 19 03 05 01 01 01 05 00 30 10 06 0C 2B 06 01 02 01 2B 10 05 01
             02 01 01 05 00",
        );
        assert_eq!(get_request("public", 0x5acd5807, &OIDS), want);
    }

    /// The owner's QL-1060N's reply (2026-12-04, DK-11208 loaded, cover closed, idle).
    #[test]
    fn the_ql_1060ns_reply() {
        let reply = hex(
            "30 82 00 A7 02 01 00 04 06 70 75 62 6C 69 63 A2 82 00 98 02 04 5A CD 58 07 02 01 00
             02 01 00 30 82 00 88 30 2D 06 0C 2B 06 01 02 01 2B 08 02 01 0C 01 01 04 1D 33 38 6D
             6D 20 78 20 39 30 6D 6D 20 2F 20 31 2D 31 2F 32 22 20 78 20 33 2D 31 2F 32 22 30 10
             06 0B 2B 06 01 02 01 19 03 05 01 02 01 04 01 00 30 11 06 0C 2B 06 01 02 01 2B 06 01
             01 03 01 01 02 01 04 30 10 06 0B 2B 06 01 02 01 19 03 05 01 01 01 02 01 03 30 20 06
             0C 2B 06 01 02 01 2B 10 05 01 02 01 01 04 10 52 45 41 44 59 20 20 20 20 20 20 20 20
             20 20 20",
        );
        let s = status(&parse_response(&reply, 0x5acd5807).unwrap());
        assert_eq!(
            s,
            Status {
                media: Some("38mm x 90mm / 1-1/2\" x 3-1/2\"".into()),
                errors: vec![],
                cover: Some(4),
                printer_status: Some(3),
                display: Some("READY".into()),
            }
        );
        assert!(s.roll_in() && !s.cover_open());
        assert!(parse_response(&reply, 1).is_err());
    }

    #[test]
    fn about_names_and_mac() {
        let b = vec![
            (
                ABOUT[0].1.to_owned(),
                Value::Octets(b"Brother QL-580N".to_vec()),
            ),
            (
                ABOUT[4].1.to_owned(),
                Value::Octets(vec![0, 0x80, 0x77, 0x51, 0x1a, 0x78]),
            ),
            (ABOUT[3].1.to_owned(), Value::None),
        ];
        assert_eq!(
            about(&b),
            vec![
                ("Model", "Brother QL-580N".into()),
                ("MAC address", "00:80:77:51:1a:78".into())
            ]
        );
    }

    /// RFC 2790's bit order: bit 0 is the first byte's most significant bit.
    #[test]
    fn error_bits() {
        assert_eq!(conditions(&[0x00]), Vec::<&str>::new());
        assert_eq!(conditions(&[0x40]), vec!["noPaper"]);
        assert_eq!(conditions(&[0x08]), vec!["doorOpen"]);
        assert_eq!(conditions(&[0x00, 0x04]), vec!["inputTrayEmpty"]);
    }
}
