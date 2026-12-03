# Brother QL Port Notes

Issue: #307.

**Reference:** `reference/brother_ql` (pklaus/brother_ql) @ commit `0dee94b5fc3721159bae556b8bd2d975f92b7b8b`  
**Licence:** GPL-3.0-or-later (see `reference/brother_ql/LICENSE`)

---

## 1. Call Path in `conversion.py::convert()` (lines 71–199)

The exact order of raster commands as emitted by `convert()`:

```
1. add_switch_mode()          # line 71 (first attempt, ignored if unsupported)
2. add_invalidate()           # line 74
3. add_initialize()           # line 75
4. add_switch_mode()          # line 77 (second attempt, ignored if unsupported)
5. add_status_information()   # line 160
6. add_media_and_quality()    # line 175 (with mtype/mwidth/mlength/pquality set just before)
7. add_autocut(True)          # line 178 (if cut=True)
8. add_cut_every(1)           # line 179 (if cut=True)
9. add_expanded_mode()        # line 186 (sets dpi_600, cut_at_end, two_color_printing)
10. add_margins()              # line 189 (feed_margin from label_specs)
11. add_compression()          # line 191 (if compress=True)
12. add_raster_data()          # line 195/197 (black_im [, red_im])
13. add_print()                # line 198
```

**Verbatim quotes (conversion.py:71–199):**
```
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
...
    qlr.add_status_information()
    tape_size = label_specs.tape_size
    if label_specs.form_factor in (FormFactor.DIE_CUT, FormFactor.ROUND_DIE_CUT):
        qlr.mtype = 0x0B
        qlr.mwidth = tape_size[0]
        qlr.mlength = tape_size[1]
    elif label_specs.form_factor in (FormFactor.ENDLESS, ):
        qlr.mtype = 0x0A
        qlr.mwidth = tape_size[0]
        qlr.mlength = 0
    elif label_specs.form_factor in (FormFactor.PTOUCH_ENDLESS, ):
        qlr.mtype = 0x00
        qlr.mwidth = tape_size[0]
        qlr.mlength = 0
    qlr.pquality = int(hq)
    qlr.add_media_and_quality(im.size[1])
    try:
        if cut:
            qlr.add_autocut(True)
            qlr.add_cut_every(1)
    except BrotherQLUnsupportedCmd:
        pass
    try:
        qlr.dpi_600 = dpi_600
        qlr.cut_at_end = cut
        qlr.two_color_printing = True if red else False
        qlr.add_expanded_mode()
    except BrotherQLUnsupportedCmd:
        pass
    qlr.add_margins(label_specs.feed_margin)
    try:
        if compress: qlr.add_compression(True)
    except BrotherQLUnsupportedCmd:
        pass
    if red:
        qlr.add_raster_data(black_im, red_im)
    else:
        qlr.add_raster_data(im)
    qlr.add_print()
```

---

## 2. Byte Sequences in `raster.py` (verbatim with file:line)

### `add_initialize()` (line 98)
```python
self.data += b'\x1B\x40'  # ESC @
```

### `add_status_information()` (line 102)
```python
self.data += b'\x1B\x69\x53'  # ESC i S
```

### `add_switch_mode()` (line 113)
```python
self.data += b'\x1B\x69\x61\x01'  # ESC i a
```

### `add_invalidate()` (line 117)
```python
self.data += b'\x00' * self.num_invalidate_bytes
```
`num_invalidate_bytes` from model: **200** (default), **400** for QL-800/810W/820NWB (models.py:55–57).

### `add_media_and_quality()` (lines 147–159)
```python
self.data += b'\x1B\x69\x7A'  # ESC i z
valid_flags = 0x80
valid_flags |= (self._mtype is not None) << 1
valid_flags |= (self._mwidth is not None) << 2
valid_flags |= (self._mlength is not None) << 3
valid_flags |= self._pquality << 6
self.data += bytes([valid_flags])
vals = [self._mtype, self._mwidth, self._mlength]
self.data += b''.join(b'\x00' if val is None else val for val in vals)
self.data += struct.pack('<L', rnumber)  # rnumber = im.size[1] (rows)
self.data += bytes([0 if self.page_number == 0 else 1])
self.data += b'\x00'
```
**Payload structure (11 bytes after ESC i z):**
| Byte | Meaning |
|------|---------|
| 0    | valid_flags (bit 7=1, bit 1=mtype, bit 2=mwidth, bit 3=mlength, bit 6=pquality) |
| 1    | mtype (0x0A=continuous, 0x0B=die-cut, 0x00=P-touch endless) |
| 2    | mwidth (tape width in mm) |
| 3    | mlength (label length in mm, 0 for endless) |
| 4–7  | rnumber (little-endian u32: number of raster rows) |
| 8    | page_number flag (0=first, 1=subsequent) |
| 9    | reserved (0x00) |
| 10   | reserved (0x00) |

### `add_autocut()` (lines 162–167)
```python
self.data += b'\x1B\x69\x4D'  # ESC i M
self.data += bytes([autocut << 6])
```
Flag: **bit 6 = autocut** (0x40 when True).

### `add_cut_every()` (lines 169–174)
```python
self.data += b'\x1B\x69\x41'  # ESC i A
self.data += bytes([n & 0xFF])
```

### `add_expanded_mode()` (lines 176–188)
```python
self.data += b'\x1B\x69\x4B'  # ESC i K
flags = 0x00
flags |= self.cut_at_end << 3
flags |= self.dpi_600 << 6
flags |= self.two_color_printing << 0
self.data += bytes([flags])
```
**Flag bits:** bit 0 = two_color_printing, bit 3 = cut_at_end, bit 6 = dpi_600.

### `add_margins()` (lines 190–192)
```python
self.data += b'\x1B\x69\x64'  # ESC i d
self.data += struct.pack('<H', dots)
```
Little-endian u16: feed margin in dots (default 0x23 = 35).

### `add_compression()` (lines 194–208)
```python
self.data += b'\x4D'  # M
self.data += bytes([compression << 1])
```
**Flag:** bit 1 = compression enable (0x02 when True).

### `add_raster_data()` (lines 213–258)
Per-row prefix and payload:
```python
if self.model.startswith('PT'):
    file_str.write(b'\x47')                    # 'G' for P-touch
    file_str.write(bytes([translen%256, translen//256]))
else:
    if second_image:
        file_str.write(b'\x77\x01' if i == 0 else b'\x77\x02')
    else:
        file_str.write(b'\x67\x00')            # 'g' + 0x00 for QL
    file_str.write(bytes([translen]))          # single-byte length (0–255)
file_str.write(row)
```
- **QL models:** `0x67 0x00` (black) or `0x77 0x01`/`0x77 0x02` (black/red), then 1-byte length, then row bytes.
- **P-touch models:** `0x47`, then 2-byte little-endian length, then row bytes.
- `row_len = width // 8` bytes per row.
- If `self._compression`: row is `packbits.encode(row)` (run-length encoding, `packbits` crate).
- Image is flipped left-right before encoding: `image.transpose(Image.FLIP_LEFT_RIGHT)`.

### `add_print()` (lines 260–264)
```python
if last_page:
    self.data += b'\x1A'  # SUB (0x1A) = EOF
else:
    self.data += b'\x0C'  # FF (0x0C) = Form Feed
```

---

## 3. Model Values (models.py)

### QL-580N (line 50)
```python
Model('QL-580N',  (150, 11811))
```
**Defaults (from Model class):**
- `number_bytes_per_row = 90` → pixel width = 720 dots
- `additional_offset_r = 0`
- `mode_setting = True`
- `cutting = True`
- `expanded_mode = True`
- `compression = True`
- `two_color = False`
- `num_invalidate_bytes = 200`
- `min_max_length_dots = (150, 11811)`
- `min_max_feed = (35, 1500)`

### QL-1060N (line 59)
```python
Model('QL-1060N', (295, 35433), number_bytes_per_row=162, additional_offset_r=44)
```
**Overrides:**
- `number_bytes_per_row = 162` → pixel width = 1296 dots
- `additional_offset_r = 44`
- `min_max_length_dots = (295, 35433)`
- All other defaults same as base Model.

---

## 4. Labels Valid per Model (labels.py, `restricted_to_models`)

### Labels **restricted to QL-1050/QL-1060N/QL-1100/QL-1110NWB/QL-1115NWB** (i.e. QL-1060N **can** use these):
- `102`   (102mm endless)           — dots_printable=(1164,0), offset_r=12
- `103`   (104mm endless)           — dots_printable=(1200,0), offset_r=12
- `102x51`  (102×51mm die-cut)      — dots_printable=(1164,526), offset_r=12
- `102x152` (102×153mm die-cut)     — dots_printable=(1164,1660), offset_r=12

### Labels **restricted to QL-1100/QL-1110NWB only** (QL-1060N **cannot** use):
- `103x164` (104×164mm die-cut)     — dots_printable=(1200,1822), offset_r=12

### Labels **unrestricted** (work on QL-580N and QL-1060N):
All endless: `12`, `29`, `38`, `50`, `54`, `62`, `62red` (black/red/white), etc.
All die-cut: `17x54`, `17x87`, `23x23`, `29x42`, `29x90`, `39x90`, `39x48`, `52x29`, `60x86`, `62x29`, `62x100`, etc.
Round die-cut: `d12`, `d24`, `d58`.
P-touch endless: `pt24`.

**QL-580N** (62mm max width) → can print labels with `tape_size[0] ≤ 62`: `12`, `29`, `38`, `50`, `54`, `62`, `62red`, `17x54`, `17x87`, `23x23`, `29x42`, `29x90`, `39x90`, `39x48`, `52x29`, `60x86`, `62x29`, `62x100`, `d12`, `d24`, `d58`, `pt24`.

**QL-1060N** (102mm max width) → all above plus `102`, `103`, `102x51`, `102x152`.

---

## 5. Status Reply (reader.py)

### Response length: `OPCODES` lists 29 (line 37: `b'\x80\x20\x42': ('status response', 29, ...)`), but `interpret_response` refuses fewer than 32 (line 161: `if len(data) < 32:`). Which length the printer sends: not checked.

### Byte-by-byte meaning (RESP_BYTE_NAMES, lines 85–111):
| Idx | Name | Meaning / Values |
|-----|------|------------------|
| 0 | Print head mark | — |
| 1 | Size | — |
| 2 | Fixed (B=0x42) | always 0x42 |
| 3 | Device dependent | unknown |
| 4 | Device dependent | unknown |
| 5 | Fixed (0=0x30) | always 0x30 |
| 6 | Fixed (0x00 or 0=0x30) | 0x00 or 0x30 |
| 7 | Fixed (0x00) | always 0x00 |
| 8 | Error information 1 | bitfield (see below) |
| 9 | Error information 2 | bitfield (see below) |
| 10 | Media width | **in mm** (0–255) |
| 11 | Media type | 0x00=No media, 0x0A=Continuous, 0x0B=Die-cut |
| 12 | Fixed (0x00) | — |
| 13 | Fixed (0x00) | — |
| 14 | Reserved | unknown |
| 15 | Mode | unknown |
| 16 | Fixed (0x00) | — |
| 17 | Media length | `media_length = data[17]` (line 180); its unit is not stated in reader.py: not checked |
| 18 | Status type | 0x00=Reply, 0x01=Print done, 0x02=Error, 0x05=Notification, 0x06=Phase change |
| 19 | Phase type | 0x00=Waiting, 0x01=Printing |
| 20 | Phase number (high) | unknown |
| 21 | Phase number (low) | unknown |
| 22 | Notification number | unknown |
| 23 | Reserved | unknown |
| 24 | Reserved | unknown |

**Error information 1 (byte 8)** (RESP_ERROR_INFORMATION_1_DEF, lines 44–53):
- bit 0: No media when printing
- bit 1: End of media (die-cut size only)
- bit 2: Tape cutter jam
- bit 3: Not used
- bit 4: Main unit in use (QL-560/650TD/1050)
- bit 5: Printer turned off
- bit 6: High-voltage adapter (not used)
- bit 7: Fan doesn't work (QL-1050/1060N)

**Error information 2 (byte 9)** (RESP_ERROR_INFORMATION_2_DEF, lines 55–64):
- bit 0: Replace media error
- bit 1: Expansion buffer full error
- bit 2: Transmission / Communication error
- bit 3: Communication buffer full error (not used)
- bit 4: Cover opened while printing (Except QL-500)
- bit 5: Cancel key (not used)
- bit 6: Media cannot be fed (also when media end detected)
- bit 7: System error

**Media type (byte 11)** (RESP_MEDIA_TYPES, lines 66–70):
- 0x00: No media
- 0x0A: Continuous length tape
- 0x0B: Die-cut labels

**Media width (byte 10)** is **separate** from media type (byte 11) — do NOT merge.

**Media length (byte 17)**: one byte, `media_length = data[17]` (line 180). Unit and range: not checked.

---

## 6. Backends

### `network.py` (BrotherQLBackendNetwork)

**Open** (`__init__`, lines 33–67):
- Parses `tcp://host:port` (default port 9100).
- Creates TCP socket, sets `TCP_NODELAY`, connects.
- **Strategy** = `'socket_timeout'` (line 41).
- Sets socket timeout to `read_timeout = 0.01` s (10 ms) (line 57).

**Write** (`_write`, lines 68–71):
```python
self.s.settimeout(10)
self.s.sendall(data)
self.s.settimeout(self.read_timeout)
```
Write timeout = 10 s.

**Read** (`_read`, lines 73–97):
- Strategy `'socket_timeout'`: **single recv()** with 10 ms timeout, returns `b''` on timeout (lines 75–85).
- Strategy `'try_twice'`: two attempts with 10 ms timeout each (lines 77–84).
- Strategy `'select'`: poll with `select.select()` for up to `read_timeout` (lines 86–95).

**Read length:** caller passes `length=32` (default in `_read` signature line 73).

**Dispose** (`_dispose`, lines 99–101):
```python
self.s.shutdown(socket.SHUT_RDWR)
self.s.close()
```

**README note (lines 184–185):**
> The network backend doesn't support reading back the printer state, currently.
> Failure such as *wrong label type* or *end of label roll reached* won't be detected by this software.

### `pyusb.py` (BrotherQLBackendPyUSB)

**Open** (`__init__`, lines 62–118):
- Parses `usb://VID:PID/serial` or takes `usb.core.Device`.
- Finds device with `idVendor=0x04f9` (Brother), class 7 (printer).
- Detaches kernel driver on interface 0 if active.
- `set_configuration()`.
- Finds interface with `bInterfaceClass=7`.
- Finds IN and OUT endpoints.
- `read_timeout = 10.0` ms (line 69), `write_timeout = 15000.0` ms (line 70).
- Strategy = `'try_twice'` (line 72).

**Write** (`_write`, lines 148–149):
```python
self.write_dev.write(data, int(self.write_timeout))
```
Write timeout = 15 s.

**Read** (`_read`, lines 123–146):
- Strategy `'try_twice'`: first `_raw_read(length)`; if empty, sleep `read_timeout/1000` s (10 ms), then second `_raw_read(length)` (lines 124–130).
- Strategy `'select'`: poll for up to `read_timeout/1000` s (lines 131–144).
- `_raw_read` (lines 119–121): `bytes(self.read_dev.read(length))`.

**Dispose** (`_dispose`, lines 151–156):
```python
usb.util.dispose_resources(self.dev)
del self.write_dev, self.read_dev
if self.was_kernel_driver_active:
    self.dev.attach_kernel_driver(0)
del self.dev
```

---

## 7. External Calls on the Path — Presence in Our Ports

| External call | Source file:line | Our port (grepped function names) |
|---------------|------------------|-----------------------------------|
| `usb.core.find` | pyusb.py:46 | **present** — `find` in `crates/engine/src/ports/labelle/pyusb.rs:747` |
| `usb.util.get_string` | pyusb.py:50 | **present** — `get_string` in `pyusb.rs:719` |
| `usb.util.get_langids` | pyusb.py:50 (via get_string) | **present** — `get_langids` in `pyusb.rs:702` |
| `usb.core.Device.is_kernel_driver_active` | pyusb.py:94 | **present** — `is_kernel_driver_active` in `pyusb.rs:527` |
| `usb.core.Device.detach_kernel_driver` | pyusb.py:95 | **present** — `detach_kernel_driver` in `pyusb.rs:533` |
| `usb.core.Device.set_configuration` | pyusb.py:101 | **present** — `set_configuration` in `pyusb.rs:522` |
| `usb.util.find_descriptor` (interface class=7) | pyusb.py:104 | **present** — `find_interface` in `pyusb.rs:482` |
| `usb.util.endpoint_direction` | pyusb.py:107–108 | **present** — `endpoint_is_in`/`endpoint_is_out` in `pyusb.rs:762/767` |
| `usb.core.Device.write` (bulk) | pyusb.py:149 (via `_write`) | **present** — `Device::write` in `pyusb.rs:543` |
| `usb.core.Device.read` (bulk) | pyusb.py:121 (via `_raw_read`) | **present** — `Device::read` in `pyusb.rs:567` |
| `usb.util.dispose_resources` | pyusb.py:152 | **present** — `Device::dispose` in `pyusb.rs:675` |
| `Image.open` | conversion.py:86 | **present** — `open` in `crates/engine/src/ports/labelle/pillow/open.rs` |
| `Image.new` | conversion.py:92, 118, 130 | **present** — `Image::new` in `pillow/image.rs` |
| `Image.paste` | conversion.py:93, 118, 131 | **present** — `Image::paste` in `pillow/image.rs` |
| `Image.convert` | conversion.py:97, 100, 139, 146, 152, 156, 158, 235 | **present** — `Image::convert` in `pillow/convert.rs` |
| `Image.resize` | conversion.py:111, 114, 129 | **present** — `Image::resize` in `pillow/resample.rs` |
| `Image.rotate` | conversion.py:109, 123, 125 | **present** — `Image::transpose(ROTATE_270)` in `pillow/image.rs` |
| `Image.transpose(FLIP_LEFT_RIGHT)` | raster.py:234 | **present** — `Image::transpose` in `pillow/image.rs` |
| `Image.tobytes` | raster.py:236 | **present** — `Image::tobytes` in `pillow/image.rs` |
| `ImageOps.invert` | conversion.py:94, 140, 148, 153 | **present** — `invert` in `pillow/convert.rs` |
| `ImageChops.subtract` | conversion.py:150 | **absent** — not in pillow port |
| `packbits.encode` | raster.py:245 | **absent** — no packbits crate used yet |
| `filtered_hsv` (custom) | conversion.py:138, 146 | **absent** — custom function in `image_trafos.py` |

---

## 8. Not Checked / Unknown

- **Exact meaning of status reply bytes 3, 4, 6, 14, 15, 16, 20, 21, 22, 23, 24** — reader.py names them but does not explain ("unknown").
- **Media length** — reader.py line 180 reads one byte (`data[17]`); its unit: not checked.
- **Status length** — 29 in `OPCODES` (line 37), at least 32 in `interpret_response` (line 161): not checked against the printer.
- **Phase number high/low, notification number** — reader.py lines 106–108: unknown.
- **Mode byte (idx 15)** — unknown.
- **Reserved bytes (14, 23, 24)** — unknown.
- **Network backend read strategy for status** — README says status not read; no timeout/retry for status read documented.
- **Exact packbits encoding algorithm** — used in `raster.py:245` via `packbits.encode`; not ported.
- **`filtered_hsv` implementation** — `image_trafos.py` not read; custom HSV filtering for red separation.
- **P-touch vs QL raster command differences** — `raster.py:247–254` handles both; only QL models needed for QL-580N/QL-1060N.
- **Two-color (red) raster format details** — `raster.py:251–252` uses `0x77 0x01`/`0x77 0x02`; exact payload per color not fully traced.
- **`packbits` crate version/algorithm** — not checked.
