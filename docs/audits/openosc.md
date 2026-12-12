# Audit: ZOYI ZT702S / ZT703S / ZT706S on OpenOSC (agent, USB CDC; plan docs/design/openosc-meters.md)

Reference (owner, 2026-12-11): the meter's own firmware.
- ZT703S, ZT706S: OpenOSC v0.23.20 (`545d809`, bve/OpenOSC, GPL-3.0), `reference/OpenOSC`.
- ZT702S: OpenOSC-ZT702S v0.23.20-702s (`ae858bb`, bve/OpenOSC-ZT702S, GPL-3.0), `reference/OpenOSC-ZT702S`.
What the app sends, and when: zoyi_gui v0.1.21 (`cfb0c0d`, MIT), `reference/zoyi_gui`.

Checker: `scripts/openosc-audit-check.py`. It compiles the firmware's own SCPI engine (`src/scpi/*.cpp` and
the sources it links, unchanged but for the `.scpi_measure` section attribute Mach-O refuses) once per board
(`-DOPENOSC_BOARD=702|703|706`) behind `scripts/openosc-audit/harness.cpp`, a `scpi::Backend` with fixed
values and no hardware (serial `SERIAL`, version `VERSION`, no frame, no DMM reading). It sends every query
zoyi_gui names as a string literal, each followed by `SYST:ERR?`, plus the identity scenario, and compares the
firmware's replies with `scripts/openosc-audit/expected.json`, which our port's tests will be held to.
No meter was used: nothing here was tried on a real one.

## Scenarios

| Scenario | Reference | Ours | Result |
|---|---|---|---|
| Identity: `*IDN?`, `SYST:CAP?`, `SYST:MODE` round trip, `*IDN?` per profile | firmware, 3 boards | `crates/engine/src/ports/openosc.rs` sends `*IDN?`, `SYST:MODE?`, `SYST:CAP?` (test `the_three_queries_in_order_each_with_lf`, the firmware's ZT703S answers) | sent bytes identical to zoyi_gui's order; answers taken as read |
| 52 zoyi_gui queries, each with `SYST:ERR?` | firmware, 3 boards | port not written yet | reference recorded |
| Scope while watched (part 16, step 6): `*CLS`, `CHANn:DISP?`, setup, window, `WAV:SNAP` + `WAV:FRAM?` | zoyi_gui `framepump.cpp` (`start`, `sendSetup`, `computeScreenWindow`, `sendWindow`, `kickCycle`) | `crates/engine/src/ports/openosc/scope.rs` (test `start_setup_window_then_the_first_frame`, the firmware's ZT703S answers for `CHANn:DISP?`, `TIM:SCAL?`, `TRIG:POS?`, `TRIG:STAT?`) | sent bytes in zoyi_gui's order; the preamble and frame in the test are ours (the harness has no frame) |
| Scope state, measurements and sets (part 16, step 7): `pollTick`'s queries, `WAV:MEAS?` after a thinned frame, `setChannelValue`, `setTriggerValue`, `TIM:SCAL`, `TRIG:POS`, `RUN`/`STOP`, `SING`, `TFOR`, `AUT`, `TIM:OFFS 0` with their read-backs | zoyi_gui `framepump.cpp:1408-1426`, `:1788-1840`, `:2114-2124`, `:2137-2198`, `:2302-2358`, `mainwindow.cpp:120-124` | `crates/engine/src/ports/openosc/scope.rs` (tests `a_trigger_source_set_then_its_read_back_and_the_level`, `a_source_that_is_off_is_not_sent`, `numbers_as_qt_writes_them`, `a_thinned_frame_is_seen_in_its_preamble`) | sent bytes in zoyi_gui's order and Qt's number form; the answers in the tests are ours (the harness has no frame) |
| The whole held record after a stop (part 16, step 8): `WAV:SNAP`, `WAV:SEQ?`, per shown channel `WAV:SOUR`, `WAV:STAR 1`, `WAV:STOP <recN>`, `WAV:POIN 0`, `WAV:PRE?`, `WAV:DATA?`; then idle; `ACQ:MDEP <n>` | zoyi_gui `framepump.cpp:607-647`, `:1699-1706`, `:1771-1781`, `decoderpanel.cpp:393-398` | `crates/engine/src/ports/openosc/scope.rs` (tests `stopped_the_whole_record_per_channel_then_idle`, `no_sequence_number_keeps_the_fetch_due`) | sent bytes in zoyi_gui's order; the answers in the tests are ours (the harness has no frame) |
| FFT, Bode and screenshot (part 16, step 9): `WAV:SPEC?` every 250 ms in the FFT view; `BODE:STAT?` every second tick and `BODE:DATA?` when `sweep,measured` changed; `BODE:CONT:OPT? <row>` with its next pages and `BODE:CONT? <row>` per setup row; `BODE:CONT <row>,<i>`, `BODE:ACT <a>`; `DISP:DATA?` on request | zoyi_gui `analysispanel.cpp:476-486`, `:488-560`, `:562-594`, `mainwindow.cpp:132-133` | `crates/engine/src/ports/openosc/scope.rs` (tests `fft_view_asks_the_spectrum_and_hands_it_out`, `bode_data_only_when_the_sweep_moved`, `bode_setup_options_page_by_page`, `bode_commands_as_zoyi_gui`, `a_screenshot_is_the_display_block`) | sent bytes in zoyi_gui's order; the answers in the tests are ours (the harness has no spectrum or sweep) |
| Calibration guide (part 16, step 10): `SYST:CAL:STAT?` baseline, 400 ms later `WAV:SNAP` and `SYST:CAL:ZERO HARD`/`SOFT`, `SYST:CAL:GAIN <ch>,<V/div>,<ref>` or `SYST:CAL:INT`, then `SYST:CAL:STAT?` every 700 ms with frames stopped; `SYST:CAL:GAIN:PROC`, `:SAVE`, `SYST:CAL:ABOR`; `ACQ:INT?`, `OUTP?`; `WAV:SNAP` + `ACQ:INT <v>`; `ACQ:INT:STAT?` every 700 ms; `OUTP ON`/`OFF` | zoyi_gui `calwizard.cpp:333-346`, `:410`, `:928-971`, `:1007-1038`, `:1065-1115` | `crates/engine/src/ports/openosc/scope.rs` (tests `a_gain_run_baseline_then_snap_and_the_command_then_polls`, `calibration_commands_as_zoyi_gui`, `interleave_snap_then_set_and_frames_again`) | sent bytes in zoyi_gui's order; the answers in the tests are ours (the harness has no calibration backend) |
| Overview strip (part 16, step 7b): due at start, on a new `seq` 500 ms or more after the last, a record change, a channel on/off, a wheel step, 400 ms after a channel/trigger/position/centre set or a position moved on the meter; then nothing when the window holds the record within 1 %, else `WAV:ENV? 400` where `DATA` lists `ENV`, else per shown channel `WAV:SOUR CHANn`, `WAV:STAR 1`, `WAV:STOP <recN>`, `WAV:POIN 0`, `WAV:DATA?` without `WAV:SNAP`/`WAV:PRE?`; then the screen window; an empty or bad `ENV` block keeps it due | zoyi_gui `framepump.cpp:47-52`, `:170`, `:597-598`, `:733`, `:1199-1205`, `:1235-1266`, `:1368-1391`, `:1536-1537`, `:1643-1697`, `:1787`, `:1906-1913`, `:2195`, `:2359`, `:2370` | `crates/engine/src/ports/openosc/scope.rs` (tests `start_setup_window_then_the_first_frame`, `overview_without_env_reads_the_leased_record_per_channel`, `overview_not_fetched_when_the_window_holds_the_record`, `a_bad_env_block_keeps_the_overview_due`, `a_new_capture_after_500_ms_fetches_the_overview`) | sent bytes in zoyi_gui's order; the `ENV` answers in the tests are ours (no harness run of `WAV:ENV?`); the wheel step's fetch comes on its read-back, not after zoyi_gui's `m_settle` window check |
| Pan by drag (part 16, step 7c): running, `scope_shift` moves only the window, `WAV:STAR`, `WAV:STOP`, `WAV:POIN`, `WAV:STAR?`, the start shifted by the shift in samples and kept inside the record; no `TIM:OFFS`/`TRIG:POS`; nothing while stopped; the shift back to 0 on `scope_center` and on RUN after a stop | zoyi_gui `framepump.cpp:356-383`, `:1540-1550`, `:1607-1617`, `:1637`, `:1815` | `crates/engine/src/ports/openosc/scope.rs` (tests `a_shift_moves_only_the_window_inside_the_record`, `run_after_a_stop_starts_on_the_device_screen`) | sent bytes in zoyi_gui's order; the page's drag (80 ms, release) and the stopped pan in the held record are the page's, not tested against zoyi_gui |
| Protocol decoders: UART, I2C, SPI, CAN, LIN, DMX512, Modbus RTU, 1-Wire, MDIO, WS2812, IR on the held record | zoyi_gui `core/decode*.cpp` and their `tests/decode_*_test.cpp` (167 tests) | `crates/hub/src/pages/decode/` run by `check.js` (hub test `the_protocol_decoders_on_known_signals`): the same 167 tests | identical results on every test; CAN's BRS shift order with a stable sort differs only for two shifts equally far from the one tried, not checked |

Per board, from the reference's own replies (`expected.json`):
- `SYST:CAP?`: ZT702S `CHAN=1`, `GEN=PIN` (a square from a timer pin, since v0.23.19-702s), `DMM=9999`, `INTL=NONE`, no `BODE`/`BODECTL`/`INT`; ZT703S `GEN=DAC`,
  `DMM=25000`, `INTL=SEL`; ZT706S `GEN=SERIAL`, `DMM=66000`, `INTL=AUTO`.
- `CHAN2:DISP?`: ZT702S `0`, others `1`.
- `SOUR:LEV:HIGH?`, `:LOW?`, `:PATH?`, `:PROF?`, `SOUR:SQU:DRIV?`: ZT703S answers; ZT702S and ZT706S `-241`.

## Not covered

- The scope's running overview (`WAV:ENV? 400`), rolling and `WAV:SEQ?` per channel (zoyi_gui
  `startRecordFetch(false)`, `rolling()`): not sent yet. The decoder panel (`ui/decoderpanel.cpp`, ported in
  `crates/hub/src/pages/decode/panel.js`): checked by hand on a drawn UART record, no test. The page's wheel (`TIM:SCAL`) and tag drags (`CHANn:OFFS`, `TRIG:EDGE:LEV`) send step 7's sets; checked by hand on a drawn frame, no test. The page's FFT and Bode plots (`showSpectrum`, `showBode`, `AnalysisPlot::paintEvent`), the screenshot as PNG (`saveScreenshot`), the CSV (`saveCsv`, its number form checked against C's `%g`) and clean view (F11, `mainwindow.cpp:488-503`) in `crates/hub/src/pages/meter_page.rs`: no test against zoyi_gui's output. The guide's steps, checks and summary (`crates/hub/src/pages/calwizard.js`, port of `calwizard.cpp`): no test; the interleave check takes even and odd by the window's own index, not the record's (zoyi_gui `:694-707`).
- Per model on the page (`applyBoard`, `mainwindow.cpp:1417-1429`; `setGenerator`, `genpanel.cpp:162-167`; `setChannels`, `decoderpanel.cpp:681-691`): CH2, Bode and the other generator shapes greyed out with zoyi_gui's reason from `SYST:CAP?`: not checked, no test.
- Waveform queries (`WAV:DATA?`, `WAV:FRAM?`, `WAV:ENV?`, `WAV:VIEW?`, `WAV:MEAS?`, `WAV:PRE?`, `WAV:SEQ?`):
  the harness has no frame, so they reply nothing. Needs a recorded frame in the harness.
- The page's measurements of a whole frame (zoyi_gui `measure.cpp`, ported in `crates/hub/src/pages/measure.js`): checked on known signals (`measure.check.js`), not against zoyi_gui's own output on the same record.
- DMM readings and `SYST:DMM:*` queries (`-113` without a meter profile reading).
- Calibration (`SYST:CAL:*`): the harness has no calibration backend (`SYST:CAL:STAT?` `-230`).
- The link itself: USB enumeration, DTR, settle and flush, the slow-query wait (`docs/notes/openosc-scpi-map.md`).
- Sets (commands without `?`): only `SYST:MODE` so far.
