#!/usr/bin/env python3
"""SCPI audit (docs/audits/scpi.md): our port `crates/engine/src/ports/pyvisa` against pyvisa-py
4a241ee with pyvisa a299772 (#319).

1. Constants: every default and code the port uses is read from the reference's own source
   (`attributes.py`, `constants.py`, `resources/messagebased.py`, pyvisa-py's `common.py`,
   `tcpip.py`) and from pyvisa itself (`str(VisaIOError(code))`), and compared with
   `crates/engine/src/ports/pyvisa/constants.rs`.
2. Behaviour: pyvisa-py itself (`ResourceManager("@py")`, `open_resource`, `read_termination`,
   `query("*IDN?")`) is run against a fake instrument, over a TCP socket and over a pseudo
   terminal, in each scenario of SCENARIOS; what the instrument received and what `query` returned
   or raised are written to `crates/engine/src/ports/pyvisa/pyvisa_expected.json`. The Rust test
   `ports::pyvisa::tests::the_port_does_what_pyvisa_py_does` runs the port against the same fake
   instrument and compares with that file. Resource names are parsed by pyvisa's `rname` the same way.
3. The audit lists every scenario and every constant.

Run with the reference's own Python (3.10 or later; pyvisa's syntax):

    reference/pyvisa-py/.venv/bin/python -I scripts/scpi-audit-check.py           # compare
    reference/pyvisa-py/.venv/bin/python -I scripts/scpi-audit-check.py --write   # write the file

The venv: Python 3.13 with `typing_extensions` and `pyserial` 3.5 (pyvisa-py's `serial` extra);
pyvisa and pyvisa-py are imported from their checkouts, not installed.
"""
import json
import os
import pathlib
import re
import socket
import sys
import threading
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
EXPECTED = ROOT / "crates/engine/src/ports/pyvisa/pyvisa_expected.json"
CONSTANTS_RS = ROOT / "crates/engine/src/ports/pyvisa/constants.rs"
AUDIT = ROOT / "docs/audits/scpi.md"
COMMITS = {"pyvisa-py": "4a241ee55fedf4fad3c089ae39c6174f2c34c208", "pyvisa": "a2997728d484764fbd13c0157e4a98a74ceba103"}


def ref_dir(name):
    """reference/ of this checkout, else the main checkout's (beside the worktrees)."""
    for base in (ROOT, ROOT / ".." / ".." / ".."):
        p = (base / "reference" / name).resolve()
        if p.is_dir():
            return p
    sys.exit(f"reference/{name} not found")


PYVISA = ref_dir("pyvisa")
PYVISA_PY = ref_dir("pyvisa-py")
for name, path in (("pyvisa", PYVISA), ("pyvisa-py", PYVISA_PY)):
    head = (path / ".git" / "HEAD").read_text().strip()
    if head.startswith("ref:"):
        head = (path / ".git" / head.split()[1]).read_text().strip()
    if head != COMMITS[name]:
        sys.exit(f"reference/{name} is at {head}, the audit is of {COMMITS[name]}")
sys.path[:0] = [str(PYVISA), str(PYVISA_PY)]

import pyvisa  # noqa: E402
from pyvisa import attributes, constants, errors, rname  # noqa: E402
from pyvisa.resources import messagebased  # noqa: E402
from pyvisa_py import common, tcpip  # noqa: E402

failures = []


def check(what, ours, theirs):
    if ours != theirs:
        failures.append(f"{what}: ours {ours!r}, the reference's {theirs!r}")


# --- 1. constants --------------------------------------------------------------------------

rs = CONSTANTS_RS.read_text()


def rs_const(name):
    m = re.search(rf"pub const {name}: [^=]+= ([^;]+);", rs)
    if not m:
        failures.append(f"constants.rs has no {name}")
        return None
    v = m.group(1).strip()
    v = re.sub(r"_u32 as i32$", "", v)
    if v in ("true", "false"):
        return v == "true"
    if v.startswith('"'):
        return json.loads(v)
    if v.startswith("Some("):
        return json.loads(v[5:-1])
    if v == "None":
        return None
    if v.startswith("SerialTermination::"):
        return {"None": "none", "LastBit": "last_bit", "TerminationChar": "termination_char",
                "TerminationBreak": "termination_break"}[v.split("::")[1]]
    if v == "VI_TMO_IMMEDIATE":
        return constants.VI_TMO_IMMEDIATE
    v = v.replace("_", "")
    if v == "20 * 1024":
        return 20 * 1024
    n = float(v) if "." in v else int(v, 0)
    if isinstance(n, int) and n >= 0x80000000 and n <= 0xFFFFFFFF and name.startswith("VI_ERROR"):
        n -= 1 << 32
    return n


def attr(name):
    return attributes.AttributesByID[getattr(constants, name)].default


CONSTANTS = [
    ("VI_SUCCESS", constants.VI_SUCCESS),
    ("VI_SUCCESS_TERM_CHAR", constants.VI_SUCCESS_TERM_CHAR),
    ("VI_SUCCESS_MAX_CNT", constants.VI_SUCCESS_MAX_CNT),
    ("VI_ERROR_RSRC_NFOUND", constants.VI_ERROR_RSRC_NFOUND),
    ("VI_ERROR_TMO", constants.VI_ERROR_TMO),
    ("VI_ERROR_NSUP_ATTR_STATE", constants.VI_ERROR_NSUP_ATTR_STATE),
    ("VI_ERROR_IO", constants.VI_ERROR_IO),
    ("VI_TMO_IMMEDIATE", constants.VI_TMO_IMMEDIATE),
    ("VI_TMO_INFINITE", constants.VI_TMO_INFINITE),
    ("VI_ATTR_TMO_VALUE_DEFAULT", attr("VI_ATTR_TMO_VALUE")),
    ("VI_ATTR_TERMCHAR_DEFAULT", attr("VI_ATTR_TERMCHAR")),
    ("VI_ATTR_TERMCHAR_EN_DEFAULT", attr("VI_ATTR_TERMCHAR_EN")),
    ("VI_ATTR_SEND_END_EN_DEFAULT", attr("VI_ATTR_SEND_END_EN")),
    ("VI_ATTR_SUPPRESS_END_EN_DEFAULT", attr("VI_ATTR_SUPPRESS_END_EN")),
    ("VI_ATTR_ASRL_END_IN_DEFAULT", attr("VI_ATTR_ASRL_END_IN").name),
    ("VI_ATTR_ASRL_END_OUT_DEFAULT", attr("VI_ATTR_ASRL_END_OUT").name),
    ("CR", messagebased.MessageBasedResource.CR),
    ("LF", messagebased.MessageBasedResource.LF),
    ("CHUNK_SIZE", messagebased.MessageBasedResource.chunk_size),
    ("QUERY_DELAY", messagebased.MessageBasedResource.query_delay),
    ("WRITE_TERMINATION", messagebased.MessageBasedResource._write_termination),
    ("READ_TERMINATION", messagebased.MessageBasedResource._read_termination),
    ("ENCODING", messagebased.MessageBasedResource._encoding),
    ("DEFAULT_OPEN_TIMEOUT", common.DEFAULT_OPEN_TIMEOUT),
    ("DEFAULT_TCPIP_PORT", tcpip.TCPIPSocketSession.default_tcpip_port),
]
# the defaults pyvisa's ResourceManager.open_resource passes (its signature)
import inspect  # noqa: E402

CONSTANTS.append(("OPEN_TIMEOUT", inspect.signature(pyvisa.ResourceManager.open_resource).parameters["open_timeout"].default))
# values written inline in pyvisa-py's source: read from it
tcpip_src = (PYVISA_PY / "pyvisa_py/tcpip.py").read_text()
sock_src = tcpip_src[tcpip_src.index("class TCPIPSocketSession"):]
CONSTANTS.append(("TCPIP_MAX_RECV_SIZE", int(re.search(r"self\.max_recv_size = (\d+)", sock_src).group(1))))
CONSTANTS.append(("TCPIP_WRITE_CHUNK", int(re.search(r"\n        chunk_size = (\d+)", sock_src).group(1))))
CONSTANTS.append(("TCPIP_SOCKET_SUPPRESS_END_EN",
                  re.search(r"self\.attrs\[ResourceAttribute\.suppress_end_enabled\] = (\w+)", sock_src).group(1) == "True"))
import serial  # noqa: E402

CONSTANTS.append(("PYSERIAL_BAUDRATE", inspect.signature(serial.Serial.__init__).parameters["baudrate"].default))

for name, theirs in CONSTANTS:
    check(f"constant {name}", rs_const(name), theirs)

# str(VisaIOError(code)) as constants.rs' visa_io_error writes it
for code in (constants.VI_ERROR_TMO, constants.VI_ERROR_IO, constants.VI_ERROR_RSRC_NFOUND,
             constants.VI_ERROR_NSUP_ATTR_STATE):
    abbreviation, description = errors.completion_and_error_messages[code]
    if f'"{abbreviation}",' not in rs or f'"{description}",' not in rs:
        failures.append(f"visa_io_error: {abbreviation} / {description!r} not in constants.rs")

# --- 2. behaviour ------------------------------------------------------------------------------

ANSWER = "ACME,Model 1,SN42,1.0"
GAP_S = 0.05

# name, transport, read termination (None: pyvisa's default), the instrument's answer in pieces
# (sent GAP_S apart, after it received a line feed); [] is no answer.
SCENARIOS = [
    ("socket-defaults", "socket", None, [ANSWER + "\n"]),
    ("socket-lf", "socket", "\n", [ANSWER + "\n"]),
    ("socket-crlf", "socket", "\r\n", [ANSWER + "\r\n"]),
    ("socket-lf-answer-crlf", "socket", "\n", [ANSWER + "\r\n"]),
    ("socket-crlf-answer-lf", "socket", "\r\n", [ANSWER + "\n"]),
    ("socket-lf-in-pieces", "socket", "\n", ["ACME,Mo", "del 1,SN4", "2,1.0\n"]),
    ("socket-lf-long", "socket", "\n", ["X" * 5000 + "\n"]),
    ("socket-lf-two-answers", "socket", "\n", [ANSWER + "\n" + "SECOND\n"]),
    ("socket-lf-silent", "socket", "\n", []),
    ("socket-lf-not-ascii", "socket", "\n", ["ACME,Modél\n"]),
    ("socket-cr", "socket", "\r", [ANSWER + "\r"]),
    ("socket-ambiguous", "socket", "\n\n", [ANSWER + "\n"]),
    ("serial-defaults", "serial", None, [ANSWER + "\n"]),
    ("serial-crlf", "serial", "\r\n", [ANSWER + "\r\n"]),
    ("serial-cr", "serial", "\r", [ANSWER + "\r"]),
    ("serial-in-pieces", "serial", None, ["ACME,Mo", "del 1,SN4", "2,1.0\n"]),
    ("serial-silent", "serial", None, []),
]


class Instrument:
    """The fake instrument: takes what comes; after a line feed, answers in pieces once."""

    def __init__(self, recv, send):
        self.recv, self.send = recv, send
        self.got = bytearray()

    def serve(self, pieces):
        answered = False
        while True:
            try:
                data = self.recv()
            except OSError:
                return
            if not data:
                return
            self.got += data
            if not answered and b"\n" in self.got:
                answered = True
                for i, p in enumerate(pieces):
                    if i:
                        time.sleep(GAP_S)
                    self.send(p.encode("latin-1"))


def outcome(f):
    try:
        return "ok:" + f()
    except Exception as e:  # the exception as pyvisa raises it
        return f"{type(e).__name__}: {e}"


def run(name, transport, termination, pieces):
    rm = pyvisa.ResourceManager("@py")
    if transport == "socket":
        srv = socket.socket()
        srv.bind(("127.0.0.1", 0))
        srv.listen(1)
        port = srv.getsockname()[1]
        holder = {}

        def accept():
            c, _ = srv.accept()
            inst = Instrument(lambda: c.recv(65536), c.sendall)
            holder["inst"] = inst
            inst.serve(pieces)
            c.close()

        t = threading.Thread(target=accept, daemon=True)
        t.start()
        resource_name = f"TCPIP::127.0.0.1::{port}::SOCKET"
    else:
        master, slave = os.openpty()
        holder = {"inst": Instrument(lambda: os.read(master, 65536), lambda b: os.write(master, b))}
        t = threading.Thread(target=holder["inst"].serve, args=(pieces,), daemon=True)
        t.start()
        resource_name = f"ASRL{os.ttyname(slave)}::INSTR"

    def query():
        inst = rm.open_resource(resource_name)
        try:
            if termination is not None:
                inst.read_termination = termination
            return inst.query("*IDN?")
        finally:
            inst.close()

    result = outcome(query)
    time.sleep(0.2)
    if transport == "socket":
        t.join(2)
        srv.close()
    else:
        os.close(slave)
        os.close(master)
    rm.close()
    got = bytes(holder["inst"].got) if "inst" in holder else b""
    return {"name": name, "transport": transport, "read_termination": termination,
            "answer": pieces, "sent": got.decode("latin-1"), "result": result}


NAMES = [
    "TCPIP::192.168.1.20::5025::SOCKET",
    "TCPIP0::192.168.1.20::5025::SOCKET",
    "tcpip::instrument.local::5025::SOCKET",
    "TCPIP::192.168.1.20::SOCKET",
    "TCPIP::192.168.1.20::99999::SOCKET",
    "TCPIP::192.168.1.20::abc::SOCKET",
    "TCPIP::192.168.1.20:: 5025 ::SOCKET",
    "TCPIP::::5025::SOCKET",
    "ASRL/dev/ttyUSB0::INSTR",
    "ASRL3::INSTR",
    "ASRL::INSTR",
    "ASRL/dev/ttyUSB0",
    "ASRL",
    "FOO::1::INSTR",
]


def parse(name):
    try:
        r = rname.parse_resource_name(name)
    except rname.InvalidResourceName as e:
        return {"error": str(e)}
    return {"class": type(r).__name__, "fields": {f: getattr(r, f) for f in r._fields}}


def behaviour():
    return {
        "reference": COMMITS,
        "python": sys.version.split()[0],
        "pyserial": serial.VERSION,
        "scenarios": [run(*s) for s in SCENARIOS],
        "names": [{"name": n, **parse(n)} for n in NAMES],
    }


got = behaviour()
if "--write" in sys.argv:
    EXPECTED.write_text(json.dumps(got, indent=1, ensure_ascii=False) + "\n")
    print(f"wrote {EXPECTED.relative_to(ROOT)}")
else:
    want = json.loads(EXPECTED.read_text())
    for a, b in zip(got["scenarios"], want["scenarios"]):
        check(f"scenario {a['name']}", b, a)
    check("scenario count", len(want["scenarios"]), len(got["scenarios"]))
    check("names", want["names"], got["names"])

# --- 3. the audit names every scenario and constant -------------------------------------------

audit = AUDIT.read_text() if AUDIT.exists() else ""
for s in SCENARIOS:
    if f"`{s[0]}`" not in audit:
        failures.append(f"the audit does not list scenario {s[0]}")
for name, _ in CONSTANTS:
    if f"`{name}`" not in audit:
        failures.append(f"the audit does not list constant {name}")

for f in failures:
    print("FAIL", f)
print(f"{len(CONSTANTS)} constants, {len(SCENARIOS)} scenarios, {len(NAMES)} names: "
      + ("all as the reference" if not failures else f"{len(failures)} failures"))
sys.exit(1 if failures else 0)
