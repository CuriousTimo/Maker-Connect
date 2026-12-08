//! pyvisa `rname.py`: parsing a resource name, for the two classes this port covers, `ASRL INSTR`
//! and `TCPIP SOCKET`. `_ResourceNameBase.from_string`, `ResourceName.from_parts`, the dataclasses'
//! `__post_init__` and `InvalidResourceName`'s messages, ported. A name of another class pyvisa
//! knows is [`Error::NotCovered`].

use super::Error;

/// A parsed resource name: `rname.ASRLInstr` or `rname.TCPIPSocket`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResourceName {
    /// `ASRL[board][::INSTR]`: `board`, "Serial connection to use", default `"0"`.
    AsrlInstr { board: String },
    /// `TCPIP[board]::host address::port::SOCKET`.
    TcpipSocket {
        board: String,
        host_address: String,
        port: String,
    },
}

/// A dataclass field: its name and default (`""`: required).
struct Field {
    name: &'static str,
    default: &'static str,
}

const ASRL_INSTR: &[Field] = &[Field {
    name: "board",
    default: "0",
}];
const TCPIP_SOCKET: &[Field] = &[
    Field {
        name: "board",
        default: "0",
    },
    Field {
        name: "host_address",
        default: "",
    },
    Field {
        name: "port",
        default: "",
    },
];

/// `_visa_syntax`, as `register_subclass` assembles it.
const ASRL_INSTR_SYNTAX: &str = "ASRL[board][::INSTR]";
const TCPIP_SOCKET_SYNTAX: &str = "TCPIP[board]::host address::port::SOCKET";

/// The interface types pyvisa registers besides the two here (`rname.py` `register_subclass`):
/// parsed by pyvisa, not covered here.
const OTHER_INTERFACE_TYPES: &[&str] = &[
    "GPIB",
    "PRLGX-ASRL",
    "PRLGX-TCPIP",
    "NI-ENET100-TCPIP",
    "VICP",
    "USB",
    "PXI",
    "VXI",
];

/// `InvalidResourceName.bad_syntax(syntax, resource_name, ex)`.
fn bad_syntax(syntax: &str, resource_name: &str, ex: &str) -> Error {
    Error::InvalidResourceName(format!(
        "Could not parse '{resource_name}'. The syntax is '{syntax}' ({ex})."
    ))
}

/// `_ResourceNameBase.from_string(resource_name)`.
pub fn from_string(resource_name: &str) -> Result<ResourceName, Error> {
    let uname = resource_name.to_uppercase();
    for interface_type in ["ASRL", "TCPIP"] {
        if !uname.starts_with(interface_type) {
            continue;
        }
        let mut parts: Vec<String> = if resource_name.chars().count() == interface_type.len() {
            Vec::new()
        } else {
            resource_name
                .chars()
                .skip(interface_type.len())
                .collect::<String>()
                .split("::")
                .map(str::to_owned)
                .collect()
        };
        let classes: &[&str] = if interface_type == "ASRL" {
            &["INSTR"]
        } else {
            &["INSTR", "SOCKET"]
        };
        // `_DEFAULT_RC`: INSTR for both
        let resource_class = match parts.last() {
            Some(last) if classes.contains(&last.as_str()) => parts.pop().unwrap(),
            _ => "INSTR".to_owned(),
        };
        let (fields, syntax) = match (interface_type, resource_class.as_str()) {
            ("ASRL", "INSTR") => (ASRL_INSTR, ASRL_INSTR_SYNTAX),
            ("TCPIP", "SOCKET") => (TCPIP_SOCKET, TCPIP_SOCKET_SYNTAX),
            (t, rc) => {
                return Err(Error::NotCovered(format!(
                    "{t} {rc} resources are not covered by this port (only ASRL INSTR and TCPIP SOCKET)"
                )));
            }
        };
        let values =
            from_parts(fields, &parts).map_err(|ex| bad_syntax(syntax, resource_name, &ex))?;
        return post_init(fields, values).map_err(|ex| bad_syntax(syntax, resource_name, &ex));
    }
    if let Some(t) = OTHER_INTERFACE_TYPES
        .iter()
        .find(|t| uname.starts_with(**t))
    {
        return Err(Error::NotCovered(format!(
            "{t} resources are not covered by this port (only ASRL INSTR and TCPIP SOCKET)"
        )));
    }
    Err(Error::InvalidResourceName(format!(
        "Could not parse {resource_name}: unknown interface type"
    )))
}

/// `ResourceName.from_parts(*parts)`: the fields' values, or the `ValueError`'s message.
fn from_parts(fields: &[Field], parts: &[String]) -> Result<Vec<String>, String> {
    if parts.len() < fields.iter().filter(|f| !f.default.is_empty()).count() {
        return Err("not enough parts".to_owned());
    } else if parts.len() > fields.len() {
        return Err("too many parts".to_owned());
    }
    let (k, mut rp) = (&fields[0], &fields[1..]);
    // "The first part (just after the interface_type) is the only optional part which can be
    // empty and therefore the default value should be used."
    let (p, mut pending) = (&parts[0], &parts[1..]);
    let mut values = vec![if p.is_empty() {
        k.default.to_owned()
    } else {
        p.clone()
    }];
    // "The rest of the parts are consumed when mandatory elements are required."
    while pending.len() < rp.len() {
        let k = &rp[0];
        rp = &rp[1..];
        if k.default.is_empty() {
            let Some(p) = pending.first() else {
                return Err(format!("{} part is mandatory", k.name));
            };
            pending = &pending[1..];
            if p.is_empty() {
                return Err(format!("{} part is mandatory", k.name));
            }
            values.push(p.clone());
        } else {
            values.push(k.default.to_owned());
        }
    }
    // "When the length of the pending provided and resource parts are equal, we just consume
    // everything."
    values.extend(rp.iter().zip(pending).map(|(_, p)| p.clone()));
    Ok(values)
}

/// The dataclass's `__init__` and `__post_init__`: every field given, then `TCPIPSocket`'s port
/// check; the `TypeError`'s or `ValueError`'s message.
fn post_init(fields: &[Field], values: Vec<String>) -> Result<ResourceName, String> {
    for (f, v) in fields.iter().zip(&values) {
        if v.is_empty() {
            return Err(format!("{} is a required parameter", f.name));
        }
    }
    let mut values = values.into_iter();
    if fields.len() == 1 {
        return Ok(ResourceName::AsrlInstr {
            board: values.next().unwrap(),
        });
    }
    let (board, host_address, port) = (
        values.next().unwrap(),
        values.next().unwrap(),
        values.next().unwrap(),
    );
    let Some(n) = py_int(&port) else {
        return Err("port must be an integer between 0 and 65535".to_owned());
    };
    if !(0..=65535).contains(&n) {
        return Err("port must be between 0 and 65535".to_owned());
    }
    Ok(ResourceName::TcpipSocket {
        board,
        host_address,
        port,
    })
}

/// Python's `int(str)` in base 10, for ASCII digits: surrounding whitespace, a sign, single
/// underscores between digits. `None` is its `ValueError`. (Other Unicode decimal digits, which
/// Python takes too, are not covered.)
pub fn py_int(s: &str) -> Option<i128> {
    let s = s.trim();
    let (neg, digits) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    if digits.is_empty()
        || digits.starts_with('_')
        || digits.ends_with('_')
        || digits.contains("__")
        || !digits.chars().all(|c| c.is_ascii_digit() || c == '_')
    {
        return None;
    }
    let n: i128 = digits.replace('_', "").parse().ok()?;
    Some(if neg { -n } else { n })
}
