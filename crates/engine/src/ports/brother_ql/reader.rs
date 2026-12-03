//! `brother_ql/reader.py` (brother_ql 0dee94b): what the print path uses of it, the status
//! reply (`interpret_response`, called by `backends/helpers.py:76`) and its tables.
//!
//! brother_ql: Copyright (c) Philipp Klaus, GPL-3.0-or-later (`reference/brother_ql/LICENSE`).
//!
//! Not ported: `OPCODES`, `chunker`, `match_opcode`, `merge_specific_instructions` and
//! `BrotherQLReader` (`reader.py:15-38`, `:119-157`, `:214-353`): only `brother_ql_debug.py` and
//! the `analyse` command use them, not the print path. `logger.debug` / `logger.error`: kept as
//! comments (Python logging, nothing the printer sees).

/// `RESP_ERROR_INFORMATION_1_DEF` (`reader.py:44-53`): byte 8, by bit.
pub const RESP_ERROR_INFORMATION_1_DEF: [(u8, &str); 8] = [
    (0, "No media when printing"),
    (1, "End of media (die-cut size only)"),
    (2, "Tape cutter jam"),
    (3, "Not used"),
    (4, "Main unit in use (QL-560/650TD/1050)"),
    (5, "Printer turned off"),
    (6, "High-voltage adapter (not used)"),
    (7, "Fan doesn't work (QL-1050/1060N)"),
];

/// `RESP_ERROR_INFORMATION_2_DEF` (`reader.py:55-64`): byte 9, by bit.
pub const RESP_ERROR_INFORMATION_2_DEF: [(u8, &str); 8] = [
    (0, "Replace media error"),
    (1, "Expansion buffer full error"),
    (2, "Transmission / Communication error"),
    (3, "Communication buffer full error (not used)"),
    (4, "Cover opened while printing (Except QL-500)"),
    (5, "Cancel key (not used)"),
    (
        6,
        "Media cannot be fed (also when the media end is detected)",
    ),
    (7, "System error"),
];

/// `RESP_MEDIA_TYPES` (`reader.py:66-70`).
pub const RESP_MEDIA_TYPES: [(u8, &str); 3] = [
    (0x00, "No media"),
    (0x0A, "Continuous length tape"),
    (0x0B, "Die-cut labels"),
];

/// `RESP_STATUS_TYPES` (`reader.py:72-78`).
pub const RESP_STATUS_TYPES: [(u8, &str); 5] = [
    (0x00, "Reply to status request"),
    (0x01, "Printing completed"),
    (0x02, "Error occurred"),
    (0x05, "Notification"),
    (0x06, "Phase change"),
];

/// `RESP_PHASE_TYPES` (`reader.py:80-83`).
pub const RESP_PHASE_TYPES: [(u8, &str); 2] =
    [(0x00, "Waiting to receive"), (0x01, "Printing state")];

/// `RESP_BYTE_NAMES` (`reader.py:85-111`): only logged (`logger.debug`), kept for that.
pub const RESP_BYTE_NAMES: [&str; 25] = [
    "Print head mark",
    "Size",
    "Fixed (B=0x42)",
    "Device dependent",
    "Device dependent",
    "Fixed (0=0x30)",
    "Fixed (0x00 or 0=0x30)",
    "Fixed (0x00)",
    "Error information 1",
    "Error information 2",
    "Media width",
    "Media type",
    "Fixed (0x00)",
    "Fixed (0x00)",
    "Reserved",
    "Mode",
    "Fixed (0x00)",
    "Media length",
    "Status type",
    "Phase type",
    "Phase number (high)",
    "Phase number (low)",
    "Notification number",
    "Reserved",
    "Reserved",
];

/// `hex_format` (`reader.py:113`).
pub fn hex_format(data: &[u8]) -> String {
    data.iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// A value of the reply: the table's name for the byte, or the byte itself when the table has
/// none (Python leaves the int in the dict).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Named {
    Name(&'static str),
    Unknown(u8),
}

fn lookup(table: &[(u8, &'static str)], value: u8) -> Named {
    match table.iter().find(|(k, _)| *k == value) {
        Some((_, name)) => Named::Name(name),
        None => Named::Unknown(value),
    }
}

/// The dict `interpret_response` returns (`reader.py:202-209`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status_type: Named,
    pub phase_type: Named,
    pub media_type: Named,
    pub media_width: u8,
    pub media_length: u8,
    pub errors: Vec<&'static str>,
}

/// `NameError(message, hex_format(data))` (`reader.py:162`, `:164`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameError(pub &'static str, pub String);

/// `interpret_response(data)` (`reader.py:159-210`).
pub fn interpret_response(data: &[u8]) -> Result<Response, NameError> {
    if data.len() < 32 {
        return Err(NameError(
            "Insufficient amount of data received",
            hex_format(data),
        ));
    }
    if !data.starts_with(b"\x80\x20\x42") {
        return Err(NameError(
            "Printer response doesn't start with the usual header (80:20:42)",
            hex_format(data),
        ));
    }
    // for i, byte_name in enumerate(RESP_BYTE_NAMES): logger.debug('Byte %2d %24s %02X', ...)
    let mut errors = Vec::new();
    let error_info_1 = data[8];
    let error_info_2 = data[9];
    for (error_bit, name) in RESP_ERROR_INFORMATION_1_DEF {
        if error_info_1 & (1 << error_bit) != 0 {
            // logger.error('Error: ' + ...)
            errors.push(name);
        }
    }
    for (error_bit, name) in RESP_ERROR_INFORMATION_2_DEF {
        if error_info_2 & (1 << error_bit) != 0 {
            // logger.error('Error: ' + ...)
            errors.push(name);
        }
    }

    let media_width = data[10];
    let media_length = data[17];

    // Each unknown value: logger.error("Unknown ... type %02X", ...)
    let media_type = lookup(&RESP_MEDIA_TYPES, data[11]);
    let status_type = lookup(&RESP_STATUS_TYPES, data[18]);
    let phase_type = lookup(&RESP_PHASE_TYPES, data[19]);

    Ok(Response {
        status_type,
        phase_type,
        media_type,
        media_width,
        media_length,
        errors,
    })
}
