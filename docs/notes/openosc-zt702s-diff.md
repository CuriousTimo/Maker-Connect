# OpenOSC vs OpenOSC-ZT702S Diff Report

**Approved Reference Trees:**
- OpenOSC: `reference/OpenOSC` @ 545d809 (v0.23.20)
- OpenOSC-ZT702S: `reference/OpenOSC-ZT702S` @ ae858bb (v0.23.20-702s)

---

## 1. USB VID:PID and Descriptors

**File:** `src/usb/instrument/descriptors.cpp:8`

| Tree | Content |
|------|---------|
| **OpenOSC** | `uint8_t deviceDescriptor[] OPENOSC_DMA_DATA = {18,1,0,2,0xef,2,1,64,0x83,4,0x2a,0x57,0,2,1,2,3,1};` |
| **OpenOSC-ZT702S** | `uint8_t deviceDescriptor[] OPENOSC_DMA_DATA = {18,1,0,2,0xef,2,1,64,0x83,4,0x2a,0x57,0,2,1,2,3,1};` |

**VID:PID** (bytes 9-12 of device descriptor): **VID=0x0483 (1155), PID=0x572a (22314)** — **IDENTICAL** in both trees.

**Product string** differs via `openosc::board::Current::InstrumentProduct`:
- OpenOSC: ZT703S → "ZT703S Instruments" / ZT706S → "ZT706S Instruments"
- OpenOSC-ZT702S: ZT702S → "ZT702S Instruments" (zt702s.hpp:10)

---

## 2. `*IDN?` Reply Format

**File:** `src/scpi/common.cpp:11-13`

| Tree | Content (verbatim) |
|------|-------------------|
| **OpenOSC** | `reply("OpenOSC,%s,%s,%s", meterProfile() ? "XDM1041" : "DS1052", backend_.serial(), backend_.version());` |
| **OpenOSC-ZT702S** | `reply("OpenOSC,%s,%s,%s", meterProfile() ? "XDM1041" : "DS1052", backend_.serial(), backend_.version());` |

**IDENTICAL** — both reply `OpenOSC,<model>,<serial>,<version>` where model is `XDM1041` (DMM) or `DS1052` (Scope).

---

## 3. `SYST:CAP?` Reply — Field Differences

**File:** `src/scpi/system.cpp:52-62` (OpenOSC) vs `src/scpi/system.cpp:52-71` (OpenOSC-ZT702S)

### OpenOSC (545d809) — line 56-62:
```cpp
reply("MODEL=%s,FW=%s,CHAN=2,REC=%lu,GEN=%s,DMM=%u,INTL=%s,PAR=1,UPL=1,INST=1,"
      "DATA=WAVE;ENV;VIEW;MEAS;SPEC;BODE;DEC;CONT;MENU;LOOKS;BODECTL,CAL=ZERO;GAIN%s",
      instrument.model, backend_.version(), static_cast<unsigned long>(scope::RecordDepth::Maximum),
      b.generator == board::GeneratorDriver::Dac ? "DAC" : "SERIAL",
      b.dmmCounts == board::DmmCounts::Counts25000 ? 25000U : 66000U,
      b.selectableInterleave ? "SEL" : b.adcInterleave ? "AUTO" : "NONE",
      b.interleaveControl() ? ";INT" : "");
```

### OpenOSC-ZT702S (ae858bb) — line 56-71:
```cpp
#if OPENOSC_BOARD == 702
#define CHANNELS "1"
#define BODE_DATA
#define BODE_CONTROL
#define GENERATOR(b) "PIN" // A logic-level square from a timer pin: no DAC.
#else
#define GENERATOR(b) (b.generator == board::GeneratorDriver::Dac ? "DAC" : "SERIAL")
#define CHANNELS "2"
#define BODE_DATA "BODE;"
#define BODE_CONTROL ";BODECTL"
#endif
reply("MODEL=%s,FW=%s,CHAN=" CHANNELS ",REC=%lu,GEN=%s,DMM=%u,INTL=%s,PAR=1,UPL=1,INST=1,"
      "DATA=WAVE;ENV;VIEW;MEAS;SPEC;" BODE_DATA "DEC;CONT;MENU;LOOKS" BODE_CONTROL ",CAL=ZERO;GAIN%s",
      instrument.model, backend_.version(), static_cast<unsigned long>(scope::RecordDepth::Maximum),
      GENERATOR(b),
      b.dmmCounts == board::DmmCounts::Counts25000 ? 25000U : b.dmmCounts == board::DmmCounts::Counts9999 ? 9999U : 66000U,
      b.selectableInterleave ? "SEL" : b.adcInterleave ? "AUTO" : "NONE",
      b.interleaveControl() ? ";INT" : "");
```

### Differences:

| Field | OpenOSC (703/706) | OpenOSC-ZT702S (702) |
|-------|-------------------|----------------------|
| **CHAN** | `2` | `1` |
| **DATA** list | `WAVE;ENV;VIEW;MEAS;SPEC;BODE;DEC;CONT;MENU;LOOKS;BODECTL` | `WAVE;ENV;VIEW;MEAS;SPEC;DEC;CONT;MENU;LOOKS` (no `BODE` or `BODECTL`) |
| **CAL** list | `ZERO;GAIN` (+ `;INT` if interleaveControl) | `ZERO;GAIN` (+ `;INT` if interleaveControl) — **same** |
| **DMM** values | `25000` or `66000` | `25000`, `9999`, or `66000` (supports `Counts9999` for ZT702S) |

**Key difference:** ZT702S is **single-channel scope** (CHAN=1) and **lacks Bode support** (no BODE in DATA, no BODECTL in CAL).

---

## 4. SCPI Commands Present in One Tree and Missing in the Other

### File list comparison: `src/scpi/*.cpp`

Both trees have **identical file sets** (18 files each):
```
arbitrary.cpp        decode_settings.cpp  generator.cpp        parser.cpp           tmc.cpp
channel.cpp          engine.cpp           header.cpp           scope.cpp            upload.cpp
common.cpp           errors.cpp           menu.cpp             settings.cpp         waveform.cpp
decode.cpp           system.cpp           meter.cpp            waveform.cpp
```

**No missing command files** — both trees contain the same SCPI command modules.

### Within-file differences:

| File | Difference |
|------|------------|
| `system.cpp` | ZT702S has conditional compilation for CHAN=1, no BODE, DMM=9999 support (see §3) |
| `setting_paths.cpp` | Line 57: `OPENOSC_BOARD == 702 ? "true" : "false"` for `display.menu_left_step` default (ZT702S defaults to `true`, others `false`) |
| `menu.cpp` | Line 93: channel range `channel > (OPENOSC_BOARD == 702 ? 1 : 2)` → error -114 for CH2 on ZT702S |
| `waveform.cpp` | Line 75-76: `MeasureBytes` also sized for `4 * (SpectrumStorage::Capacity / 2 + 1)`; buffer size only, no wire change |
| `meter.cpp` and all other `src/scpi/*` | Identical (`diff -rq`, checked by hand) |

**No entirely missing SCPI commands** in either tree. The ZT702S variant adds board-specific conditionals but does not remove command handlers.

---

## 5. `reference/OpenOSC/docs/SCPI_DESKTOP.md` Differences

**Files compared:**
- `/Users/timo/Coding/Maker-Connect/reference/OpenOSC/docs/SCPI_DESKTOP.md`
- `/Users/timo/Coding/Maker-Connect/reference/OpenOSC-ZT702S/docs/SCPI_DESKTOP.md`

**Result: IDENTICAL** — byte-for-byte identical content (both 567 lines, same text).

---

## 6. USB Remote Setting (`setting_paths.cpp:80-81`)

**File:** `src/settings/setting_paths.cpp` line 80-81

| Tree | Content (verbatim) |
|------|-------------------|
| **OpenOSC** | `{"usb.controller", Kind::Name, 0, nullptr, nullptr, [](P &t, const P &f) { t.usbController = f.usbController; }, [](P &v, unsigned i) { return indexed(v.usbController, i, Preferences::UsbControllerCount); }},` |
| **OpenOSC-ZT702S** | `{"usb.controller", Kind::Name, 0, nullptr, nullptr, [](P &t, const P &f) { t.usbController = f.usbController; }, [](P &v, unsigned i) { return indexed(v.usbController, i, Preferences::UsbControllerCount); }},` |

**IDENTICAL** — both expose `usb.controller` setting path with same kind, flags, absent, clears, copy, and option lambda.

---

## Summary

| Item | Status |
|------|--------|
| USB VID:PID | **Identical** (0x0483:0x572a) |
| `*IDN?` format | **Identical** |
| `SYST:CAP?` fields | **Different** — CHAN=1 vs 2; no BODE on ZT702S; DMM supports 9999 counts |
| SCPI command files | **Identical set** (18 files each) |
| `SCPI_DESKTOP.md` | **Identical** |
| USB Remote setting | **Identical** |

**Conclusion:** The ZT702S variant is a single-channel scope without Bode capability, with 9999-count DMM support, but shares the same USB identity, SCPI command set, documentation, and settings paths as the main OpenOSC tree.