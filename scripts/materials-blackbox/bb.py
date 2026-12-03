"""Black-box harness for the materials module (issue #275).

Runs a fixed list of cases (cases/*.json, in name order) against a running
server and writes each response to out/<case>.json. One fake xBuddy printer
(stdlib WebSocket client) can be told per case what its tools report, so the
NFC instance, odometer and consumed_weight reach the server as a printer would
send them. No third-party code; run with python3 -I.

  python3 -I bb.py --base http://127.0.0.1:18080 --user demo --password X [--out DIR] [--catalogue-zip ZIP]

See README.md for the case format.
"""

import argparse
import atexit
import base64
import http.client
import http.server
import io
import json
import os
import re
import shutil
import socket
import ssl
import subprocess
import tempfile
import sys
import threading
import time
import urllib.parse
import zipfile

MOUNT = "/api/v1/modules/com.github.aux.prusa3d.materials"


def http_call(base, method, path, body=None, headers=None):
    u = urllib.parse.urlsplit(base)
    conn = http.client.HTTPConnection(u.hostname, u.port, timeout=30)
    data = body if isinstance(body, bytes) else None if body is None else json.dumps(body).encode()
    h = dict(headers or {})
    if data is not None:
        h["Content-Type"] = "application/json"
    conn.request(method, path, body=data, headers=h)
    r = conn.getresponse()
    raw = r.read()
    out = (r.status, dict(r.getheaders()), raw)
    conn.close()
    return out


def parse(raw):
    try:
        return json.loads(raw) if raw else None
    except ValueError:
        return raw.decode(errors="replace")


class Printer:
    """One printer over the xBuddy protocol: POST/GET /p/register, then /p/ws."""

    def __init__(self, base, serial, fingerprint, printer_type, firmware):
        self.base, self.sn, self.fp = base, serial, fingerprint
        self.ptype, self.fw = printer_type, firmware
        self.sock, self.lock = None, threading.Lock()
        self.received = []

    def register(self):
        body = {"sn": self.sn, "fingerprint": self.fp, "printer_type": self.ptype, "firmware": self.fw}
        st, h, raw = http_call(self.base, "POST", "/p/register", body)
        code = {k.lower(): v for k, v in h.items()}.get("code")
        if st != 200 or not code:
            raise RuntimeError(f"register: {st} {raw!r}")
        for _ in range(60):
            st, h, raw = http_call(self.base, "GET", "/p/register", headers={"Code": code})
            token = {k.lower(): v for k, v in h.items()}.get("token")
            if st == 200 and token:
                self.token = token
                return
            time.sleep(1)
        raise RuntimeError("register: no token")

    def connect(self):
        u = urllib.parse.urlsplit(self.base)
        s = socket.create_connection((u.hostname, u.port), timeout=30)
        key = base64.b64encode(os.urandom(16)).decode()
        req = (f"GET /p/ws HTTP/1.1\r\nHost: {u.netloc}\r\nUpgrade: websocket\r\nConnection: upgrade\r\n"
               f"Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Protocol: prusa-connect\r\n"
               f"Fingerprint: {self.fp}\r\nToken: {self.token}\r\n\r\n")
        s.sendall(req.encode())
        head = b""
        while b"\r\n\r\n" not in head:
            chunk = s.recv(1)
            if not chunk:
                raise RuntimeError("ws: closed during upgrade")
            head += chunk
        if b" 101 " not in head.split(b"\r\n")[0]:
            raise RuntimeError(f"ws upgrade: {head!r}")
        s.settimeout(None)
        self.sock = s
        threading.Thread(target=self._reader, daemon=True).start()

    def _frame(self, opcode, payload):
        mask = os.urandom(4)
        n = len(payload)
        hdr = bytes([0x80 | opcode])
        if n < 126:
            hdr += bytes([0x80 | n])
        elif n < 65536:
            hdr += bytes([0x80 | 126]) + n.to_bytes(2, "big")
        else:
            hdr += bytes([0x80 | 127]) + n.to_bytes(8, "big")
        body = bytes(b ^ mask[i % 4] for i, b in enumerate(payload))
        with self.lock:
            self.sock.sendall(hdr + mask + body)

    def send(self, obj):
        self._frame(0x1, json.dumps(obj).encode())

    def _recv_exact(self, n):
        buf = b""
        while len(buf) < n:
            c = self.sock.recv(n - len(buf))
            if not c:
                raise EOFError
            buf += c
        return buf

    def _reader(self):
        try:
            while True:
                b0, b1 = self._recv_exact(2)
                n = b1 & 0x7F
                if n == 126:
                    n = int.from_bytes(self._recv_exact(2), "big")
                elif n == 127:
                    n = int.from_bytes(self._recv_exact(8), "big")
                payload = self._recv_exact(n)
                op = b0 & 0x0F
                if op == 0x9:
                    self._frame(0xA, payload)
                elif op == 0x8:
                    return
                elif op == 0x1:
                    self.received.append(payload.decode(errors="replace"))
        except (EOFError, OSError):
            return


class CatalogueServer:
    """ZIPs served over https on 127.0.0.1 with a self-signed certificate, which the
    module trusts through its catalogue_ca setting. Connect Local takes only https."""

    def __init__(self):
        self.zips, self.dir = {}, tempfile.mkdtemp(prefix="materials-bb-")
        atexit.register(shutil.rmtree, self.dir, True)
        self.ca = os.path.join(self.dir, "ca.pem")
        key = os.path.join(self.dir, "key.pem")
        subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
                        "-subj", "/CN=materials-blackbox", "-addext", "subjectAltName=IP:127.0.0.1",
                        "-keyout", key, "-out", self.ca], check=True, capture_output=True)
        zips = self.zips

        class Handler(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                data = zips.get(self.path)
                self.send_response(200 if data is not None else 404)
                self.send_header("Content-Type", "application/zip")
                self.send_header("Content-Length", str(len(data or b"")))
                self.end_headers()
                self.wfile.write(data or b"")

            def log_message(self, *args):
                pass

        srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        ctx.load_cert_chain(self.ca, key)
        srv.socket = ctx.wrap_socket(srv.socket, server_side=True)
        self.port = srv.server_address[1]
        threading.Thread(target=srv.serve_forever, daemon=True).start()

    def add(self, name, data):
        self.zips["/" + name] = data
        return f"https://127.0.0.1:{self.port}/{name}"


def zip_of(files):
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as z:
        for path, text in files.items():
            z.writestr(path, text)
    return buf.getvalue()


def point_catalogue(base, auth, url, ca):
    """Set the module's catalogue_url and catalogue_ca as the Settings tab does: the
    instance read, its config changed, written back under the read's ETag."""
    inst = "/api/v1/resources/sink/materials"
    st, h, raw = http_call(base, "GET", inst, headers=auth)
    spec = json.loads(raw)
    spec.setdefault("config", {}).update(catalogue_url=url, catalogue_ca=ca)
    etag = {k.lower(): v for k, v in h.items()}["etag"]
    st, _, raw = http_call(base, "PUT", inst, spec, {**auth, "If-Match": etag})
    if st >= 300:
        raise RuntimeError(f"catalogue settings: {st} {raw!r}")
    wait_ready(base, auth)


def wait_ready(base, auth):
    for _ in range(120):  # the module answers 503 RESOURCE_NOT_READY while its process starts
        if http_call(base, "GET", MOUNT + "/catalogue", headers=auth)[0] == 200:
            return
        time.sleep(1)


def substitute(obj, env):
    if isinstance(obj, str):
        whole = re.fullmatch(r"\$\{(\w+)\}", obj)
        if whole and whole.group(1) in env:
            return env[whole.group(1)]
        return re.sub(r"\$\{(\w+)\}", lambda m: str(env.get(m.group(1), m.group(0))), obj)
    if isinstance(obj, list):
        return [substitute(x, env) for x in obj]
    if isinstance(obj, dict):
        return {k: substitute(v, env) for k, v in obj.items()}
    return obj


def pick(doc, path):
    for part in path.split("."):
        doc = doc[int(part)] if isinstance(doc, list) else doc[part]
    return doc


def main():
    global MOUNT
    ap = argparse.ArgumentParser()
    ap.add_argument("--base", required=True)
    ap.add_argument("--user", required=True)
    ap.add_argument("--password", required=True)
    ap.add_argument("--cases", default=os.path.join(os.path.dirname(os.path.abspath(__file__)), "cases"))
    ap.add_argument("--out", default="out")
    ap.add_argument("--catalogue-zip", help="serve this ZIP over https and point the module at it")
    # Against Maker Connect's hub (design materials.md "How we prove it"): its mount, a space API
    # token (`mct_…`) instead of the demo login, and a file the hub fetches its catalogue from
    # (MC_CATALOGUE_URL serves it); a case's catalogue is written there before its request.
    ap.add_argument("--mount")
    ap.add_argument("--token")
    ap.add_argument("--guest-token", help="the token for cases with as_role viewer")
    ap.add_argument("--catalogue-file")
    a = ap.parse_args()
    os.makedirs(a.out, exist_ok=True)

    MOUNT = a.mount or MOUNT
    if a.token:
        cookie, auth = None, {"Authorization": "Bearer " + a.token}
    else:
        st, h, raw = http_call(a.base, "POST", "/api/v1/auth/login", {"username": a.user, "password": a.password})
        cookie = h.get("Set-Cookie", "").split(";")[0]
        st, _, raw = http_call(a.base, "POST", "/api/v1/auth/credentials", {"name": "blackbox", "scopes": ["administer"]},
                               {"Cookie": cookie})
        token = json.loads(raw)["token"]
        auth = {"Authorization": "Bearer " + token}

    wait_ready(a.base, auth)
    server = None
    if a.catalogue_zip:
        server = CatalogueServer()
        point_catalogue(a.base, auth, server.add("catalogue.zip", open(a.catalogue_zip, "rb").read()), server.ca)

    env = {"M": MOUNT}
    printers = {}

    for name in sorted(f for f in os.listdir(a.cases) if f.endswith(".json")):
        case = json.load(open(os.path.join(a.cases, name)))
        record = {"case": name, "note": case.get("note", "")}

        if a.catalogue_file and ("catalogue_files" in case or "catalogue_bytes" in case):
            with open(a.catalogue_file, "wb") as f:
                f.write(zip_of(case["catalogue_files"]) if "catalogue_files" in case else case["catalogue_bytes"].encode())
        elif "catalogue_files" in case:  # a ZIP of exactly these files becomes the module's catalogue
            server = server or CatalogueServer()
            point_catalogue(a.base, auth, server.add(name + ".zip", zip_of(case["catalogue_files"])), server.ca)
            record["catalogue_files"] = case["catalogue_files"]
        if "catalogue_bytes" in case and not a.catalogue_file:  # these bytes, not a ZIP, served as the catalogue
            server = server or CatalogueServer()
            point_catalogue(a.base, auth, server.add(name + ".zip", case["catalogue_bytes"].encode()), server.ca)
            record["catalogue_bytes"] = case["catalogue_bytes"]

        if "printer" in case:
            p = substitute(case["printer"], env)
            key = p.get("name", "P1")
            printer = printers.get(key)
            if printer is None:
                printer = Printer(a.base, p["sn"], p["fingerprint"], p["printer_type"], p.get("firmware", "6.4.0"))
                printer.register()
                printer.connect()
                printers[key] = printer
                for _ in range(30):
                    st, _, raw = http_call(a.base, "GET", "/api/v1/devices?limit=200", headers=auth)
                    found = [d for d in (parse(raw) or {}).get("items", []) if d.get("serial") == p["sn"]]
                    if found:
                        env["DEVICE_" + key] = found[0]["id"]
                        break
                    time.sleep(1)
            if p.get("close"):
                printer.sock.close()
                del printers[key]
            for frame in p.get("frames", []):
                printer.send(frame)
                time.sleep(p.get("gap", 0.5))
            record["printer_sent"] = p.get("frames", [])

        time.sleep(case.get("wait", 0))

        if a.token and "as_role" in case:
            # ours: a space token of the role that matches (viewer → guest; Q5); others not mapped
            if case["as_role"] != "viewer" or not a.guest_token:
                record["skipped"] = "as_role " + case["as_role"] + ": not mapped on this hub"
                with open(os.path.join(a.out, name), "w") as f:
                    json.dump(record, f, indent=1, sort_keys=True)
                print(name, "skipped")
                continue
            env["TOKEN"] = {"Authorization": "Bearer " + a.guest_token}
            record["as_role"] = case["as_role"]
        elif a.token and "token_scopes" in case:
            # ours has no credential scopes: operate and administer go with the space token; read is
            # not mapped (Q5)
            if "read" in case["token_scopes"]:
                record["skipped"] = "token_scopes read: not mapped on this hub"
                with open(os.path.join(a.out, name), "w") as f:
                    json.dump(record, f, indent=1, sort_keys=True)
                print(name, "skipped")
                continue
            record["token_scopes"] = case["token_scopes"]
        elif "token_scopes" in case or "as_role" in case:
            # this case's request goes with a credential of these scopes, minted by the demo account
            # or by an account of that role ("" = an account with no role)
            who = cookie
            if "as_role" in case:
                role = case["as_role"]
                user, pw = "bb-" + (role or "norole"), "blackboxpw1-" + (role or "norole")
                acct = {"username": user, "password": pw, **({"role": role} if role else {})}
                http_call(a.base, "POST", "/api/v1/auth/accounts", acct, {"Cookie": cookie})  # 409 when it exists
                st, h, raw = http_call(a.base, "POST", "/api/v1/auth/login", {"username": user, "password": pw})
                who = h.get("Set-Cookie", "").split(";")[0]
                record["as_role"] = role
            scopes = case.get("token_scopes", ["administer"])
            st, _, raw = http_call(a.base, "POST", "/api/v1/auth/credentials",
                                   {"name": "blackbox-" + name, "scopes": scopes}, {"Cookie": who})
            env["TOKEN"] = {"Authorization": "Bearer " + json.loads(raw)["token"]}
            record["token_scopes"] = scopes

        if "request" in case:
            r = substitute(case["request"], env)
            body_in = r.get("body")
            if "body_raw" in r:  # these bytes as they are, e.g. JSON that does not parse
                body_in = r["body_raw"].encode()
            elif "body" in r and r["body"] is None:  # the JSON literal null
                body_in = b"null"
            if "body_bytes" in r:  # a JSON string value of exactly that many bytes
                body_in = {"pad": "x" * (r["body_bytes"] - len('{"pad": ""}'))}
            st, h, raw = http_call(a.base, r["method"], ("" if r.get("core") else MOUNT) + r["path"], body_in,
                                   env.pop("TOKEN", auth) if r.get("auth", True) else {})
            body = parse(raw)
            if isinstance(body, dict):
                body.pop("trace_id", None)
            record["request"] = r
            # header names are case-insensitive (RFC 9110 §5.1): Go writes Content-Type, axum content-type
            ct = {k.lower(): v for k, v in h.items()}.get("content-type")
            record["response"] = {"status": st, "content_type": ct, "body": body}
            for var, path in case.get("capture", {}).items():
                try:
                    env[var] = pick(body, path)
                except (KeyError, IndexError, TypeError, ValueError):
                    env[var] = None

        with open(os.path.join(a.out, name), "w") as f:
            json.dump(record, f, indent=1, sort_keys=True)
        print(name, record.get("response", {}).get("status", "-"))

    return 0


if __name__ == "__main__":
    sys.exit(main())
