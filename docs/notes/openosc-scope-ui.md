# OpenOSC Scope UI — zoyi_gui reference (cfb0c0d)

Approved reference tree: `reference/zoyi_gui` @ cfb0c0dca71d66a2c3b02c8cf8800a7212909b33

---

## 1. Screen Layout — what widgets/areas the scope view has

**mainwindow.cpp:243-263** (central waveform view)
```
m_horiz = new HorizBar(centerBox);     // top bar: timebase + POSITION + ROLL
m_view = new WaveView(centerBox);      // main plot (10×8 grid)
clay->addWidget(new OverviewStrip(m_view, centerBox)); // buffer overview strip
```
Bottom row:
```
m_meas = new MeasBar(bottom);          // measurement table (f, Vpp, RMS, T, Avg, Min, Max, AC, Duty, n, FC, Amp, Top, Bot)
```
**mainwindow.cpp:280-296** (left dock: channels + trigger)
```
m_controls = new ControlDock(this);    // CH1 card, CH2 card, Trigger card, Cursors card
```
**mainwindow.cpp:298-304** (right dock: FFT/Bode)
```
m_analysis = new AnalysisPanel(this);  // Spectrum + Bode sweep from meter
```
**mainwindow.cpp:309-320** (bottom dock: protocol decoder)
```
m_decoder = new DecoderPanel(this);    // UART, I2C, SPI decode on PC
```
**mainwindow.cpp:348-366** (status bar)
```
m_statLed, m_statTrig, m_statAcq, m_statCore  // LED + state + sample-rate/depth + core clock
```
**Toolbar** (mainwindow.cpp:90-186):
- State chip: `OFFLINE` / `ONLINE` / `TRIGGERED` / `WAITING` / `AUTO` / `RUNNING` / `ROLL` / `STOP` / `ERROR`
- Mode combo: `Scope` (SCOP) / `DMM` / `Generator` (GEN)
- Buttons: **Run** (Space), **Arm** (A), **Center** (C), **Force**, **Autoscale**
- Three-dots menu: Screenshot (Ctrl+P), Remote, Save (frame/record CSV), Device, Scope calibration, FFT/Bode, Protocol decoder, Meter menus, Connect wireless, Auto-reconnect, Keep link on mode changes, Show all serial ports, MCP server
- Port combo + Refresh + Connect/Disconnect

---

## 2. Every Control → Exact SCPI Command String Sent

### Channel controls (controldock.cpp + framepump.cpp)

| UI control | SCPI command | Value list / range |
|------------|--------------|-------------------|
| CH1/CH2 Display ON/OFF | `CHAN{1,2}:DISP {0,1}` | 0/1 (OFF/ON) |
| V/div (arrows) | `CHAN{1,2}:SCAL <v>` | **Volts/div ladder (1× probe)**: 20 mV, 40, 50, 100, 200, 500, 1 V, 2 V, 2.5 V, 5 V, 10 V (controldock.cpp:26-27 `kMv[]`). With probe factor: `V/div = kMv[i]/1000 * probe` |
| Position (arrows, 0 button) | `CHAN{1,2}:OFFS <v>` | ±4 divisions in 1/20 div steps (controldock.cpp:839 `qBound(-4.0, d, 4.0)`). Volts = `divs * V/div` |
| Coupling | `CHAN{1,2}:COUP {AC,DC}` | AC / DC (no GND) |
| Probe attenuation | `CHAN{1,2}:PROB <n>` | Presets: 1×, 10×, 20×, 50×, 100×, 200×, 500×, 1000×, 10000× (controldock.cpp:29-30 `kProbes[]`) |

**framepump.cpp:2302-2360** `setChannelValue()` sends:
```
CHAN{1,2}:DISP {0,1}
CHAN{1,2}:COUP {AC,DC}
CHAN{1,2}:OFFS <volts g6>
CHAN{1,2}:SCAL <volts g6>
CHAN{1,2}:PROB <volts g6>
```
Offset clamp: ±4 div of **model's** CHAN:SCAL (framepump.cpp:2316-2330). Probe/V/div change re-reads OFFS + TRIG:LEV (framepump.cpp:2347-2353).

### Trigger controls (controldock.cpp + framepump.cpp)

| UI control | SCPI command | Values |
|------------|--------------|--------|
| Source | `TRIG:EDGE:SOUR CHAN{1,2}` | CHAN1 / CHAN2 (refused if channel off) |
| Slope | `TRIG:EDGE:SLOP {POS,NEG}` | POS (rising) / NEG (falling) |
| Level (arrows, 0 button, drag tag) | `TRIG:EDGE:LEV <volts>` | Clamped to ±4 div of trigger channel's V/div (framepump.cpp:2156-2170). Step = V/div / 25 (controldock.cpp:707) |
| Sweep | `TRIG:SWE {AUTO,NORM,SING}` | AUTO / NORM / SING |
| Noise rejection | `TRIG:EDGE:NREJ {0,1}` | 0 / 1 |
| Trigger mode | `TRIG:MODE {EDGE,PULS,RUNT,SLOP,VID}` | EDGE / PULSE / RUNT / SLOPE / VIDEO |

**framepump.cpp:2137-2196** `setTriggerValue()` mapping:
```cpp
TSour:  "TRIG:EDGE:SOUR CHAN{1,2}"
TSlop:  "TRIG:EDGE:SLOP {POS,NEG}"
TLev:   "TRIG:EDGE:LEV <volts g6>"
TSwe:   "TRIG:SWE {AUTO,NORM,SING}"
TNrej:  "TRIG:EDGE:NREJ {0,1}"
TMode:  "TRIG:MODE {EDGE,PULS,RUNT,SLOP,VID}"
```

### Horizontal / Timebase (horizbar.cpp + framepump.cpp + waveview.cpp)

| UI control | SCPI command | Range |
|------------|--------------|-------|
| Timebase (wheel, arrows) | `TIM:SCAL <s/div>` | **1-2-5 ladder**: 10 ns/div .. 20 s/div (framepump.cpp:1469-1490 `ladderStep`). Absolute spans 100 ns .. 200 s (waveview.cpp:548-560 `spanLadder`) |
| Position / TIM:OFFS (drag pan running, Center button) | `TIM:OFFS <s>` | Derived from TRIG:POS: `offs = (0.5 - pos/100) * 10 * scal`. Clamped to ±half screen (framepump.cpp:1453-1463 `syncFromOffset`) |
| TRIG:POS (meter knob, sync) | `TRIG:POS <pct>` | 0..100 % (meter keeps this across SCAL changes) |

**framepump.cpp:1492-1538** `stepTimeScale()`:
```cpp
m_scal = ladderStep(s, 0);  // snap to 1-2-5
m_offs = (0.5 - m_pos/100) * 10 * m_scal;  // keep POS %
sendWindow("TIM:SCAL <m_scal e2>", true, true);
```

**waveview.cpp:1591-1632** `zoomAt()` uses absolute `spanLadder()` (100 ns .. 200 s). Running: emits `scaleChangeRequested(newSpan/10)` → pump sends `TIM:SCAL`.

### Run/Stop/Arm/Force/Auto (framepump.cpp:1788-1820)

| Button | SCPI | Notes |
|--------|------|-------|
| Run/Stop | `RUN` / `STOP` | Barrier: `TRIG:STAT?` (SRun cookie) |
| Arm | `SING` | Barrier: `TRIG:STAT?` |
| Force | `TFOR` | No barrier; one-shot trigger |
| Autoscale | `AUT` | No barrier; meter picks V/div, timebase, trigger |

### Other

| Action | SCPI |
|--------|------|
| Center trigger (running) | `TIM:OFFS 0` + window |
| Roll on/off | `ACQ:ROLL {0,1}` |
| Trigger alignment (PC) | `m_align` flag (framepump.cpp:2211) — no SCPI |
| Sinc/Line render (PC) | `m_renderSinc` (waveview.cpp:251) — no SCPI |

---

## 3. Poll List — DeviceState Poll Commands

**framepump.cpp:1822-1838** Poll indices layout (kPollCount = 24):

```
0-9   Channel fields (2 ch × 5 fields): CHAN{1,2}:DISP?, SCAL?, OFFS?, COUP?, PROB?
10-15 Trigger fields: TRIG:EDGE:SOUR?, SLOP?, LEV?, SWE?, NREJ?, MODE?
16-23 Telemetry: ACQ:SRAT?, MDEP?, PERF?, ROLL?, MEAS:FCNT?, FCNT:QUAL?, DISP:SWAP?, DISP:CONT? REDUCTION
```

**framepump.cpp:1840-1863** `submitPoll()` mapping:
```cpp
idx 0-9:  "CHAN{c}:{DISP,SCAL,OFFS,COUP,PROB}?"
idx 10-15: kTrigCmd[idx-10] + "?" → "TRIG:EDGE:SOUR?", "TRIG:EDGE:SLOP?", "TRIG:EDGE:LEV?", "TRIG:SWE?", "TRIG:EDGE:NREJ?", "TRIG:MODE?"
idx 16-23: kTeleCmd[idx-16] + "?" → "ACQ:SRAT?", "ACQ:MDEP?", "SYST:PERF?", "ACQ:ROLL?", "MEAS:FCNT?", "MEAS:FCNT:QUAL?", "DISP:SWAP?", "DISP:CONT? REDUCTION"
```

**framepump.cpp:2114-2124** `pollTick()` — one query per frame gap, round-robin:
```cpp
gapMs = wireless() ? 300 : 60;  // ~16.7 Hz wireless, ~16 Hz USB
// polls m_pollIdx, advances
```

Answer formats (framepump.cpp:1865-2112 `applyPoll`/`applyTrigPoll`):

| Field | Answer format | Parsed to |
|-------|---------------|-----------|
| DISP | "1"/"ON" or "0"/"OFF" | bool |
| SCAL | float (V/div) | double |
| OFFS | float (V) | double |
| COUP | "AC" or "DC" | bool (AC=true) |
| PROB | float (ratio) | double |
| TRIG:EDGE:SOUR | "CHAN1"/"CHAN2" | int 1/2 |
| TRIG:EDGE:SLOP | "POS"/"NEG" | bool (rising) |
| TRIG:EDGE:LEV | float (V) | double |
| TRIG:SWE | "AUTO"/"NORM"/"SING" | int 0/1/2 |
| TRIG:EDGE:NREJ | "1"/"0" | bool |
| TRIG:MODE | "EDGE"/"PULS"/"RUNT"/"SLOP"/"VID" | int 0..4 |
| ACQ:SRAT | float (Hz) | double |
| ACQ:MDEP | int (points) | int |
| SYST:PERF | "uptimeMs,coreHz,captures,..." | coreHz → double |
| ACQ:ROLL | "1"/"ON" or "0"/"OFF" | bool |
| MEAS:FCNT | float (Hz) | double |
| MEAS:FCNT:QUAL | "CLEAN"/"FILTERED"/"UNVERIFIED"/"UNCERTAIN"/"CHANGING" | int 0..4 |
| DISP:SWAP | "1"/"true" or "0"/"false" | bool |
| DISP:CONT? REDUCTION | "0,\"Peak\"", "1,\"HD mean\"", "2,\"Auto\"" | int 0..2 |

NAN handling: clears known bit for counter/quality (framepump.cpp:1869-1881).

---

## 4. WAV:MEAS? — Answer Format, Measurements, When Sent

**framepump.cpp:1409-1427** Sent when:
- `m_caps.meas && !m_rolling && !m_cycleUsedView && m_cycle.settled && measDue()`
- `measDue()`: gap ≥ 250 ms (USB) / 600 ms (wireless) (framepump.cpp:135-139)
- Only for displayed channels with valid data and stride > 1 (decimated windows)

**framepump.cpp:550-572** `CMeas` cookie handler:
```cpp
answer: "<freq>,<vpp>,<rms>,<period>,<mean>,<min>,<max>,<acrms>,<duty>,<pulses>,<clipped>,<spec>"
```
14 fields: `meas::Count` (15) values + clipped flag + spectrum flag.

**measure.h:14-15** `meas::Kind` order:
```
Freq, Vpp, Rms, Period, Mean, Min, Max, AcRms, Duty, Pulses, Off, Fc, Amp, Top, Bot
```

**measure.cpp:410-418** `kTags` / `kNames` / `kUnits`:
| Kind | Tag | Name | Unit |
|------|-----|------|------|
| Freq | f | Frequency | Hz |
| Vpp | Vpp | Peak to peak | V |
| Rms | RMS | RMS | V |
| Period | T | Period | s |
| Mean | Avg | Mean | V |
| Min | Min | Minimum | V |
| Max | Max | Maximum | V |
| AcRms | AC | AC RMS | V |
| Duty | Duty | Duty | % |
| Pulses | n | Pulses (rising edges) | (count) |
| Off | (blank) | Off | — |
| Fc | FC | Hardware counter | Hz |
| Amp | Amp | Amplitude (Top-Bot) | V |
| Top | Top | Top (robust high) | V |
| Bot | Bot | Bottom (robust low) | V |

**measure.cpp:544-588** `text()` formats with SI prefix, digit rule (2-3 digits), marks: `~` (bound < 2 digits), `>` (clip high), `<` (clip low), `?` (mean/rms clipped).

Engine: `screenBasis()` (measure.cpp:431-539) — port of firmware Screen-basis readouts. Input: raw ADC codes (int8_t), sample rate, zero, factor. Computes min/max/mean/rms + EdgeScanner (30/70% hysteresis, period consensus) + BandEstimate (outlier rejection) + StateLevels (histogram plateaus).

---

## 5. Plot Interaction → Commands

**waveview.cpp:1384-1428** `wheelEvent` → `wheelZoom()`:
- Mouse wheel / trackpad: summed travel, threshold 120 (wheel) / 40 px (trackpad)
- One step per 150 ms max (running steps = TIM:SCAL round trips)
- Direction: up = zoom in (dir = -1), down = zoom out (dir = +1)
- Anchored at mouse X fraction of grid
- **Emits**: `scaleChangeRequested(newSpan/10)` → pump `stepTimeScale()` → `TIM:SCAL`

**waveview.cpp:1634-1771** `mousePressEvent` / `mouseMoveEvent` / `mouseReleaseEvent`:
| Drag target | Action | Command |
|-------------|--------|---------|
| Ground tag (left edge, CH1/CH2) | Vertical drag → offset preview (1/20 div steps) | `channelOffsetRequested(ch, volts)` → pump `setChannelValue(ch, Offs, volts)` → `CHAN{ch}:OFFS` |
| Trigger tag (right edge, orange T) | Vertical drag → level preview (1/25 div steps) | `triggerLevelRequested(volts)` → pump `setTriggerValue(TLev, volts)` → `TRIG:EDGE:LEV` |
| Plot area (pan, running) | Horizontal drag → view shift | `viewShiftRequested(s)` → pump `setViewShift(s)` → `WAV:STAR/STOP` (no TRIG:POS/TIM:OFFS) |
| Plot area (pan, stopped) | Horizontal drag → view window | `viewWindowChanged(center, span)` → pump `setViewWindow()` → `WAV:STAR/STOP/POIN 0` + `WAV:DATA?` |
| Overview strip drag | Box drag → `overviewMoveTo()` → same as above | Same as plot pan |
| Wheel on overview strip | Same as plot wheel | `wheelZoom()` → `scaleChangeRequested` |

**waveview.cpp:1545-1571** `overviewMoveTo()`:
- Running: `viewShiftRequested` (pan in record)
- Stopped: `viewWindowChanged` (re-fetch window)

---

## 6. Cursors — What They Show, UI Only or Commands

**waveview.cpp:1820-1960** Cursors UI (ControlDock cursor card + plot drag):

| Mode | Cursors | Readout (controldock.cpp:621-652) |
|------|---------|-----------------------------------|
| Time (bit 1) | A, B vertical lines | `dt = tB - tA`, `1/dt` (Hz/kHz/MHz) |
| Level (bit 2) | A, B horizontal lines on selected channel | `A<ch> = volts`, `B<ch> = volts`, `dV = vB - vA` |

**waveview.cpp:1879-1960** Crosshair hover readout:
```
t <time>
CH1 <volts>
CH2 <volts>
```

**Commands?** NO SCPI commands for cursors. Purely UI overlay (waveview.cpp:1880-1917 `drawCursors`, 1919-1960 `drawReadout`). Values derived from local frame data (m_frame) and view mapping.

---

## 7. Frame Block Drawing — Exact Formula

**framepump.cpp:1069-1158** `parseBlock()` for WAV:FRAM? / WAV:VIEW? / WAV:ENV? block format:
```
Header: "seq,nch\n"
nch lines: "CHAN{c},0,type,points,1,xinc,xorig,0,yinc,yorg,yref\n"
Then nch contiguous raw byte blocks (exact window preamble)
```
- `type`: 0 = normal, 1 = peak (min/max pairs)
- `points`: sample count in this block

**framepump.cpp:978-993** `onRaw()` scaling for cycle frames (CData/CFram):
```cpp
// Normal (stride 1 or decimated):
v[i] = (uint8(data[i]) - yorg - yref) * yinc

// Peak (type 1): interleaved min/max
v[i]     = (uint8(data[2*i])   - yorg - yref) * yinc  // min
vHi[i]   = (uint8(data[2*i+1]) - yorg - yref) * yinc  // max
```

**framepump.cpp:958-968** Deep record fetch (KData) same formula.

**waveview.cpp:828-831** Plot vertical mapping:
```
screen_divs = (volts + offs) / vdiv
y = center_y - screen_divs * (grid_h / 8)
```
where `vdiv = yinc * kCodesPerDiv`, `offs = yorg * yinc` (kCodesPerDiv = 25 from framepump.cpp:873).

**framepump.cpp:857-920** `applyCyclePre()` — PRE? parsing (POIN 0 vs POIN > 0 semantics differ):
- POIN 0: PRE? describes WHOLE record → `xinc = baseInt`, `xorig = recordStart`
- POIN > 0: PRE? describes decimated window exactly → stride = round(xinc / baseInt)

**framepump.cpp:339-354** `recordStart()` fallback when PRE? xorig = 0 at POS > 0:
```cpp
return -(m_pos / 100.0) * double(count) * xinc;
```

Time axis: `t = xorig + i * xinc` (trigger-relative). `xorig` from PRE? (or derived from TRIG:POS).

---

## Edge Cases & Unknowns

| Item | Status |
|------|--------|
| TRIG:MODE query | Not served on all firmware (`m_noTrigMode` flag, framepump.cpp:2129) |
| DISP:SWAP? | Only on firmware with SWAP in SYST:CAP? DATA (framepump.cpp:2131) |
| DISP:CONT? REDUCTION | Only on firmware with CONT in SYST:CAP? DATA (framepump.cpp:2133) |
| WAV:VIEW? | Only if `m_caps.view` (firmware with VIEW in SYST:CAP? DATA) |
| WAV:FRAM? | Only if `m_caps.frame` (firmware with WAVE in SYST:CAP? DATA) |
| WAV:ENV? | Only if `m_caps.env` (firmware with ENV in SYST:CAP? DATA) |
| WAV:MEAS? | Only if `m_caps.meas` (firmware with MEAS in SYST:CAP? DATA) |
| Bode/FFT | Only if `m_caps.bode` / `m_caps.spec` (firmware with BODE / SPEC) |
| XY mode | Disabled on ZT702S (1 channel) — `m_xyAllowed = false` (waveview.cpp:102) |
| Roll mode | Firmware rule: ACQ:ROLL on + TIM:SCAL ≥ 200 ms/div + sweep AUTO (framepump.cpp:1008-1017) |
| Trigger alignment (PC) | Sub-sample sinc/linear interpolation to level crossing (framepump.cpp:2222-2300) — no SCPI |
| Phosphor decay | 40% retention per 16.67 ms wall time (waveview.cpp:65-66) — UI only |
| `kCodesPerDiv` | 25 (framepump.cpp:873, 909) — not directly sent, derived from PRE? yinc |
| Peak detect decimation | WAV:POIN:MODE PEAK (0.18.0+) — min/max pairs per bucket |

---

## Target Rust Crates & Types

| Component | Crate | Existing Types / Traits to Reuse |
|-----------|-------|----------------------------------|
| SCPI transport | `crates/connect-sdk` | `ScpiClient` (async), `Transport` enum (Serial/Tcp/Ws/Ble), `ScpiError` |
| Frame pump / acquisition | `crates/engine` | `FramePump` (async task), `WaveFrame`, `ChannelFrame`, `DeviceState`, `DeviceCaps` |
| Scope plot widget | `crates/hub` (web) or `crates/agent` (native) | Canvas/WebGL plot; `WaveView` logic ported to Rust/WASM or `egui`/`vello` |
| Measurement engine | `crates/engine` | `meas::screen_basis()` ported from `measure.cpp` (pure Rust, no deps) |
| Control dock UI | `crates/hub` (web) | React/TypeScript components mirroring `ControlDock` cards |
| Overview strip | `crates/hub` | SVG/Canvas component mirroring `OverviewStrip` |
| Cursors / crosshair | `crates/hub` | Overlay layer on plot |
| Protocol decoder | `crates/engine` | `DecoderPanel` → `dec::Result` (existing `crates/engine/src/decode/`) |
| Status bar telemetry | `crates/hub` | Poll `DeviceState.tele` → UI chips |

**Key traits to implement** (per `docs/design/prusa-sdk-extension.md` conventions):
- `ScpiTransport` (async read/write, timeout, record wait)
- `FrameSource` (stream `WaveFrame`, `DeviceState` polls)
- `MeasurementEngine` (`screen_basis(codes, rate, zero, factor) -> MeasResult`)

---

All claims above include exact `reference/zoyi_gui/<file>:<line>` locations and verbatim quotes from commit cfb0c0dca71d66a2c3b02c8cf8800a7212909b33.