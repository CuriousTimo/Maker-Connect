#!/usr/bin/env python3
"""The SDK extension's check: nothing in docs/design/prusa-sdk-extension.md that the protocol has already.

Owner, 2026-11-21: parts were written for things the SDK already has (the bed mesh, layer triggers,
UPGRADE, a state's reason). This check makes that fail instead of relying on someone remembering to look.

It reads the page's table "Every addition" (one row per addition: name, kind, of, part, searched) and:

  1. Declared: every addition the page names is in that table. An upper-case name in backticks that is
     neither a reference's own name nor a declared addition, or a lower-case key in the first column of
     a part's table that is neither, fails ("undeclared").
  2. Not the protocol's: every declared command, telemetry key, INFO key, event field, endpoint, and
     kwarg of a command the protocol already has, is searched in the references, at their commits
     (wire.md "References"). A name a reference already uses fails ("the reference has it"), unless it
     is in REUSED below, with the reference's place and why it is the same thing.
     Not searched, by construction: a kwarg of a new command and a sub-key of a new key. They live
     only inside the addition, so they cannot clash with anything the protocol has.
  3. Searched: every row says what was looked at for the same *meaning* under another name, and each
     file it cites exists in its reference. A name check cannot see a meaning; this column is where
     the person writing the row shows they looked (the SDK's `reason` was the case it missed).

Not covered: a meaning the protocol has under another name, beyond what the "searched" column says.

Run with `python3 -I scripts/sdk-extension-check.py`. Standard library and git only."""
import os, re, subprocess, sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DOC = os.environ.get("SDK_EXTENSION_DOC") or os.path.join(ROOT, "docs", "design", "prusa-sdk-extension.md")


def ref_dir(name):
    """The reference checkouts live beside the worktrees, in the main checkout's reference/."""
    for base in (ROOT, os.path.join(ROOT, "..", "..", "..")):
        p = os.path.join(base, "reference", name)
        if os.path.isdir(p):
            return os.path.normpath(p)
    sys.exit(f"reference/{name} not found")


# The references, at the commits wire.md names; each with the paths that hold the printer protocol.
REFS = {
    "SDK": ("Prusa-Connect-SDK-Printer", "dea3ad5874f1b590cbe9652379b79662ffc03de4", ["prusa/connect/printer/"]),
    "PrusaLink": ("Prusa-Link", "3eb19177913806687638d591f4bde65f772a07ab", ["prusa/link/"]),
    "Buddy": ("buddy-9.1.0", "d63d016c5", ["src/connect/"]),
    "Connect": ("prusa-connect", "2e8c62b", ["internal/connector/xbuddy/"]),
}
SOURCE = re.compile(r"\.(py|cpp|hpp|h|go)$")

# A name a reference already has, used here with the reference's own meaning: (kind, name) -> why.
REUSED = {
    ("kwarg", "path"): "START_PRINT's own kwarg, read by PrusaLink (prusa_link.py:563-570)",
    ("telemetry", "printing_file_byte"): "PrusaLink's own field for the byte being printed (printer_adapter/job.py:246-250), kept local there; the same value, now sent (part 9)",
}

# Names in backticks that are no addition and no name of the printer protocol.
WORDS = {
    "raster2dymolw": "DYMO's CUPS filter (dymo-cups-drivers-1.4.0)",
    "w167h288": "a PageSize choice of DYMO's ppd/lw450.ppd",
    "SHA256SUMS": "the checksum list of our releases (crates/update)",
    "print_scale_data": "usbscale's function that reads a scale's report (usbscale.c:380-456)",
    "UNITS": "usbscale's table of unit names (usbscale.c:93-107)",
    "CHAN": "a field of OpenOSC's SYST:CAP? answer (src/scpi/system.cpp:56)",
    "CHAN1": "OpenOSC's channel 1 in SCPI (zoyi_gui core/framepump.cpp:1846)",
    "CHAN2": "OpenOSC's channel 2 in SCPI (zoyi_gui core/framepump.cpp:1846)",
    "SCAL": "OpenOSC's CHANn:SCAL, V/div (zoyi_gui core/framepump.cpp:1824)",
    "PROB": "OpenOSC's CHANn:PROB, the probe factor (zoyi_gui core/framepump.cpp:1825)",
    "SING": "OpenOSC's single acquisition (zoyi_gui core/framepump.cpp:1804)",
    "SPEC": "a DATA kind in OpenOSC's SYST:CAP? (zoyi_gui core/devicestate.h:104)",
    "BODE": "a DATA kind in OpenOSC's SYST:CAP? (zoyi_gui core/devicestate.h:105)",
    "BODECTL": "a DATA kind in OpenOSC's SYST:CAP? (zoyi_gui core/devicestate.h:106)",
    "SWAP": "a DATA kind in OpenOSC's SYST:CAP? (zoyi_gui core/framepump.cpp:1849)",
    "DATA": "the field of OpenOSC's SYST:CAP? that lists what it serves (OpenOSC src/scpi/system.cpp:57)",
    "sweep": "the fourth field of OpenOSC's BODE:STAT? (zoyi_gui ui/analysispanel.cpp:572)",
    "START": "a Bode setup row (zoyi_gui ui/analysispanel.cpp:331)",
    "DENSITY": "a Bode setup row (zoyi_gui ui/analysispanel.cpp:331)",
    "SETTLE": "a Bode setup row (zoyi_gui ui/analysispanel.cpp:331)",
    "AVERAGES": "a Bode setup row (zoyi_gui ui/analysispanel.cpp:331)",
    "DRIVE": "a Bode setup row (zoyi_gui ui/analysispanel.cpp:331)",
    "EXIT": "BODE:ACT EXIT, close the Bode panel (zoyi_gui ui/analysispanel.cpp:323)",
    "STOP": "OpenOSC's STOP and TRIG:STAT? answer (zoyi_gui core/framepump.cpp:1794, :1598)",
    "TFOR": "OpenOSC's force trigger (zoyi_gui ui/mainwindow.cpp:120)",
    "arm": "zoyi_gui's FramePump::arm (core/framepump.cpp:1800)",
    "center": "zoyi_gui's FramePump::center (core/framepump.cpp:1809)",
    "CONT": "zoyi_gui's DMM function word CONF:CONT (ui/dmmpanel.cpp:32)",
    "DIOD": "zoyi_gui's DMM function word CONF:DIOD (ui/dmmpanel.cpp:33)",
    "TEMP": "zoyi_gui's DMM function word CONF:TEMP (ui/dmmpanel.cpp:37)",
    "FREQ": "zoyi_gui's FUNC2 FREQ (ui/dmmpanel.cpp:239)",
    "HALF": "a zoyi_gui generator shape (ui/genpanel.cpp:17)",
    "RAMP": "a zoyi_gui generator shape (ui/genpanel.cpp:17)",
    "CUST": "a zoyi_gui generator level profile (ui/genpanel.cpp:20)",
    "FACT": "zoyi_gui's SOUR:SQU:DRIV FACT (ui/genpanel.cpp:123)",
    "REST": "zoyi_gui's OUTP:STAR REST (ui/genpanel.cpp:139)",
    "SCOP": "OpenOSC's SYST:MODE? answer for the scope (src/scpi/common.cpp:227)",
    "DMM": "OpenOSC's SYST:MODE? answer for the multimeter (src/scpi/common.cpp:227)",
    "GEN": "OpenOSC's SYST:MODE? answer for the generator (src/scpi/common.cpp:227)",
    "M115": "the firmware report OctoPrint asks a Marlin printer for (OctoPrint-1.11.8 comm.py)",
    "MACHINE_TYPE": "a field of a Marlin printer's M115 answer (Marlin gcode/host/M115.cpp)",
    "FIRMWARE_NAME": "a field of a Marlin printer's M115 answer (Marlin gcode/host/M115.cpp)",
    "EXTRUDER_COUNT": "a field of a Marlin printer's M115 answer (Marlin gcode/host/M115.cpp)",
    "SOURCE_CODE_URL": "a field of a Marlin printer's M115 answer (Marlin gcode/host/M115.cpp)",
    "NAME": "a field of a firmware's M115 answer OctoPrint reads beside VER (util/comm.py:2873-2898)",
    "AUTOLEVEL": "a Cap: line of a Marlin printer's M115 answer (Marlin gcode/host/M115.cpp:173)",
    "LEVELING_DATA": "a Cap: line of a Marlin printer's M115 answer (Marlin gcode/host/M115.cpp:182)",
    "parse_firmware_line": "OctoPrint's parser of the M115 answer (util/comm.py)",
    "parse_capability_line": "OctoPrint's parser of a Cap: line (util/comm.py:6593)",
    "get_sd_files": "OctoPrint's Printer's list of the card (printer/standard.py, the files API's names)",
    "on_comm_sd_files": "OctoPrint's callback with comm's list of the card (util/comm.py)",
    "sd_updated": "an action command OctoPrint takes from the printer (util/comm.py:2481)",
    "LONG_FILENAME_HOST_SUPPORT": "Marlin's option for long names in M20 L (Marlin Configuration_adv.h:1977)",
    "sd_files": "the port's telemetry to the agent (port.rs K19, #238), not on the wire to the hub",
    "M115_GEOMETRY_REPORT": "Marlin's option for the area: line of M115 (Marlin Configuration_adv.h:4193)",
    "X_MIN_POS": "a Marlin configuration value, the travel's start (Marlin gcode/host/M115.cpp:280)",
    "X_MAX_POS": "a Marlin configuration value, the travel's end (Marlin gcode/host/M115.cpp:281)",
    "X_BED_SIZE": "a Marlin configuration value, the bed's width (Marlin gcode/host/M115.cpp:279)",
    "area": "the line of a Marlin printer's M115 answer with its geometry (Marlin gcode/host/M115.cpp:289)",
    "build_volume": "Connect's device field the server fills from its table of models (prusa-connect httpapi/devices.go:301), not sent by a printer",
    "get_all_values": "riden-dongle's read of all values (src/riden_modbus/riden_modbus.cpp:137)",
    "subset": "get_all_values's argument for the first registers only (riden_modbus.cpp:137-146)",
    "set_voltage_set": "riden-dongle's write of V-SET (riden_modbus.cpp:259)",
    "set_current_set": "riden-dongle's write of I-SET (riden_modbus.cpp:269)",
    "set_output_on": "riden-dongle's write of the output switch (riden_modbus.cpp:319)",
    "set_over_voltage_protection": "riden-dongle's write of preset M0's OVP (riden_modbus.cpp:636)",
    "set_over_current_protection": "riden-dongle's write of preset M0's OCP (riden_modbus.cpp:641)",
    "M0_OVP": "riden-dongle's register of preset M0's OVP (riden_modbus_registers.h:81)",
    "M0_OCP": "riden-dongle's register of preset M0's OCP (riden_modbus_registers.h:82)",
    "who_am_i": "the MegaCell charger's identify request (megacnc mccprolib/api.py:114)",
    "get_cells_info": "the MegaCell charger's slot read (megacnc mccprolib/api.py:21)",
    "ach": "the MegaCell charger's charge command (megacnc API_README.md:216)",
    "adc": "the MegaCell charger's discharge command (megacnc API_README.md:217)",
    "esr": "the MegaCell charger's ESR command (megacnc API_README.md:221)",
    "asc": "the MegaCell charger's store command (megacnc API_README.md:226)",
    "success": "the MegaCell charger's answer to a command (megacnc API_README.md:228)",
    "require_media_loaded": "inkscape-silhouette's media check before a job (sendto_silhouette.py:457)",
    "safe_write": "inkscape-silhouette's chunked write (silhouette/Graphtec.py:835)",
    "moving": "a Silhouette cutter's status answer 1 (silhouette/Graphtec.py:194)",
    "unloaded": "a Silhouette cutter's status answer 2 (silhouette/Graphtec.py:195)",
    "progress_cb": "inkscape-silhouette's progress callback (silhouette/Graphtec.py:769)",
    "get_version": "inkscape-silhouette's firmware query (silhouette/Graphtec.py:1028)",
    "wait_done": "inkscape-silhouette's option to wait until the cutter stops (sendto_silhouette.py:311-313)",
    "wait_sec": "inkscape-silhouette's poll interval in its wait_done loop (sendto_silhouette.py:1302)",
    "query": "pyvisa's write-then-read of a message (pyvisa resources/messagebased.py:692)",
    "VI_ATTR_ASRL_END_IN": "VISA's attribute of how a serial read ends (pyvisa attributes.py AttrVI_ATTR_ASRL_END_IN)",
    "AP_STATE_FAILED": "OpenEPaperLink's AP state 5 (ESP32_AP-Flasher/include/serialap.h:10)",
    "AP_STATE_REQUIRED_POWER_CYCLE": "OpenEPaperLink's AP state 4 (ESP32_AP-Flasher/include/serialap.h:9)",
    "online": "OpenEPaperLink's page's text for AP state 1 (ESP32_AP-Flasher/wwwroot/main.js:24)",
}

def device_words():
    """Names of a device's own reference that the page cites, which are no protocol names: OctoPrint
    1.11.8's comm states (`comm.py` `MachineCom.STATE_*`, part 9)."""
    comm = os.path.join(ref_dir("OctoPrint-1.11.8"), "src", "octoprint", "util", "comm.py")
    text = open(comm, encoding="utf-8").read()
    return {n for n in re.findall(r"^\s+STATE_([A-Z_]+) = \d+", text, re.M)}


KINDS = {"command", "telemetry", "info", "event-field", "endpoint", "kwarg", "sub-key", "value", "name"}


def load_refs():
    files = {}
    for label, (name, commit, prefixes) in REFS.items():
        d = ref_dir(name)
        listing = subprocess.run(["git", "-C", d, "ls-tree", "-r", "--name-only", commit],
                                 check=True, capture_output=True, text=True).stdout.split()
        for path in listing:
            if SOURCE.search(path) and any(path.startswith(p) for p in prefixes) and "test" not in path:
                text = subprocess.run(["git", "-C", d, "show", f"{commit}:{path}"],
                                      check=True, capture_output=True, text=True).stdout
                files[(label, path)] = text
    return files


def ref_names(files):
    """Every quoted string and enum member in the references: the protocol's own names."""
    names = set()
    for text in files.values():
        names.update(re.findall(r"[\"']([A-Za-z_/][A-Za-z0-9_/.\-]*)[\"']", text))
        names.update(re.findall(r"^\s*([A-Z][A-Z0-9_]+)\s*=", text, re.M))
        names.update(re.findall(r"\b(?:def|func|class)\s+(?:\([^)]*\)\s*)?(\w+)", text))
    return names


def hits(files, name):
    enum = r"|^\s*" + re.escape(name) + r"\s*=" if name.isupper() else ""  # an enum member is upper case
    pat = re.compile(r"[\"']" + re.escape(name) + r"[\"']" + enum, re.M)
    out = []
    for (label, path), text in files.items():
        for m in pat.finditer(text):
            line = text.count("\n", 0, m.start()) + 1
            out.append(f"{label} {path}:{line}")
    return out


def table_after(lines, heading):
    """Rows of the first table under a heading, as lists of cells."""
    try:
        i = next(n for n, l in enumerate(lines) if l.strip() == heading)
    except StopIteration:
        sys.exit(f"no section {heading!r} in {DOC}")
    rows, started = [], False
    for l in lines[i + 1:]:
        if l.startswith("|"):
            started = True
            cells = [c.strip() for c in l.strip().strip("|").split("|")]
            if not set("".join(cells)) <= set("-: "):
                rows.append(cells)
        elif started:
            break
    return rows[1:], i


def unquote(cell):
    m = re.fullmatch(r"`([^`]+)`", cell)
    return m.group(1) if m else cell


def main():
    lines = open(DOC, encoding="utf-8").read().splitlines()
    rows, at = table_after(lines, "## Every addition")
    files = load_refs()
    known = ref_names(files)
    words = set(WORDS) | device_words()
    errors = []

    declared = set()
    for r in rows:
        if len(r) != 5:
            errors.append(f"row {r}: wants 5 cells (name, kind, of, part, searched)")
            continue
        name, kind, of, part, searched = unquote(r[0]), r[1], unquote(r[2]), r[3], r[4]
        declared.add(name)
        if kind not in KINDS:
            errors.append(f"{name}: kind {kind!r} is not one of {sorted(KINDS)}")
            continue
        # 3. what was searched, and the files it cites.
        if not searched or searched == "-":
            errors.append(f"{name}: says nothing of what was searched for the same meaning")
        for cite in re.findall(r"`([\w./-]+\.(?:py|cpp|hpp|go))(?::[\d,-]+)?`", searched):
            if not any(p.endswith(cite) for (_, p) in files):
                errors.append(f"{name}: cites {cite}, which is in none of the references")
        # 2. not the protocol's own name.
        searchable = kind in {"command", "telemetry", "info", "event-field", "endpoint"} or (
            kind == "kwarg" and of in known)
        if searchable and (kind, name) not in REUSED:
            found = hits(files, name)
            if found:
                errors.append(f"{name} ({kind}): the reference has it: {', '.join(found[:4])}")

    # 1. every addition the page names is declared.
    body = lines[:at]
    for n, l in enumerate(body, 1):
        for name in re.findall(r"`([A-Z][A-Z0-9_]{3,})`", l):
            if name not in known and name not in declared and name not in words:
                errors.append(f"line {n}: `{name}` is no reference's name and not in Every addition")
        for name in re.findall(r"`([a-z][a-z0-9_]*)`", l):
            if re.fullmatch(r"[0-9a-f]{7,40}", name):
                continue  # a commit
            if name not in known and name not in declared and name not in words:
                errors.append(f"line {n}: `{name}` is no reference's name and not in Every addition")

    commits = ", ".join(f"{k} {v[1][:8]}" for k, v in REFS.items())
    print(f"sdk-extension-check: {len(rows)} additions, against {commits} ({len(files)} files)")
    for e in errors:
        print("  FAIL", e)
    print("sdk-extension-check:", "FAILED" if errors else "all passed")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
