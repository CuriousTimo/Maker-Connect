# Brother QL-580N and QL-1060N (#307)

Reference: brother_ql (pklaus/brother_ql, GPL-3.0-or-later) at `0dee94b5fc3721159bae556b8bd2d975f92b7b8b`,
run in `reference/.venv-brother-ql` (Python 3.14, pillow 12.3.0, pyusb 1.3.1, packbits 0.6; `scripts/venvs/brother-ql.txt`).
Ours: `crates/engine/src/ports/brother_ql/` (`models.rs`, `raster.rs`, `labels.rs`, `conversion.rs`, `reader.rs`, `backends/`), with Pillow from `ports/labelle/pillow` and pyusb from `ports/labelle/pyusb.rs` (added for this: `bDeviceClass`, `attach_kernel_driver`, `get_string`'s `langid`; `nusb_backend.rs` reads the descriptors of vendor 0x04f9 too) (added for this: `rotate_90`/`rotate_180`, `Image.new` with white, `getband`, `paste` with an "L" mask, `point` to "1", the LANCZOS filter).
Checker: `scripts/brother-ql-port-check.py`; tests `ports::brother_ql::tests` and `ports::brother_ql::backends_tests`.
CI runs 172 of the 8120 `convert()` cases (`convert-ci.txt`, picked by `scripts/brother-ql-ci-cases.py`: every model, label, option, size kind, image mode and error answer); all 8120: `convert_identical_to_brother_ql_all`, `--ignored`, by hand on a change to the port.

## Raster instructions

Real `BrotherQLRaster` and the port get the calls of `conversion.convert()` (`conversion.py:71-198`,
its `except BrotherQLUnsupportedCmd: pass` kept) for every model of `ALL_MODELS` (19), with
`exception_on_warning` off and on, three media (endless 0x0A, die-cut 0x0B, P-touch endless 0x00),
one image and two (red), one 3-row "L" picture at the model's pixel width: 228 cases, every byte compared.

**Result: identical, 228 of 228.**

## Pictures to instructions (`conversion.convert`)

Real `convert(qlr, [png], label, **kw)` with `exception_on_warning` on, and the port on the same PNG
files (`tests/brother_ql/png/`, written by Pillow): every label of `ALL_LABELS` (27), pictures in the
modes "L", "RGB", "RGBA", "LA", "P", "1" (every mode on 62, 102, 29x90, 102x51, d24, pt24; one a size
on the others), sizes that fit, turned, one dot off, twice as big, and for endless smaller and larger;
models QL-580N, QL-1060N, QL-500, PT-P750W; options default, dither, no cut, low quality, threshold 50,
rotate 0/90/180/270, 600 dpi. Compared: the length and MD5 of the instructions, or the exception and
its message.

**Result: identical, 8120 of 8120** (4104 instructions, 4016 exceptions).

## The status reply (`reader.interpret_response`)

Real `interpret_response` and the port on the same replies: the 32-byte reply with every value
0-255 at each byte it reads (8, 9, 10, 11, 17, 18, 19), 500 random replies of 32 to 35 bytes, and
the errors (too short, empty, wrong header). Compared: the whole dict (`repr(sorted(d.items()))`),
or the `NameError` and its arguments.

**Result: identical, 2297 of 2297.**

## Sending (`backends`: `helpers.send`, `pyusb.py`, `network.py`)

One change from the reference, the owner's rule (2026-12-03: "als we het zeker weten en kunnen
fixen, dan meteen fixen"): `pyusb.py:50` calls `usb.util.get_string(dev, 256, dev.iSerialNumber)`,
pyusb 1.0.0b1's signature (`util.py:221`, `def get_string(dev, length, index, langid = None)`); with
pyusb 1.3.1 (`util.py:283`, `def get_string(dev, index, langid = None)`) 256 is the index and the
serial's index the langid. Ours calls `get_string(dev, dev.iSerialNumber)`; the checker runs brother_ql
with the same call.

Real `helpers.send()` and `pyusb.list_available_devices()` on a fake pyusb backend that records every
operation (open, string requests, kernel driver, configuration, claim, each write and read with its
endpoint and timeout, release, close), and the port on the same scenes: printed, empty reads in
between, not blocking, printer errors, a short reply and a wrong header (`NameError`), an unknown
status, a bound kernel driver (detached, attached again on dispose), no kernel driver API, a write
timeout, two printers (the first with the vendor and product), a serial in the identifier (never
used: `pyusb.py:81` compares an int with a str), not found, another vendor, device class 7, no printer
interface, no IN endpoint, interrupt endpoints, a bad hex id, no langid; the device lists. `network.py`
against a local TCP server: what the server receives (length, MD5; up to 3 MB) and `send()`'s status,
a refused connection, a bad port. Compared: the record and the outcome (status dict or exception).

**Result: identical, 35 of 35.**

## A job (`port.rs`: `brother_ql -m <model> -p <printer> print -l <label> <file>`)

`convert()` with the command's defaults (`cli.py:126-133`) and `exception_on_warning`, then
`send(..., blocking=True)` with the backend from the printer identifier (`guess_backend`). An endless
label is sent as `rotate = 0`, a die-cut one as `'auto'`, as brother_ql_web prints
(pklaus/brother_ql_web a55dd93, GPL-3.0, `brother_ql_web.py:197-200`; owner 2026-12-04 "volg
brother_ql_web"). The hub's label page draws the picture as brother_ql_web's `create_label_im`
(`brother_ql_web.py:107-148`): "standard" across the roll, as long as the text; "rotated" drawn
along and turned to stand across the roll in the hub, so the agent sends `rotate = 0` for both.
Ours, not brother_ql_web's: a QR code or barcode before the text (owner 2026-12-04, "ja, qr code
terug bij de brother"). The hub sends the roll's brother_ql label identifier as `page_size`; its rolls are
brother_ql's labels for the model (`scripts/brother-ql-profiles.py`, test
`brother_ql_rolls_are_brother_qls_labels`: identifier, width, length and `dots_printable`). Compared:
what the port's job sends over TCP against what real brother_ql's `convert()` gives for the same PNG
and label with `rotate=0` (`convert.txt`, `62-wide-L.png QL-580N 62 r0`: length and MD5); `send()`
over TCP writes the instructions unchanged (the sending cases above).

**Result: identical, 1 of 1** (the `r0` cases of `convert()` above: 812 of 812). Printed on the
owner's QL-580N over TCP on DK-N55224 (54 mm endless), 2026-12-04: "geprint, ziet er goed uit".
Printed on the owner's QL-1060N over TCP on DK-11208 (38 × 90 mm die-cut), 2026-12-04: "geprint, ziet er goed uit".

## SNMP (ours, owner 2026-12-04, #309)

Not brother_ql's: a network QL's status while idle (owner 2026-12-04: "een bewuste keuze maken om snmp
als aanvulling te gebruiken"). Ours: `snmp.rs`, one SNMP v1 GetRequest (RFC 1157), community `public`,
to UDP 161 every 30 s while no job runs and right after each print (`port.rs`). References, from
rfc-editor.org into `reference/rfc/`: RFC 1157, RFC 2790 (Host Resources MIB), RFC 3805 (Printer MIB v2).

| Object | Reference | Ours |
|---|---|---|
| `prtInputMediaName` 1.3.6.1.2.1.43.8.2.1.12.1.1 | RFC 3805 l.4768-4771: "A description of the media contained in this input sub-unit; ... This description is not processed by the printer." | the roll's name; the hub sets the one profile medium of that width (and length) as loaded, on exactly one match |
| `hrPrinterDetectedErrorState` 1.3.6.1.2.1.25.3.5.1.2.1 | RFC 2790 l.1006-1028 (lowPaper 0 ... overduePreventMaint 14), l.1030-1031: "Bits are numbered starting with the most significant bit of the first byte being bit 0" | the set conditions, in RFC 2790's words, as the problem; `noPaper`: no roll in |
| `prtCoverStatus` 1.3.6.1.2.1.43.6.1.1.3.1.1 | RFC 3805 l.1675-1676: `coverOpen(3)`, `coverClosed(4)` | 3: `coverOpen` in the problem |
| `hrPrinterStatus` 1.3.6.1.2.1.25.3.5.1.1.1 | RFC 2790 l.984-985: `idle(3)`, `printing(4)` | read, not used |
| `prtConsoleDisplayBufferText` 1.3.6.1.2.1.43.16.5.1.2.1.1 | RFC 3805 | read, not used |

Once, in a request of its own (`snmp::ABOUT`, owner 2026-12-04 "ja, bouw dat"): `hrDeviceDescr`,
`prtGeneralSerialNumber`, `sysDescr`, `sysName`, `ifPhysAddress`, shown in Details as the printer gives
them (test `about_names_and_mac`).

The request against net-snmp's (`snmpget -d -v1 -c public` of the five objects, same request-id):
test `the_request_is_net_snmps`. **Result: identical, 1 of 1.**
The owner's printers' answers (2026-12-04), parsed: QL-1060N `38mm x 90mm / 1-1/2" x 3-1/2"` (DK-11208),
no conditions, cover 4, status 3, display `READY` (test `the_ql_1060ns_reply`); QL-580N `54mm / 2-1/8"`
(DK-N55224), the same.

Not covered: the answers with a condition set (no roll, cover open) from a real printer; round
labels' names; SNMP v2c/v3; a community other than `public`.

## Reachability (ours, owner 2026-12-06)

brother_ql asks an idle printer nothing. Ours (`ports/reach.rs`, "ja, bouw 1 t/m 3"): a `tcp://` printer, at the
same turns as the SNMP ask (every 30 s while no job runs, right after each print), gets a plain TCP connect to its
port (9100 unless given, as `network.py`), 2 s timeout, closed at once, no byte sent: unreachable is Gone, reachable
again Back. Never during a job. The agent page lets the address change while on (UI only); its port starts again.
brother_ql reports nothing while a job connects (`helpers.send` logs only after it), so nothing is added there.

## Not covered

- Compression: `packbits.encode` (`raster.py:245`) is not ported; the port returns an error.
- The error routes: `BrotherQLRasterError` (wrong width, two images of different size), the
  `AttributeError` of `add_media_and_quality` before `mtype` is set, and `bytes([translen])` past 255.
  None of the 228 cases reaches one.
- In the raster cases: `add_print(last_page=False)`, `dpi_600`, `cut_every` other than 1, pictures that are not "L" (convert covers the other modes).
- Red printing (`conversion.py:134-150`, `image_trafos.py`): not ported (QL-8xx only); the port returns an error.
- `Image.rotate` by other than right angles; the `Image.open` of a file that is not a PNG; "I;16" pictures.
- QL-800, QL-1100 and the other models in `convert()` (the raster cases cover all 19).
- `reader.py`: `OPCODES`, `chunker`, `match_opcode`, `merge_specific_instructions`, `BrotherQLReader` not ported (only `brother_ql_debug.py` and `analyse` use them, not the print path).
- The status reply's length: `OPCODES` says 29 bytes after the header (`reader.py:37`), `interpret_response` wants at least 32 (`reader.py:161`): the port follows `interpret_response`; what the printer sends: not checked. The unit of the media length (byte 17): not checked.
- The backends: `linux_kernel` (not ported; USB is pyusb on every OS), `discover`, a `usb.core.Device` or `os.open()` handle as the device, the `select` and `try_twice` network strategies (fixed `socket_timeout` in the reference). The `send()` loop's 10 s end with no reply (timing, not compared). A name that does not resolve (`socket.gaierror`; its text is the OS's).
- `nusb_backend.rs` against libusb on a real Brother printer (descriptors read from an opened device, `attach_kernel_driver`): not checked.
- Pillow's `transpose(FLIP_LEFT_RIGHT)`, `convert("1")` and `tobytes()` only through 3-row "L" pictures at the model's width.
- `if second_image:` (`raster.py:227`, an image's truthiness) is read as "an image was given": not checked.
- `add_media_and_quality`'s `is not None` bits (`raster.py:150-152`) are always set in the port: the setters never store None, and unset attributes are the `AttributeError` above.
- A job over USB end to end (the pyusb route is covered by the sending cases): not checked.
- The label page against brother_ql_web's own pictures (fonts differ: the browser's, not its TrueType files): not compared; its sizes and margins are its formulas.
- The roll names' DK numbers (UI only, never sent): glabels-qt cee96c8's lines, read on GitHub; no checkout under `reference/`, so `quote-check.py` does not check them: not checked.
