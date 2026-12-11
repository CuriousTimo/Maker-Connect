# OpenOSC Waveform Streaming — Reference Brief (zoyi_gui + OpenOSC)

Approved reference trees and commits:
- **zoyi_gui** @ **cfb0c0d** (Version 0.1.21) — `reference/zoyi_gui`
- **OpenOSC** @ **545d809** (0.23.20 pre-release) — `reference/OpenOSC`
- **OpenOSC-ZT702S** @ **ae858bb** — `reference/OpenOSC-ZT702S`

---

## 1. SCPI Queries for Live Scope View (zoyi_gui)

### Query order per cycle (`framepump.cpp:kickCycle`, lines 385–433)

| Condition | Queries sent (in order) | Tag |
|-----------|------------------------|-----|
| **Wireless + caps.view + !rolling + running + winCount > effectivePoints + !(caps.meas && settle==0 && measDue())** | `WAV:VIEW? <points>` (CFram, raw=true) | `CFram` |
| **Else if caps.frame + !rolling** | `WAV:SNAP` (if !wireless), then `WAV:FRAM?` (CFram, raw=true) | `CFram` |
| **Else (rolling or no frame cap)** | `WAV:SNAP`, then `WAV:SEQ?` (SSeq) | `SSeq` |

**Per-channel read** (after WAV:SEQ? or FRAM?: `framepump.cpp:readChannel`, lines 1269–1297):
1. `WAV:SOUR CHANn` (if source changed)
2. `WAV:PRE?` (CPre) — unless cached
3. `WAV:DATA?` (CData, raw=true)

**Horizontal refresh** (`refreshHoriz`, lines 1438–1451): every 1.5 s (3 s wireless)
- `TIM:SCAL?` (RScal), `TRIG:POS?` (RPos), `TRIG:STAT?` (RStat)

**Measurements** (`frameDone`, lines 1409–1427): if `caps.meas + settled + !m_cycleUsedView`, every ~250/600 ms
- `WAV:MEAS?` (CMeas) per displayed channel

**Record overview** (`startRecordFetch`, lines 1643–1707):
- Overview (env): `WAV:ENV? 400` (KEnv)
- Deep (stopped): `WAV:SNAP`, `WAV:SEQ?` (KSeq) → per-channel `WAV:SOUR`, `WAV:STAR 1`, `WAV:STOP recN`, `WAV:POIN 0`, `WAV:PRE?` (KPre), `WAV:DATA?` (KData)

### Pump intervals / back-pressure (`framepump.cpp`)

- **Min cycle cap**: `ZOYI_GUI_MIN_CYCLE_MS` env var (default 0 → uncapped), enforced by `m_pace` timer (`line 82–83`, `line 1432–1435`)
- **Roll mode min cycle**: `kRollCycleMs` (not defined in snippet; `line 1432` uses `qMax(m_minCycleMs, kRollCycleMs)`)
- **Poll round-robin**: one state query per frame gap, `kPollGapMs = 60` ms (300 ms wireless) (`line 1837`, `line 2116`)
- **Stat timer**: 500 ms (1000 ms wireless) (`line 35`, `line 177`)
- **Refresh timer**: 1500 ms (3000 ms wireless) (`line 76`, `line 178`)
- **Idle poll (stopped)**: 300 ms (`line 37–44`)

### When it stops (`framepump.cpp:stop`, lines 212–231)

```
m_active = false
m_client->dropPumpWork()  // drops all queued scope traffic
all timers stopped: m_retry, m_setupRetry, m_watchdog, m_refresh, m_pace, m_statTimer, m_idlePoll, m_ovPos
m_idle = false, m_recBusy = false, m_rolling = false
emit "pump stop"
```

No `STOP` command sent to meter; the USB link may stay up for DMM/GEN.

---

## 2. Binary Block Format (zoyi_gui parsing + OpenOSC emission)

### zoyi_gui block parsing (`scpiclient.cpp:tryReadBlock`, lines 1422–1475)

IEEE 488.2 **definite-length block** with **nine-digit size field** (`#9xxxxxxxxx`):

```cpp
// wire format: '#' <digits-count(1)> <9 decimal digits> <length bytes> <LF>
const int digits = m_rx.at(1) - '0';  // always 9 for WAV:FRAM?/VIEW?/ENV?
const qint64 len = m_rx.mid(2, 9).toLongLong(&ok);
const QByteArray data = m_rx.mid(11, int(len));  // 2 + 9 = 11 header bytes
m_rx.remove(0, 11 + int(len) + 1);  // +1 for trailing LF
```

### OpenOSC block emission (`waveform.cpp:waveformCommand`, lines 476–498)

```
reply("#9%09lu%s", binaryBytes + headerBytes, headerText);
```

**Header text format** (ASCII, LF-terminated lines):

```
<sequence>,<channel_count>\n
CHANn,<preamble>\n          (per enabled+calibrated channel)
<binary payload>            (channel data in same order)
<LF>                        (outside the block length)
```

**Preamble line** (`waveform.cpp:preamble`, lines 258–275):

```
0,<type>,<point_count>,1,<xinc>,<xorig>,0,<yinc>,<yorg>,128
```

| Field | Meaning |
|-------|---------|
| `0` | format version (always 0) |
| `<type>` | `0` = 1 byte/sample (uint8), `1` = 2 bytes/sample (min,max) |
| `<point_count>` | number of points/buckets in this channel's payload |
| `1` | stride multiplier (always 1 in preamble) |
| `<xinc>` | seconds per point/bucket (stride × sample interval) |
| `<xorig>` | time of first point/bucket relative to trigger (seconds) |
| `0` | reserved |
| `<yinc>` | volts per ADC code (calibrated: `voltsPerCode * probeNum/probeDen`) |
| `<yorg>` | zero code (ADC code for 0 V) |
| `128` | yref (always 128 for BYTE/RAW) |

**Payload per channel** (`waveform.cpp:fillWave`, lines 200–234; `parseBlock`, lines 1069–1158):

| `type` | Bytes per point | Layout | Conversion (zoyi_gui `onRaw`, lines 979–1006) |
|--------|-----------------|--------|---------------------------------------------|
| 0 (STR) | 1 | `uint8` per sample | `(uint8(code) - yorg - yref) * yinc` |
| 1 (PEAK) | 2 | `min, max` per bucket | same formula for each |

**Max block size**: `binaryBytes_ = segmentCount_ * s.sent * (peakStream_ ? 2 : 1)` (`waveform.cpp:495`)

- `segmentCount_` = enabled channels (1 or 2)
- `s.sent` = points/buckets per channel
- `peakStream_` = true if `WAV:POIN:MODE PEAK` or `WAV:VIEW?`/`WAV:ENV?`

**Stage buffers** (`engine.hpp`):
- `StageBytes = 512` (FAT sector, used for streaming blocks)
- `MeasureBytes = max(sizeof(RecordReadouts), sizeof(ScreenJob))` (ITCM, used for previews/env/meas)
- `WaveSliceSamples = 32768` (max points scanned per foreground refill)

---

## 3. Firmware Handlers (OpenOSC `src/scpi/waveform.cpp`)

| Query | Handler location | Key behaviour |
|-------|------------------|---------------|
| `WAV:FRAM?` | `waveform.cpp:457–498` (inside `waveformCommand`) | Waits for fresh record in RUN (`waitFrame`), pins it, builds multi-channel block with header + binary, returns `#9<len><header><payload><LF>` |
| `WAV:VIEW? [buckets]` | Same as FRAM (`preview=true`) | Uses `span(waveStart, waveStop, waveBuckets, samples)`, releases frame lease immediately after staging (`preview=true` in `prepareBlock`), default 320 buckets, max 1024 |
| `WAV:ENV? [buckets]` | Same as FRAM (`envelope=true`) | `span(1, 0, waveBuckets, samples)` — whole record as min/max pairs (type 1), ignores START/STOP/POIN, default 1500 buckets, max `RecordDepth::Maximum` (524288) |
| `WAV:PRE?` | `waveform.cpp:425–456` | Returns preamble text only (no binary). If `WAV:POIN 0` → whole record; else window. |
| `WAV:DATA?` | `waveform.cpp:425–456` | Streams binary via `prepareBlock` + `openBlock` + `fillWave` refills. Requires leased frame. |
| `WAV:SEQ?` | `waveform.cpp:416–419` | Returns `metadata().sequence` (frame counter) of leased/pinned record. |
| `WAV:SNAP` | `waveform.cpp:367–369` | Releases current frame lease (`backend_.releaseFrame()`), next query waits for new record. |
| `WAV:POIN:MODE PEAK` | `waveform.cpp:362–366` | Sets `wavePeak_ = true` → payload type 1 (min,max pairs). |

**Wait logic** (`waitFrame`, lines 321–342):
```
RUN + fresh record: wait 1 s + record_ms + max(1 s, record_ms/4), capped at 200 s
HOLD / completed Single: no wait (returns held record)
```
`record_ms = samples / sample_rate * 1000` (from ACQ plan) or `timebase_ns * 10 / 1e6` (10 divisions).

**Max record depth**: `RecordDepth::Maximum = 524288` (one channel, full budget; `record_depths.hpp:44`)

**Per-channel depths** (budget split):
- 1 channel: 524288, 262144, 131072, 65536
- 2 channels: 262144, 131072, 65536, 32768 per channel

---

## 4. Frame Size & Rate

### Bytes per frame (worst case, RAW, stride 1, no peak)

| Channels | Record depth (per ch) | Points per frame (full window) | Bytes (type 0) | Bytes (type 1, PEAK) |
|----------|----------------------|-------------------------------|----------------|----------------------|
| 1 | 524288 | 524288 | ~524 KB header+payload | ~1048 KB |
| 2 | 262144 | 262144 | ~524 KB header+payload | ~1048 KB |

**Header overhead**: ~100–150 bytes per channel (ASCII preamble lines).

### zoyi_gui capped frame rate

- **USB (wired)**: uncapped (paced by `ZOYI_GUI_MIN_CYCLE_MS` or meter's acquisition rate). Measured ~2–6 f/s typical at 50–200 ms/div (`framepump.cpp:rateTick`, line 1581 logs `pump X f/s (Y pts/ch)`).
- **Wireless**: capped at **400 points/channel** (`framepump.cpp:effectivePoints`, line 128–133) using `WAV:VIEW?`. Frame rate limited by Wi-Fi/BLE throughput and `m_minCycleMs` pace.
- **Roll mode**: continuous streaming, frame size = screen width (adaptive), ~10–30 f/s depending on timebase.

**Not found in reference**: explicit USB bulk endpoint max throughput numbers, sustained frame rate at max depth over USB CDC.

---

## 5. Whole Record Fetch (REC = 524288)

### Overview strip (running) — `startRecordFetch`, lines 1643–1696

```
if (!deep && m_recN > 0 && m_baseInt > 0.0 && m_caps.env):
    WAV:ENV? 400  (KEnv) → min/max envelope, 400 buckets, whole record
else if (!deep && m_recN > 0 && m_baseInt > 0.0):
    // No WAV:SNAP, no repeated PRE? — uses frame ALREADY leased by current cycle
    per enabled channel:
        WAV:SOUR CHANn
        WAV:STAR 1
        WAV:STOP recN
        WAV:POIN 0
        WAV:DATA? (KData)  // PRE? skipped; frame's PRE already known
```

### Deep fetch (stopped) — `startRecordFetch`, lines 1699–1706

```
WAV:SNAP
WAV:SEQ? (KSeq)  // waits for frame sequence
per enabled channel:
    WAV:SOUR CHANn
    WAV:STAR 1
    WAV:STOP recN
    WAV:POIN 0
    WAV:PRE? (KPre)
    WAV:DATA? (KData)
```

**Chunking**: Not chunked by zoyi_gui — single `WAV:DATA?` per channel returns entire record (up to 524288 bytes type 0, 1048576 bytes type 1). OpenOSC streams it in `StageBytes` (512 B) refills via `fillWave` called by transport.

---

## Edge Cases & Unknowns

| Item | Status |
|------|--------|
| USB CDC bulk endpoint max sustained throughput (bytes/s) | **Not present in reference — do NOT invent** |
| Exact frame rate at max depth (524288 pts, 1 ch) over USB | **Not present in reference — do NOT invent** |
| `WAV:VIEW?` bucket count for wireless: hard-coded 400 cap in `effectivePoints()` | `framepump.cpp:128–133` |
| Whether `WAV:FRAM?` can be used wireless (code allows it but `effectivePoints` caps) | `framepump.cpp:416–418` uses `WAV:VIEW?` when wireless + caps.view |
| `WAV:POIN:MODE PEAK` interaction with `WAV:VIEW?` (always peak) | `waveform.cpp:484` `peakStream_ = query != WaveQuery::Data \|\| ...` |
| `WAV:ENV?` bucket range: 100–524288 | `waveform.cpp:466` |
| `WAV:VIEW?` bucket range: 100–1024 | `waveform.cpp:466` |
| Frame lease release: `WAV:SNAP` or second `WAV:PRE?` in Normal mode releases lease → 1 s wait | `waveform.cpp:339–342`, `framepump.cpp:1660–1662` |
| `SYST:PAR ON` (parallel scope+DMM+gen): how waveform queries behave | **Not present in reference — do NOT invent** |

---

## Target Rust Crates & Types (Maker Connect)

| Crate | Relevant types/traits |
|-------|----------------------|
| `crates/connect-sdk` | `ScpiClient`, `ScpiTransport`, `Task` queue, binary block parsing (`tryReadBlock` equivalent) |
| `crates/engine` | `WaveformPump` / `FramePump` equivalent, `WaveFrame`, `ChannelFrame`, `DeviceCaps` |
| `crates/protocol` | SCPI command definitions (`WAV:FRAM?`, `WAV:VIEW?`, `WAV:ENV?`, `WAV:DATA?`, `WAV:PRE?`, `WAV:SEQ?`, `WAV:SNAP`, `WAV:POIN:MODE`), IEEE 488.2 block codec |
| `crates/hub` | Live waveform stream ingestion, overview strip (env), deep record fetch |
| `crates/agent` | USB CDC / WebSocket transport to scope, pump task scheduling |

**Design note**: The agent runs the pump (framepump logic) and streams `WaveFrame` → hub. Hub serves live view + overview strip to UI. No waveform processing in hub.