# OpenOSC FFT (Spectrum) and Bode Analysis — Reference Brief

**Approved Reference Tree & Commit:** `reference/zoyi_gui` @ `cfb0c0dca71d66a2c3b02c8cf8800a7212909b33` (MIT)
**Firmware Reference Tree:** `reference/OpenOSC` (not ported as code; clean-room, behaviour reproduced exactly)

---

## 1. SCPI Commands & Queries for FFT (Spectrum)

### zoyi_gui (PC client) — `ui/analysispanel.cpp`

**Polling:**
- `WAV:SPEC?` sent every **250 ms** while FFT tab is active and `m_spec` capability is true
- Raw reply expected (`raw=true`)
- Tag range 100–139 (cycled)

```cpp
// ui/analysispanel.cpp:481-482
if (m_tabs->currentIndex() == 0 && m_spec && !outstanding(KSpec))
    send(KSpec, QStringLiteral("WAV:SPEC?"), true);
```

**Reply format (binary block after header line):**

Header line (CSV): `rev,CHANn,bins,binHz,peakHz,voltsPerCode,window,averaged`
```cpp
// ui/analysispanel.cpp:600-601
// rev,CHANn,bins,binHz,peakHz,voltsPerCode,window,averaged
if (raw.isEmpty() || !splitTable(raw, h, body) || h.size() < 8) { ... }
```

Binary body: `bins` × float32 LE (amplitude per bin, starting at bin 0 = DC)
```cpp
// ui/analysispanel.cpp:624-627
for (int k = 1; k < bins; ++k) {
    const double a = leFloat(body.constData() + 4 * k) * (vpc > 0 ? vpc / std::sqrt(2.0) : 1.0);
    t.x << k * binHz;
    t.y << (a > 0 ? 20 * std::log10(a) : qQNaN());
}
```

- Bin 0 (DC offset) is skipped (`k = 1`)
- `voltsPerCode > 0` → dBV (rms = peak/√2); else dB codes
- `window` string from `Windows[] = {"RECT", "HANN", "HAMMING", "BLACKMAN"}` (index in header)
- `averaged` = running average count (max from UI settings)

**Capability gate (SYST:CAP?):**
```cpp
// core/devicestate.h:104-106
spec = data.contains(QLatin1String("SPEC"));
```

---

### OpenOSC firmware — `src/scpi/waveform.cpp` + `src/application/remote/backend.cpp`

**WAV:SPEC? handler (Engine::analysisDataCommand):**
```cpp
// src/scpi/waveform.cpp:126-140
if (spec) {
    const auto s = backend_.spectrumReading();
    static constexpr const char *Windows[] = {"RECT", "HANN", "HAMMING", "BLACKMAN"};
    if (!s.amplitudes || !s.bins || s.bins > scope::SpectrumStorage::Capacity / 2 + 1 ||
        s.window >= sizeof Windows / sizeof *Windows) { error(-221, true); return true; }
    char bin[32], peak[32] = "NAN", scale[32], metadata[140];
    if (!Decimal::number(s.binHz, bin, sizeof bin) ||
        (s.hasPeak && !Decimal::number(s.peakHz, peak, sizeof peak)) ||
        !Decimal::number(s.voltsPerCode, scale, sizeof scale)) { error(-230, true); return true; }
    const int size = std::snprintf(metadata, sizeof metadata, "%lu,CHAN%u,%u,%s,%s,%s,%s,%u\n",
                                  static_cast<unsigned long>(s.revision), s.channel, s.bins,
                                  bin, peak, scale, Windows[s.window], s.averaged);
    for (unsigned i = 0; i < s.bins; ++i) littleFloat(measureStorage + 4 * i, s.amplitudes[i]);
    openAnalysisBlock(metadata, 4 * s.bins);
}
```

**SpectrumReading struct (firmware → SCPI):**
```cpp
// include/openosc/scpi/backend.hpp:19-25
struct SpectrumReading {
    const float *amplitudes = nullptr;
    uint32_t revision = 0;
    unsigned channel = 0, bins = 0, averaged = 0, window = 0;
    double binHz = 0, peakHz = 0, voltsPerCode = 0;
    bool hasPeak = false;
};
```

**Where spectrum is computed (PC side in zoyi_gui, firmware side in OpenOSC):**

- **zoyi_gui:** FFT computed on PC from `WAV:DATA?` / `WAV:FRAM?` time-domain data — NOT from `WAV:SPEC?`. `WAV:SPEC?` is only used when the meter shows its own FFT view ("Analyze > Display > FFT"). The empty text says: `"Open the FFT view on the meter:\nAnalyze > Display > FFT"`
- **OpenOSC:** Spectrum computed on-device (CMSIS-DSP `arm_rfft_fast_f32`) in `src/acquisition/spectrum.cpp:116-121`:
```cpp
bool Spectrum::transform(SpectrumStorage &s,unsigned count) {
    arm_rfft_fast_instance_f32 instance;
    if (arm_rfft_fast_init_f32(&instance,uint16_t(count))!=ARM_MATH_SUCCESS) return false;
    arm_rfft_fast_f32(&instance,s.real,s.imaginary,0);
    return true;
}
```
- Window functions applied in `Spectrum::window()` (RECT, HANN, HAMMING, BLACKMAN) — `src/acquisition/spectrum.cpp:95-113`
- CIC decimation (4th order) for reduced sample rates — `src/acquisition/spectrum.cpp:37-93`
- Running mean of powers for averaging — `src/acquisition/spectrum.cpp:28-36`
- Peak detection with parabolic interpolation — `src/acquisition/spectrum.cpp:198-208`

---

## 2. SCPI Commands & Queries for Bode

### zoyi_gui (PC client) — `ui/analysispanel.cpp`

**Polling sequence (Bode tab active):**
1. `BODE:STAT?` every **500 ms** (tag range 140–169)
2. When sweep/measured changes → `BODE:DATA?` (tag range 170–199)

```cpp
// ui/analysispanel.cpp:483-485
else if (m_tabs->currentIndex() == 1 && m_bode && !outstanding(KStat) && !outstanding(KData)
         && m_tick % 2 == 0)
    send(KStat, QStringLiteral("BODE:STAT?"), false);
```

**BODE:STAT? reply format (text):**
```
STATE,points,measured,sweep
```
```cpp
// ui/analysispanel.cpp:577-590
const QStringList f = text.split(QLatin1Char(','));
if (f.size() < 4) { ... }
const QString key = f[3] + QLatin1Char(',') + f[2];
...
if (f[3] != QLatin1String("0") && key != m_bodeHave && m_active && !outstanding(KData))
    send(KData, QStringLiteral("BODE:DATA?"), true);
```
- `STATE` = "IDLE" | "RUN" | "DONE" | "STOPPED" | "FAILED"
- `points` = total points in sweep
- `measured` = points measured so far
- `sweep` = sweep ID (increments each run)

**BODE:DATA? reply format (binary block after header):**

Header: `STATE,points,measured,sweep\n`
Body: `measured` × 16 bytes = `float32 f, float32 gainDb, float32 phaseDeg, uint32 flags` (all LE)
```cpp
// ui/analysispanel.cpp:656-680
// 16 bytes a point: f Hz, gain dB, phase deg (float32), flags (uint32).
constexpr quint32 Invalid = 0x3f7, WeakCh2 = 8;
...
for (int i = 0; i < n; ++i) {
    const char *p = body.constData() + 16 * i;
    quint32 flags; std::memcpy(&flags, p + 12, 4); flags = qFromLittleEndian(flags);
    const double f = leFloat(p);
    if (!(f > 0)) continue;
    const bool valid = !(flags & Invalid);
    bad += !valid;
    gain.x << f; gain.y << (valid ? double(leFloat(p + 4)) : qQNaN());
    phase.x << f; phase.y << (valid && !(flags & WeakCh2) ? double(leFloat(p + 8)) : qQNaN());
}
```

**Flag bits (from OpenOSC `src/acquisition/bode.hpp`):**
```cpp
enum Flag : uint16_t {
    Incomplete = 1,     // record not usable
    Uncalibrated = 2,   // channel not calibrated
    Alias = 4,          // frequency > max fraction of sample rate
    FewCycles = 8,      // < 10 cycles in record
    ClipCh1 = 16,       // CH1 clipped (ADC rail)
    ClipCh2 = 32,       // CH2 clipped
    WeakCh1 = 64,       // CH1 amplitude below threshold
    WeakCh2 = 128,      // CH2 amplitude below threshold
    NoTone = 256,       // no tone detected
    NoFrame = 512,      // no capture frame
    Partial = 1024,     // fewer averages than requested
    // 0x3f7 = Incomplete|Uncalibrated|Alias|FewCycles|ClipCh1|ClipCh2|WeakCh1|WeakCh2|NoTone|NoFrame
};
```

**Bode control (BODECTL) — setup & actions:**

**Setup queries (when panel opens / drive changes):**
```cpp
// ui/analysispanel.cpp:502-510
void AnalysisPanel::loadSetup() {
    static const char *const kNames[kSetupRows] = {"START", "STOP", "DENSITY", "SETTLE", "AVERAGES", "DRIVE"};
    for (int i = 0; i < kSetupRows; ++i) {
        emit wantRequest(kSetupFirst + i, QStringLiteral("BODE:CONT:OPT? %1").arg(QLatin1String(kNames[i])), false,
                         QStringLiteral("an:bopt:%1").arg(i));
        emit wantRequest(kSetupFirst + 12 + i, QStringLiteral("BODE:CONT? %1").arg(QLatin1String(kNames[i])), false,
                         QStringLiteral("an:bval:%1").arg(i));
    }
}
```

**BODE:CONT:OPT? NAME[,start]** → paged list: `total,count,"name",...`
**BODE:CONT? NAME** → current value: `index,"name"`

**Setup rows (indices):**
| Index | Name | Type | Options (examples) |
|-------|------|------|-------------------|
| 0 | START | Choice | frequencies up to drive limit |
| 1 | STOP | Choice | frequencies up to drive limit |
| 2 | DENSITY | Choice | 1, 2, 5, 10, 20, 50 points/decade |
| 3 | SETTLE | Choice | 0, 10, 20, 50, 100, 200, 500, 1000 ms |
| 4 | AVERAGES | Choice | 1, 2, 4 |
| 5 | DRIVE | Choice | From GEN, Dedicated, Low, High, Custom (ZT703S); From GEN only (ZT706S) |

**Actions (BODE:ACT):**
```cpp
// ui/analysispanel.cpp:320-323, 488-499
m_open = button(tr("Open"), ..., "OPEN");
m_run = button(tr("Run"), ..., "RUN");
m_stop = button(tr("Stop"), ..., "STOP");
m_close = button(tr("Close"), ..., "EXIT");

void AnalysisPanel::bodeAction(const char *action) {
    if (!m_active || !m_control) return;
    emit wantSet(QStringLiteral("BODE:ACT ") + QLatin1String(action));
    if (qstrcmp(action, "EXIT")) {
        loadSetup();
    } else {
        for (auto *box : m_setup) box->setEnabled(false);
        m_setupInfo->setText(tr("Bode panel closed on the meter."));
    }
}
```

**Capability gate (SYST:CAP?):**
```cpp
// core/devicestate.h:105-106
bode = data.contains(QLatin1String("BODE"));
bodeCtl = data.contains(QLatin1String("BODECTL"));
```

---

### OpenOSC firmware — `src/application/bode.cpp` + `src/acquisition/bode.cpp`

**Bode sweep runs entirely on-device:**
- Generator frequency sweep controlled by `BodeSweep::step()` — `src/acquisition/bode.cpp:218-285`
- Per-point: tune generator → wait for settle → capture N averages → auto-range adjust → compute gain/phase via `BodeTone` (Goertzel-like phasor + Hann window)
- Results stored in `BodePoint[]` array (max 256 points)

**BodeReading struct (firmware → SCPI):**
```cpp
// include/openosc/scpi/backend.hpp:26-31
struct BodeReading {
    const scope::BodePoint *results = nullptr;
    const char *state = "IDLE";
    unsigned points = 0, measured = 0;
    uint32_t sweep = 0;
};
```

**BodePort interface (used by sweep):**
```cpp
// src/acquisition/bode.hpp:54-72
struct BodePort {
    enum class Drive { Playing, Stopped, Underrun };
    virtual bool tune(uint64_t millihertz) = 0;          // set generator frequency
    virtual Tuning tuned(double &hz) = 0;                // poll until confirmed
    virtual Drive drive() const = 0;                     // generator state
    virtual bool configure(const ScopeRequest &) = 0;    // set capture config
    virtual uint64_t nowUs() const = 0;                  // timestamp
    virtual bool frame(scope::FrameLease &) = 0;         // acquire frame
};
```

**BodeTone (per-frequency measurement):**
- Uses phasor rotation + Hann window over captured samples
- Computes complex amplitude for CH1 (reference) and CH2 (output)
- Gain = 20×log10(|CH2|/|CH1|), Phase = atan2(-Im, Re) difference
- `src/acquisition/bode.cpp:42-127`

**BodeSweep state machine:**
```
Tune → Tuning → Wait → Measure → (adjust ranges?) → Wait (next avg) → ... → Done/Failed
```
- `MaximumTuneMs = 5000` for generator confirmation
- `MinimumWaitMs = 10`, `WaitRecords = 4` between averages
- `MaximumAdjustments = 3` for auto-range
- `src/acquisition/bode.cpp:129-285`

**BODE:CONTROL (remote) — `src/application/bode.cpp:701-775`:**
- `BODE:CONT? NAME` / `BODE:CONT:OPT? NAME[,start]` / `BODE:CONT NAME,value`
- `BODE:ACT OPEN|RUN|STOP|SETUP|PLOT|RESULTS|SAVECSV|EXIT`
- Only works when Bode panel is open and no sweep running (`panel_ == Panel::Bode && !bodeRunning()`)
- Each committed row writes into saved `Preferences::bode` (persisted at power-off)

---

## 3. UI Settings & Display (zoyi_gui)

**FFT tab:**
- Log frequency axis toggle (`m_fftLog`)
- Empty text: `"Open the FFT view on the meter:\nAnalyze > Display > FFT"`
- Shows: channel name, window, bins, binHz, peak frequency, averaged count
- Marker at peak frequency

**Bode tab:**
- Requires `m_bode && m_control` (BODECTL capability)
- Buttons: Open, Run, Stop, Close (EXIT)
- Setup rows (6): START, STOP, DENSITY, SETTLE, AVERAGES, DRIVE (Custom shows Low/High code rows)
- Plot: gain (dB, left axis) + phase (deg, right axis), log-X
- Cursors A/B (MENU swaps), delta B−A readout
- Markers: Peak/f0, −3 dB bounds (f1/f2 or fc), phase 0°/±180° crossings
- Table view (F3 cycles: Both → Gain → Phase → Table → Results)
- Results page: peak gain/f0, −3 dB bounds, bandwidth, gain/phase margins, run settings, rules

**Capability messages:**
```cpp
// ui/analysispanel.cpp:409-415
if (!spec)
    m_fftInfo->setText(tr("This firmware has no WAV:SPEC?"));
...
if (!bode)
    m_bodeInfo->setText(tr("This firmware has no BODE:DATA?"));
```

---

## 4. Answer Formats — Summary

| Query | Header (text) | Binary Body |
|-------|---------------|-------------|
| `WAV:SPEC?` | `rev,CHANn,bins,binHz,peakHz,voltsPerCode,window,averaged\n` | `bins` × float32 LE (amplitude) |
| `BODE:STAT?` | `STATE,points,measured,sweep` | (none) |
| `BODE:DATA?` | `STATE,points,measured,sweep\n` | `measured` × 16 bytes (f, gainDb, phaseDeg, flags) all LE |
| `BODE:CONT:OPT? NAME[,start]` | `total,count,"name",...` | (none) |
| `BODE:CONT? NAME` | `index,"name"` | (none) |

**Float32 LE encoding (both sides):**
```cpp
// src/scpi/waveform.cpp:95-103
void littleFloat(uint8_t *out, float value) {
    static_assert(sizeof(float) == sizeof(uint32_t));
    uint32_t word; std::memcpy(&word, &value, sizeof word);
    littleWord(out, word);
}
void littleWord(uint8_t *out, uint32_t value) {
    for (unsigned i = 0; i < 4; ++i) out[i] = uint8_t(value >> (8 * i));
}
```

---

## 5. Edge Cases & Unknowns

| Item | Status |
|------|--------|
| `WAV:SPEC?` availability | Gated by `SYST:CAP?` DATA containing `SPEC` — not all firmwares |
| `BODE:DATA?` / `BODE:STAT?` | Gated by `SYST:CAP?` DATA containing `BODE` |
| `BODE:CONT` / `BODE:ACT` | Gated by `SYST:CAP?` DATA containing `BODECTL` |
| FFT computed on PC (zoyi_gui) vs on-device (OpenOSC) | **Different** — zoyi_gui uses meter's FFT view; OpenOSC computes on device. Port must follow OpenOSC (on-device). |
| Bode sweep generator control | OpenOSC: on-device sweep (`BodeSweep::step()`). zoyi_gui only sends `BODE:ACT RUN/STOP` and setup. Port must follow OpenOSC (on-device sweep). |
| Phase wrap handling | OpenOSC: phase wraps at ±180° not joined; weak CH2 = no phase. zoyi_gui: same (flags `WeakCh2`=8). |
| Bode auto-range | OpenOSC: up to 3 adjustments per point (clip → up, <24 codes → down). Not present in zoyi_gui SCPI. |
| Settle time | OpenOSC: `settings_.settleMs` (0–1000 ms) before first capture at each frequency. |
| Averages | OpenOSC: `settings_.averages` (1, 2, 4). Complex mean for gain, vector mean for phase (weak CH2 → 0°). |
| Drive levels (ZT703S) | From GEN / Dedicated / Low / High / Custom (DAC codes). ZT706S: only From GEN (module amplitude). |
| CSV export | OpenOSC: `BodeCsvFile` writes run settings, grid, excitation, all points. `SAVECSV` action. |

**Not present in reference — do NOT invent:**
- No explicit timeout for `WAV:SPEC?` / `BODE:DATA?` binary transfers (handled by SCPI client `recordWaitMs()` for frame queries, but analysis blocks use `MeasureMs` bound)
- No retry logic for failed Bode points beyond `MaximumAdjustments` and `WaitRecords`
- No interpolation between sweep points (only marker interpolation in UI)
- No user-configurable window function for Bode (fixed Hann in `BodeTone`)

---

## 6. Target Rust Crates & Types (Maker Connect)

| Functionality | Crate | Existing Types / Traits |
|---------------|-------|------------------------|
| SCPI transport | `crates/connect-sdk` | `ScpiClient`, `FramePump`-like request/response |
| FFT/Spectrum data | `crates/engine` | `SpectrumData { bins, bin_hz, amplitudes: Vec<f32>, peak_hz, window, averaged }` |
| Bode sweep control | `crates/engine` | `BodeSweep { settings, state, points: Vec<BodePoint> }` |
| BodePoint | `crates/engine` | `struct BodePoint { freq_hz: f32, gain_db: f32, phase_deg: f32, flags: BodeFlags, ch1_vpp: f32, range: [u8;2] }` |
| BodeFlags | `crates/engine` | bitflags matching OpenOSC `Flag` enum |
| Bode setup (remote) | `crates/protocol` | `BodeSetup { start_hz, stop_hz, points_per_decade, settle_ms, averages, drive }` |
| Capability negotiation | `crates/connect-sdk` | `DeviceCaps { spec: bool, bode: bool, bode_ctl: bool }` from `SYST:CAP?` |
| UI bindings | `crates/agent` / `crates/hub` | Follow `docs/design/prusa-sdk-extension.md` conventions for property lists |

**Connection to existing code:**
- `connect-sdk` already has `FramePump`-style request tagging and binary block parsing (`WAV:DATA?`, `WAV:FRAM?`)
- `engine` crate has `WaveFrame`, `ChannelFrame` — add `SpectrumFrame` and `BodeSweepFrame`
- `protocol` crate defines SCPI command strings — add `WAV:SPEC?`, `BODE:STAT?`, `BODE:DATA?`, `BODE:CONT*`, `BODE:ACT`
- Capability parsing in `DeviceCaps::parseCap()` (zoyi_gui `core/devicestate.h:82-117`) maps directly to `SYST:CAP?` DATA field

---

## 7. Verbatim Quotes Checklist (for audit)

| Item | Reference File:Line |
|------|---------------------|
| FFT poll interval 250 ms | `ui/analysispanel.cpp:481-482` |
| Bode STAT poll 500 ms (tick % 2) | `ui/analysispanel.cpp:483-485` |
| WAV:SPEC? header format | `ui/analysispanel.cpp:600-601` |
| WAV:SPEC? bin parsing (skip DC, dBV) | `ui/analysispanel.cpp:624-627` |
| BODE:STAT? reply format | `ui/analysispanel.cpp:577-590` |
| BODE:DATA? 16-byte row format | `ui/analysispanel.cpp:656-680` |
| Bode flags (Invalid=0x3f7, WeakCh2=8) | `ui/analysispanel.cpp:657` |
| BODE:CONT:OPT? / BODE:CONT? commands | `ui/analysispanel.cpp:506-509` |
| BODE:ACT actions (OPEN/RUN/STOP/EXIT) | `ui/analysispanel.cpp:320-323, 488-499` |
| SYST:CAP? parsing for SPEC/BODE/BODECTL | `core/devicestate.h:104-106` |
| OpenOSC WAV:SPEC? handler | `src/scpi/waveform.cpp:126-140` |
| OpenOSC SpectrumReading struct | `include/openosc/scpi/backend.hpp:19-25` |
| OpenOSC Spectrum::transform (CMSIS-DSP) | `src/acquisition/spectrum.cpp:116-121` |
| OpenOSC BodeReading struct | `include/openosc/scpi/backend.hpp:26-31` |
| OpenOSC BodeSweep state machine | `src/acquisition/bode.cpp:218-285` |
| OpenOSC BodeTone phasor+Hann | `src/acquisition/bode.cpp:42-127` |
| OpenOSC BODE:CONT remote handling | `src/application/bode.cpp:701-725` |
| OpenOSC BODE:ACT remote handling | `src/application/bode.cpp:728-775` |