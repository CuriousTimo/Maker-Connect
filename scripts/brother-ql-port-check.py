#!/usr/bin/env python3
"""Brother QL port (#307): our Rust `ports/brother_ql` against brother_ql, mechanically.

The one reference is brother_ql (pklaus/brother_ql, GPL-3.0-or-later) at BROTHER_QL_COMMIT, in
reference/brother_ql, installed with its runtime in reference/.venv-brother-ql (Python 3.14,
pillow 12.3.0, pyusb 1.3.1, packbits 0.6, attrs, future, click). The script re-runs itself there.

1. Real `BrotherQLRaster` gets the calls of `conversion.convert()` (`conversion.py:71-198`, its
   try/except blocks kept) for every model of `ALL_MODELS`, with exception_on_warning off and on,
   endless and die-cut media, one image and two (red); compression off (packbits is not ported).
   Each case's bytes (or its exception) go to crates/engine/tests/brother_ql/expected.txt.
   Also `convert()` (convert.txt), `interpret_response()` (response.txt), and the backends
   (backends.txt): `helpers.send()`/`list_available_devices()` on a recording fake pyusb backend,
   `network.py` against a local TCP server.
2. `cargo test -p maker-connect-engine brother_ql` runs the same cases on the port and compares.
Exit 0 only when every case is identical.
"""

import os
import subprocess
import sys
from pathlib import Path

BROTHER_QL_COMMIT = "0dee94b5fc3721159bae556b8bd2d975f92b7b8b"
ROOT = Path(__file__).resolve().parent.parent
VENV_PY = ROOT / "reference" / ".venv-brother-ql" / "bin" / "python"
OUT = ROOT / "crates" / "engine" / "tests" / "brother_ql" / "expected.txt"

if Path(sys.prefix).resolve() != VENV_PY.parent.parent.resolve():
    os.execv(str(VENV_PY), [str(VENV_PY), "-I", __file__, *sys.argv[1:]])

head = subprocess.run(["git", "-C", str(ROOT / "reference" / "brother_ql"), "rev-parse", "HEAD"],
                      capture_output=True, text=True, check=True).stdout.strip()
assert head == BROTHER_QL_COMMIT, f"reference/brother_ql is at {head}"

from PIL import Image  # noqa: E402
from brother_ql.raster import BrotherQLRaster  # noqa: E402
from brother_ql.models import ALL_MODELS  # noqa: E402
from brother_ql.exceptions import BrotherQLUnsupportedCmd  # noqa: E402

# (name, mtype, mwidth, mlength, feed_margin): conversion.py:162-173's three media branches.
MEDIA = [("endless", 0x0A, 62, 0, 35), ("diecut", 0x0B, 29, 90, 0), ("ptendless", 0x00, 12, 0, 14)]
HEIGHT = 3


def image(width, k):
    """The same "L" picture the Rust test makes: pixel (x, y) = (x*7 + y*13 + k) % 256."""
    im = Image.new("L", (width, HEIGHT))
    im.putdata([(x * 7 + y * 13 + k) % 256 for y in range(HEIGHT) for x in range(width)])
    return im


def case(model, ewarn, media, red):
    _, mtype, mwidth, mlength, margin = media
    qlr = BrotherQLRaster(model)
    qlr.exception_on_warning = ewarn
    try:
        try:
            qlr.add_switch_mode()
        except BrotherQLUnsupportedCmd:
            pass
        qlr.add_invalidate()
        qlr.add_initialize()
        try:
            qlr.add_switch_mode()
        except BrotherQLUnsupportedCmd:
            pass
        qlr.add_status_information()
        qlr.mtype, qlr.mwidth, qlr.mlength = mtype, mwidth, mlength
        qlr.pquality = 1
        qlr.add_media_and_quality(HEIGHT)
        try:
            qlr.add_autocut(True)
            qlr.add_cut_every(1)
        except BrotherQLUnsupportedCmd:
            pass
        try:
            qlr.dpi_600 = False
            qlr.cut_at_end = True
            qlr.two_color_printing = red
            qlr.add_expanded_mode()
        except BrotherQLUnsupportedCmd:
            pass
        qlr.add_margins(margin)
        w = qlr.get_pixel_width()
        if red:
            qlr.add_raster_data(image(w, 0), image(w, 101))
        else:
            qlr.add_raster_data(image(w, 0))
        qlr.add_print()
        return qlr.data.hex()
    except Exception as e:  # noqa: BLE001
        return f"error {type(e).__name__}: {e}"


# --- conversion.convert(): real brother_ql on PNG files, the port on the same files ---
import hashlib  # noqa: E402
import random  # noqa: E402
from brother_ql.conversion import convert  # noqa: E402
from brother_ql.labels import ALL_LABELS, FormFactor  # noqa: E402

PNG_DIR = OUT.parent / "png"
PNG_DIR.mkdir(parents=True, exist_ok=True)


def png(name, mode, size, seed):
    """Flat areas with a noisy band (rows 8-23, so the files stay small), saved as PNG by Pillow."""
    rnd = random.Random(seed)
    w, h = size
    bands = {"1": 1, "L": 1, "P": 1, "LA": 2, "RGB": 3, "RGBA": 4}[mode]
    px = []
    for y in range(h):
        for x in range(w):
            flat = (x // 9 + y // 7) % 3
            vals = tuple((rnd.randrange(256) if 8 <= y < 24 or flat == 0 and y % 50 == 0 else (0, 255)[flat - 1]) for _ in range(bands))
            px.append(vals[0] if bands == 1 else vals)
    base = "L" if mode in ("1", "P") else mode
    im = Image.new(base, size)
    im.putdata(px)
    if mode == "1":
        im = im.convert("1")
    elif mode == "P":
        im = im.convert("P")
    path = PNG_DIR / f"{name}.png"
    im.save(path)
    return path


MODES = ["L", "RGB", "RGBA", "LA", "P", "1"]
CONV_MODELS = ["QL-580N", "QL-1060N", "QL-500", "PT-P750W"]
# Every mode on these labels; on the others one mode a size, in turn.
ALL_MODES_ON = ("62", "102", "29x90", "102x51", "d24", "pt24")
OPTIONS = [
    ("default", {}),
    ("dither", {"dither": True}),
    ("nocut", {"cut": False}),
    ("lq", {"hq": False}),
    ("t50", {"threshold": 50.0}),
    ("r90", {"rotate": "90"}),
    ("r180", {"rotate": "180"}),
    ("r270", {"rotate": "270"}),
    ("r0", {"rotate": "0"}),
    ("dpi600", {"dpi_600": True}),
]
conv_lines = []
seed = 0
for label in ALL_LABELS:
    w, h = label.dots_printable
    if label.form_factor in (FormFactor.ENDLESS, FormFactor.PTOUCH_ENDLESS):
        sizes = [("wide", (w, 40)), ("small", (97, 31)), ("big", (w + 53, 23))]
    else:
        sizes = [("exact", (w, h)), ("turned", (h, w)), ("wrong", (w + 1, h)), ("x2", (2 * w, 2 * h))]
    for sname, size in sizes:
        modes = MODES if label.identifier in ALL_MODES_ON else [MODES[seed % len(MODES)]]
        for mode in modes:
            seed += 1
            name = f"{label.identifier}-{sname}-{mode}"
            path = png(name, mode, size, seed)
            for model in CONV_MODELS:
                for oname, kw in OPTIONS:
                    qlr = BrotherQLRaster(model)
                    qlr.exception_on_warning = True
                    try:
                        data = convert(qlr, [str(path)], label.identifier, **kw)
                        got = f"{len(data)} {hashlib.md5(data).hexdigest()}"
                    except Exception as e:  # noqa: BLE001
                        got = f"error {type(e).__name__}: {e}"
                    conv_lines.append(f"{name}.png {model} {label.identifier} {oname}|{got}")
(OUT.parent / "convert.txt").write_text("\n".join(conv_lines) + "\n")
print(f"{len(conv_lines)} convert cases")

# --- reader.interpret_response(): every byte value at each position it reads, and the errors ---
from brother_ql.reader import interpret_response  # noqa: E402

base = bytearray(b"\x80\x20\x42" + bytes(29))
replies = [bytes(base), bytes(base[:31]), b"", b"\x80\x20\x43" + bytes(29), bytes(base) + b"\x01\x02"]
for pos in (8, 9, 10, 11, 17, 18, 19):
    for v in range(256):
        r = bytearray(base)
        r[pos] = v
        replies.append(bytes(r))
rnd = random.Random(7)
for _ in range(500):
    replies.append(b"\x80\x20\x42" + bytes(rnd.randrange(256) for _ in range(29 + rnd.randrange(4))))
resp_lines = []
for r in replies:
    try:
        d = interpret_response(r)
        got = repr(sorted(d.items()))
    except NameError as e:
        got = f"NameError {e.args!r}"
    resp_lines.append(f"{r.hex()}|{got}")
(OUT.parent / "response.txt").write_text("\n".join(resp_lines) + "\n")
print(f"{len(resp_lines)} response cases")

# --- backends: helpers.send() and pyusb.list_available_devices() on a fake pyusb backend (every
# operation recorded, as labelle-port-check.py's FakeBackend), network.py against a local TCP
# server. pyusb.py:50 is run with the owner's fix (2026-12-03, journal:brother-ql:0013):
# `get_string(dev, 256, dev.iSerialNumber)` is pyusb 1.0.0b1's (length, index); here (index). ---
def backends_section():
    import array
    import gc
    import json
    import socket
    import threading
    import weakref
    import usb.core
    import usb.util
    from brother_ql.backends import helpers, pyusb as bq_pyusb

    class Desc:
        def __init__(self, **fields): self.__dict__.update(fields)
        def __getattr__(self, name): return 0

    class Fake:
        def __init__(self, log, devices):
            self.log, self.devices = log, devices
            self.state = {id(d): dict(active=1, drivers={i[0]: i[3] for i in d["ifaces"]}, replies=list(d["replies"]))
                          for d in devices}
            self.writes = 0
        def rec(self, h, text): self.log.append(f"{h['bus']}.{h['addr']} {text}")
        def enumerate_devices(self): yield from self.devices
        def get_device_descriptor(self, d):
            return Desc(bLength=18, bDescriptorType=1, idVendor=d["vid"], idProduct=d["pid"], bDeviceClass=d["cls"],
                        bNumConfigurations=1, iManufacturer=0, iProduct=0, iSerialNumber=d["serial"],
                        bus=d["bus"], address=d["addr"])
        def groups(self, d):
            out = {}
            for i in d["ifaces"]: out.setdefault(i[0], []).append(i)
            return list(out.values())
        def get_configuration_descriptor(self, d, config):
            if config != 0: raise IndexError
            return Desc(bLength=9, bDescriptorType=2, bNumInterfaces=len(self.groups(d)), bConfigurationValue=1)
        def get_interface_descriptor(self, d, intf, alt, config):
            g = self.groups(d)
            if intf >= len(g) or alt >= len(g[intf]): raise IndexError
            n, a, cls, bound, eps = g[intf][alt]
            return Desc(bLength=9, bDescriptorType=4, bInterfaceNumber=n, bAlternateSetting=a, bInterfaceClass=cls,
                        bNumEndpoints=len(eps))
        def get_endpoint_descriptor(self, d, ep, intf, alt, config):
            address, kind = self.groups(d)[intf][alt][4][ep]
            return Desc(bLength=7, bDescriptorType=5, bEndpointAddress=address, bmAttributes=kind, wMaxPacketSize=64)
        def open_device(self, d):
            h = dict(d); h["_dev"] = d
            self.rec(h, "open_device"); return h
        def close_device(self, h): self.rec(h, "close_device")
        def get_configuration(self, h):
            v = self.state[id(h["_dev"])]["active"]; self.rec(h, f"get_configuration -> {v}"); return v
        def set_configuration(self, h, v):
            self.rec(h, f"set_configuration {v}"); self.state[id(h["_dev"])]["active"] = v
        def is_kernel_driver_active(self, h, i):
            if "nokernelapi" in h["flags"]:
                self.rec(h, f"is_kernel_driver_active {i} -> NotImplementedError"); raise NotImplementedError
            v = self.state[id(h["_dev"])]["drivers"][i]; self.rec(h, f"is_kernel_driver_active {i} -> {v}"); return v
        def detach_kernel_driver(self, h, i):
            self.rec(h, f"detach_kernel_driver {i}"); self.state[id(h["_dev"])]["drivers"][i] = False
        def attach_kernel_driver(self, h, i):
            self.rec(h, f"attach_kernel_driver {i}"); self.state[id(h["_dev"])]["drivers"][i] = True
        def claim_interface(self, h, i): self.rec(h, f"claim_interface {i}")
        def release_interface(self, h, i): self.rec(h, f"release_interface {i}")
        def write(self, kind, h, ep, data, timeout):
            self.rec(h, f"{kind}_write {ep:02x} {bytes(data).hex()} {timeout}")
            self.writes += 1
            if "failwrite" in h["flags"]: raise usb.core.USBTimeoutError("Operation timed out", -7, 110)
            return len(data)
        def read(self, kind, h, ep, buff, timeout):
            q = self.state[id(h["_dev"])]["replies"]
            r = bytes.fromhex(q.pop(0)) if q else b""
            self.rec(h, f"{kind}_read {ep:02x} {len(buff)} {timeout}")
            buff[:len(r)] = array.array("B", r)
            return len(r)
        def bulk_write(self, h, ep, intf, data, timeout): return self.write("bulk", h, ep, data, timeout)
        def intr_write(self, h, ep, intf, data, timeout): return self.write("intr", h, ep, data, timeout)
        def bulk_read(self, h, ep, intf, buff, timeout): return self.read("bulk", h, ep, buff, timeout)
        def intr_read(self, h, ep, intf, buff, timeout): return self.read("intr", h, ep, buff, timeout)
        def ctrl_transfer(self, h, bm, req, value, index, buff, timeout):
            self.rec(h, f"ctrl_transfer {bm:02x} {req:02x} {value:04x} {index:04x} {len(buff)} {timeout}")
            if bm & 0x80 and req == 6 and value >> 8 == 3:
                i = value & 0xFF
                if i == 0:
                    if "nolangid" in h["flags"]: raise usb.core.USBError("Pipe error", -9, 32)
                    data = [4, 3, 0x09, 0x04]
                else:
                    text = f"SN{i}".encode("utf-16-le")
                    data = [2 + len(text), 3] + list(text)
                buff[:len(data)] = array.array("B", data)
                return len(data)
            raise usb.core.USBError("Pipe error", -9, 32)
        def __getattr__(self, name):
            def other(*args): self.log.append(f"{name} (not expected)")
            return other

    def status_text(st):
        state = repr(sorted(st["printer_state"].items())) if st["printer_state"] else "None"
        return f"{st['outcome']} {st['instructions_sent']} {st['did_print']} {st['ready_for_next_job']} {state}"

    def finish():
        weakref.finalize._exitfunc()
        weakref.finalize._shutdown = False
        gc.collect()

    real_find, real_get_string = usb.core.find, usb.util.get_string
    usb.util.get_string = lambda dev, length, index, langid=None: real_get_string(dev, index, langid)

    def run_usb(scene):
        log = []
        fake = Fake(log, scene["devices"])
        usb.core.find = lambda **kw: real_find(backend=fake, **kw)
        try:
            if scene["op"] == "list":
                got = " ".join(r["identifier"] for r in bq_pyusb.list_available_devices())
            else:
                got = status_text(helpers.send(bytes.fromhex(scene["data"]), scene["spec"], scene["backend"],
                                               scene["blocking"]))
        except Exception as e:  # noqa: BLE001
            got = f"error {type(e).__name__}: {e}"
            del e
        finish()
        usb.core.find = real_find
        return ";".join(log) + "|" + got

    def dev(bus, addr, pid=0x2015, vid=0x04f9, cls=0, iface_cls=7, serial=3, flags=(), replies=(), bound=False,
            eps=((0x81, 2), (0x02, 2))):
        return dict(bus=bus, addr=addr, vid=vid, pid=pid, cls=cls, serial=serial, flags=list(flags),
                    replies=list(replies),
                    ifaces=[[0, 0, iface_cls, bound, [list(e) for e in eps]]])

    def reply(status=0x00, phase=0x00, err1=0, err2=0, n=32):
        r = bytearray(b"\x80\x20\x42" + bytes(29))
        r[8], r[9], r[10], r[11], r[17], r[18], r[19] = err1, err2, 62, 0x0A, 0, status, phase
        return bytes(r[:n]).hex()

    done = [reply(0x06, 0x01), reply(0x01), reply(0x06, 0x00)]
    data = "1b40" * 3
    sends = [
        ("printed", [dev(1, 4, replies=done)], "usb://0x04f9:0x2015", None, True),
        ("printed, explicit backend", [dev(1, 4, replies=done)], "usb://0x04f9:0x2015/SN3", "pyusb", True),
        ("hex specifier", [dev(1, 4, replies=done)], "0x04f9:0x2015", None, True),
        ("empty reads between", [dev(1, 4, replies=["", "", reply(0x01), "", reply(0x06, 0x00)])],
         "usb://0x04f9:0x2015", None, True),
        ("not blocking", [dev(1, 4)], "usb://0x04f9:0x2015", None, False),
        ("printer error", [dev(1, 4, replies=[reply(0x02, 0, 0x01, 0x10)])], "usb://0x04f9:0x2015", None, True),
        ("short reply", [dev(1, 4, replies=[reply(n=8)])], "usb://0x04f9:0x2015", None, True),
        ("bad header", [dev(1, 4, replies=["802043" + "00" * 29])], "usb://0x04f9:0x2015", None, True),
        ("unknown status", [dev(1, 4, replies=[reply(0x07), reply(0x01), reply(0x06, 0)])],
         "usb://0x04f9:0x2015", None, True),
        ("kernel driver bound", [dev(1, 4, bound=True, replies=done)], "usb://0x04f9:0x2015", None, True),
        ("no kernel api", [dev(1, 4, flags=["nokernelapi"], replies=done)], "usb://0x04f9:0x2015", None, True),
        ("write timeout", [dev(1, 4, flags=["failwrite"])], "usb://0x04f9:0x2015", None, True),
        ("second of two", [dev(1, 4, pid=0x2016, replies=done), dev(2, 5, replies=done)],
         "usb://0x04f9:0x2015", None, True),
        ("first of two, same ids", [dev(1, 4, replies=done), dev(2, 5, replies=done)],
         "usb://0x04f9:0x2015", None, True),
        ("serial does not pick", [dev(1, 4, pid=0x2016, replies=done)], "usb://0x04f9:0x2015/3", None, True),
        ("not found", [dev(1, 4, pid=0x2016)], "usb://0x04f9:0x2015", None, True),
        ("other vendor", [dev(1, 4, vid=0x0922)], "usb://0x04f9:0x2015", None, True),
        ("device class 7", [dev(1, 4, cls=7, iface_cls=7, replies=done)], "usb://0x04f9:0x2015", None, True),
        ("no printer interface", [dev(1, 4, iface_cls=255)], "usb://0x04f9:0x2015", None, True),
        ("device class 7, no printer interface", [dev(1, 4, cls=7, iface_cls=255)], "usb://0x04f9:0x2015",
         None, True),
        ("no in endpoint", [dev(1, 4, eps=((0x02, 2),))], "usb://0x04f9:0x2015", None, True),
        ("interrupt endpoints", [dev(1, 4, eps=((0x81, 3), (0x02, 3)), replies=done)], "usb://0x04f9:0x2015",
         None, True),
        ("bad hex", [dev(1, 4)], "usb://0xzz:0x2015", None, True),
        ("no langid", [dev(1, 4, flags=["nolangid"], replies=done)], "usb://0x04f9:0x2015", None, True),
    ]
    lists = [
        ("none", []),
        ("one", [dev(1, 4)]),
        ("no serial index", [dev(1, 4, serial=0)]),
        ("no langid", [dev(1, 4, flags=["nolangid"])]),
        ("three, one other vendor", [dev(1, 4), dev(1, 7, vid=0x0922), dev(2, 5, pid=0x2042, serial=5)]),
        ("not a printer", [dev(1, 4, iface_cls=255), dev(1, 6, cls=7, iface_cls=255)]),
    ]
    out = []
    for name, devices, spec, backend, blocking in sends:
        scene = dict(name=name, op="send", devices=devices, spec=spec, backend=backend, blocking=blocking, data=data)
        out.append(json.dumps(scene) + "|" + run_usb(scene))
    for name, devices in lists:
        scene = dict(name=name, op="list", devices=devices)
        out.append(json.dumps(scene) + "|" + run_usb(scene))
    usb.util.get_string = real_get_string

    # network.py: what a local server receives, and send()'s status. `listen`: a server on the
    # port (True), a port with none (False), no connection tried (None).
    def run_net(spec, backend, payload, listen):
        got_bytes, port, t = [], 0, None
        if listen:
            srv = socket.socket(); srv.bind(("127.0.0.1", 0)); srv.listen(1)
            port = srv.getsockname()[1]
            def serve():
                c, _ = srv.accept()
                buf = b""
                while True:
                    chunk = c.recv(65536)
                    if not chunk: break
                    buf += chunk
                got_bytes.append(buf); c.close(); srv.close()
            t = threading.Thread(target=serve); t.start()
        elif listen is False:
            tmp = socket.socket(); tmp.bind(("127.0.0.1", 0)); port = tmp.getsockname()[1]; tmp.close()
        try:
            got = status_text(helpers.send(payload, spec.replace("{port}", str(port)), backend, True))
        except Exception as e:  # noqa: BLE001
            got = f"error {type(e).__name__}: {e}"
            del e
        finish()
        if t is not None:
            t.join()
            got += f" received {len(got_bytes[0])} {hashlib.md5(got_bytes[0]).hexdigest()}"
        return got

    big = bytes((i * 7) % 256 for i in range(3_000_000))
    nets = [("small", "tcp://127.0.0.1:{port}", None, bytes.fromhex(data), True),
            ("3 MB", "tcp://127.0.0.1:{port}", None, big, True),
            ("backend named, no tcp://", "127.0.0.1:{port}", "network", b"x", True),
            ("refused", "tcp://127.0.0.1:{port}", None, b"x", False),
            ("bad port", "tcp://127.0.0.1:abc", None, b"x", None)]
    for name, spec, backend, payload, listen in nets:
        scene = dict(name=name, op="net", spec=spec, backend=backend, size=len(payload), listen=listen)
        out.append(json.dumps(scene) + "|" + run_net(spec, backend, payload, listen))
    (OUT.parent / "backends.txt").write_text("\n".join(out) + "\n")
    print(f"{len(out)} backend cases")


backends_section()

lines = []
for m in ALL_MODELS:
    for ewarn in (False, True):
        for media in MEDIA:
            for red in (False, True):
                name = f"{m.identifier} {int(ewarn)} {media[0]} {int(red)}"
                lines.append(f"{name}|{case(m.identifier, ewarn, media, red)}")
OUT.parent.mkdir(parents=True, exist_ok=True)
OUT.write_text("\n".join(lines) + "\n")
print(f"{len(lines)} cases -> {OUT.relative_to(ROOT)}")
r = subprocess.run(["cargo", "test", "-q", "--release", "-p", "maker-connect-engine", "--lib", "brother_ql"], cwd=ROOT)
sys.exit(r.returncode)
