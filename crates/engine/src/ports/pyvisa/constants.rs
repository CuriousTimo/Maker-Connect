//! pyvisa's constants (`constants.py`), attribute defaults (`attributes.py`), the defaults of
//! `MessageBasedResource` (`resources/messagebased.py:76-93`) and pyvisa-py's own
//! (`common.py`, `tcpip.py`), as far as this port uses them. Each value is extracted from the
//! reference by `scripts/scpi-audit-check.py`.

/// `VI_SUCCESS = _to_int(0x00000000)` (`constants.py:58`).
pub const VI_SUCCESS: i32 = 0;
/// `VI_SUCCESS_TERM_CHAR = _to_int(0x3FFF0005)` (`constants.py:62`).
pub const VI_SUCCESS_TERM_CHAR: i32 = 0x3FFF_0005;
/// `VI_SUCCESS_MAX_CNT = _to_int(0x3FFF0006)` (`constants.py:63`).
pub const VI_SUCCESS_MAX_CNT: i32 = 0x3FFF_0006;
/// `VI_ERROR_RSRC_NFOUND = _to_int(0xBFFF0011)` (`constants.py:88`).
pub const VI_ERROR_RSRC_NFOUND: i32 = 0xBFFF_0011_u32 as i32;
/// `VI_ERROR_TMO = _to_int(0xBFFF0015)` (`constants.py:91`).
pub const VI_ERROR_TMO: i32 = 0xBFFF_0015_u32 as i32;
/// `VI_ERROR_NSUP_ATTR_STATE = _to_int(0xBFFF001E)` (`constants.py:96`).
pub const VI_ERROR_NSUP_ATTR_STATE: i32 = 0xBFFF_001E_u32 as i32;
/// `VI_ERROR_IO = _to_int(0xBFFF003E)` (`constants.py:118`).
pub const VI_ERROR_IO: i32 = 0xBFFF_003E_u32 as i32;

/// `VI_TMO_IMMEDIATE = 0` (`constants.py:565`).
pub const VI_TMO_IMMEDIATE: u32 = 0;
/// `VI_TMO_INFINITE = 0xFFFFFFFF` (`constants.py:567`).
pub const VI_TMO_INFINITE: u32 = 0xFFFF_FFFF;

/// `AttrVI_ATTR_TMO_VALUE.default = 2000` (ms, `attributes.py`), set by `Session.__init__`
/// (pyvisa-py `sessions.py:403-406`).
pub const VI_ATTR_TMO_VALUE_DEFAULT: u32 = 2000;
/// `AttrVI_ATTR_TERMCHAR.default = 0x0A  # (linefeed)`.
pub const VI_ATTR_TERMCHAR_DEFAULT: u8 = 0x0A;
/// `AttrVI_ATTR_TERMCHAR_EN.default = False`.
pub const VI_ATTR_TERMCHAR_EN_DEFAULT: bool = false;
/// `AttrVI_ATTR_SEND_END_EN.default = True`.
pub const VI_ATTR_SEND_END_EN_DEFAULT: bool = true;
/// `AttrVI_ATTR_SUPPRESS_END_EN.default = False` (a serial session's; a TCPIP SOCKET session sets
/// True, [`TCPIP_SOCKET_SUPPRESS_END_EN`]).
pub const VI_ATTR_SUPPRESS_END_EN_DEFAULT: bool = false;
/// `self.attrs[ResourceAttribute.suppress_end_enabled] = True` (`tcpip.py`
/// `TCPIPSocketSession.after_parsing`, "to use same default as ni visa driver (NI-VISA 15.0)").
pub const TCPIP_SOCKET_SUPPRESS_END_EN: bool = true;

/// `constants.SerialTermination` (`constants.py`): `VI_ATTR_ASRL_END_IN`/`_OUT`'s values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SerialTermination {
    None,
    LastBit,
    TerminationChar,
    TerminationBreak,
}
/// `AttrVI_ATTR_ASRL_END_IN.default = constants.SerialTermination.termination_char`.
pub const VI_ATTR_ASRL_END_IN_DEFAULT: SerialTermination = SerialTermination::TerminationChar;
/// `AttrVI_ATTR_ASRL_END_OUT.default = constants.SerialTermination.none`.
pub const VI_ATTR_ASRL_END_OUT_DEFAULT: SerialTermination = SerialTermination::None;

/// `MessageBasedResource.CR: str = "\r"`.
pub const CR: &str = "\r";
/// `MessageBasedResource.LF: str = "\n"`.
pub const LF: &str = "\n";
/// `chunk_size: int = 20 * 1024`.
pub const CHUNK_SIZE: usize = 20 * 1024;
/// `query_delay: float = 0.0`.
pub const QUERY_DELAY: f64 = 0.0;
/// `_write_termination: str = CR + LF`.
pub const WRITE_TERMINATION: &str = "\r\n";
/// `_read_termination: Optional[str] = None`.
pub const READ_TERMINATION: Option<&str> = None;
/// `_encoding: str = "ascii"` (the only encoding this port has).
pub const ENCODING: &str = "ascii";

/// `common.py` `DEFAULT_OPEN_TIMEOUT = 2000.0` (ms).
pub const DEFAULT_OPEN_TIMEOUT: f64 = 2000.0;
/// `ResourceManager.open_resource(open_timeout = constants.VI_TMO_IMMEDIATE)` (`highlevel.py`).
pub const OPEN_TIMEOUT: u32 = VI_TMO_IMMEDIATE;
/// `TCPIPSocketSession.default_tcpip_port = 5025` (used by pyvisa-py's discovery only; a resource
/// name always carries its port).
pub const DEFAULT_TCPIP_PORT: u16 = 5025;
/// `self.max_recv_size = 4096` (`TCPIPSocketSession.after_parsing`).
pub const TCPIP_MAX_RECV_SIZE: usize = 4096;
/// `chunk_size = 4096` (`TCPIPSocketSession.write`).
pub const TCPIP_WRITE_CHUNK: usize = 4096;
/// pyserial's `Serial(baudrate=9600)`: pyvisa-py's `serial_for_url(port, timeout=..,
/// write_timeout=..)` passes none (`serial.py` `after_parsing`).
pub const PYSERIAL_BAUDRATE: i64 = 9600;

/// `str(VisaIOError(error_code))`: `"%s (%d): %s" % (abbreviation, error_code, description)` with
/// `completion_and_error_messages` (`errors.py`), for the codes this port returns.
pub fn visa_io_error(code: i32) -> String {
    let (abbreviation, description) = match code {
        VI_ERROR_TMO => (
            "VI_ERROR_TMO",
            "Timeout expired before operation completed.",
        ),
        VI_ERROR_IO => (
            "VI_ERROR_IO",
            "Could not perform operation because of I/O error.",
        ),
        VI_ERROR_RSRC_NFOUND => (
            "VI_ERROR_RSRC_NFOUND",
            "Insufficient location information or the requested device or resource is not present in the system.",
        ),
        VI_ERROR_NSUP_ATTR_STATE => (
            "VI_ERROR_NSUP_ATTR_STATE",
            "The specified state of the attribute is not valid, or is not supported as defined by the object.",
        ),
        _ => ("?", "Unknown code."),
    };
    format!("{abbreviation} ({code}): {description}")
}
