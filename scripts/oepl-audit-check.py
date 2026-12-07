#!/usr/bin/env python3
"""OpenEPaperLink v2 link audit (docs/audits/oepl-v2-link.md): crates/oepl against OpenEPaperLink fb76dc8.

Compiles OpenEPaperLink's own oepl-radio-v2.h and ESP32_AP-Flasher/src/v2transport.cpp, unchanged, with
host stand-ins for Arduino/FreeRTOS (scripts/oepl/stub) and a fake radio (scripts/oepl/harness.cpp);
runs it and crates/oepl/examples/v2_check.rs on the same script; compares the output per case: every
byte written to the radio with its time, every log line, every event handed to addRXQueue, every
return value. Then checks that each "Reference" cell of the audit table cites lines that hold the
quoted name.

    scripts/oepl-audit-check.py
"""
import os
import pathlib
import re
import subprocess
import sys
import tempfile

root = pathlib.Path(__file__).resolve().parent.parent
ref = root / "reference/OpenEPaperLink"
if not ref.exists():  # a worktree: reference/ is in the main checkout
    ref = pathlib.Path(subprocess.run(["git", "rev-parse", "--path-format=absolute", "--git-common-dir"],
                                      cwd=root, capture_output=True, text=True, check=True).stdout.strip()).parent / "reference/OpenEPaperLink"
head = (ref / ".git/HEAD").read_text().strip()
if not head.startswith("fb76dc8"):
    sys.exit(f"reference/OpenEPaperLink is at {head}, the audit is for fb76dc8")

MAC = "0102030405060708"
ADR = "".join(f"{i:02x}" for i in range(0x10, 0x10 + 21))


def le(v, n):
    return (v & ((1 << 8 * n) - 1)).to_bytes(n, "little").hex()


def pat(n, seed=0):
    """n bytes with zeros in them: (i * 7 + seed) % 5 == 0 gives 0x00."""
    return "".join("00" if (i * 7 + seed) % 5 == 0 else f"{(i * 31 + seed) % 256:02x}" for i in range(n)) or "-"


ACK, NAK, STATUS, HELLO_REPLY = 0x7E, 0x7F, 0x82, 0x81
cases = {}

# --- framing primitives -----------------------------------------------------------------------------
cases["layout"] = ["layout"]
cases["consts"] = ["consts"]
cases["crc"] = [f"crc {h}" for h in ["-", "00", "313233343536373839", "7e0001", pat(240), "ff" * 300]]
enc = ["-", "00", "0000", "11", "110022", "1100", "0011", "11220033", pat(253, 1).replace("00", "01"),
       "01" * 253, "01" * 254, "01" * 255, "01" * 508, "01" * 254 + "00", pat(261), "00" * 261]
cases["cobs_encode"] = [f"enc {h}" for h in enc]
cases["cobs_decode"] = (
    [f"dec {h} 300" for h in ["01", "0101", "02110100", "0311220233", "ff" + "01" * 254, "ff" + "01" * 254 + "01"]]
    + [f"dec {h} {m}" for h, m in [("0311220233", 4), ("0311220233", 3), ("0311220233", 5), ("0211", 1), ("0211", 0)]]
    + [f"dec {h} 300" for h in ["00", "0311", "031100", "0200", "05112233"]]  # malformed / truncated
)
build = [(0x01, 0, 0, "02010d00"), (0x02, 1, 0, "-"), (0x7E, 5, 1, "-"), (0x06, 255, 2, pat(256)),
         (0x06, 3, 0, le(0x1122334455667788, 8) + le(4096, 4) + le(9000, 4) + pat(240)),
         (0x04, 9, 0, MAC + "00" * 19), (0x40, 0, 0, "00" * 49), (0x08, 0, 0, pat(257))]
cases["build_frame"] = [f"build {t} {s} {f} {p}" for t, s, f, p in build]
cases["check_frame"] = [f"check {h}" for h in ["-", "7e00", "7e0001", "7e0001b41f", "7e0001b41e", "7e0001b51f",
                                               "7e00011fb4", "0200001d0f", "0200001d0e"]]

# --- request: stop-and-wait, retries, NAK, typed reply ------------------------------------------------
st = le(123456, 4) + "0b" + "ff" + "0a" + "01" + le(2, 2) + le(3, 2) + le(0, 2) + le(100, 4) + le(200, 4) + "0000" * 4 + "00"
cases["request_ack"] = ["reset", "reply 1 0 126 w 1 -", "request 2 -", "reply 2 3 126 w 1 -", f"request 4 {MAC}{'00' * 19}"]
cases["request_status"] = ["reset", f"reply 1 1 130 w 1 {st}", "request 8 -"]
cases["request_long_reply_cut_at_48"] = ["reset", f"reply 1 1 130 w 1 {pat(60)}", "request 8 -"]
cases["request_nak"] = ["reset", "reply 1 1 127 w 1 04", "request 4 -", "reset", "reply 1 1 127 w 1 -", "request 4 -"]
cases["request_retry_then_ack"] = ["reset", "reply 3 2 126 w 1 -", "request 2 -"]
cases["request_late_ack_29_30"] = ["reset", "reply 1 29 126 w 1 -", "request 2 -", "reset", "reply 1 30 126 w 1 -", "request 2 -",
                                   "reset", "reply 1 31 126 w 1 -", "request 2 -"]
cases["request_no_answer"] = ["reset", "request 2 -", "request 2 -"]
cases["request_wrong_seq_ignored"] = ["reset", "reply 1 1 126 9 1 -", "reply 2 1 126 w 1 -", "request 2 -"]
cases["request_bad_crc_reply"] = ["reset", "replyraw 1 1 037e0001b41e00", "reply 2 1 126 w 1 -", "request 2 -"]
cases["request_seq_wraps"] = sum([[f"reply {i} 0 126 w 1 -", "request 2 -"] for i in range(1, 260)], ["reset"])
cases["request_payload_too_long"] = ["reset", f"request 6 {pat(257)}"]

# --- sendChunks / sendBlock -------------------------------------------------------------------------
VER = 0x1122334455667788


def acks(n, delay=1, skip=(), nak=()):
    out = []
    for k in range(1, n + 1):
        if k in skip:
            continue
        out.append(f"reply {k} {delay} {NAK if k in nak else ACK} w 1 {'04' if k in nak else '-'}")
    return out


cases["block_one_chunk_240"] = ["reset"] + acks(1) + [f"block {VER} 0 240 {pat(240)}"]
cases["block_4096"] = ["reset"] + acks(18) + [f"block {VER} 8192 10000 {pat(4096, 3)}"]
cases["block_last_short"] = ["reset"] + acks(4) + [f"block {VER} 4096 4801 {pat(705, 2)}"]
cases["block_1_byte"] = ["reset"] + acks(1) + [f"block {VER} 0 1 00"]
cases["block_empty"] = ["reset", f"block {VER} 0 0 -"]
cases["block_acks_out_of_order"] = ["reset"] + [f"reply {k} {d} 126 w 1 -" for k, d in
                                                 [(1, 9), (2, 2), (3, 5), (4, 1), (5, 1), (6, 3), (7, 1)]] + [f"block {VER} 0 1500 {pat(1500)}"]
cases["block_chunk_retransmit"] = ["reset"] + acks(9, skip=(2,)) + [f"block {VER} 0 1500 {pat(1500)}"]
cases["block_chunk_nak"] = ["reset"] + acks(6, nak=(3,)) + [f"block {VER} 0 1500 {pat(1500)}"]
cases["block_no_answer"] = ["reset", f"block {VER} 0 720 {pat(720)}"]
cases["block_slow_acks"] = ["reset"] + acks(10, delay=29) + [f"block {VER} 0 1500 {pat(1500)}"]

# --- reception: events, ACK/NAK, repeats, onIdle, garbage --------------------------------------------
ci = MAC + le(777, 4) + "c4" + "aa" + "00" + "0b" + le(0x4447, 2) + "00" + le(VER, 8) + "03" + ADR
dn = MAC + le(VER, 8) + le(3 * 4096, 4) + le(4096, 4) + le(150, 2)
xe = MAC + le(VER, 8)
bs = MAC + le(VER, 8) + "02" + "2a" + "2c" + le(-5, 2)
trd = MAC + le(5, 4) + "c0" + "40"
cases["event_checkin"] = ["reset", f"feed 0 64 0 0 {ci}", "idle 2", f"feed 0 64 1 0 {ci[:-2]}", "idle 2"]
cases["event_data_needed"] = ["reset", f"feed 0 65 7 0 {dn}", "idle 2", f"feed 0 65 8 0 {MAC + le(VER, 8) + le(300 * 4096, 4) + le(1, 4) + '0000'}", "idle 2"]
cases["event_xfer_complete_timeout"] = ["reset", f"feed 0 67 1 0 {xe}", f"feed 0 68 2 0 {xe}", "idle 2", f"feed 0 67 3 0 {xe[:-2]}", "idle 2"]
cases["event_tag_return_data"] = ["reset", f"feed 0 69 1 0 {trd + pat(20)}", f"feed 0 69 2 0 {trd}", f"feed 0 69 3 0 {trd + pat(150)}", "idle 2"]
cases["event_block_served"] = ["reset", f"feed 0 66 1 0 {bs}", "idle 2"]
cases["event_log"] = ["reset", f"feed 0 70 1 0 03{b'hello radio'.hex()}", f"feed 0 70 2 0 03", "idle 2"]
cases["event_repeat_seq"] = ["reset", f"feed 0 67 5 0 {xe}", f"feed 0 67 5 2 {xe}", f"feed 0 67 6 0 {xe}", "idle 2"]
cases["event_unknown_type"] = ["reset", "feed 0 71 4 0 -", "feed 0 63 5 0 -", "feed 0 1 6 0 -", "idle 2"]
cases["response_without_request"] = ["reset", "feed 0 126 0 1 -", f"feed 0 64 0 0 {ci}", "idle 2"]
cases["rx_bad_crc_and_truncated"] = ["reset", "feedraw 0 037e0001b41e00", "feedraw 0 03430100", "feedraw 0 00",
                                     "feedraw 0 0200", "feedraw 0 ff0100", "idle 3"]
cases["rx_on_idle_drops_partial"] = ["reset", "feedraw 0 0443", "idle 25", f"feed 0 67 9 0 {xe}", "idle 2",
                                     "feedraw 0 0443", "idle 5", f"feed 0 67 10 0 {xe}", "idle 2"]
cases["rx_overlong_discarded"] = ["reset", f"feedraw 0 {'11' * 300}00", f"feed 0 67 9 0 {xe}", "idle 2"]
cases["event_during_request"] = ["reset", f"feed 2 64 0 0 {ci}", "reply 1 5 126 w 1 -", "request 2 -", "idle 1"]

# --- the start (bringAPOnline) and the supervision (APTask), against the fake C6 ------------------------
# Each case is a fresh process: "boot" is an S3 that just started. "c6" puts the fake C6 radio of the
# harness (main.c processAscii :356-382, v2link.c handleFrame :98-126, v2HandleRequest :514-583) on
# the line; "c6set" changes it.
NOISE = (b"RES>RDY>" + b"I (312) MAIN: CC1101 NOT detected.\r\n" + b"I (318) MAIN: C6 ready!\r\n").hex()
cases["start_clean"] = ["boot", "c6", "online", "ap"]
cases["start_no_ack_then_ack"] = ["boot", "c6", "c6set deaf 0 3200", "online", "ap"]
cases["start_never_ack"] = ["boot", "c6", "c6set deaf 0 99999", "online", "ap"]
cases["start_cap_without_framing"] = ["boot", "c6", f"c6set caps {0x0E}", "online", "ap"]
cases["start_hello_fails_then_succeeds"] = ["boot", "c6", "c6set drophello 2", "online", "ap"]
cases["start_hello_fails_round_again"] = ["boot", "c6", "c6set drophello 3", "online", "ap"]
cases["start_noise_res_cc1101"] = ["boot", "c6", "rb 115200", f"feedraw 505 {NOISE}", "online", "ap"]
cases["start_no_sch"] = ["boot", "c6", "c6set sch 0", "online", "ap"]
cases["start_s3_restart_radio_in_v2"] = ["boot", "c6", "c6set v2", "online", "ap"]
cases["status_applied"] = ["reset", "c6", "c6set v2", "c6set crc 3 1", "info", "ap", "ping", "c6set crc 4 1", "ping", "ap"]
cases["set_config_11_10"] = ["reset", "c6", "c6set v2", "scp 11 10", "ap", "scp 12 10", "scp 0 127", "info", "ap"]
cases["data_avail_cancel"] = ["boot", "c6", "online", f"avail {MAC} {VER} 9000 32 0 5 20", f"avail {MAC} {VER} 9000 32 0 5 20",
                              f"avail {MAC} {VER + 1} 0 0 0 10 0", f"cancel {MAC}", "ap"]
cases["heartbeat_ok"] = ["boot", "c6", "aptask 5000", "ap"]
cases["heartbeat_3_missed_restart"] = ["boot", "c6", "c6set deaf 3000 6600", "aptask 25000", "ap"]
cases["heartbeat_2_missed_recovers"] = ["boot", "c6", "c6set deaf 3000 4600", "aptask 7000", "ap"]

def run_cases(cmd, **kw):
    """Runs each case on its own process input, so outputs line up per case."""
    res = {}
    for name, lines in cases.items():
        res[name] = subprocess.run(cmd, input="\n".join(lines) + "\n", capture_output=True, text=True, check=True, **kw).stdout
    return res


# The build the C6 radio comes with: an S3 board with a C6 and no flasher pins (platformio.ini
# [env:ESP32_S3_16_8_4inch_AP], :256-288), without HAS_SUBGHZ (no CC1101 on the owner's DevKitC-1).
BUILD = ["-DC6_OTA_FLASHING", "-DFLASHER_AP_MOSI=-1", "-DFLASHER_AP_RESET=1", "-DFLASHER_AP_POWER={-1}",
         "-DFLASHER_AP_TXD=40", "-DFLASHER_AP_RXD=44", "-DPOWER_NO_SOFT_POWER"]
with tempfile.TemporaryDirectory() as t:
    exe = pathlib.Path(t) / "ref"
    src = ref / "ESP32_AP-Flasher/src"
    addcrc = pathlib.Path(t) / "addcrc.inc"  # addCRC, checkCRC: newproto.cpp:108-121, unchanged
    lines = (src / "newproto.cpp").read_text().splitlines()
    assert lines[107].startswith("void addCRC(") and lines[120] == "}"
    addcrc.write_text("\n".join(lines[107:121]) + "\n")
    cc = ["c++", "-std=c++17", "-O0", "-w", "-I", str(root / "scripts/oepl/stub"), "-I", str(ref / "ESP32_AP-Flasher/include")] + BUILD
    subprocess.run(cc + [f'-DV2_CPP="{src / "v2transport.cpp"}"', f'-DADDCRC_INC="{addcrc}"',
                         f'-DSERIALAP_CPP="{src / "serialap.cpp"}"', str(root / "scripts/oepl/harness.cpp"),
                         str(root / "scripts/oepl/serialap_tu.cpp"), str(src / "legacytransport.cpp"), "-o", str(exe)], check=True)
    theirs = run_cases([str(exe)])
subprocess.run(["cargo", "build", "-q", "-p", "mc-oepl", "--example", "v2_check"], cwd=root, check=True)
target = pathlib.Path(os.environ.get("CARGO_TARGET_DIR", root / "target"))
if not target.is_absolute():
    target = root / target
ours = run_cases([str(target / "debug/examples/v2_check")])

if os.environ.get("OEPL_DUMP"):  # OEPL_DUMP=case,case: print the reference's output of those cases
    for name in os.environ["OEPL_DUMP"].split(","):
        print(f"===== {name}\n{theirs[name]}")
bad = []
for name in cases:
    a, b = ours[name].splitlines(), theirs[name].splitlines()
    if a == b:
        print(f"  {name}: identical ({len(b)} lines)")
    else:
        bad.append(name)
        for i, (x, y) in enumerate(zip(a + [""] * len(b), b + [""] * len(a))):
            if x != y:
                print(f"  {name}: DIFFERS at line {i + 1}:\n    ours   {x}\n    theirs {y}")
                break
print(f"{len(cases) - len(bad)}/{len(cases)} cases identical")

# The audit's citations: `name` (file:a-b) must name a line in that range.
audit = (root / "docs/audits/oepl-v2-link.md").read_text()
cites = re.findall(r"`([A-Za-z0-9_]+)` \(`?([\w./-]+\.(?:h|cpp)):(\d+)-(\d+)`?\)", audit)
miss = []
for name, f, a, b in cites:
    src = next(ref.rglob(f.split("/")[-1])) if "/" not in f else ref / f
    lines = src.read_text().splitlines()[int(a) - 1:int(b)]
    if not any(name in l for l in lines):
        miss.append(f"{name} not in {f}:{a}-{b}")
print(f"{len(cites) - len(miss)}/{len(cites)} cited line ranges hold")
for m in miss:
    print("  " + m)
sys.exit(1 if bad or miss or not cites else 0)
