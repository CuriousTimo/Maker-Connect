# materials-blackbox

Black-box cases for the materials module (#275, clean room). They run against
Connect Local's demo now and against our hub later; diff the two output folders.

```bash
npm install --prefix /tmp/pnpm pnpm@11.3.0     # once; the checkout pins this version
PATH=/tmp/pnpm/node_modules/.bin:$PATH scripts/materials-blackbox/run.sh /tmp/out-cl
```

`CATALOGUE_ZIP=/tmp/opt-a28c37c.zip run.sh /tmp/out` uses a local catalogue instead of GitHub's
(bb.py serves it over https with a self-signed certificate and sets the module's `catalogue_url`
and `catalogue_ca`; no internet needed then). The pinned ZIP:
`git -C reference/openprinttag-database archive --prefix=openprinttag-database-main/ -o /tmp/opt-a28c37c.zip a28c37c`.

`run.sh` wipes `reference/prusa-connect/bin/materials-demo`, runs the module's
`install.sh`, starts `make demo` on 127.0.0.1:18080 (password `blackboxpw1`,
`-flap 0 -idle`), runs `bb.py`, and stops the demo. It needs internet once, for the
catalogue ZIP.

`bb.py` (stdlib only, `python3 -I`) logs in, mints a bearer token, waits until the
module answers, then runs `cases/*.json` in name order and writes
`<out>/<case>.json` with what was sent and what came back (status, content type,
body; `trace_id` removed).

Case fields:

- `note`: what the case does.
- `printer`: a fake xBuddy printer, registered and connected on first use
  (`name` P1/P2, `sn`, `fingerprint`, `printer_type`), `frames` sent over its
  WebSocket (INFO events in tree shape, telemetry with `tools.<id>.odometer_*`
  and `consumed_weight`), `close: true` to drop its socket. Its device id
  becomes `${DEVICE_<name>}`.
- `wait`: seconds to wait before the request.
- `request`: `method`, `path` under the module mount (or the server root when
  `core: true`), `body` (`null` sends the JSON literal), `body_raw` for bytes sent as they are, or `body_bytes` for a JSON object of exactly that size.
- `catalogue_bytes`: these bytes (text), not a ZIP, served as the catalogue.
- `catalogue_files`: `{"path in zip": "text"}`; bb.py zips exactly these, serves the ZIP over
  https and points the module's `catalogue_url`/`catalogue_ca` at it before the request.
- `token_scopes`: the request goes with a fresh credential of only these scopes.
- `as_role`: the request goes with a credential minted by an account of this role (`viewer`,
  `operator`, `admin`; `""` = no role), created on first use (scopes `token_scopes` or `administer`).
- `capture`: `{"VAR": "dotted.path"}` from the response body, used as `${VAR}`.

Comparing runs: ids, uuids of new spools and printers, and timestamps differ per
run; the order of rows in `/printers/tools` follows the random device ids.
