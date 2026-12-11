# OpenOSC + zoyi_gui SCPI Map

Approved reference trees and commits:
- OpenOSC @ 545d809 (tag v0.23.20)
- zoyi_gui @ cfb0c0d (tag v0.1.21)

---

## 1. OpenOSC/docs/SCPI_DESKTOP.md — All Documented Commands/Queries

| Command/Query | One-line Purpose | File:Line |
|---|---|---|
| `SYST:CAP?` | Returns CSV of capabilities (MODEL, FW, CHAN, REC, GEN, DMM, INTL, PAR, UPL, INST, DATA, CAL) | SCPI_DESKTOP.md:8-20 |
| `<menu>:CONT? <row>` | Menu query: choice replies with `index,"name"`, number with current integer value | SCPI_DESKTOP.md:26 |
| `<menu>:CONT:OPT? <row>[,<start>]` | One page of choice names as `total,count,"name",...` | SCPI_DESKTOP.md:27 |
| `<menu>:CONT <row>,<value>` | Commits an index or number using menu limits and apply path | SCPI_DESKTOP.md:28 |
| `ANAL:ACT <action>` | Runs CENTERCHANNELS, RESETPAN, TRIGGERMIDPOINT, ARMSINGLE, SAVECSV, SAVERAW | SCPI_DESKTOP.md:29 |
| `BODE:ACT <action>` | Runs OPEN, RUN, STOP, SETUP, PLOT, RESULTS, SAVECSV, EXIT | SCPI_DESKTOP.md:30 |
| `SYST:SET? "path"` | Current setting as JSON number, Boolean, or string | SCPI_DESKTOP.md:54 |
| `SYST:SET "path",value` | Applies one setting using menu and settings.json validation | SCPI_DESKTOP.md:55 |
| `SYST:SET:KEYS? "path"[,start]` | total,count then paths under group or choices for setting | SCPI_DESKTOP.md:56 |
| `WAV:SPEC?` | Spectrum from scope's FFT/FFT overlay view; payload: revision,CHANn,bins,binHz,peakHz,voltsPerCode,window,averaged LF then bins float32 magnitudes in ADC codes | SCPI_DESKTOP.md:78-96 |
| `BODE:STAT?` | state,points,measured,sweep (states: IDLE, RUN, DONE, STOPPED, FAILED) | SCPI_DESKTOP.md:80 |
| `BODE:DATA?` | Same status fields + LF, then measured rows: freq Hz, gain dB, phase deg (float32), flags uint32 | SCPI_DESKTOP.md:81 |
| `SYST:CAL:ZERO HARD\|SOFT` | Hardware zero (inputs grounded) or software zero (disconnected); 15-60 s | SCPI_DESKTOP.md:126 |
| `SYST:CAL:GAIN <ch>,<V/div>,<V>` | Gain of one range; channel 1/2, V/div at input (20mV-10V), reference at probe tip (≤400V) | SCPI_DESKTOP.md:127 |
| `SYST:CAL:GAIN:PROC` | WAIT: reference on tip, measure it (→ REVIEW with proposed gain); RETRY: ground reading refused, measure ground again | SCPI_DESKTOP.md:128 |
| `SYST:CAL:GAIN:SAVE` | Keep reviewed gain (REVIEW only, else -221) | SCPI_DESKTOP.md:129 |
| `SYST:CAL:INT` | Measure interleave offset with CH1 grounded, interleaving RUN, CH2 off, Auto trigger | SCPI_DESKTOP.md:130 |
| `SYST:CAL:ABOR` | Cancels running calibration | SCPI_DESKTOP.md:131 |
| `SYST:CAL:STAT?` | kind,state,result,percent,run[,a,b,c] for last calibration | SCPI_DESKTOP.md:132 |
| `WAV:FRAM?` | Fetch enabled, calibrated channels from one acquisition; uses session's WAV:STAR, WAV:STOP, WAV:POIN, WAV:POIN:MODE | SCPI_DESKTOP.md:138 |
| `WAV:VIEW? [buckets]` | Fetch min/max preview of window selected by WAV:STAR, WAV:STOP; default 320 buckets, range 100-1024 | SCPI_DESKTOP.md:139 |
| `WAV:POIN:MODE STR` | Send every stride-th sample when WAV:POIN nonzero (default) | SCPI_DESKTOP.md:140 |
| `WAV:POIN:MODE PEAK` | Send min/max of each bucket when WAV:POIN nonzero; bucket size = stride used by STR | SCPI_DESKTOP.md:141 |
| `WAV:ENV? [buckets]` | Fetch min/max pairs for entire acquisition; default 1500 buckets, range 100-524288; leaves session settings unchanged | SCPI_DESKTOP.md:142 |
| `SYST:WIRE:STAT?` | GPIO link to Wireless Module: baud, transactions, accepted/missing/interrupted, DMA faults, stream requests, bytes, counters | SCPI_DESKTOP.md:173-179 |
| `SYST:WIRE:RSSI?` | Latest Wi-Fi and BLE RSSI in dBm, AP client count; NAN when unavailable | SCPI_DESKTOP.md:189-193 |
| `ACQ:STAT?` | Grouped: TRIG:STAT?, TRIG:SWE?, ACQ:SRAT?, ACQ:INT:STAT?, ACQ:PROG?, CHAN1:FCNT?, CHAN2:FCNT?, MEAS:FCNT:QUAL?, SYST:REM? | SCPI_DESKTOP.md:203 |
| `ACQ:SETT?` | Grouped: TIM:SCAL?, TIM:OFFS?, TRIG:EDGE:SOUR?, TRIG:EDGE:SLOP?, TRIG:EDGE:LEV?, TRIG:EDGE:NREJ?, TRIG:POS?, ACQ:MDEP?, ACQ:ROLL?, ACQ:INT?, then per-channel DISP?, COUP?, PROB?, SCAL?, OFFS? for CHAN1/CHAN2, then TRIG:MODE?, TRIG:WHEN?, TRIG:TIME:LOW?, TRIG:TIME:UPP?, TRIG:LEV:LOW?, TRIG:LEV:HIGH? | SCPI_DESKTOP.md:204 |
| `SYST:PAR ON\|OFF\|?` | Scope+DMM+generator in one session; off by default; *IDN? keeps identity; unprefixed commands keep following profile | SCPI_DESKTOP.md:210-242 |
| `WAV:MEAS? SCR\|REC` | Measurements for window (SCR) or entire record (REC); selected channel WAV:SOUR | SCPI_DESKTOP.md:258-284 |
| `SYST:DMM:CONT[?] WARNING` | 0 Off, 1 On | SCPI_DESKTOP.md:290 |
| `SYST:DMM:CONT[?] WARNDC` | DC threshold V, 10-250 | SCPI_DESKTOP.md:291 |
| `SYST:DMM:CONT[?] WARNAC` | AC threshold V, 10-250 | SCPI_DESKTOP.md:292 |
| `SYST:DMM:CONT[?] WARNCOLOR` | 0 Default, then 16 named colors | SCPI_DESKTOP.md:293 |
| `SYST:DMM:TEMP:TYPE[?]` | Thermocouple type: B, E, J, K, N, R, S, T | SCPI_DESKTOP.md:311 |
| `SYST:DMM:TEMP:CJUN[?]` | Manual cold junction °C, -50 to 100 step 0.1, or NONE | SCPI_DESKTOP.md:312 |
| `SYST:DMM:TEMP:UNIT[?]` | C or F on screen; SCPI readings always °C | SCPI_DESKTOP.md:313 |
| `MMEM:CAT? "FOLDER"[,start]` | total,count then count of "filename",size_in_bytes; folders: SCREENSHOTS, LOGS, CAPTURES, DECODE, FRA | SCPI_DESKTOP.md:333-337 |
| `MMEM:DATA? "FOLDER/FILENAME"` | File as definite-length binary block ending in LF; block length = file length | SCPI_DESKTOP.md:339-340 |
| `MMEM:DEL "FOLDER/FILENAME"` | Delete file; read SYST:ERR? after to check success | SCPI_DESKTOP.md:341-342 |
| `MMEM:UPL:DATA "FILENAME",offset,#<block>` | Write 1-512 bytes to /openosc/UPDATE/FILENAME.TMP; offset 0 starts upload, replaces old .TMP | SCPI_DESKTOP.md:368-386 |
| `MMEM:UPL:END?` | Close file, check as Recovery does before flashing; valid image replaces FILENAME, reply bytes,crc32 | SCPI_DESKTOP.md:377-386 |
| `SYST:REC:INST?` | Two comma-separated flags: USB session present, Recovery supports auto-install; both must be 1 | SCPI_DESKTOP.md:388-391 |
| `SYST:REC:INST "FILENAME"` | Verify staged file and restart into Recovery; installs /openosc/UPDATE/FILENAME, starts new firmware | SCPI_DESKTOP.md:392-397 |
| `DEC:PROT <name>\|OFF` | Select protocol and switch decoder on; names: UART, I2C, SPI, LIN, CAN, CANFD, RS232, RS485, DMX512, ONEWIRE, MODBUS, WS2812, IR, MDIO, MAVLINK, SBUS, CRSF, DSHOT (v0.23.20) | SCPI_DESKTOP.md:478-479 |
| `DEC:STAT ON\|OFF\|?` | Switch decoder on with last protocol or off; 1/0 also work | SCPI_DESKTOP.md:480-481 |
| `DEC:PROT?` | Protocol name while on, OFF while off | SCPI_DESKTOP.md:482 |
| `DEC:UART:BAUD <n>` | 50-20000000 baud (default 115200) | SCPI_DESKTOP.md:499 |
| `DEC:UART:BITS <n>` | 5-9 data bits (default 8) | SCPI_DESKTOP.md:500 |
| `DEC:UART:PAR NONE\|EVEN\|ODD\|MARK\|SPAC` | Parity (default NONE) | SCPI_DESKTOP.md:501 |
| `DEC:UART:STOP 1\|1.5\|2` | Stop bits (default 1) | SCPI_DESKTOP.md:502 |
| `DEC:UART:BITO LSBF\|MSBF` | Bit order (default LSBF) | SCPI_DESKTOP.md:503 |
| `DEC:UART:POL NORM\|INV` | Idle high, idle low (default NORM) | SCPI_DESKTOP.md:504 |
| `DEC:UART:SOUR CHAN1\|CHAN2` | Shared single-ended input channel (default CHAN1) | SCPI_DESKTOP.md:505 |
| `DEC:RS232:THR <V>` | -25 to 25 V (default 0 V) | SCPI_DESKTOP.md:508 |
| `DEC:RS485:SOUR DIFF\|CHAN1\|CHAN2` | CH1-CH2 or receiver RO on one channel (default DIFF) | SCPI_DESKTOP.md:509 |
| `DEC:RS485:POL NORM\|INV` | Idle high, idle low (default NORM) | SCPI_DESKTOP.md:510 |
| `DEC:RS485:THR <V>` | -400 to 400 V on CH1-CH2 (default 0 V) | SCPI_DESKTOP.md:511 |
| `DEC:I2C:SDA CHAN1\|CHAN2` | SDA channel, SCL on other (default CHAN1) | SCPI_DESKTOP.md:512 |
| `DEC:SPI:SCLK CHAN1\|CHAN2` | Clock channel, data on other (default CHAN2) | SCPI_DESKTOP.md:513 |
| `DEC:SPI:MODE <n>` | 0-3 (default 0) | SCPI_DESKTOP.md:514 |
| `DEC:SPI:BITS <n>` | 4-16 bits/word (default 8) | SCPI_DESKTOP.md:515 |
| `DEC:SPI:BITO LSBF\|MSBF` | Bit order (default MSBF) | SCPI_DESKTOP.md:516 |
| `DEC:SPI:WORD PAUS\|MAN` | Word starts after pause or at set point (default PAUS) | SCPI_DESKTOP.md:517 |
| `DEC:SPI:PAUS <n>` | 1ns-100ms (default 10µs) | SCPI_DESKTOP.md:518 |
| `DEC:SPI:POIN <n>` | 0-2147483647, first word record point (default 0) | SCPI_DESKTOP.md:519 |
| `DEC:LIN:BAUD <n>` | 50-20000000 baud (default 19200) | SCPI_DESKTOP.md:520 |
| `DEC:LIN:CHEC CLAS\|ENH` | Checksum (default ENH) | SCPI_DESKTOP.md:521 |
| `DEC:LIN:SOUR CHAN1\|CHAN2` | Input channel (default CHAN1) | SCPI_DESKTOP.md:522 |
| `DEC:LIN:LENG <id>,<bytes>` | ID 0-63, 0-8 data bytes, 0 for unknown | SCPI_DESKTOP.md:523 |
| `DEC:CAN:SOUR CHAN1\|CHAN2\|DIFF` | Transceiver RXD on one channel or CANH CH1-CANL CH2 (default CHAN1) | SCPI_DESKTOP.md:525 |
| `DEC:CAN:BITR <n>` | 5000-1000000 bit/s nominal (default 500000) | SCPI_DESKTOP.md:526 |
| `DEC:CAN:SAMP <%>` | 10-90% in 0.1% steps (default 75.0) | SCPI_DESKTOP.md:527 |
| `DEC:CAN:FD:BITR <n>` | Nominal to 10000000 bit/s FD data phase (default 2000000) | SCPI_DESKTOP.md:528 |
| `DEC:CAN:FD:SAMP <%>` | 10-90% in 0.1% steps (default 75.0) | SCPI_DESKTOP.md:529 |
| `DEC:CAN:THR <V>` | -400 to 400 V on CANH-CANL (default 0.7 V) | SCPI_DESKTOP.md:530 |
| `DEC:THR:CHAN1\|CHAN2 <V>` | -400 to 400 V at probe tip (default 1.65 V) | SCPI_DESKTOP.md:531 |
| `DEC:HYST:MODE AUTO\|MAN` | Auto uses signal swing per record (default AUTO) | SCPI_DESKTOP.md:532 |
| `DEC:HYST <V>` | 0-100 V total width around threshold (default 0.2 V) | SCPI_DESKTOP.md:533 |
| `SOUR:ARB:DATA` | Load codes 0-4095 as binary block little-endian int16; 2-1024 (ZT703S), 20-255 (ZT706S) | SCPI_DESKTOP.md:588 |
| `SYST:POW:TIM[?]` | Minutes: 0(off), 15, 30, 60 | SCPI_DESKTOP.md:594 |
| `SYST:DISP:TIM[?]` | Seconds: 0(off), 30, 60, 120 | SCPI_DESKTOP.md:595 |
| `SYST:DISP:DIM[?]` | Percent full brightness: 0, 5, 10, 15, 20, 25 | SCPI_DESKTOP.md:596 |

---

## 2. Binary Block Reply Layouts (verbatim from SCPI_DESKTOP.md:144-155)

```
WAV:FRAM?, WAV:VIEW? and WAV:ENV? return an IEEE 488.2 definite-length block
with a nine-digit size field. The payload begins with an ASCII line
sequence,channel_count. The next line for each included channel is
CHANn,<preamble>, where the preamble describes that channel's payload.
All these lines end in LF. The channel data follows in the same order as
the preambles. A final LF terminates the block and is outside its payload.

Preamble type 0 sends one unsigned byte per point. Type 1 sends two bytes
per bucket, minimum followed by maximum. The preamble's point count is
the number of buckets in type 1. The bytes use the same vertical scaling
and offset as the existing WAV:DATA? byte format. The last bucket may
contain fewer samples.
```

---

## 3. OpenOSC SCPI Command Table & Dispatcher

- **Command table (engine.cpp + system.cpp + scope.cpp + waveform.cpp + common.cpp + meter.cpp + channel.cpp + generator.cpp + decode.cpp + menu.cpp + settings.cpp + upload.cpp + arbitrary.cpp + tmc.cpp + errors.cpp + header.cpp + parser.cpp)** — each file implements a command subset; dispatch is in `Engine::dispatch()` at **engine.cpp:249-272**.

- **`*IDN?` reply format** — **common.cpp:38-40**:
  ```cpp
  reply("OpenOSC,%s,%s,%s", meterProfile() ? "XDM1041" : "DS1052", backend_.serial(), backend_.version());
  ```

- **`SYST:CAP?` reply** — **system.cpp:52-63**:
  ```cpp
  reply("MODEL=%s,FW=%s,CHAN=2,REC=%lu,GEN=%s,DMM=%u,INTL=%s,PAR=1,UPL=1,INST=1,"
        "DATA=WAVE;ENV;VIEW;MEAS;SPEC;BODE;DEC;CONT;MENU;LOOKS;BODECTL,CAL=ZERO;GAIN%s",
        instrument.model, backend_.version(), static_cast<unsigned long>(scope::RecordDepth::Maximum),
        b.generator == board::GeneratorDriver::Dac ? "DAC" : "SERIAL",
        b.dmmCounts == board::DmmCounts::Counts25000 ? 25000U : 66000U,
        b.selectableInterleave ? "SEL" : b.adcInterleave ? "AUTO" : "NONE",
        b.interleaveControl() ? ";INT" : "");
  ```

- **`SYST:MODE?` values** — **common.cpp:227-235**: returns `"SCOP"`, `"DMM"`, or `"GEN"` (indices 0,1,2 of `InstrumentMode`).

- **USB CDC vs USBTMC setup** — **transport.cpp:43-75** shows two transport modes:
  - USBTMC (interface 0, Bulk-OUT 0x01, Bulk-IN 0x81) with split transactions via `TmcRecovery`
  - USB CDC (interface 1, Bulk-OUT 0x02, Bulk-IN 0x82) as virtual COM port
  - `Engine::Transport::Usb` vs `Engine::Transport::Companion` (engine.hpp)
  - `companionSerial_` flag switches between them (device.cpp:81,125,128,131)

- **"USB Remote" on/off (Settings → Files & USB → USB Remote)** — **setting_paths.cpp:80-81** defines `usb.controller` setting with values `disabled`/`enabled`/`auto` (index 0/1/2); **usb_auto.cpp:5,11-13** applies it at runtime; **properties.cpp:139,260-261,309** shows UI mapping; **i18n/catalog.cpp:310** string `"USB Remote: hold MENU to exit"`.

---

## 4. zoyi_gui/core/scpiclient.cpp — Connect Sequence & Timeouts

**Connect sequence (openPort, scpiclient.cpp:431-527):**
1. `normalizeTarget()` — parse target string (serial, tcp://, ws://, ble://)
2. For **Serial** (default):
   - Set port name, 115200 8N1, no flow control (line 512-516)
   - Open port ReadWrite (line 517-521)
   - `setDataTerminalReady(true)` — assert DTR (line 525)
   - Start `m_dtrTimer` 200 ms (line 526)
   - `afterDtr()` clears input buffer, emits "link up" (line 866-873)
3. For **TCP** (tcp://):
   - `m_sock.connectToHost(host, port)` (line 504)
   - `onSockConnected()`: set LowDelay+KeepAlive, emit "link up", `pump()` (line 529-547)
4. For **WebSocket** (ws://):
   - `connectToHost` → `onSockConnected()` → `sendWsHandshake()` (line 536, 549-588)
   - `handleWsHandshake()` validates HTTP 101 + Sec-WebSocket-Accept (line 591-648)
   - Then `pump()`
5. For **BLE** (ble://):
   - `m_ble->connectTo(bleId, bleName)` (line 482)
   - `onBleConnected()` sets chunk size, emits "link up", `pump()` (line 788-810)

**Timeouts (scpiclient.cpp):**
- `kConnectTimeoutMs = 5000` (line 14) — TCP/WS connect
- `kBleConnectTimeoutMs = 25000` (line 16) — BLE scan+connect+pair+GATT
- `m_timeoutMs = 1500` serial, `4000` TCP/WS, `5000` BLE (lines 509, 499, 469)
- `taskTimeoutMs()` (line 301-306): slow queries (`WAV:FRAM?`, `WAV:VIEW?`, `WAV:ENV?`) get `m_timeoutMs + m_recordWaitMs`; others get `m_timeoutMs`
- `recordWaitMs()` (framepump.cpp:102-106): `1000 + ceil(recMs + max(1000, recMs/4))` where `recMs = min(200000, 10 * m_scal * 1000)`
- `silentLimitMs()` (line 286-299): Serial 260s (kSilentMs), WS 15s (kWirelessSilentMs), BLE 260s or kBleSilentMs depending on slow query in flight
- `kWsPingMs` keepalive ping interval (line 999)
- Resync probe every 3000 ms (line 1395)

---

## 5. zoyi_gui/core/framepump.cpp — Per-Frame Queries (in order)

**Startup (start(), line 142-210):**
1. `TIM:SCAL?` (SScal)
2. Poll loop: `CHAN1:DISP?`, `CHAN2:DISP?`, `CHAN1:SCAL?`, `CHAN2:SCAL?`, `CHAN1:OFFS?`, `CHAN2:OFFS?`, `CHAN1:COUP?`, `CHAN2:COUP?`, `CHAN1:PROB?`, `CHAN2:PROB?`, `TRIG:EDGE:SOUR?`, `TRIG:EDGE:SLOP?`, `TRIG:EDGE:LEV?`, `TRIG:EDGE:NREJ?`, `TRIG:SWE?`, `TRIG:POS?`, `ACQ:SRAT?`, `ACQ:MDEP?`, `ACQ:ROLL?`, `SYST:PERF?`, `ACQ:INT?`, `MEAS:FCNT?`, `MEAS:FCNT:QUAL?`, `DISP:SWAP?`, `DISP:CONT? REDUCTION?`
3. Capability probes: `WAV:POIN?`, `SYST:STAL?`, `SYST:BOOT?`, `SYST:CAP?`, `WAV:POIN:MODE?`, `WAV:FRAM?`, `WAV:ENV? 100`, `WAV:MEAS?`
4. `CHAN1:DISP?`, `CHAN2:DISP?` (setup retry armed)

**Running cycle (kickCycle(), line 385-433):**
- If wireless + caps.view + !rolling + running + winCount > effectivePoints + settle==0 + !measDue():
  - `WAV:VIEW? <points>` (CFram, raw=true)
- Else if caps.frame + !rolling:
  - `WAV:SNAP` (if !wireless)
  - `WAV:FRAM?` (CFram, raw=true)
- Else:
  - `WAV:SNAP`
  - `WAV:SEQ?` (SSeq)

**Per-channel read (readChannel(), line 1269-1297):**
- `WAV:SOUR CHANn` (if source changed)
- `WAV:PRE?` (CPre) — unless cached
- `WAV:DATA?` (CData, raw=true)

**Window update (sendWindow(), line 280-337):**
- Optional leading `TIM:SCAL`/`TIM:OFFS` set
- `WAV:STAR <start>`
- `WAV:STOP <stop>`
- Optional record check: `WAV:POIN 0`, `WAV:PRE?` (SRec)
- `WAV:POIN <poin>` (0 or capped points)
- `WAV:STAR?` (SWin barrier)

**Record fetch (startRecordFetch(), line 1643-1707):**
- Overview (env): `WAV:ENV? 400` (KEnv)
- Or deep: `WAV:SNAP`, `WAV:SEQ?` (KSeq) → per-channel `WAV:SOUR`, `WAV:STAR 1`, `WAV:STOP recN`, `WAV:POIN 0`, `WAV:PRE?` (KPre), `WAV:DATA?` (KData)

**Periodic (frameDone → pollTick, line 1305-1436):**
- `TRIG:STAT?` (RStat) every ~250/300ms
- Poll round-robin: one state query per frame gap (CHAN*:DISP/SCAL/OFFS/COUP/PROB, TRIG:*, ACQ:*, MEAS:*, DISP:*)
- Measurements (if caps.meas + settled): `WAV:MEAS?` (CMeas) per channel

**Horizontal refresh (refreshHoriz(), line 1438-1451):**
- `TIM:SCAL?` (RScal), `TRIG:POS?` (RPos), `TRIG:STAT?` (RStat) every 1.5s (3s wireless)

---

## 6. zoyi_gui/core/decode*.h — Decoders Summary

| Decoder | File | Input (function signature) |
|---|---|---|
| UART / RS-232 / RS-485 | decode_uart.h:26 | `decodeUart(const Line &line, double dt, const UartOptions &o, Result &out)` |
| I2C | decode_i2c.h:19 | `decodeI2c(const Line &scl, const Line &sda, double dt, Result &out)` |
| SPI | decode_spi.h:21 | `decodeSpi(const Line &clk, const Line &data, double dt, const SpiOptions &o, Result &out)` |
| CAN / CAN FD | decode_can.h:70 | `decodeCan(const Line &line, double dt, const CanOptions &o, Result &out)` |
| LIN | decode_lin.h:80 | `decodeLin(const Line &line, double dt, const LinOptions &o, Result &out)` |
| DMX512 | decode_dmx.h:42 | `decodeDmx(const Line &line, double dt, const DmxOptions &o, Result &out)` |
| Modbus RTU | decode_modbus.h:82 | `decodeModbus(const Line &line, double dt, const ModbusOptions &o, Result &out)` |
| 1-Wire | decode_onewire.h:88 | `decodeOneWire(const Line &dq, double dt, Result &out)` |
| IR (NEC/RC-5) | decode_ir.h:84 | `decodeIr(const Line &line, double dt, Result &out)` |
| MDIO | decode_mdio.h:96 | `decodeMdio(const Line &mdc, const Line &mdio, double dt, const MdioOptions &o, Result &out)` |
| WS2812 | decode_ws2812.h:70 | `decodeWs2812(const Line &line, double dt, const Ws2812Options &o, Result &out)` |

All decoders take a `Line` (digitized signal: initial level + edges + sample count), `dt` (seconds per sample), protocol-specific `Options`, and write to a `Result` (protocol string, t0, dt, events[], bytes[], notes[], text function). The `Line` is produced by `digitize()` (decode.h:44) from raw voltage samples + threshold/hysteresis/invert.