# OpenOSC DMM & Generator — Reference Commands & Replies

## Approved Reference Trees & Commits
- `reference/zoyi_gui` @ **cfb0c0d** (Version 0.1.21)
- `reference/OpenOSC` @ **545d809** (OpenOSC 0.23.20 pre-release)

---

## 1. DMM PAGE — Queries While Page Shown

### zoyi_gui dmmpanel.cpp
| Query | Interval | Trigger | Tag | UI Filled |
|-------|----------|---------|-----|-----------|
| `SYST:DMM:TEMP:UNIT?` | once on activation | `setActive(true)` | 23 (TUnit) | `m_tunit` combobox (C/F) |
| `SYST:DMM:RES?` | **250 ms** (timer interval) | `poll()` every tick | 20 (TRes) | Primary value, unit, function label, secondary (Hz), range, auto, hold, rel, flags, trend, log |
| `SYST:DMM:STAT?` | **1000 ms** (every 4th tick: `(m_tick++ & 3) == 0`) | `poll()` | 21 (TStat) | Statistics label (n, min, max, avg) |
| `SYST:DMM:RANG:LIST?` | on function change | `applyResult()` when `fn != m_fn` | 22 (TRanges) | `m_range` combobox items |

**Timer:** `m_timer->setInterval(250);` (line 268)

### Reply Parsing — zoyi_gui dmmpanel.cpp

#### `SYST:DMM:RES?` → split on `,` (line 346)
| Index | Field | Meaning |
|-------|-------|---------|
| 0 | function index (0–12) | selects `kFns[]` label, unit, trend clear |
| 1 | primary value (double) | displayed in `m_value` with SI prefix (except Temp) |
| 2 | health (int) | 0=OK, 6=OL, others → flag chip from `kHealth[]` |
| 3 | secondary value (double) | if qty==5 → shown as Hz in `m_second` |
| 4 | secondary quantity (int) | 5 = Frequency |
| 5 | range index (1-based) | sets `m_range` currentIndex = idx-1 |
| 6 | auto range (0/1) | `m_auto` checked, flag chip AUTO/MANUAL |
| 7 | hold (0/1) | `m_hold` checked, flag chip HOLD |
| 8 | rel (0/1) | `m_rel` checked, flag chip REL |
| 9 | sequence (ulong) | new reading → trend push + CSV log |
| 10 | timestamp (unused in UI) | — |

#### `SYST:DMM:STAT?` → split on `,` (line 451)
| Index | Field |
|-------|-------|
| 0 | count |
| 1 | minimum |
| 2 | maximum |
| 3 | average |
| 4 | quantity |
| 5 | sequence |

#### `SYST:DMM:RANG:LIST?` → split on `,` (line 474)
| Index | Field |
|-------|-------|
| 0 | count |
| 1..n | full-scale maximum (SI) for each range index |

#### `SYST:DMM:TEMP:UNIT?` (line 333-336)
- Contains `'F'` → Fahrenheit (index 1), else Celsius (index 0)

---

## 2. DMM PAGE — Set Commands from User Actions

| User Action | Command Sent (exact) | Follow-up |
|-------------|---------------------|-----------|
| Function button (V DC, V AC, Ohm, Cont, Diode, Cap, A DC, A AC, mV DC, mV AC, mA DC, mA AC, Temp) | `CONF:VOLT:DC` \| `CONF:VOLT:AC` \| `CONF:RES` \| `CONF:CONT` \| `CONF:DIOD` \| `CONF:CAP` \| `CONF:CURR:DC` \| `CONF:CURR:AC` \| `CONF:MVOL:DC` \| `CONF:MVOL:AC` \| `CONF:MCUR:DC` \| `CONF:MCUR:AC` \| `CONF:TEMP` | `SYST:DMM:RES?` immediately |
| Auto range toggle | `AUTO 1` (on) / `AUTO 0` (off) | `SYST:DMM:RES?` |
| Manual range combobox | `RANG <index+1>` (1-based) | `SYST:DMM:RES?` |
| Hold button | `SYST:DMM:HOLD 1` / `SYST:DMM:HOLD 0` | `SYST:DMM:RES?` |
| Rel button | `SYST:DMM:REL 1` / `SYST:DMM:REL 0` | `SYST:DMM:RES?` |
| Freq (Hz) button | `FUNC2 FREQ` (on) / `FUNC2 NONE` (off) | `SYST:DMM:RES?` |
| Temp unit combobox | `SYST:DMM:TEMP:UNIT C` / `SYST:DMM:TEMP:UNIT F` | `SYST:DMM:RES?` |
| Reset stats button | `SYST:DMM:STAT:RES` | (no immediate poll) |

All set commands go through `set()` which emits `wantSet(cmd)` then `wantRequest(TRes, "SYST:DMM:RES?", false)` (line 302-308).

---

## 3. GENERATOR PAGE — Queries While Page Shown

### zoyi_gui genpanel.cpp
On `setActive(true)` → `readAll()` emits 10 requests (tags 40-49):

| Tag | Query | Skip Condition |
|-----|-------|----------------|
| 40 (TFunc) | `SOUR:FUNC?` | never |
| 41 (TFreq) | `SOUR:FREQ?` | never |
| 42 (TDuty) | `SOUR:PULS:DCYC?` | never |
| 43 (TProf) | `SOUR:LEV:PROF?` | if `m_pin` (ZT702S) |
| 44 (TLow) | `SOUR:LEV:LOW?` | if `m_pin` |
| 45 (THigh) | `SOUR:LEV:HIGH?` | if `m_pin` |
| 46 (TDrive) | `SOUR:SQU:DRIV?` | if `m_pin` |
| 47 (TPath) | `SOUR:LEV:PATH?` | if `m_pin` |
| 48 (TOut) | `OUTP?` | never |
| 49 (TStart) | `OUTP:STAR?` | never |

**No periodic timer** — only on activation and after each set (via `set()` → `readAll()`).

### Reply Parsing — zoyi_gui genpanel.cpp (onReply)
Each reply `text.trimmed().toUpper()` matched:

| Tag | Expected Reply | UI Element |
|-----|----------------|------------|
| TFunc | One of `SIN`,`SQU`,`TRI`,`HALF`,`POS`,`RAMP` | `m_shape` combobox index |
| TFreq | Double (Hz) | `m_freq` value |
| TDuty | Double (percent) | `m_duty` value |
| TProf | Starts with `DED`/`LOW`/`HIGH`/`CUST` | `m_prof` combobox index |
| TLow | Int 0-4095 | `m_low` spinbox |
| THigh | Int 0-4095 | `m_high` spinbox |
| TDrive | Starts with `PWM` → index 1, else 0 | `m_drive` combobox |
| TPath | String (empty → `--`) | `m_path` label |
| TOut | Starts with `1` → ON, else OFF | `m_out` button text/color |
| TStart | Starts with `REST` → index 1, else 0 | `m_startup` combobox |

---

## 4. GENERATOR PAGE — Set Commands from User Actions

| User Action | Command Sent (exact) | Notes |
|-------------|---------------------|-------|
| Shape combobox | `SOUR:FUNC <SIN\|SQU\|TRI\|HALF\|POS\|RAMP>` | If output ON: sends `OUTP 0`, then `SOUR:FUNC`, then `OUTP 1`, then `readAll()` |
| Frequency spinbox (editingFinished) | `SOUR:FREQ <value>` (3 decimals, e.g. `1000.000`) | |
| Duty spinbox (editingFinished) | `SOUR:PULS:DCYC <value>` (1 decimal, e.g. `50.0`) | |
| Level profile combobox | `SOUR:LEV:PROF <DED\|LOW\|HIGH\|CUST>` | |
| Low DAC code spinbox | `SOUR:LEV:LOW <0-4095>` | Sets profile to Custom |
| High DAC code spinbox | `SOUR:LEV:HIGH <0-4095>` | Sets profile to Custom |
| Square drive combobox | `SOUR:SQU:DRIV PWM` / `SOUR:SQU:DRIV FACT` | |
| Startup combobox | `OUTP:STAR REST` / `OUTP:STAR OFF` | |
| Output button | `OUTP 1` (on) / `OUTP 0` (off) | |

All set commands go through `set()` which emits `wantSet(cmd)` then `readAll()` (line 194-200).

---

## 5. OpenOSC Firmware — Handler & Reply Format

### meter.cpp (reference/OpenOSC/src/scpi/meter.cpp @ 545d809)

| Command | Handler Location | Reply Format (verbatim) |
|---------|------------------|-------------------------|
| `SYST:DMM:RES?` | line 148-160 | `"%u,%s,%u,%s,%u,%u,%d,%u,%u,%lu,%s"` → `fn,primary,health,secondary,qty2,rangeIdx,auto,hold,rel,seq,ts` |
| `SYST:DMM:STAT?` | line 165-176 | `"%s,%s,%s,%s,%u,%lu"` → `count,min,max,avg,qty,seq` |
| `SYST:DMM:RANG:LIST?` | line 179-189 | `"%u"` + `",%s"` per range → `count,max1,max2...` |
| `SYST:DMM:HOLD?` / `SYST:DMM:HOLD <0\|1>` | line 161-164 | Query: `"%u"` (hold state); Set: boolean |
| `SYST:DMM:REL?` / `SYST:DMM:REL <0\|1>` | line 161-164 | Query: `"%u"` (rel state); Set: boolean |
| `SYST:DMM:TEMP:UNIT?` / `SYST:DMM:TEMP:UNIT <C\|F>` | line 116-123 | Query: `"%s"` → `C` or `F`; Set: `C`/`F` |
| `SYST:DMM:TEMP:TYPE?` / `SYST:DMM:TEMP:TYPE <letter>` | line 125-138 | Query: `"%s"` → thermocouple letter; Set: letter |
| `SYST:DMM:TEMP:CJUNC?` / `SYST:DMM:TEMP:CJUNC <value\|NONE>` | line 92-114 | Query: `number(junctionCelsius)` or error -230; Set: value or NONE |
| `SYST:DMM:HOLD:MODE?` / `SYST:DMM:HOLD:MODE <MAN\|DEL\|STAB\|AUTO>` | line 55-60 | Query: `"%s"` → `MAN`/`DEL`/`STAB`/`AUTO`; Set: mode word |
| `SYST:DMM:HOLD:DELAY\|STABLE\|BAND\|REARM\|COUNT\|ZERO?` / `<value>` | line 42-71 | Query: `"%lu"` (uint16); Set: uint16 value |
| `SYST:DMM:HOLD:ARM` | line 72-76 | Set only (no query); arms hold |
| `SYST:DMM:HOLD:STATe?` | line 77-86 | `"%s,%u,%lu,%lu"` → `phase,captured,captures,remainingMs` |
| `SYST:DMM:STAT:RES` | line 177-178 | Set only; resets statistics |
| `FUNC?` | line 206-219 | `"\"%s\""` → function name (e.g. `"VOLT"`) |
| `FUNC2?` / `FUNC2 <FREQ\|NONE>` | line 220-224 | Query: `"\"%s\""` → `FREQ` or `NONE`; Set: `FREQ`/`NONE` |
| `AUTO?` / `AUTO <0\|1>` | line 225-227 | Query: `"%u"` (1=auto); Set: boolean |
| `RANG?` / `RANG <1-8>` | line 228-232 | Query: `"%u"` (1-based index); Set: 1-8 |
| `RATE?` / `RATE <F>` | line 233-234 | Query: `"F"`; Set: only `F` accepted |
| `MEAS?` / `MEAS1` / `FETCh?` | line 235-236 | Primary reading via `meterReading(false)` → `number(value.si)` |
| `MEAS2?` | line 237 | Secondary reading via `meterReading(true)` → `number(value.si)` or `NON` |
| `READ?` | line 238-241 | Waits for new reading (2000 ms deadline) |
| `CONF:VOLT:DC` etc. (13 functions) | line 243-248 | Set only (no query); selects function |

### generator.cpp (reference/OpenOSC/src/scpi/generator.cpp @ 545d809)

| Command | Handler Location | Reply Format (verbatim) |
|---------|------------------|-------------------------|
| `OUTP:STAR?` / `OUTP:STAR <OFF\|REST>` | line 18-23 | Query: `"%s"` → `REST` or `OFF`; Set: `OFF`/`RESTORE` |
| `OUTP?` / `OUTP <0\|1>` | line 33, 48-51 | Query: `"%u"` (enabled 0/1); Set: boolean |
| `SOUR:FUNC?` | line 45 | `"%s"` → one of `SIN`,`SQU`,`TRI`,`HALF`,`POS`,`RAMP`,`ARB` |
| `SOUR:FUNC <shape>` | line 70-73 | Accepts: `SINusoid`,`SQUare`,`TRIangle`,`HALF`,`POSitive`,`RAMP`,`ARBitrary` |
| `SOUR:FREQ?` | line 34-38 | If arbitrary: `rate/points`; else `number(frequencyHz)` |
| `SOUR:FREQ <Hz>` | line 74-86 | Accepts frequency with unit; validates against caps |
| `SOUR:PULS:DCYC?` | line 39 | `"%s"` → `dutyPermille/10.` (percent with 1 decimal) |
| `SOUR:PULS:DCYC <pct>` | line 96-99 | Accepts percent; converts to permille (`*10`) |
| `SOUR:LEV:PROF?` | line 41 | `"%s"` → `DED`/`LOW`/`HIGH`/`CUST` |
| `SOUR:LEV:PROF <profile>` | line 57-61 | Accepts: `DEDicated`,`LOW`,`HIGH`,`CUSTom` |
| `SOUR:LEV:LOW?` / `SOUR:LEV:HIGH?` | line 44 | `"%u"` → min/max DAC code (0-4095) |
| `SOUR:LEV:LOW <0-4095>` / `SOUR:LEV:HIGH <0-4095>` | line 62-69 | Sets min/max code; forces profile=Custom; validates |
| `SOUR:SQU:DRIV?` | line 42 | `"%s"` → `PWM` or `FACT` |
| `SOUR:SQU:DRIV <PWM\|FACT>` | line 53-56 | Sets `squareDrive` enum |
| `SOUR:LEV:PATH?` | line 43 | `"%s"` → `PWM` or `DAC` (query only; set returns -113) |
| `SOUR:VOLT?` / `SOUR:VOLT <V>` | line 40, 87-94 | Query: `number(amplitudeMillivolts/1000.)`; Set: volts → millivolts (step check) |

---

## 6. Edge Cases & Unknowns

| Item | Status |
|------|--------|
| `SYST:DMM:PACKet?` (raw packet hex) | Present in firmware (meter.cpp:140-147), **not used by zoyi_gui DMM page** |
| `SYST:DMM:HOLD:STATE?` (phase,captured,remaining) | Present in firmware, **not used by zoyi_gui** |
| `SYST:DMM:TEMP:CJUNC?`, `TYPE?` | Present in firmware, **not used by zoyi_gui DMM page** |
| `READ?` (wait for new reading) | Present in firmware, **not used by zoyi_gui** (uses 250ms poll) |
| `MEAS?`/`FETCh?` | Present in firmware, **not used by zoyi_gui** (uses `SYST:DMM:RES?`) |
| Periodic polling on Generator page | **Not present** — only on activation and after sets |
| ZT702S (PIN generator) limitations | `m_pin=true` hides DAC controls; only SQU allowed; freq range 0.1 Hz–5 MHz |
| `SOUR:VOLT` (amplitude) | Only for ZT706S (Caps::Amplitude); returns -241 on ZT703S |
| `SOUR:LEV:PATH` set | **Not allowed** — query only (returns -113 on set) |
| `OUTP:STAR` values | Firmware accepts `OFF`/`RESTORE`; zoyi_gui sends `OFF`/`REST` (line 139) — **mismatch?** |

> **Note on OUTP:STAR mismatch**: zoyi_gui sends `OUTP:STAR OFF` / `OUTP:STAR REST` (line 139) but firmware expects `OFF` / `RESTORE` (line 20-21). This is a known discrepancy in the reference.