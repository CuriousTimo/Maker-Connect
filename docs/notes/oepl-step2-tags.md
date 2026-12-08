# OEPl Step 2: Tags — Port Plan

Reference: `reference/OpenEPaperLink` at `fb76dc8` (CC BY-NC-SA 4.0). All paths relative to it.
Scope: tag types **57** (0x57, TLSR BWR 1.54"), **58** (0x58, TLSR BW 2.13"), **69** (0x69, TLSR BW 2.13") — hwType read as hex from `tagtypes/57.json`, `58.json`, `69.json` (`tag_db.cpp:484` `snprintf(filename, ..., id > 0xFF ? "/tagtypes/%04X.json" : "/tagtypes/%02X.json", id);`).

Already ported in `crates/oepl/src`: `radio_v2.rs`, `v2transport.rs`, `serialap.rs`, `radiotransport.rs` (the `Event` enum and `Io` trait) — **do not redo**.

---

## 1. Function-by-function port order (what to add in `crates/oepl`)

Each entry: `name (source_file:lines)` → verbatim signature + what in `crates/oepl` calls it or new `Io` trait methods needed (exact C++ names).

### 1.1 `newproto.rs` — tag protocol state machine (from `S3/src/newproto.cpp:404` kept lines)

| # | Function (ref) | Verbatim signature | Called by / needs from `Io` |
|---|----------------|---------------------|----------------------------|
| 1 | `processDataReq` (`newproto.cpp:711,722-742,758-780,804-808,836-844,894-897,931`) | `void processDataReq(const uint8_t* mac, const uint8_t* adr, bool checkinViaRadio, bool isShort, uint8_t radioType, uint8_t channel, int8_t rssi, uint8_t lqi, uint32_t timestampUs)` | Called from `radiotransport::Event::Adr` via `add_rx_queue`; needs `Io::add_rx_queue` (already), `Io::allow_list_macs` (for lock check — **new**), `Io::refresh_all_pending` (already). |
| 2 | `findOrAddRecord` (`newproto.cpp:711` inline) | `tagRecord* findOrAddRecord(const uint8_t mac[8])` → `tagRecord::findByMAC` (`tag_db.cpp:69-77`) then `addRecord` (`tag_db.cpp:79-89`) | New `Io` method: `tag_db_find_or_add(mac: &[u8; 8]) -> TagRecordHandle` (see §1.3). |
| 3 | `recordOffered` (`newproto.cpp:75-98`) | `void recordOffered(const uint8_t dst[8], const pendingData* pending, uint16_t offeredSleep)` | Called by `processDataReq` after `sendDataAvail` succeeds; stores `pendingIdle`, `expectedNextCheckin`. |
| 4 | `offeredMatches` (`newproto.cpp:101-106`) | `bool offeredMatches(const uint8_t dst[8], const pendingData* pending)` | Called by `processXferComplete`; compares `dataVer` and `dataType`. |
| 5 | `prepareIdleReq` (`newproto.cpp:155-166`) | `void prepareIdleReq(const uint8_t dst[8], uint16_t nextCheckin)` | Called by `contentRunner` (not ported; hub decides); we expose `prepare_idle_req(mac, next_checkin_min)` for the hub to call. |
| 6 | `prepareDataAvail` (`newproto.cpp:247-249,259-264,283-301,318-319,324-337,339,347-348`) | `bool prepareDataAvail(String& dataVer, const uint8_t* dst, uint8_t dataType, uint8_t dataTypeArg, uint16_t nextCheckin, const uint8_t* data, size_t len)` → **our split**: `prepare_data_avail(mac, data_ver, data_size, data_type, data_type_arg, next_checkin, data: &[u8]) -> bool` | Called by hub when it has an image; fills `pendingData`, computes MD5 `dataVer`, calls `queueDataAvail`. |
| 7 | `queueDataAvail` (`newproto.cpp:1372-1383,1394-1397,1413-1426,1432-1433,1442-1445`) | `void queueDataAvail(pendingData* pending)` | Enqueues `PendingItem` (`newproto.h:8-13`), calls `checkQueue`. |
| 8 | `checkQueue` (`newproto.cpp:1353-1365`) | `void checkQueue(const uint8_t mac[8])` | Announces first queued item again via `sendDataAvail`. Called from `processDataReq` (line 897) and `processXferComplete`/`processXferTimeout`. |
| 9 | `processBlockRequest` (`newproto.cpp:467,477-505`) | `void processBlockRequest(const espBlockRequest* br, const uint8_t src[8])` | Called from `radiotransport::Event::Rqb`; finds queued item by `br->ver`, clamps `blockId`, calls `sendBlock`. |
| 10 | `sendBlock` (from `v2transport.cpp:330-339`) | `uint32_t sendBlock(const uint8_t* data, size_t len, uint64_t ver, uint32_t offset, uint32_t total)` | Returns byte-sum checksum (logged only); calls `v2transport::sendChunks`. Already in `v2transport.rs`. |
| 11 | `processXferComplete` (`newproto.cpp:548,571-581,605-609,611-618,636-650`) | `void processXferComplete(const espXferComplete* xfc, const uint8_t src[8])` | Called from `radiotransport::Event::Xfc`; clears `announced`, checks `offeredMatches`, dequeues, updates tag, calls `checkQueue` or `sendCancelPending`. |
| 12 | `processXferTimeout` (`newproto.cpp:655,671-680`) | `void processXferTimeout(const espXferComplete* xto, const uint8_t src[8])` | Called from `Event::Xto`; clears `announced`, sets `pendingIdle = 60`, `dequeueAllItems`, `checkQueue`. |
| 13 | `prepareCancelPending` (`newproto.cpp:137-153`) | `void prepareCancelPending(const uint8_t dst[8])` | Calls `sendCancelPending` (v2transport), `setAnnounced(dst, nullptr)`, clears queue. |
| 14 | `dequeueItem` / `dequeueAllItems` (`newproto.cpp:1248-1267`, `1291,1295-1305,1309`) | `bool dequeueItem(const uint8_t mac[8])`, `void dequeueAllItems(const uint8_t mac[8])` | Queue management. |
| 15 | `enqueueItem` (`newproto.cpp:1212-1215`) | `void enqueueItem(PendingItem* item)` | Adds to `pendingQueue`. |
| 16 | `setAnnounced` (`newproto.cpp:63-70`) | `void setAnnounced(const uint8_t dst[8], const pendingData* pending)` | Updates `announced[dst]`. |

### 1.2 `tag_db.rs` — tag database & hardware type (from `S3/src/tag_db.cpp:115` kept lines)

| # | Function (ref) | Verbatim signature | Called by / needs from `Io` |
|---|----------------|---------------------|----------------------------|
| 17 | `getHwType` (`tag_db.cpp:473-541`) | `HwType getHwType(uint16_t id)` | Reads `resources/tagtypes/{id}.json`; fills `width`, `height`, `rotatebuffer`, `bpp`, `shortlut`, `zlib` (hex `strtol`), `colortable`, `nominal`, `g5`, `highlightColor`. **Needs `Io::read_tag_type_file(id: u16) -> Result<HwTypeJson, Error>`**. |
| 18 | `initAPconfig` (`tag_db.cpp:385,389,392,393,396`) | defaults: `config.channel = 0`, `config.led = 255`, `config.maxsleep = 10`, `config.stopsleep = 1`, `config.lock = 0` | Hard-coded defaults; no file read for our scope. |
| 19 | `tagRecord::findByMAC` (`tag_db.cpp:69-77`) | `static tagRecord* findByMAC(const uint8_t mac[8])` | Returns record where `memcmp(tag->mac, mac, 8) == 0 && tag->version == 0`. |
| 20 | `addRecord` (`tag_db.cpp:79-89`) | `tagRecord* addRecord(const uint8_t mac[8])` | Allocates new `tagRecord`, zeros fields, `version = 0`, inserts into `tagDB`. |
| 21 | `clearPending` (`tag_db.cpp:366-370`) | `void clearPending(tagRecord* taginfo)` | Zeros `pendingCount`, `pendingIdle`, `dataType`, `imageDataType`, `filename`, frees `data`. |

### 1.3 `image.rs` — image pipeline (from `S3/src/makeimage.cpp:157` + `colorquant.h:258` kept lines)

| # | Function (ref) | Verbatim signature | Called by / needs from `Io` |
|---|----------------|---------------------|----------------------------|
| 22 | `spr2color` (`makeimage.cpp:94-134`) | `void spr2color(TFT_eSprite&, imgParam&, uint8_t* plane0, uint8_t* plane1, size_t buffer_size)` → **our**: `spr2color(src: &[u16], src_w: u16, src_h: u16, params: &ImgParams, plane0: &mut[u8], plane1: &mut[u8]) -> bool` (returns `hasRed`) | Rotation per `rotatebuffer` (1 for all 3 types → 90° CW), palette from `colortable` (white=0, black=1, red=2), `invert` swaps 0↔1, `quantizeImage` with `dither=2` (ordered). Calls `colorquant::quantizeImage`. |
| 23 | `quantizeImage` (`colorquant.h:109-272`) | template `bool quantizeImage(const QuantParams&, ReadPixel, uint8_t* plane0, uint8_t* plane1)` | **Port 1:1**; distance: `300*dr^2 + 547*dg^2 + 153*db^2 / 100`; grey = `|r-g|<20 && |b-g|<20`; ordered dither levels 0..4 by weight; Burkes error diffusion (dither=1) not used; bit-plane layout: MSB first, row padding to byte boundary (`rowBytes = (bufw+7)/8`). |
| 24 | `prepareHeader` (`makeimage.cpp:136-156`) | `size_t prepareHeader(uint8_t headerbuf[6], uint16_t bufw, uint16_t bufh, imgParam, size_t buffer_size)` | `headerbuf[0]=6`; `rotatebuffer=1` → bytes 1-2 = `bufh` (LE), bytes 3-4 = `bufw` (LE); byte 5 = `2` if `hasRed && bpp>1` else `1`. Returns `totalbytes = headersize + planes * buffer_size`. |
| 25 | `initializeCompressor` (`makeimage.cpp:158-160`) | `bool initializeCompressor(tdefl_compressor*, int flags)` → **our**: `miniz_oxide::deflate::compress_to_vec_zlib(input, level)` with `level=10` (miniz-oepl's `1500` = unofficial level 10; `TDEFL_WRITE_ZLIB_HEADER`). |
| 26 | `compressAndWrite` (`makeimage.cpp:162-172`) | Streaming zlib: header (6) + black plane (SYNC_FLUSH if 2 planes) + red plane (FINISH). **Our**: single `miniz_oxide` compress of concatenated `[header, black_plane, red_plane?]` — **but reference does it in 2 or 3 flushes**; we must replicate exact stream for byte-for-byte match. |
| 27 | `rewriteHeader` (`makeimage.cpp:174-185`) | Overwrites zlib CMF/FLG at file offset 4: `cmf=0x48` (window 4096), `flevel=3`, `flg = (cmf<<8 | flevel<<6) + 31 - (header % 31) & 0xFF` → `0xC7`. **Our**: after compressing, seek to 4, write `0x48`, `0xC7`. |
| 28 | `spr2buffer` zlib branch (`makeimage.cpp:341-377`) | File = `uint32_t totalbytes` (LE) + zlib stream (header+black[+red]). `totalbytes = headersize + planes*buffer_size`. |
| 29 | `spr2buffer` raw branch (`makeimage.cpp:442-447`) | File = black plane, then red plane if `hasRed && bpp>1`; **no header, no length**. |

### 1.4 `content.rs` — tag-type → image params & idle offer (from `S3/src/contentmanager.cpp:90` kept lines)

| # | Function (ref) | Verbatim signature | Called by / needs from `Io` |
|---|----------------|---------------------|----------------------------|
| 30 | `buildImgParams` (`contentmanager.cpp:267-287,303-311,393-422`) | `imgParam buildImgParams(hwType: u16, tagSoftwareVersion: u16, invert: u8, rotate: u8)` | `width/height/bpp/rotatebuffer/shortlut` from `HwType`; `hasRed=false`; `dataType = DATATYPE_IMG_RAW_1BPP (0x20)`; `dither=2`; if `hwdata.zlib != 0 && tagSoftwareVersion >= hwdata.zlib` → `zlib=1`, `dataType = DATATYPE_IMG_ZLIB (0x30)`; else if `hasRed` → `DATATYPE_IMG_RAW_2BPP (0x21)`; LUT: default `EPD_LUT_NO_REPEATS (1)`, `EPD_LUT_DEFAULT (0)` when `shortlut == SHORTLUT_DISABLED (0) || lastfullupdate < last_midnight || taginfo->lut == 1`; for 57 `shortlut=2` → NO_REPEATS; 58/69 `shortlut=0` → DEFAULT. `dataTypeArgument = (lut & 0x03)`. |
| 31 | `prepareIdleReq` (`contentmanager.cpp:109-132`) | `void prepareIdleReq(tagRecord* taginfo, Config& config, uint32_t now)` | Only if `expectedNextCheckin ∈ (now-10, now+30)`, `pendingIdle==0`, `pendingCount==0`; `minutesUntilNextUpdate = (nextupdate - now)/60`, capped at `config.maxsleep`; if `minutesUntilNextUpdate > 1 && (wsClientCount()==0 || config.stopsleep==0)` → `pendingIdle = minutes*60`, `expectedNextCheckin = now + pendingIdle`, call `newproto::prepareIdleReq(mac, minutes)`. **For us: hub supplies `next_checkin_min` directly; we expose the same function.** |

---

## 2. Minimal path for one tag: check-in → offer → block requests → XFC

Exact wire structs (all `__packed`, little endian). Verbatim from headers.

### 2.1 Tag check-in (radio → S3): `V2_CHECKIN` event (0x40)

Radio sends `v2Checkin` (`oepl-radio-v2.h:208-220`):
```
struct v2Checkin {
    uint8_t mac[8];
    uint32_t timestampUs;
    int8_t rssi;
    uint8_t lqi;
    uint8_t radio;      // V2_RADIO_24GHZ = 0
    uint8_t channel;
    uint16_t pan;
    uint8_t kind;       // V2_CHECKIN_FULL = 0 or V2_CHECKIN_SHORT = 1
    uint64_t answeredVer;
    uint8_t answeredType;
    uint8_t adr[21];    // struct AvailDataReq (oepl-proto.h:74-98)
} __attribute__((packed));
```
`adr` (21 bytes) = `AvailDataReq`:
```
struct AvailDataReq {
    uint8_t checksum;           // 1-byte sum of the struct (in-process only)
    uint8_t lastPacketLQI;
    int8_t lastPacketRSSI;
    int8_t temperature;
    uint16_t batteryMv;
    uint8_t hwType;             // 0x57, 0x58, or 0x69
    uint8_t wakeupReason;
    uint8_t capabilities;
    uint16_t tagSoftwareVersion;
    uint8_t currentChannel;
    uint8_t customMode;
    uint8_t reserved[8];
} __packed;
```
S3 ACKs at once (`v2transport.cpp:590-600`), dedupes by `lastEventSeq`, calls `handleEvent` → `processDataReq(mac, adr, true, false, radio, channel, rssi, lqi, timestampUs)`.

### 2.2 S3 → radio: offer data available (`V2_SET_PENDING` = 0x04)

`v2SetPending` (`oepl-radio-v2.h:138-147`):
```
struct v2SetPending {
    uint8_t mac[8];
    uint64_t dataVer;           // first 8 bytes of MD5 of the whole file (length+stream)
    uint32_t dataSize;          // file size in bytes
    uint8_t dataType;           // 0x20 RAW_1BPP, 0x21 RAW_2BPP, 0x30 ZLIB
    uint8_t dataTypeArg;        // imageDataTypeArgStruct (lut:2, preloadImage:1, specialType:5)
    uint16_t nextCheckin;       // minutes, bit 15 = seconds (0x8000 = seconds)
    uint16_t ttlMin;            // attemptsLeft (default 20 = MAX_XFER_ATTEMPTS)
    uint8_t flags;              // V2_PENDING_DATA_FOLLOWS (0x01) if preloading
} __attribute__((packed));
```
- `dataVer` computed in `newproto.cpp:283-290`: `md5.addStream(file, filesize);` then `*((uint64_t*)md5bytes)`.
- `ttlMin = pending->attemptsLeft ? pending->attemptsLeft : 1` (`v2transport.cpp:368`). `attemptsLeft = MAX_XFER_ATTEMPTS (20)` from `settings.h:16`.
- If `flags & V2_PENDING_DATA_FOLLOWS`, S3 immediately streams `V2_DATA_CHUNK`s (preload, optional).
- Radio ACKs; starts counting down `ttlMin` once per minute (`C6/main.c:1079-1090`).

### 2.3 Tag requests a block: `V2_DATA_NEEDED` event (0x41)

Radio sends `v2DataNeeded` (`oepl-radio-v2.h:224-230`):
```
struct v2DataNeeded {
    uint8_t mac[8];
    uint64_t dataVer;
    uint32_t offset;    // blockId * V2_BLOCK_SIZE (4096)
    uint32_t length;    // up to V2_BLOCK_SIZE, less for last block
    uint16_t pleaseWaitMs;
} __attribute__((packed));
```
S3 ACKs, calls `processBlockRequest` → finds queued item by `dataVer`, clamps `blockId = offset / 4096`, calls `sendBlock(data + blockId*4096, len, ver, offset, total)`.

### 2.4 S3 sends block as chunks: `V2_DATA_CHUNK` (0x06)

`v2DataChunk` (`oepl-radio-v2.h:153-158`):
```
struct v2DataChunk {
    uint64_t dataVer;
    uint32_t offset;      // within the file; chunk never crosses 4 KB boundary
    uint32_t totalSize;   // file size
    uint8_t bytes[];      // 1..V2_CHUNK_MAX (240)
} __attribute__((packed));
```
`sendChunks` (`v2transport.cpp:253-326`): window `V2_CHUNK_WINDOW=4`, per-chunk timeout/retry (`V2_ACK_TIMEOUT_MS=30`, `V2_RETRIES=3`), NAK = fail. Chunk size = `min(240, remaining)`.

### 2.5 Transfer complete: `V2_XFER_COMPLETE` (0x43) or timeout `V2_XFER_TIMEOUT` (0x44)

`v2XferEnd` (`oepl-radio-v2.h:242-245`):
```
struct v2XferEnd {
    uint8_t mac[8];
    uint64_t dataVer;
} __attribute__((packed));
```
- `XFER_COMPLETE`: `processXferComplete` → `offeredMatches`, `clearAnnounced`, `dequeueItem`, `checkQueue`.
- `XFER_TIMEOUT`: `processXferTimeout` → `pendingIdle = 60`, `dequeueAllItems`, `checkQueue`.

---

## 3. Image pipeline for the three tag types (verbatim from reference)

All three types: `rotatebuffer = 1` (90° CW), `zlib_compression = "27"` (hex → 0x27 = 39), `bpp`: 57=2, 58=1, 69=1.

### 3.1 Type 57 (0x57) — TLSR BWR 1.54" (200×200, bpp 2, colours white/black/red)

`57.json` verbatim:
```json
{
	"version": 3,
	"name": "TLSR BWR 1.54\"",
	"width": 200,
	"height": 200,
	"rotatebuffer": 1,
	"bpp": 2,
	"colortable": {
		"white": [255, 255, 255],
		"black": [0, 0, 0],
		"red": [255, 0, 0]
	},
	"shortlut": 2,
	"zlib_compression": "27",
	"options": [ "button" ],
	"contentids": [ 22, 23, 1, 2, 3, 4, 5, 7, 10, 14, 17, 18, 19, 20, 21],
	"template": { ... }
}
```

- `spr2color` (`makeimage.cpp:99-108`): `rotatebuffer=1, rotate=0` → `params.rotate = 3`, `bufw = spr.height() = 200`, `bufh = spr.width() = 200`. Read pixel: `case 3: v = readPixel(bufh - 1 - y, x)` (`colorquant.h:157-158`).
- Palette order = JSON key order: white(0), black(1), red(2). `invert=1` swaps 0↔1 (`makeimage.cpp:119-122`).
- `bpp=2` → two bit planes. `buffer_size = (200+7)/8 * 200 = 25 * 200 = 5000` (`makeimage.cpp:313`).
- `hasRed` becomes true if any pixel maps to index 2 or 3 (`colorquant.h:243`).
- `prepareHeader` (`makeimage.cpp:141-142`): `rotatebuffer=1` → bytes 1-2 = `bufh` (200), bytes 3-4 = `bufw` (200), both LE. Byte 5 = 2 (`hasRed && bpp>1`).
- `totalbytes = 6 + 2*5000 = 10006`.
- zlib stream: `f_out.write(&totalbytes, 4)` (LE) → header(6) + black(5000, SYNC_FLUSH) + red(5000, FINISH) → `rewriteHeader` overwrites bytes 4-5 with `0x48, 0xC7`.

### 3.2 Type 58 (0x58) — TLSR BW 2.13" (256×128, bpp 1, colortable has red but bpp=1 drops it)

`58.json` verbatim:
```json
{
	"version": 3,
	"name": "TLSR BW 2.13\"",
	"width": 256,
	"height": 128,
	"rotatebuffer": 1,
	"bpp": 1,
	"colors": 2,
	"colortable": {
	  "white": [255, 255, 255],
	  "black": [0, 0, 0],
	  "red": [255, 0, 0]
	},
	"shortlut": 0,
	"zlib_compression": "27",
	"options": ["led"],
	"contentids": [ 22, 23, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 14, 16, 17, 18, 19, 20 ],
	"template": { ... }
}
```

- `rotatebuffer=1` → `params.rotate=3`, `bufw = 128`, `bufh = 256`.
- `buffer_size = (256+7)/8 * 128 = 32 * 128 = 4096` (unrotated). Rotated: rows 128 wide = 16 bytes × 256 rows = 4096.
- `bpp=1` → only `plane0` (black). `hasRed` may become true but `imageParams.bpp > 1` is false so red plane not written (`makeimage.cpp:302-303`, `147`, `360`).
- `shortlut=0` → LUT = `EPD_LUT_DEFAULT (0)` (`contentmanager.cpp:307-311`).
- `dataType`: if `zlib` → `0x30`, else `DATATYPE_IMG_RAW_1BPP (0x20)`.
- Header byte 5 = 1. `totalbytes = 6 + 4096 = 4102`.

### 3.3 Type 69 (0x69) — TLSR BW 2.13" (250×136, bpp 1, no red in colortable)

`69.json` verbatim:
```json
{
	"version": 4,
	"name": "TLSR BW 2.13\"",
	"width": 250,
	"height": 136,
	"rotatebuffer": 1,
	"bpp": 1,
	"colortable": {
		"white": [ 255, 255, 255 ],
		"black": [ 0, 0, 0 ]
	},
	"shortlut": 0,
	"zlib_compression": "27",
	"options": [ "led" ],
	"contentids": [ 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 14, 16, 17, 19, 20, 21, 22, 23, 27, 29 ],
	"template": { ... }
}
```

- `rotatebuffer=1` → `params.rotate=3`, `bufw = 136`, `bufh = 250`.
- `buffer_size = (250+7)/8 * 136 = 32 * 136 = 4352`. Rotated: 136 wide = 17 bytes × 250 rows = 4250; last 102 bytes are zero padding from `memset` (`colorquant.h:110`).
- `bpp=1`, colortable has only white/black → `hasRed` stays false.
- `shortlut=0` → LUT = DEFAULT (0).
- Header byte 5 = 1. `totalbytes = 6 + 4352 = 4358`.

---

## 4. Tag type JSON keys used (verbatim content of the 3 files)

Already quoted in §3.1–3.3. Keys read by `getHwType` (`tag_db.cpp:506-532`):
- `width` (u16), `height` (u16), `rotatebuffer` (u8), `bpp` (u8), `shortlut` (u8)
- `zlib_compression` (string, hex → `strtol(..., 16)`) → `hwdata.zlib` (u8)
- `colortable` (object with string keys → `Color` vector in that order)
- `nominal` (not present in these 3 files; `getHwType` leaves it empty: `tag_db.cpp:495` `nominal` only filled if present)
- `g5_compression` (not present → 0)
- `highlightColor` (not present → 0)
- `colors` (key present in 58.json only, **not read by `getHwType`** — filter `tag_db.cpp:492-498` skips it)

---

## 5. Not covered / unknown (explicitly absent in reference)

| Item | Status | Reference |
|------|--------|-----------|
| hwType numbers confirmed on real tags | **not checked** — only a live check-in reveals the actual `hwType` byte; `tag_types.h`/`oepl-definitions.h` do not name 0x57/0x58/0x69 | `oepl-reference-notes.md §5.1` |
| Palette for type 58: `"colors": 2` not read; colortable has 3 entries, red (index 2) dropped for bpp 1 | **not stated** whether this is intended | `oepl-reference-notes.md §5.2` |
| `dither` default when key absent in config | **not stated** in source; `contentmanager.cpp:278` sets `dither=2`, then `376` `imageParams.dither = cfgobj["dither"]` — value if key missing is unknown | `oepl-reference-notes.md §5.3` |
| Image source size validation | **not traced** — `jpg2buffer` uses JPG's own `w x h`; nothing checks against `hwdata.width/height` | `oepl-reference-notes.md §5.4` |
| `HAS_SUBGHZ` build flag | **not stated** which build defines it; for 802.15.4 tags only `V2_CFG_UNCHANGED_U8` values matter | `oepl-reference-notes.md §5.5` |
| `RES>` at boot handling after link up | Legacy parser queues `RX_CMD_RSET`; `rxCmdProcessor` only runs when `apInfo.isOnline`; calls `refreshAllPending`, `sendChannelPower`. Whether our program should repeat: **not decided by source** | `oepl-reference-notes.md §5.6` |
| Block preload (`V2_CAP_BLOCK_CACHE`) | Optional; reference does it (`cacheBlock` + `wantPreload` + `processPreload`). Whether to port: **owner's decision** | `oepl-reference-notes.md §5.7` |
| miniz-oepl internals (`tdefl_initOEPL`, `m_max_dist`, adler32 trailer, flag 1500) | **not read**; byte-for-byte comparison in proposal covers it | `oepl-reference-notes.md §5.8` |
| Tag firmware check-in interval | `INTERVAL_BASE 40` seconds (`powermgt.h:28`), `INTERVAL_AT_MAX_ATTEMPTS 600` — not traced further | `oepl-reference-notes.md §2.23` |
| `wsClientCount()` (web UI) feeding timing rules | Without web client both rules are false (`newproto.cpp:249`, `contentmanager.cpp:125`) | `oepl-reference-notes.md §5.9` |

---

## 6. Target crates & types (where this lives)

| Component | Crate / Module | Existing types to reuse |
|-----------|----------------|------------------------|
| Tag protocol state machine | `crates/oepl/src/newproto.rs` (new) | `radiotransport::Event`, `radiotransport::PendingData`, `radiotransport::AvailDataInfo`, `radiotransport::SetChannelPower` |
| Tag DB & hwType | `crates/oepl/src/tag_db.rs` (new) | `radiotransport::Io::allow_list_macs`, new `Io::read_tag_type_file`, `Io::tag_db_find_or_add` |
| Image pipeline | `crates/oepl/src/image.rs` (new) | `miniz_oxide` for zlib; `colorquant` ported 1:1 |
| Content params & idle offer | `crates/oepl/src/content.rs` (new) | Called by hub (via `mc-oepl` stdin/stdout JSON) |
| `Io` trait extensions | `crates/oepl/src/radiotransport.rs` | Add: `fn read_tag_type_file(&mut self, id: u16) -> Result<TagTypeJson, Error>; fn tag_db_find_or_add(&mut self, mac: &[u8; 8]) -> TagRecordHandle; fn refresh_all_pending(&mut self);` |
| Wire structs | `crates/oepl/src/radio_v2.rs` | Already has `V2Checkin`, `V2DataNeeded`, `V2SetPending`, `V2DataChunk`, `V2XferEnd`, `V2BlockServed`, `V2Status`, `V2HelloReply` — verify sizes match `oepl-radio-v2.h` static asserts |

---

All claims above carry verbatim quotes with `file:line` from the reference at `fb76dc8`. Anything not quoted is marked `"not checked"` or `"not stated"`.