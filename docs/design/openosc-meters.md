# ZOYI ZT702S / ZT703S / ZT706S with OpenOSC (plan, for the owner)

Owner 2026-12-11: "een plan om deze 3 meters te ondersteunen met dezelfde UIX insteek en gedachte die
zoyi_gui heeft. functionaliteit dus." USB only, through the agent; the protocol decoders are in.
Lane `openosc` in atlas (journal:openosc:0002).

## References

| What | Reference | Licence | Pin |
|---|---|---|---|
| The wire: every byte to and from the meter | OpenOSC firmware, `reference/OpenOSC/docs/SCPI_DESKTOP.md` and `src/scpi/*` | GPL-3.0 | `reference/OpenOSC` v0.23.20 `545d809` |
| ZT702S wire (one input, AT32) | OpenOSC-ZT702S | GPL-3.0 | `reference/OpenOSC-ZT702S` v0.23.20-702s `ae858bb` |
| What the app does and how it feels; the PC-side protocol decoders | zoyi_gui | MIT | `reference/zoyi_gui` v0.1.21 `cfb0c0d` |

The owner chose this split (2026-12-11). zoyi_gui is read for the wire only to understand OpenOSC, never
to add own timing; where zoyi_gui's link handling is the only working example of a firmware rule (the
DTR start, the slow-query wait), the rule is cited from OpenOSC and zoyi_gui is named as the example.

Map of both, quote-backed: `docs/notes/openosc-scpi-map.md` (ref-scout, checked by hand for the rows
below).

## Facts checked

- USB: VID:PID `0483:572A` (`OpenOSC/src/usb/instrument/descriptors.cpp:8`; zoyi_gui
  `ui/mainwindow.cpp:74-75`). USB CDC (a serial port) and USBTMC; we use CDC.
- The meter talks only with **Settings → Files & USB → USB Remote** on (`setting_paths.cpp:80-81`,
  `usb.controller` disabled/enabled/auto).
- `*IDN?` → `OpenOSC,DS1052|XDM1041,<serial>,<version>` (`src/scpi/common.cpp:40`).
- `SYST:CAP?` → `MODEL=…,FW=…,CHAN=2,REC=…,GEN=DAC|SERIAL|PIN,DMM=9999|25000|66000,INTL=…,…,DATA=WAVE;ENV;VIEW;…`
  (`src/scpi/system.cpp:56`): what this meter serves; the page is built from it.
- `SYST:MODE?` → `SCOP` / `DMM` / `GEN`.
- Waveforms: `WAV:FRAM?` (both channels of one acquisition), `WAV:VIEW?` (min/max of the window),
  `WAV:ENV?` (min/max of the whole record) as IEEE 488.2 blocks, nine-digit size, preamble per channel
  (`SCPI_DESKTOP.md:144-155`).
- A slow query (`WAV:FRAM?` in RUN) may hold its reply until a trigger: zoyi_gui allows up to 260 s
  before it calls a USB link dead (`core/scpiclient.cpp:286-299`).

## What the owner gets (function, as zoyi_gui)

1. **The meter appears by itself.** The agent sees `0483:572A`, asks `*IDN?` and `SYST:CAP?`, and offers
   it in the hub. It never opens another device's port. Unplugged or re-enumerated after a mode change:
   it finds it again (our serial_ports.rs already keeps a device by VID, PID and place).
2. **The page follows the meter's mode** (`SYST:MODE?`): Scope, DMM or Generator. Switching in the hub
   switches the meter.
3. **Scope.** Live view of both channels, an overview strip of the whole record with a box for what is on
   screen, measurements (`WAV:MEAS?`), cursors, Run/Stop, Single, Force, Auto, roll at slow timebases.
4. **The plot is the control.** Wheel = timebase on the meter, drag = pan in the record (running) or
   re-fetch (stopped), drag the trigger tag = trigger level, drag a channel tag = its offset.
5. **Shown at once, then what the meter did.** A change shows immediately; the read-back decides what
   stays; a refused set snaps back and says why (SCPI error).
6. **One layout for all three models.** What a model lacks (ZT702S: CH2, XY, Bode, other generator
   shapes, two-line decoders) stays greyed out with the reason, from `SYST:CAP?`.
7. **DMM.** Reading, range (auto/manual), hold, rel, secondary value, min/max/avg, a trend of the
   reading, logging into a measurement as the MegaCell and RD6006 have.
8. **Generator.** Shape, frequency, amplitude, offset; arbitrary waveform where `GEN=DAC`; ZT702S (`GEN=PIN`) a square only (zoyi_gui `genpanel.cpp:164-167`).
9. **Protocol decoders on the hub**, ported from zoyi_gui (MIT): UART/RS-232/RS-485, I²C, SPI, CAN/CAN FD,
   LIN, DMX512, Modbus RTU, 1-Wire, IR, MDIO, WS2812. Table under the waveform, detail of one frame,
   CSV export. They run on the record the meter sent.
10. **FFT and Bode** where `SYST:CAP?` lists `SPEC` / `BODE`.
11. **Extras.** A screenshot of the meter's own screen, CSV of the frame or the whole record, a view with
    the plot alone, keys (Space run/stop, A single, C centre trigger).
12. **Calibration guide**, as zoyi_gui's wizard, over the meter's own calibration commands (owner
    2026-12-11: "kalibratiegids meteen erbij").
13. **Never undo another program's setting.** `SYST:PAR` is switched off only if we switched it on.

Not in: the Wi-Fi/BLE module (own-soldered ESP32), zoyi_gui's MCP server, firmware update over SCPI (owner
2026-12-11: "firmware-updates niet").

## How it fits Maker Connect

- **Agent:** a new device kind (driver `openosc.meter`), on the existing SCPI port
  (`crates/engine/src/ports/pyvisa`, serial session). The meter link (DTR, settle, flush, slow-query
  wait) follows OpenOSC with zoyi_gui as the example.
- **SDK extension:** a new part for the type, its `*IDN?`/`SYST:CAP?` in INFO, the mode and DMM reading in
  telemetry, sets through `SET_VALUE`. Written by me in the main chat (memory sdk-extension-rules), owner
  approves the text.
- **Live waveforms** do not fit telemetry. As the live camera view: the hub opens a stream to the agent
  while somebody watches (the one exception to "the device dials the hub", design
  prusa-sdk-extension.md "Live view"). The agent forwards the meter's blocks; the hub draws them.
- **Hub:** a machine page per meter (Scope / DMM / Generator), the decoders in JS on the page.

## Steps, smallest first

| # | Step | Needs a meter | Est. (session h) |
|---|---|---|---|
| 1 | Audit table of the wire we use (`docs/audits/openosc.md`, checker) | no | 2 |
| 2 | Agent: find the meter (VID:PID), `*IDN?`, `SYST:CAP?`, `SYST:MODE?`; shows in the hub with its identity | yes | 2 |
| 3 | SDK part: type, INFO, telemetry, SET_VALUE (owner ok on the text) | no | 1 |
| 4 | DMM page: reading, range, hold, rel, stats, trend, logging | yes | 3 |
| 5 | Generator page | yes | 1.5 |
| 6 | Live link for waveforms (hub ↔ agent stream while watched) | yes | 3 |
| 7 | Scope page: plot, overview strip, measurements, cursors, run/stop; the plot as control (7b: the overview strip's record; pan by drag and rolling still open) | yes | 5 |
| 8 | Decoders ported (11), table, detail, CSV; each against zoyi_gui's own output on the same record | no (recorded records) | 6 |
| 9 | FFT/Bode, screenshot, CSV, clean view, keys | yes | 2 |
| 10 | Calibration guide (wire from OpenOSC, flow from zoyi_gui) | yes | not estimated until the wire is mapped |
| 11 | Greyed-out per model; each step is built for all three (owner 2026-12-11: "bouw gewoon support voor alle 3") | per model | 1 |

Steps 1, 3 and 8 can start without a meter; the rest needs one on the agent.

## Open for the owner

None.
