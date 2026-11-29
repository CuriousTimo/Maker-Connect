#!/usr/bin/env python3
"""Riden audit (docs/audits/riden.md): our port against riden-dongle 1ebbc768 and modbus-esp8266 4.1.1.

Cuts the reference's own code out of reference/ (modbus-esp8266 `_auchCRC` and `crc16`; riden-dongle
`begin`'s model table, the `riden_modbus.h` multipliers, `value_to_*`, `values_to_power`, `*_to_value`),
compiles it with c++ beside a few lines of glue, runs it and our crates/engine/examples/riden_check.rs on
the same inputs, and compares line by line.

    scripts/riden-audit-check.py
"""
import pathlib
import re
import subprocess
import sys
import tempfile

root = pathlib.Path(__file__).resolve().parent.parent
rtu = (root / "reference/modbus-esp8266/src/ModbusRTU.cpp").read_text()
cpp = (root / "reference/riden-dongle/src/riden_modbus/riden_modbus.cpp").read_text()
hdr = (root / "reference/riden-dongle/include/riden_modbus/riden_modbus.h").read_text()


def cut(text, start, end):
    i = text.index(start)
    return text[i : text.index(end, i) + len(end)]


table = cut(rtu, "static const uint16_t _auchCRC[] PROGMEM", "};")
crc = cut(rtu, "uint16_t ModbusRTUTemplate::crc16(", "\n}").replace("ModbusRTUTemplate::", "")
models = cut(cpp, "this->v_max = 60.1;", 'LOG_LN("Failed decoding power supply id");\n        return false;\n    }')
multis = "\n".join(l for l in hdr.splitlines() if re.match(r"\s*double [vip](_in)?_multi = ", l))
convs = "\n".join(
    cut(cpp, f"{t} RidenModbus::{f}(", "\n}").replace("RidenModbus::", "")
    for t, f in [("double", "value_to_voltage"), ("double", "value_to_voltage_in"), ("double", "value_to_current"),
                 ("double", "values_to_power"), ("uint16_t", "voltage_to_value"), ("uint16_t", "current_to_value")])

glue = f"""
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <iostream>
#include <sstream>
#include <string>
#define PROGMEM
#define pgm_read_word(p) (*(p))
#define highByte(w) ((uint8_t)((w) >> 8))
#define lowByte(w) ((uint8_t)((w) & 0xff))
#define LOG_LN(x)
{table}
{crc}
struct Range {{ double multiplier; const char *name; }};
struct R {{
{multis}
    double v_max, i_max; int precision = 2; Range i_multi_ranges[2]; std::string type;
    bool model(uint16_t id) {{
        {models}
        return true;
    }}
{convs}
}};
static std::string f(double d) {{ uint64_t u; memcpy(&u, &d, 8); char b[32]; snprintf(b, sizeof b, "%016llx", (unsigned long long)u); return b; }}
static std::string g(double d) {{ std::ostringstream o; o << d; return o.str(); }}
int main() {{
    std::string line;
    while (std::getline(std::cin, line)) {{
        std::istringstream in(line); std::string op; in >> op;
        if (op == "crc") {{
            unsigned a; std::string hex; in >> a >> hex; uint8_t pdu[256]; int n = hex.size() / 2;
            for (int i = 0; i < n; i++) pdu[i] = std::stoi(hex.substr(2 * i, 2), nullptr, 16);
            uint16_t c = crc16(a, pdu, n);
            printf("%02x%02x\\n", c >> 8, c & 0xff);  // rawSend: newCrc >> 8, then newCrc & 0xFF
        }} else if (op == "model") {{
            unsigned id; in >> id; R r;
            if (r.model(id)) std::cout << r.type << " " << g(r.v_multi) << " " << g(r.i_multi) << " "
                                       << g(r.p_multi) << " " << g(r.v_in_multi) << "\\n";
            else std::cout << "none\\n";
        }} else {{
            unsigned id, v, hi, lo; double d; in >> id >> v >> hi >> lo >> d; R r; r.model(id);
            uint16_t p[2] = {{(uint16_t)hi, (uint16_t)lo}};
            std::cout << f(r.value_to_voltage(v)) << " " << f(r.value_to_current(v)) << " "
                      << f(r.value_to_voltage_in(v)) << " " << f(r.values_to_power(p)) << " "
                      << r.voltage_to_value(d) << " " << r.current_to_value(d) << "\\n";
        }}
    }}
}}
"""

# The examples: frames we send and the RD6006W answered (2026-11-29), every model id boundary,
# register values and settings within the RD6006's range.
inputs = []
for a, pdu in [(1, "030000000a"), (1, "03000a0005"), (1, "0300000001"), (1, "0300000014"), (1, "0300140014"),
               (1, "0300280003"), (1, "0600080190"), (1, "0600090bb8"), (1, "0600120001"), (1, "0600120000"),
               (1, "0304ea9e0000"), (1, "8302"), (2, "0300000001"), (255, "ff")]:
    inputs.append(f"crc {a} {pdu}")
for id in [0, 60059, 60060, 60062, 60064, 60065, 60066, 60119, 60120, 60124, 60125, 60129, 60130, 60180,
           60184, 60185, 60189, 60190, 60240, 60241, 60301, 65535]:
    inputs.append(f"model {id}")
for id in [60062, 60065, 60180, 60185, 60301]:
    for v, hi, lo, d in [(0, 0, 0, 0.0), (500, 0, 2415, 5.0), (3000, 1, 0, 3.0), (6000, 0xFFFF, 0xFFFF, 0.123),
                         (65535, 0, 1, 1.005), (1234, 2, 3456, 2.675), (1, 0, 9, 0.001)]:
        inputs.append(f"conv {id} {v} {hi} {lo} {d}")
stdin = "\n".join(inputs) + "\n"

with tempfile.TemporaryDirectory() as t:
    src, exe = pathlib.Path(t) / "ref.cpp", pathlib.Path(t) / "ref"
    src.write_text(glue)
    subprocess.run(["c++", "-std=c++17", "-O0", "-w", str(src), "-o", str(exe)], check=True)
    theirs = subprocess.run([str(exe)], input=stdin, capture_output=True, text=True, check=True).stdout.splitlines()
ours = subprocess.run(["cargo", "run", "-q", "-p", "maker-connect-engine", "--example", "riden_check"],
                      cwd=root, input=stdin, capture_output=True, text=True, check=True).stdout.splitlines()

# Where ours differs on purpose (docs/rules/drivers.md, Riden): the RD6012P's current ranges are not ported.
expected = {f"model {id}" for id in range(60125, 60130)}
identical, differ = 0, []
for i, a, b in zip(inputs, ours, theirs):
    if a == b:
        identical += 1
    elif i in expected:
        print(f"  {i}: differs as documented (ours {a!r}, riden-dongle {b!r})")
    else:
        differ.append(f"{i}: ours {a!r}, reference {b!r}")
if len(ours) != len(theirs):
    differ.append(f"line count: ours {len(ours)}, reference {len(theirs)}")
print(f"{identical}/{len(inputs)} identical")
for line in differ:
    print("  " + line)
sys.exit(1 if differ else 0)
