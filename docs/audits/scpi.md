# Audit: SCPI instruments, the general framework (agent; #319, part 14 of the SDK extension)

Reference (owner, 2026-12-08): pyvisa-py (`4a241ee55fedf4fad3c089ae39c6174f2c34c208`, pyvisa/pyvisa-py, MIT),
`reference/pyvisa-py`, and where pyvisa-py stands on it pyvisa (`a2997728d484764fbd13c0157e4a98a74ceba103`,
pyvisa/pyvisa, MIT), `reference/pyvisa`: its resource defaults, `write`, `read`, `query`, the resource names.
pyserial 3.5 (pyvisa-py's `serial` extra) on the reference's side; on ours the pyserial port of `ports/octoprint`.
Ours: `crates/engine/src/ports/pyvisa/` (`constants.rs`, `rname.rs`, `sessions.rs`, `tcpip.rs`, `serial.rs`,
`messagebased.rs`; `port.rs` is ours), the agent's `Kind::Scpi`, the hub's `scpi.instrument`.
Checker: `scripts/scpi-audit-check.py`, run with the reference's own Python
(`reference/pyvisa-py/.venv/bin/python -I scripts/scpi-audit-check.py`; Python 3.13.18, `typing_extensions`,
pyserial 3.5; pyvisa and pyvisa-py imported from their checkouts). It reads every constant below from the
reference and compares it with `constants.rs`, runs pyvisa-py itself (`ResourceManager("@py")`, `open_resource`,
`read_termination`, `query("*IDN?")`) against a fake instrument in every scenario below and compares with
`crates/engine/src/ports/pyvisa/pyvisa_expected.json`, which the Rust tests hold the port to. No instrument was
used: nothing here was tried on a real one.

## Constants

Each read from the reference by the checker and compared with `constants.rs`; tests: the scenarios below.

| Item | Reference | Ours | Result |
|---|---|---|---|
| `VI_SUCCESS` | `constants.py` 0 | same | identical |
| `VI_SUCCESS_TERM_CHAR` | `constants.py` 0x3FFF0005 | same | identical |
| `VI_SUCCESS_MAX_CNT` | `constants.py` 0x3FFF0006 | same | identical |
| `VI_ERROR_RSRC_NFOUND` | `constants.py` 0xBFFF0011 | same, and `str(VisaIOError)` | identical |
| `VI_ERROR_TMO` | `constants.py` 0xBFFF0015 | same, and `str(VisaIOError)` | identical |
| `VI_ERROR_NSUP_ATTR_STATE` | `constants.py` 0xBFFF001E | same, and `str(VisaIOError)` | identical |
| `VI_ERROR_IO` | `constants.py` 0xBFFF003E | same, and `str(VisaIOError)` | identical |
| `VI_TMO_IMMEDIATE` | `constants.py` 0 | same | identical |
| `VI_TMO_INFINITE` | `constants.py` 0xFFFFFFFF | same | identical |
| `VI_ATTR_TMO_VALUE_DEFAULT` | `attributes.py` 2000 ms | same | identical |
| `VI_ATTR_TERMCHAR_DEFAULT` | `attributes.py` 0x0A | same | identical |
| `VI_ATTR_TERMCHAR_EN_DEFAULT` | `attributes.py` False | same | identical |
| `VI_ATTR_SEND_END_EN_DEFAULT` | `attributes.py` True | same | identical |
| `VI_ATTR_SUPPRESS_END_EN_DEFAULT` | `attributes.py` False | same | identical |
| `VI_ATTR_ASRL_END_IN_DEFAULT` | `attributes.py` `termination_char` | same | identical |
| `VI_ATTR_ASRL_END_OUT_DEFAULT` | `attributes.py` `none` | same | identical |
| `CR` | `messagebased.py` `"\r"` | same | identical |
| `LF` | `messagebased.py` `"\n"` | same | identical |
| `CHUNK_SIZE` | `messagebased.py` `20 * 1024` | same | identical |
| `QUERY_DELAY` | `messagebased.py` 0.0 | same | identical |
| `WRITE_TERMINATION` | `messagebased.py` `CR + LF` | same | identical |
| `READ_TERMINATION` | `messagebased.py` None | same | identical |
| `ENCODING` | `messagebased.py` `"ascii"` | same | identical |
| `DEFAULT_OPEN_TIMEOUT` | pyvisa-py `common.py` 2000.0 ms | same | identical |
| `OPEN_TIMEOUT` | pyvisa `open_resource(open_timeout=VI_TMO_IMMEDIATE)` | same | identical |
| `DEFAULT_TCPIP_PORT` | pyvisa-py `tcpip.py` 5025 (discovery only; the name carries the port) | same | identical |
| `TCPIP_MAX_RECV_SIZE` | `TCPIPSocketSession.after_parsing` 4096 | same | identical |
| `TCPIP_WRITE_CHUNK` | `TCPIPSocketSession.write` 4096 | same | identical |
| `TCPIP_SOCKET_SUPPRESS_END_EN` | `TCPIPSocketSession.after_parsing` True | same | identical |
| `PYSERIAL_BAUDRATE` | pyserial `Serial(baudrate=9600)`; pyvisa-py passes none | same | identical |

## Scenarios: pyvisa-py itself and the port against the same fake instrument

The instrument takes what comes and, after a line feed, answers once in the pieces given (50 ms apart). Both sides:
`open_resource(name)`, the read termination set when one is given, `query("*IDN?")`, `close()`. Compared: every byte
the instrument received, and the string `query` returned or the exception it raised (class and text). Test:
`ports::pyvisa::tests::the_port_does_what_pyvisa_py_does`.

| Item | Read termination | Answer | pyvisa-py (sent; returned) | Result |
|---|---|---|---|---|
| `socket-defaults` | pyvisa's default (none) | `…\n` | `*IDN?\r\n`; `VI_ERROR_TMO` after 2 s | identical |
| `socket-lf` | `\n` | `…\n` | `*IDN?\r\n`; the answer | identical |
| `socket-crlf` | `\r\n` | `…\r\n` | the answer | identical |
| `socket-lf-answer-crlf` | `\n` | `…\r\n` | the answer with its `\r` | identical |
| `socket-crlf-answer-lf` | `\r\n` | `…\n` | the answer with its `\n` (warning) | identical |
| `socket-lf-in-pieces` | `\n` | three pieces | the answer | identical |
| `socket-lf-long` | `\n` | 5000 bytes | all 5000 (received in pieces of up to 4096) | identical |
| `socket-lf-two-answers` | `\n` | two lines at once | the first line | identical |
| `socket-lf-silent` | `\n` | none | `VI_ERROR_TMO` | identical |
| `socket-lf-not-ascii` | `\n` | a byte 0xE9 | `UnicodeDecodeError` | identical |
| `socket-cr` | `\r` | `…\r` | the answer | identical |
| `socket-ambiguous` | `\n\n` | | nothing sent; `ValueError` "ambiguous ending" | identical |
| `serial-defaults` | pyvisa's default (none) | `…\n` | the answer with its `\n` (ended by `VI_ATTR_ASRL_END_IN`) | identical (see S1) |
| `serial-crlf` | `\r\n` | `…\r\n` | the answer | identical (S1) |
| `serial-cr` | `\r` | `…\r` | the answer | identical (S1) |
| `serial-in-pieces` | pyvisa's default | three pieces | the answer with its `\n` | identical (S1) |
| `serial-silent` | pyvisa's default | none | `VI_ERROR_TMO` | identical (S1) |

Resource names: 14 names parsed by pyvisa's `rname.parse_resource_name` and by `rname::from_string` (class, fields or
the `InvalidResourceName` text): identical (test `names_are_parsed_as_pyvisa_parses_them`). Names of the classes not
covered are refused as not covered (test `other_classes_are_not_covered`).

Run 2026-12-08 on macOS: 30 of 30 constants, 17 of 17 scenarios, 14 of 14 names identical.

## Where ours differs

- S1. The serial scenarios run pyvisa-py's `SerialSession` port over a test stand-in for pyserial (a raw pseudo
  terminal, `read(1)` with the 2 s timeout) in `tests.rs`, not over the agent's pyserial port (`ports/octoprint`,
  the `serialport` crate), which cannot open a pseudo terminal: its DTR call answers ENOTTY, which pyserial ignores.
  So the session's read and write are compared; opening a real serial port is that pyserial port's, as audited for
  OctoPrint.
- `select.select` is `poll(2)` on Unix and WinSock's `select` on Windows; `time.time()` is the system clock as there.
- A host name is resolved by Rust's `ToSocketAddrs`, its first IPv4 address taken; CPython's `AF_INET` socket asks
  `getaddrinfo` for IPv4 only. Not compared (the scenarios use 127.0.0.1).
- Exceptions pyvisa-py lets through (an OS error of `send`/`recv`, pyserial's `SerialException`): their texts are
  Rust's or the pyserial port's, not Python's. `warnings.warn` and pyvisa's `logger.debug` are not passed on.
- What is asked and when is ours (`port.rs`), as a pyvisa user's script is its user's: `*IDN?` once after the open,
  no poll, no retry; a failure leaves the device not connected with the error as its problem.

## Not covered

- USBTMC (pyvisa-py `usb.py`, `protocols/usbtmc.py`, over pyusb): not ported. Too large to port faithfully in this
  step; an instrument on USB waits for it.
- `TCPIP::…::INSTR` (VXI-11, HiSLIP), VICP, GPIB, Prologix, USB RAW, PXI, VXI: refused as not covered.
- pyserial's URLs (`loop://`, `socket://`, …) as an ASRL board; a baud rate other than pyserial's 9600 (pyvisa's
  `baud_rate`); `VI_ATTR_ASRL_END_IN`/`END_OUT` other than their defaults; `send_end`, `io_protocol`.
- `clear`, `flush`, `read_stb`, `assert_trigger`, locks, events, `read_bytes`, ASCII and binary value transfers,
  encodings other than `ascii`, `query_delay` other than 0, `write_termination` other than CR LF.
- A refused TCP connection: pyvisa-py's `select` reports the failed socket ready, the open succeeds and the first
  `send` raises the OS error; ours does the same by construction, not compared (the text is the OS's).
- Splitting the `*IDN?` answer into make, model, serial and firmware: no reference on disk does it (IEEE 488.2 is not
  here): not checked; the answer is kept as one string.
- Python's `int()` of other Unicode decimal digits in a port number.
- Windows: built (clippy), not run against the reference.
