# OpenOSC Calibration Guide — ZOYI ZT702S / ZT703S / ZT706S

**Approved Reference Trees & Commits**
- `reference/OpenOSC` @ cf0c263add3afc4d596ab08b60ade71b62bb67ec (OpenOSC v0.23.18)
- `reference/OpenOSC-ZT702S` @ 4c586454b971406b53c1dd4d4b46883476580792 (ZT702S variant)
- `reference/zoyi_gui` @ cfb0c0dca71d66a2c3b02c8cf8800a7212909b33 (v0.1.21) — calibration wizard flow

---

## A. Wire — SCPI Calibration Commands

All commands below from `reference/OpenOSC/src/scpi/common.cpp` (identical in both trees at the same lines).

### 1. `SYSTem:CAPabilities?`
**File:** `reference/OpenOSC/src/scpi/system.cpp:52-72` (OpenOSC), `reference/OpenOSC-ZT702S/src/scpi/system.cpp:52-72` (ZT702S)
**Verbatim reply format (OpenOSC, line 56-62):**
```
reply("MODEL=%s,FW=%s,CHAN=2,REC=%lu,GEN=%s,DMM=%u,INTL=%s,PAR=1,UPL=1,INST=1,"
      "DATA=WAVE;ENV;VIEW;MEAS;SPEC;BODE;DEC;CONT;MENU;LOOKS;BODECTL,CAL=ZERO;GAIN%s",
      instrument.model, backend_.version(), static_cast<unsigned long>(scope::RecordDepth::Maximum),
      b.generator == board::GeneratorDriver::Dac ? "DAC" : "SERIAL",
      b.dmmCounts == board::DmmCounts::Counts25000 ? 25000U : 66000U,
      b.selectableInterleave ? "SEL" : b.adcInterleave ? "AUTO" : "NONE",
      b.interleaveControl() ? ";INT" : "");
```
**ZT702S difference (line 56-71):** `CHAN=1`, no `BODE` or `BODECTL`, no `;INT`. `DMM` can be `9999U`.
**Calibration field:** `CAL=ZERO;GAIN` (both models). ZT703S/706S also have `INT` (interleave) via `b.interleaveControl()`.

**Precondition:** Query only (`c.query` required). Returns `-109` if not a query.

---

### 2. `SYSTem:CALibration:FACTory?`
**File:** `reference/OpenOSC/src/scpi/common.cpp:112-118`
**Syntax:** Query only. No arguments.
**Reply:** `valid,identity_crc,gainword1,gainword2,factory_scale1,factory_scale2` (six unsigned integers)
**Errors:** `-108` if not query or has argument; `-230` if backend fails.
**Persists:** Read-only factory record. Does not write flash.

---

### 3. `SYSTem:CALibration:FACTory:FORMat?`
**File:** `reference/OpenOSC/src/scpi/common.cpp:170-175`
**Syntax:** Query only.
**Reply:** `active_boot_policy,resolved_format` (two strings)
**Errors:** `-108` if not query or has argument; `-230` if backend fails.

---

### 4. `SYSTem:CALibration:ZERO <HARDware|SOFTware>`
**File:** `reference/OpenOSC/src/scpi/common.cpp:119-124`
**Syntax:** Command only (not query). One argument: `HARDware` or `SOFTware`.
**Verbatim:**
```cpp
else if (Header::word(c.argument,"HARDware")) { if (const int e=backend_.calibrate(Backend::Calibration::HardwareZero)) error(e); }
else if (Header::word(c.argument,"SOFTware")) { if (const int e=backend_.calibrate(Backend::Calibration::SoftwareZero)) error(e); }
else error(-224);
```
**Preconditions (from SCPI_DESKTOP.md line 126, zoyi_gui calwizard.cpp:364-378):**
- **HARDware:** Both inputs grounded (probe tip to ground clip, or shorted BNC). "Keep both inputs grounded while the progress panel runs (about 15 s)."
- **SOFTware:** Both inputs disconnected. "Leave the inputs disconnected until the meter is done."
- Scope measurement screen active, no menu/panel open, not in USB Remote, not calibrating, not running Auto Setup/Bode sweep, not shutting down/entering Recovery.
**Duration:** ~15–60 s per SCPI_DESKTOP.md.
**Persists:** Writes calibration to flash (via backend `calibrate`).
**Errors:** `-108` if query; `-109` if missing argument; `-224` if argument not HARD/SOFT; backend error codes propagated.

---

### 5. `SYSTem:CALibration:GAIN <ch>,<V/div at input>,<reference V at tip>`
**File:** `reference/OpenOSC/src/scpi/common.cpp:125-145`
**Syntax:** Command only. Three comma-separated fields:
1. Channel: `1` or `2` (ZT702S only has CH1)
2. V/div at input (probe not included): 20 mV to 10 V (values from `acquisition/ranges.hpp`: 20, 40, 50, 100, 200, 500, 1000, 2000, 2500, 5000, 10000 mV/div)
3. Reference voltage at probe tip: up to 400 V; units (mV, V) accepted via `Header::Unit::Voltage`
**Verbatim parsing (lines 127-145):**
```cpp
double value[3]={};
unsigned fields=1;
for (const char *p=c.argument;*p;++p) fields+=*p==',';
int problem=c.query ? -108 : fields<3 ? -109 : fields>3 ? -108 : 0;
const char *at=c.argument;
for (unsigned i=0;i<3 && !problem;++i) {
    const char *comma=std::strchr(at,',');
    size_t n=comma ? size_t(comma-at) : std::strlen(at);
    const char *next=comma ? comma+1 : at+n;
    while (n && (at[n-1]==' ' || at[n-1]=='\t')) --n;
    char field[sizeof c.argument]; std::memcpy(field,at,n); field[n]=0;
    if (!field[std::strspn(field," \t")]) problem=-109;
    else if (!Header::number(field,value[i],i ? Header::Unit::Voltage : Header::Unit::Scalar)) problem=-104;
    at=next;
}
unsigned range=0;
if (problem) error(int16_t(problem),c.query);
else if ((value[0]!=1 && value[0]!=2) || !voltageRange(value[1]*1000,range)) error(-222);
else if (const int e=backend_.calibrate(Backend::Calibration::Gain,unsigned(value[0])-1,range,value[2])) error(e);
```
**Preconditions (SCPI_DESKTOP.md line 127, zoyi_gui calwizard.cpp:400-410):**
- Factory calibration must exist (else `-221`).
- Span must be 40–110 ADC codes (else `-222`). `codes = |Vref| / probe / (V/div) * 26.7`.
- Scope measurement screen, no menu/panel open, etc.
**Two-phase flow (SCPI_DESKTOP.md line 121-122, 128-129):**
1. **Ground phase:** Command starts, measures grounded tip. State becomes `WAIT`.
2. **Reference phase:** Client sends `SYST:CAL:GAIN:PROC` after connecting reference. State becomes `REVIEW` with proposed gain.
3. **Save:** Client sends `SYST:CAL:GAIN:SAVE` to commit, or `SYST:CAL:ABOR` to discard.
**Errors:** `-108` if query; `-109` if <3 fields; `-108` if >3 fields; `-104` if malformed number; `-222` if channel not 1/2 or V/div not in range table or span out of 40–110 codes; backend errors.

---

### 6. `SYSTem:CALibration:GAIN:PROCeed`
**File:** `reference/OpenOSC/src/scpi/common.cpp:146-148`
**Syntax:** Command only, no arguments.
**Verbatim:**
```cpp
else if (!backend_.calibrationProceed()) error(-221);
```
**When valid:** Only in `WAIT` state (reference on tip) or `RETRY` state (ground reading refused). In any other step returns `-221`.
**Effect:** Continues gain calibration — measures reference (in `WAIT`) or re-measures ground (in `RETRY`).

---

### 7. `SYSTem:CALibration:GAIN:SAVE`
**File:** `reference/OpenOSC/src/scpi/common.cpp:149-151`
**Syntax:** Command only, no arguments.
**Verbatim:**
```cpp
else if (!backend_.calibrationSave()) error(-221);
```
**When valid:** Only in `REVIEW` state. Else `-221`.
**Effect:** Commits the reviewed gain to flash. `SYST:CAL:ABOR` discards it.

---

### 8. `SYSTem:CALibration:INTerleave`
**File:** `reference/OpenOSC/src/scpi/common.cpp:152-154`
**Syntax:** Command only, no arguments.
**Verbatim:**
```cpp
else if (const int e=backend_.calibrate(Backend::Calibration::Interleave)) error(e);
```
**Preconditions (SCPI_DESKTOP.md line 130, zoyi_gui calwizard.cpp:429-441):**
- CH1 alone grounded, interleaving in RUN, CH2 off, Auto trigger.
- ZT703S: measures at current timing, saves offset for that timing.
- ZT706S: measures at 280 MHz, saves single service offset.
- Only available if `SYST:CAP?` includes `INT` (i.e., `b.interleaveControl()` true).
**Duration:** ~4 captures per zoyi_gui.
**Persists:** Writes to flash.

---

### 9. `SYSTem:CALibration:ABORt`
**File:** `reference/OpenOSC/src/scpi/common.cpp:155-157`
**Syntax:** Command only, no arguments.
**Verbatim:**
```cpp
else backend_.calibrationAbort();
```
**Effect:** Cancels running calibration. If nothing running or only settings restore left: no effect.

---

### 10. `SYSTem:CALibration:STATe?`
**File:** `reference/OpenOSC/src/scpi/common.cpp:158-169`
**Syntax:** Query only.
**Reply format:** `kind,state,result,percent,run[,value,value,value]`
**Fields (verbatim from line 163-168):**
```cpp
char values[3][20] = {};
for (unsigned i=0;i<st.values && i<3;++i) {
    values[i][0]=',';
    if (!Decimal::number(st.value[i],values[i]+1,sizeof values[i]-1,6)) std::strcpy(values[i]+1,"NAN");
}
reply("%s,%s,%s,%u,%lu%s%s%s",st.kind,st.state,st.result,st.percent,(unsigned long)st.run,values[0],values[1],values[2]);
```
**kind:** `NONE`, `HZERO`, `SZERO`, `GAIN`, `INT`
**state:** `IDLE`, `RUN`, (for GAIN) `WAIT`, `REVIEW`, `RETRY`
**result (while running):** `RUN`; for zero/gain: `COMPLETE`, `BUSY`, `CANCELLED`, `INPUT`, `UNCALIBRATED`, `TIMEOUT`, `IO`, `HARDWARE`, `RESTORE`, `SHADOWED`; for INT: `MEASURED`, `NOTQUIET`, `RANGE`, `TIMEOUT`, `INTERRUPTED`, `CANCELLED`, `SAVE`, `CLIPPED`
**Extra values:**
- GAIN in `REVIEW`/`COMPLETE`: proposed gain, gain in force before, span in codes
- INT `MEASURED`/`NOTQUIET`: offset (codes), spread (codes), core clock (MHz)
**run:** Calibration run counter since power-on. Client compares with value before start to identify its run.

---

## B. Flow — zoyi_gui Calibration Wizard

**File:** `reference/zoyi_gui/ui/calwizard.h` and `calwizard.cpp` (v0.1.21 @ cfb0c0d)

### Wizard Structure
The wizard is a `QDialog` with two pages:
1. **Setup page** (`buildSetup()`, lines 163-257): User selects which calibrations to run and parameters.
2. **Run page** (lines 71-117): Steps shown in a `QListWidget`, each with title, instruction text, and action button.

### Setup Page Options (verbatim strings from calwizard.cpp:167-235)
| Option | Control | Default | Verbatim Label |
|--------|---------|---------|----------------|
| Zero | `QCheckBox m_doZero` | Checked | `"Zero, both channels"` |
| Zero type | `QRadioButton m_hwZero` / `m_swZero` | Hardware | `"Hardware zero (PWM): inputs grounded, recommended"` / `"Software zero: inputs disconnected, for a small drift"` |
| Gain | `QCheckBox m_doGain` | Unchecked | `"Gain of one range against a known DC voltage"` |
| Gain channel | `QComboBox m_gainCh` | CH1 | Items: `"CH1"`, `"CH2"` (disabled for ZT702S) |
| Probe ratio (gain) | `QDoubleSpinBox m_gainProbe` | 1 | Range 1–1000, integer |
| V/div (gain) | `QComboBox m_gainRange` | 1 V/div (index 6) | Populated from 11 ranges × probe |
| Reference voltage | `QDoubleSpinBox m_gainRef` | 3.3 V | Range –400 to 400 V, 3 decimals |
| Match | `QCheckBox m_doMatch` | Unchecked | `"Match CH2 to CH1 on the 1 kHz calibration output"` |
| Probe ratio (match) | `QDoubleSpinBox m_matchProbe` | 10 | Range 1–1000 |
| V/div (match) | `QComboBox m_matchRange` | 100 mV/div (index 3 @ probe 10×) | |
| Interleave | `QCheckBox m_doIntl` | Unchecked | `"Interleave offset of CH1 (ZT703S, Interleave CH1 option)"` (enabled only for ZT703S) |

**Span check (line 260-268):** `codes = |ref| / probe / (mV[r]/1000) * 26.7`. Must be 40–110 codes. Start button disabled if gain checked and span invalid.

**Intro text (lines 167-172):**
> "The meter runs each calibration from its own menu, **Settings > Device > Scope calibration** (wiki). This guide tells you what to connect and what to select, and measures the result before and after with its own captures. Let the meter warm up for a few minutes first. While a check runs, the app changes the scope settings; they are restored when you close this window."

---

### Step Sequence (built in `buildSteps()`, lines 348-447)
For each enabled calibration, steps are added in this order:

#### Zero (if checked)
1. **Check before** — Action: `Measure` → `zeroSweep(false)`
   - **Text:** `"Connect both inputs to ground: each probe tip to its ground clip, or a shorted BNC."` (HW) or `"Disconnect both inputs."` (SW)
   - **Explanation:** `"The app measures the zero of both channels on all 11 ranges at three positions (about 40 s). Each value is the error in ADC codes; one division is 26.7 codes."`
2. **On the meter** — Action: `Meter` → `startOnMeter()` (if `SYST:CAP?` has `ZERO`)
   - **Text:** `"On the meter: Settings > Device > Scope calibration > Hardware zero (PWM) / Software zero. Confirm GROUND BOTH SCOPE INPUTS? / DISCONNECT SCOPE INPUTS?. Keep both inputs grounded / disconnected while the progress panel runs (about 15 s). When the meter is back on the scope screen, select Next. If it says Hardware zero in force, run Use factory zero first. F4, MENU or MODE cancel it; a cancelled or failed run keeps the previous correction."`
   - **SCPI sent:** `SYST:CAL:ZERO HARD` or `SYST:CAL:ZERO SOFT`
3. **Check after** — Action: `Measure` → `zeroSweep(true)` (same prep text as before)

#### Gain (if checked)
1. **Gain: ground (before)** — Action: `Measure` → `gainPart(false, false)`
   - **Text:** `"Connect the CH<ch> probe tip to ground (probe x<probe>, <range>)."`
2. **Gain: reference (before)** — Action: `Measure` → `gainPart(false, true)`
   - **Text:** `"Connect the CH<ch> probe tip to the reference, <ref> V. Measure it with a good multimeter if you can, and enter that value on the setup page next time."`
3. **On the meter** — Action: `Meter` → `startOnMeter()` (if `SYST:CAP?` has `GAIN`)
   - **Text:** `"On the meter: Settings > Device > Scope calibration > Gain. Open Gain and set Channel CH<ch>, V/div <range>, Reference at tip <ref> V. The channel's probe must be x<probe>. The page should show Expected span close to <codes> codes. Select Start measurement, confirm GROUND THE CH<ch> PROBE TIP? with the tip grounded. When it asks for the reference, connect it and select Reference applied. Check the review and select Save. F4, MENU or MODE cancel it; a cancelled or failed run keeps the previous correction."`
   - **SCPI sent:** `SYST:CAL:GAIN <ch>,<V/div>,<ref>` (e.g., `SYST:CAL:GAIN 1,1.0,3.3000`)
   - **Then wizard polls `SYST:CAL:STAT?`** and shows buttons:
     - `WAIT` → button `"Reference applied"` sends `SYST:CAL:GAIN:PROC`
     - `RETRY` → button `"Retry ground"` sends `SYST:CAL:GAIN:PROC`
     - `REVIEW` → button `"Save gain"` sends `SYST:CAL:GAIN:SAVE` (shows proposed gain, prior gain, span)
4. **Gain: ground (after)** — Action: `Measure` → `gainPart(true, false)`
5. **Gain: reference (after)** — Action: `Measure` → `gainPart(true, true)`

#### Match (if checked, not ZT702S)
1. **Match: check before** — Action: `Measure` → `matchCheck(false)`
   - **Prep:** `"Connect both probes (x<probe>, compensated) to the meter's 1 kHz calibration output: the generator jack with the generator output off. The app turns the output off and sets both channels to <range>."` (sends `OUTP OFF`)
2. **On the meter** — Action: `Meter`
   - **Text:** `"On the meter: Settings > Device > Scope calibration > Gain. Open Gain, set Channel CH2 and V/div <range>, then Match to other channel > Measure. With equal probes, select Swap probes when offered and swap them, then swap them back before the check after. Select Save. F4, MENU or MODE cancel it..."`
   - **SCPI:** No direct SCPI for match — uses meter's Gain > Match to other channel UI flow.
3. **Match: check after** — Action: `Measure` → `matchCheck(true)`

#### Interleave (if checked, ZT703S only)
1. **Interleave: check before** — Action: `Measure` → `interleaveCheck(false)`
   - **Prep:** `"Connect CH1 to ground. The app turns Interleave CH1 on, CH2 off and sets 25 ns/div. The value is the DC step between the two ADCs in codes."`
2. **On the meter** — Action: `Meter`
   - **Text:** `"Leave the app's settings as they are (CH1 alone, Interleave CH1 on, Auto, RUN). On the meter: Settings > Device > Scope calibration > Interleave offset. Select Interleave offset and confirm GROUND CH1?. After 4 captures the row shows the result, for example +9.8 codes. Then select Next. The value is per performance profile: repeat for the others you use."`
   - **SCPI sent:** `SYST:CAL:INT`
3. **Interleave: check after** — Action: `Measure` → `interleaveCheck(true)`

#### Summary (always last)
- **Title:** `"Summary"`
- **Action:** `None` → button `"Save report..."` → `saveReport()`
- **Shows:** Table of before/after for Zero (max/mean codes per channel), Gain error %, Match diff %, Interleave step (codes).
- **Restores scope settings** before showing summary.

---

### Wizard SCPI Command Sequence & Timing

| Step | SCPI Commands Sent | Timing / Wait Logic |
|------|-------------------|---------------------|
| Setup → Start | `ACQ:INT?`, `OUTP?` (to save current state) | Immediate |
| Zero check (each of 33 points: 11 ranges × 3 positions × 1/2 ch) | Channel setup via `wantChannel`, `wantTimeScale`, `wantTrigger`, `wantRunStop` | 3 frames per point, 8 s timeout per point (`kTimeoutMs=8000`) |
| Zero on meter | `SYST:CAL:STAT?` (baseline), then `WAV:SNAP`, then `SYST:CAL:ZERO HARD\|SOFT` | Polls `SYST:CAL:STAT?` every 700 ms. Timeout: 120 s normally, 330 s if state `WAIT`/`REVIEW`/`RETRY` (line 937). If no `STAT?` reply in 10 s → abort (line 941). |
| Gain check (ground + ref, before/after) | Channel setup per `gainPart` | 6 frames per measurement, 8 s timeout |
| Gain on meter | `SYST:CAL:STAT?` baseline → `WAV:SNAP` → `SYST:CAL:GAIN <ch>,<V/div>,<ref>` → poll `STAT?` | Same polling. In `WAIT`: button "Reference applied" → `SYST:CAL:GAIN:PROC`. In `REVIEW`: button "Save gain" → `SYST:CAL:GAIN:SAVE`. In `RETRY`: button "Retry ground" → `SYST:CAL:GAIN:PROC`. |
| Match check | `OUTP OFF`, channel setup | 8 frames, 8 s timeout |
| Match on meter | No SCPI (meter UI only) | Wizard waits for user to press Next |
| Interleave check | `ACQ:INT ON`, `WAV:SNAP`, channel setup (CH1 only, 25 ns/div, raw) | 6 frames, 8 s timeout. Polls `ACQ:INT:STAT?` every 700 ms to wait for interleave active (blockers checked). |
| Interleave on meter | `SYST:CAL:INT` | Polls `SYST:CAL:STAT?` same as zero/gain |
| Summary | Restore saved settings: channel probe/coupling/V/div/offset/disp, timebase, trigger level/sweep, `OUTP` state, `ACQ:INT` state | Restore loop up to 10 s (`m_restoring.elapsed() < 10000`). If link lost, deferred until scope reconnects. |

---

### Error Handling & Abort Logic (calwizard.cpp:928-982)
- **Calibration state machine:** `Cal::None` → `Cal::Base` (baseline STAT?) → `Cal::Sent` (command sent, polling) → `Cal::Abort` (ABOR sent, waiting for IDLE)
- **Back button during run:** Changes to "Cancel run". In `Base`: calls `stopRun()` → `calEnd("Not started.")` → `offerStart()`. In `Sent`: calls `sendAbort()` → sends `SYST:CAL:ABOR`.
- **Timeouts (tick(), line 937-948):**
  - `Sent` + user-wait state (`WAIT`/`REVIEW`/`RETRY`): 330 s
  - `Sent` + running: 120 s
  - `Base` no STAT? reply: 10 s
  - `Abort` waiting for IDLE: 30 s then gives up and restores anyway
- **Measurement timeout:** 8 s per `measure()` call (`kTimeoutMs=8000`, line 50). On timeout: `fail("the meter did not take the settings within 8 s: <reason>")`.
- **Link loss during run:** `m_abortPending = true`; `sendAbort()` called once link restored (`setLink()` line 307-308).

---

### Verbatim User-Facing Strings (from calwizard.cpp)
| Step | String |
|------|--------|
| Intro | `"The meter runs each calibration from its own menu, <b>Settings &gt; Device &gt; Scope calibration</b> (<a href=\"https://github.com/bve/OpenOSC/wiki/Calibration\">wiki</a>). This guide tells you what to connect and what to select, and measures the result before and after with its own captures."` |
| Zero HW prep | `"Connect <b>both inputs to ground</b>: each probe tip to its ground clip, or a <b>shorted BNC</b>."` |
| Zero SW prep | `"<b>Disconnect both inputs</b>."` |
| Zero explanation | `"<p>The app measures the zero of both channels on all 11 ranges at three positions (about 40 s). Each value is the error in ADC codes; one division is 26.7 codes.</p>"` |
| Zero meter (HW) | `"On the meter: <b>Settings &gt; Device &gt; Scope calibration &gt; Hardware zero (PWM)</b>. Confirm <b>GROUND BOTH SCOPE INPUTS?</b>. Keep both inputs grounded while the progress panel runs (about 15 s). When the meter is back on the scope screen, select Next."` |
| Zero meter (SW) | `"On the meter: <b>Settings &gt; Device &gt; Scope calibration &gt; Software zero</b>. Confirm <b>DISCONNECT SCOPE INPUTS?</b>. Leave the inputs disconnected until the meter is done, then select Next. If it says <i>Hardware zero in force</i>, run Use factory zero first."` |
| Cancel note | `"<p>F4, MENU or MODE cancel it; a cancelled or failed run keeps the previous correction.</p>"` |
| Gain ground prep | `"<p>Connect %1 to ground (probe x%2, %3).</p>"` |
| Gain ref prep | `"<p>Connect %1 to the reference, <b>%2 V</b>. Measure it with a good multimeter if you can, and enter that value on the setup page next time.</p>"` |
| Gain meter | `"On the meter: <b>Settings &gt; Device &gt; Scope calibration &gt; Gain</b>. Open <b>Gain</b> and set <b>Channel</b> CH%2, <b>V/div</b> %3, <b>Reference at tip</b> %4 V. The channel's probe must be x%5. The page should show <b>Expected span</b> close to %6 codes. Select <b>Start measurement</b>, confirm <b>GROUND THE CH%2 PROBE TIP?</b> with the tip grounded. When it asks for the reference, connect it and select <b>Reference applied</b>. Check the review and select <b>Save</b>."` |
| Match prep | `"<p>Connect <b>both probes</b> (x%1, compensated) to the meter's 1 kHz calibration output: the generator jack with the generator output off. The app turns the output off and sets both channels to %2.</p>"` |
| Match meter | `"On the meter: <b>Settings &gt; Device &gt; Scope calibration &gt; Gain</b>. Open <b>Gain</b>, set <b>Channel</b> CH2 and <b>V/div</b> %2, then <b>Match to other channel &gt; Measure</b>. With equal probes, select <b>Swap probes</b> when offered and swap them, then swap them back before the check after. Select <b>Save</b>."` |
| Interleave prep | `"<p>Connect <b>CH1 to ground</b>. The app turns Interleave CH1 on, CH2 off and sets 25 ns/div. The value is the DC step between the two ADCs in codes.</p>"` |
| Interleave meter | `"Leave the app's settings as they are (CH1 alone, Interleave CH1 on, Auto, RUN). On the meter: <b>Settings &gt; Device &gt; Scope calibration &gt; Interleave offset</b>. Select <b>Interleave offset</b> and confirm <b>GROUND CH1?</b>. After 4 captures the row shows the result, for example <i>+9.8 codes</i>. Then select Next. The value is per performance profile: repeat for the others you use."` |
| Gain WAIT button | `"Reference applied"` → sends `SYST:CAL:GAIN:PROC` |
| Gain RETRY button | `"Retry ground"` → sends `SYST:CAL:GAIN:PROC` |
| Gain REVIEW button | `"Save gain"` → sends `SYST:CAL:GAIN:SAVE` (shows `"Proposed gain %1 (in force %2), span %3 codes. Save keeps it, Cancel run drops it."`) |
| Meter refused | `"<b>The meter refused it.</b> It must show the scope screen with no menu open and USB Remote off; a gain needs its span in range, the interleave CH1 alone with Interleave on. The app's console shows the error."` |
| No STAT? reply | `"<b>The meter did not answer SYST:CAL:STAT?.</b>"` |
| No end from meter | `"<b>No end from the meter: the app cancelled it. Check the meter's screen.</b>"` |
| Success result | `"The meter says complete. Select Next for the check after."` |
| Failure result | `"<b>The meter says ...</b>"` (with extra: SHADOWED → "Hardware zero is in force: run Use factory zero on the meter first."; INPUT/NOTQUIET/CLIPPED → "Check the inputs are as the step says.") |

---

## Differences Between OpenOSC and OpenOSC-ZT702S

| Aspect | OpenOSC (ZT703S/706S) | OpenOSC-ZT702S |
|--------|----------------------|----------------|
| `SYST:CAP?` CHAN | 2 | 1 |
| `SYST:CAP?` DATA | Includes `BODE;` and `BODECTL` | No BODE / BODECTL |
| `SYST:CAP?` CAL | `ZERO;GAIN;INT` (if interleaveControl) | `ZERO;GAIN` only |
| `SYST:CAP?` DMM | 25000 or 66000 | 25000, 9999, or 66000 |
| `SYST:CAL:INT` | Available if interleaveControl() | Not implemented (returns not found in common.cpp) |
| Zero sampler | Loops `c<2` | Loops `c<Channels` (Channels=1) |
| Gain calibration | CH1 or CH2 | CH1 only (channel validation allows only 1) |
| Match calibration | Supported | Not shown in wizard (disabled for ZT702S) |
| Interleave calibration | Supported (ZT703S/706S) | Not supported |

**Verbatim ZT702S capability reply (system.cpp:65-71):**
```cpp
reply("MODEL=%s,FW=%s,CHAN=" CHANNELS ",REC=%lu,GEN=%s,DMM=%u,INTL=%s,PAR=1,UPL=1,INST=1,"
      "DATA=WAVE;ENV;VIEW;MEAS;SPEC;" BODE_DATA "DEC;CONT;MENU;LOOKS" BODE_CONTROL ",CAL=ZERO;GAIN%s",
      instrument.model, backend_.version(), static_cast<unsigned long>(scope::RecordDepth::Maximum),
      b.generator == board::GeneratorDriver::Dac ? "DAC" : "SERIAL",
      b.dmmCounts == board::DmmCounts::Counts25000 ? 25000U : b.dmmCounts == board::DmmCounts::Counts9999 ? 9999U : 66000U,
      b.selectableInterleave ? "SEL" : b.adcInterleave ? "AUTO" : "NONE",
      b.interleaveControl() ? ";INT" : "");
```
With `#define CHANNELS "1"`, `#define BODE_DATA`, `#define BODE_CONTROL` (empty).

---

## Edge Cases & Unknowns

| Item | Status |
|------|--------|
| `SYST:CAL:ZERO` exact flash write timing | Not specified in reference — backend `calibrate()` handles persistence |
| Gain calibration span 40–110 codes enforcement | Verbatim in common.cpp:144 — `!voltageRange(value[1]*1000,range)` or span check |
| Interleave calibration on ZT703S vs ZT706S | SCPI_DESKTOP.md: ZT706S measures at 280 MHz, saves single service offset; ZT703S saves offset for current timing |
| Factory calibration format/structure | `SYST:CAL:FACTory?` returns 6 uints; `FACTory:FORMat?` returns policy+format strings — exact meaning not in reference |
| `SYST:CAL:STAT?` extra values for GAIN REVIEW | Verbatim: proposed gain, prior gain, span codes (3 values) |
| `SYST:CAL:STAT?` extra values for INT MEASURED | Verbatim: offset codes, spread codes, core clock MHz |
| Meter's internal calibration progress panel timing | "About 15 s" for zero, "about 4 captures" for interleave — from wizard text, not firmware |
| What happens if `SYST:CAL:GAIN:PROC` sent in wrong state | Returns `-221` (verbatim: `else if (!backend_.calibrationProceed()) error(-221);`) |
| Calibration run counter (`run` field) persistence | Increments per calibration started since power-on; not persistent across reboot |
| ZT702S interleave offset calibration | Not present — `interleaveControl()` returns false, so `;INT` not in CAP, wizard disables checkbox |

---
