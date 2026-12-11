# OpenOSC / ZOYI USB CDC Serial Link — Reference Brief

## Approved Reference Trees & Commits

- **zoyi_gui** (host/client): `reference/zoyi_gui` @ **cfb0c0dca71d66a2c3b02c8cf8800a7212909b33** (Version 0.1.21)
  - Core file: `core/scpiclient.cpp` (lines 1–1525)
  - Port detection: `ui/mainwindow.cpp` (lines 75–76, 842–848)
- **OpenOSC** (firmware/device): `reference/OpenOSC` @ **545d8093eb2fbdc355fc5f643b5749fae374ac68** (0.23.20 pre-release)
  - USB device stack: `src/usb/instrument/` (class.cpp, device.cpp, transport.cpp, descriptors.cpp)
  - SCPI MODE command: `src/scpi/common.cpp` (lines 185–195)
  - Mode change → USB profile change: `src/application/data_actions.cpp` (lines 78–107)
  - USB descriptors (VID/PID): `src/usb/instrument/descriptors.cpp` (line 8)

---

## A. zoyi_gui — Opening the Serial Port (CDC)

### Port Detection (VID:PID)
- **VID:PID**: `0x0483:0x572A` (STMicro CDC) — `reference/zoyi_gui/ui/mainwindow.cpp:75-76`
- Enumeration: `QSerialPortInfo::availablePorts()` filtered by `vendorIdentifier() == kZoyiVid && productIdentifier() == kZoyiPid` — `mainwindow.cpp:842-848`

### Serial Port Parameters (scpiclient.cpp:508-527)
```cpp
m_port.setPortName(target);
m_port.setBaudRate(QSerialPort::Baud115200);  // 115200
m_port.setDataBits(QSerialPort::Data8);       // 8 data bits
m_port.setParity(QSerialPort::NoParity);      // No parity
m_port.setStopBits(QSerialPort::OneStop);     // 1 stop bit
m_port.setFlowControl(QSerialPort::NoFlowControl); // No flow control
```

### DTR / RTS / Settle / Flush
- **DTR asserted immediately after open**: `m_port.setDataTerminalReady(true);` — `scpiclient.cpp:525`
- **Settle timer**: 200 ms (`m_dtrTimer.start(200);` — `scpiclient.cpp:526`)
- **Input flush after settle**: In `afterDtr()` (triggered by the 200 ms timer):
  ```cpp
  m_port.clear(QSerialPort::Input);
  emit traffic(QStringLiteral(". link up %1 115200 8N1 DTR").arg(m_port.portName()));
  ```
  — `scpiclient.cpp:870-873`

### First Command Sent
- **No automatic first command on open**. The link is announced (`opened` signal), then `pump()` starts the task queue. The first command depends on the UI/pump (typically `*IDN?`, `SYST:REM?`, `SYST:MODE?` — `mainwindow.cpp:1316-1321`).

### Line Terminators
- **Send**: LF (`'\n'`) appended to every command — `scpiclient.cpp:1121`
  ```cpp
  const QByteArray bytes = (t.cmd + QLatin1Char('\n')).toUtf8();
  ```
- **Receive**: Split on LF (`'\n'`), CR stripped if present — `scpiclient.cpp:1263-1271`
  ```cpp
  const int nl = m_rx.indexOf('\n');
  QByteArray raw = m_rx.left(nl);
  if (raw.endsWith('\r')) raw.chop(1);
  ```

### Per-Query Timeout
- **Ordinary queries**: 1500 ms (`m_timeoutMs = 1500;` — `scpiclient.cpp:509`)
- **Slow queries** (`WAV:FRAM?`, `WAV:VIEW?`, `WAV:ENV?`): Extra wait up to 255 s via `m_recordWaitMs` — `scpiclient.cpp:301-306`
  ```cpp
  int ScpiClient::taskTimeoutMs(const Task &t) const {
      if (isSlowQueryCmd(t.cmd))
          return m_timeoutMs + m_recordWaitMs;
      return m_timeoutMs;
  }
  ```

### On Close (scpiclient.cpp:336-366, 876-899)
- `closeTransport()`:
  - Stops all timers
  - `m_port.close()` (serial)
  - `m_sock.abort()` (TCP/WebSocket)
  - **No DTR de-assert**, **no `SYST:REM OFF`** sent
- `closePort()`:
  - Clears all queues (`m_queue`, `m_pumpQ`, `m_inflight`, `m_rx`)
  - Calls `closeTransport()`
  - Emits `closed()`

### Re-find After SYST:MODE Switch (Re-enumeration)
- **SYST:MODE** causes the meter to restart its USB link — `mainwindow.cpp:188-189, 754-757`
- zoyi_gui detects loss via:
  1. `writeFailed()`: stale handle fails writes — `scpiclient.cpp:927-942`
  2. `portListed()`: old port name no longer in `QSerialPortInfo::availablePorts()` — `scpiclient.cpp:954-968`
- On link loss: `linkLost()` → `closePort()` → auto-reconnect scans for VID:PID again — `mainwindow.cpp:832-868`

---

## B. OpenOSC Firmware — CDC Endpoint Requirements

### USB Descriptors (VID/PID)
- **VID:PID**: `0x0483:0x572A` (shared with Recovery) — `descriptors.cpp:8`
  ```cpp
  uint8_t deviceDescriptor[] = {18,1,0,2,0xef,2,1,64,0x83,4,0x2a,0x57,0,2,1,2,3,1};
  //                                                           ^^^^ ^^^^  VID=0x0483, PID=0x572A
  ```

### CDC Line Coding (Default, from instrument_class.hpp:20)
```cpp
alignas(4) uint8_t lineCoding[64] = {0x00,0xc2,0x01,0,0,0,8,0};
```
Decoded (little-endian):
- **Baud**: `0x0001c200` = 115200
- **Stop bits**: `0x00` = 1 stop bit
- **Parity**: `0x00` = None
- **Data bits**: `0x08` = 8

**Baud rate is ignored by the CDC ACM endpoint** — the USB CDC serial emulation does not use the baud value for timing; it is a USB bulk endpoint. The host may set any baud via `SET_LINE_CODING`; the device accepts it but does not constrain the USB transfer rate.

### DTR Handling (class.cpp:29-36, 86-88)
- **SET_CONTROL_LINE_STATE** (request 0x22 on CDC interface 1):
  ```cpp
  if (r->bRequest == 0x22 && r->bmRequest == 0x21 && !r->wLength) {
      const bool dtr = r->wValue & 1;
      if (dtr != instrument.dtr) resetSerialSession();
      instrument.dtr = dtr;
      return USBD_OK;
  }
  ```
- **DTR assertion** triggers `resetSerialSession()`:
  - Sets `clearMask |= 2` (marks CDC pipe for reset)
  - Re-arms receive on pipe 1 (Bulk-OUT EP3) — **does not flush RX FIFO** (comment: "Flushing OUT3 flushes the shared RX FIFO during this very EP0 SETUP transaction and disturbs TMC")
- **RTS**: Not handled (no code for bit 1 of `wValue`)

### Line Terminator on Device Side
- **Not explicitly specified in firmware**. The SCPI engine (`scpi::Engine`) parses text lines; the transport feeds bytes one by one via `consume()` (`instrument_class.hpp:39-48`). The SCPI parser expects LF-terminated commands (standard SCPI).

### SYST:MODE → USB Profile Change (Re-enumeration)
- **SCPI command**: `SYST:MODE <SCOPe|DMM|GENerator>` — `common.cpp:225-235`
  ```cpp
  else if (match("SYSTem:MODE")) {
      // The MODE screen; a different measurement reconnects USB and keeps wireless SCPI open.
      if (c.query) reply("%s", names[unsigned(backend_.screen())]);
      else { ... if (!backend_.screen(MeasurementMode(mode))) error(-221); }
  }
  ```
- **Effect**: `ApplicationController::selectMode()` calls `usb_->profileChanged(now)` — `data_actions.cpp:93`
  ```cpp
  if (previousMeasurement != data_.measurementMode() && usb_) usb_->profileChanged(now);
  ```
- **profileChanged()** (instrument_usb.hpp:59):
  ```cpp
  void profileChanged(uint32_t now) { stop(); reattach(now); }
  ```
- **stop()** → `release(true)` → `USBD_DeInit()` + `UsbCore::powerOff()` (OTG core reset, PHY off, clock stopped, NVIC disabled) — `instrument_usb.cpp:65-69, 70-82`
- **reattach()** → `attach_.request()` → `connect()` → `HAL_PCD_DevDisconnect()` + 10 ms delay + `HAL_PCD_DevConnect()` — `instrument_usb.cpp:30-41`
- **Result**: Full USB disconnect + re-enumeration with new product string (per-mode: "ZOYI ZT703S", "ZOYI ZT706S", etc.) — `descriptors.cpp:15`
  ```cpp
  uint8_t *product(...) { return string(openosc::board::Current::InstrumentProduct, size); }
  ```

### "USB Remote" Setting (USB Controller Enable/Disable)
- **Controlled by**: `InstrumentUsb::enable(bool on, uint32_t now)` — `instrument_usb.hpp:30-35`
  ```cpp
  void enable(bool on, uint32_t now) {
      if (on == enabled_) return;
      enabled_ = on;
      if (!on) stop();
      else reattach(now);
  }
  ```
- **When OFF**: `stop()` → full USB de-init + PHY power off. **The CDC port is physically absent from the bus** (D+ released, OTG core reset).
- **When ON** (and clock allows): `reattach()` → full USB init + attach. Device enumerates with USBTMC + CDC ACM interfaces.
- **Not "present but silent"** — the device is electrically detached from USB when disabled.

---

## Edge Cases & Unknowns

| Item | Status |
|------|--------|
| RTS handling on firmware side | **Not present in reference — do NOT invent** (no code for RTS in `class.cpp`) |
| Baud rate change via SET_LINE_CODING | Accepted but **ignored for USB transfer rate** (CDC ACM is bulk endpoints) |
| DTR de-assert on host close | **Not done by zoyi_gui** (`closeTransport()` only calls `m_port.close()`) |
| SYST:REM OFF on close | **Not sent by zoyi_gui** |
| Exact USB re-enumeration timing | 10 ms detach delay (`Board::delay(10)` in `connect()`), then host-driven enumeration |
| Wireless SCPI during SYST:MODE | Kept open (comment: "keeps wireless SCPI open") — `common.cpp:226` |
| CDC endpoint max packet size | 64 bytes (Bulk endpoints, `class.cpp:39`) |

---

Note (checked by hand): `m_timeoutMs = 1500` (`scpiclient.cpp:509`) is the USB/serial value; BLE 5000 (`:469`) and Wi-Fi 4000 (`:499`) are not ours.
