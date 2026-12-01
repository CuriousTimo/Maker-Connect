# MK3 port (PrusaLink): working notes for the handover

Kept up to date while the MK3 port (#79, the D-H issues) is being built. Read this together with
`docs/handoff.md` and the plan `docs/archive/plans/mk3-port-plan.md` (section order in its §4).
Newest session first.

## Session 2026-12-01 (second MacBook, the home AI off)

### Handover in short (read this first)

**State at the end of 2026-12-01.** Sections D to K of the plan are ported
(`crates/engine/src/ports/prusalink/`, and the SDK's `Printer` in
`crates/connect-sdk/src/printer.rs`), including `prusa_link.py` (J1+J2) and PrusaLink's own
`LCDPrinter` (`link_lcd_printer.rs`). The MK3 talks the Prusa Connect printer protocol to the
hub itself (decision of 2026-11-20; option 3 of plan §7 was taken back, choice 51). Everything is
pushed to `origin/main`.

**Proven identical to PrusaLink** (comparison drivers, Linux, CPython 3.13, each checked to fail
on a changed driver; `docs/audits/prusalink-port.md`, section "D to K"):

| Section | Driver | Cases |
|---|---|---|
| D (#246) `serial_adapter` | `driver_serial_adapter.py` | 32 |
| E (#247) `job`, `state_manager` | `driver_job.py`, `driver_state_manager.py` | 8, 10 |
| E2 (#249) `sd_card` | `driver_sd_card.py` | 6 |
| F2 (#250) `special_commands`, `mmu_observer`, `telemetry_passer` | `driver_f2.py` | 6 |
| F1 (#251) `printer_polling`, `auto_telemetry`, `print_stat_doubler`, `keepalive` | `driver_f1.py` | 7 |

Each driver records every step as a copy (`json.loads(json.dumps(...))`): PrusaLink's own dicts
change in place later. Printer lines come from PrusaLink's `tests/test_regular_expressions.py`.

**Tests.** macOS `ports::prusalink` 520 and the SDK 152; Linux 534 (1 ignored, flaky as
PrusaLink's own); the agent 60; `scripts/quick-check.sh` passes. Run the comparisons with
`scripts/linux-test.sh ports::prusalink::` (on macOS they are skipped: no
`reference/.venv-prusalink` here).

**Next, in this order:**
1. Comparison drivers for the rest of the owner's list, the same way (a `driver_*.py` + a
   `compare::identical_to_prusalink` test): **G1** (#248, the SDK `Printer`), G2 (#252), I
   (#253), H1 (#254), H2 (#255, `file_printer`), J1/J2 (#256, #257, `prusa_link.rs`), K (#258),
   and L (`link_lcd_printer`). The pattern to copy: `printer_polling/tests.rs` + `driver_f1.py`.
2. The agent starting a `PrusaLink` for an MK3 (`Config`/`Settings` with the hub as Connect
   server, registration, `stop()`): nothing built or decided (choice 65). One MK3 per agent
   process (choice 64). Marlin and Prusa become separate modules in the agent (choice 74).
3. The harness against the fake MK3S (`scripts/mk3-harness/`), then a real print on the AtomX MK3.
4. Small: CPython 3.13's exact `TypeError` text of `Path()` for a non-str `path`
   (`my_printer.rs`, choice 76); `scripts/quote-check.py` over the MK3 modules' comments (195
   quotes without their source file named; 185 checked letter for letter).

**Waiting for the owner:** approval of the differences of D to K (each module's header);
whether quote-check must pass on ported code.
**Out of scope for now** (owner): pyric and WiringPi, the MK3 on a Pi Zero W only (choice 76).
**Tools on this MacBook:** see "Tools on this MacBook" below (zig, the SDK symlink for
`scripts/linux-test.sh`).

### How the owner wanted it done today

- The owner: "Zoveel mogelijk code geport eerst": port first, prove later. While porting only `cargo check`
  (macOS and Linux) runs, of the code and of the ported tests. The tests themselves, the audits,
  the Python comparison drivers, the `on-track` watchdog and `scripts/quick-check.sh` are left for
  one batch later (see "Deferred" below).
- One local commit per section; nothing pushed (this MacBook is a guest of the home dev).

### Done (commits)

| Commit | Section | What |
|---|---|---|
| `c5e05f6` | D (#246) | `serial_adapter.rs`; `Serial` usable from two threads |
| `601324d` | E (#247) | `job.rs`, `state_manager.rs` |
| `a6d1a3e` | G1 (#248) | the SDK `Printer` (then with option 3) |
| `76de348` | E2 (#249) | `sd_card.rs` |
| `c1be239` | F2 (#250) | `telemetry_passer.rs`, `mmu_observer.rs`, `special_commands.rs` |
| `2117088` | F1 (#251) | `printer_polling.rs`, `auto_telemetry.rs`, `keepalive.rs`, `print_stat_doubler.rs` |
| `c84a6e3` | G2 (#252) | `my_printer.rs` (MyPrinter, CommandHandler) |
| `192fffd` | I (#253) | `controls.rs` |
| `f70a3b1` | H1 (#254) | `command.rs`, `command_handlers.rs` |
| `f0b786c` | H2 (#255) | `file_printer.rs`, `link_print_stats.rs`, `storage.rs` |
| `6f5273f` | K (#258) | `ip_updater.rs` |
| `94788cd` | J1 part 1 | the SDK `Printer`'s Connect link back (decision of 2026-11-20) |
| `f5be32b` | L (in J1) | `link_lcd_printer.rs`, `test_carousel.py` |
| `810057d` | J1+J2 (#256, #257) | `prusa_link.rs` |
| `6d17e06`, `b39e2b4` | tests | the tests run on macOS and Linux, fixes (choices 66 to 68) |
| `53a9d95` | audit | `prusalink-port.md` section D to K; quote-check findings |
| `09687e3` | fill-ins | own fill-ins taken out (choices 69 to 71) |
| `f756f79`, `522add1` | on-track | the watchdog's fixes (choices 72, 75) |
| `caf777b`, `ac2fb97`, `5619024` | owner-proxy | verdicts agreed by the owner (choice 76) |

### Choices made (each one is also written in the module's header)

1. **`Serial` from two threads** (`serial.rs`): `fd`, the read buffer and `dtr` each behind their
   own lock, and every method takes `&self`. PrusaLink reads (`_read_continually`) and writes
   (`write`) on one `Serial` object at the same time; a single `Mutex<Serial>` would make a write
   wait for up to a 2 s `readline`. That would be a timing change on the wire.
2. **`SerialAdapterData.ports` / `using_port` hold `Shared<Port>`**: in PrusaLink the detection
   thread changes the same `Port` object that sits in `data.ports` (the web page sees "Waiting
   for printer to boot" during the 8 s). `SerialAdapterData` lost `PartialEq` for it.
3. **`JobData.selected_file_size` is `Option<serde_json::Value>`**: pydantic says `Optional[str]`,
   but `job.py` assigns ints (`:196`, `:257`) and pydantic v1 does not check assignments. So the
   field holds a str or an int, as in PrusaLink.
4. **Seams for what PrusaLink's tests patch**: `serial_adapter::Env` (Serial, Thread, sleep, time,
   glob, realpath, readlink, Path.resolve, get_usb_printers, wiringpi) and `state_manager::Env`
   (Timer, Thread, monotonic, ERROR_REASON_TIMEOUT). `Real` makes the real calls.
5. **`JobPrinter`** (`job.rs`): what `Job` uses of the SDK's `Printer` (`fs.get`, `mbl`). The
   `Printer` itself is section G1 (#248); it should implement this trait then.
6. **The model is `Shared<Model>`** for `Job` and `StateManager` (they read other modules' data
   when a method runs). `SerialAdapter::new` takes `&Shared<Model>` too, for one way.
7. **Signals**: a receiver gets the keyword arguments, not the sender (`Signal<()>`,
   `Signal<Option<i64>>`, `Signal<StateChanged>`); the owner of the module already holds the sender.
8. **Handlers hold the state manager weakly** (`Weak`), the source's bound methods strongly; the
   same while the state manager lives, and no reference cycle.
9. **`wiringpi`**: the agent has none, so `Real::wiringpi()` is `None` (PrusaLink's "WiringPi
   missing" branch). The calls are ported for a test's fake.
10. **`SERIAL` and `HW` in the tests are real `Condition`s**, not mocks. Setting `SERIAL` back to
    OK runs the fixed handler the state manager registered, so `test_link_error_resolved` and
    `test_error_and_resolution` check the same thing in a slightly different order (written in the
    tests).
11. **Not covered** (written in the modules): logging (kept as comments), `prctl_name`,
    `except UnicodeDecodeError` (cp437 decodes every byte), `glob`/`realpath` beyond what
    `_reopen` uses.

### G1 (#248): the SDK `Printer`, choices

12. *(Taken back in J1 part 1, choice 51.)* **Option 3** (owner, 2026-12-01): `event_cb` and `telemetry` without their token checks
    (differences 1 and 2 in `printer.rs`). The Connect link is not ported: server, token,
    `requests` session, `register`, `loop`/`loop_step`, the WebSocket, the camera controller
    (difference 3). `make_headers` stays for the download manager, without `Token`.
13. *(Taken back with option 3, choice 51: `start_connect_download` is fully ported.)*
    **`start_connect_download`** fails with the source's own `RuntimeError("Printer.server must
    be set!")`: there is no Connect server (difference 5).
14. **The queue** is `PrinterQueue` (`put`, `get(timeout)`, `qsize`), the Python `Queue` the top
    edge drains.
15. *(Gone with option 3: the `Printer`'s own `loop` sends over `/p/ws`, choice 51.)* **The sink** (plan §7: the drain thread that turns queued `Telemetry`/`Event`s into engine
    `Event`s) is **not** in G1: it needs the port's top edge and the engine's event table (plan
    §3.1), so it comes with J1 (#256). G1 is the `Printer` side of the seam only. (My choice;
    tell the owner.)
16. **`JobPrinter` is implemented for the SDK `Printer`** (`job.rs`), as planned in choice 5.
17. **Tests**: 18 of `test_printer.py`'s tests ported; commands go through `Command`
    (`check_state`, `accept`, `run`) as `handle_ws_message` does, instead of over a fake
    WebSocket. The others test the Connect link and are listed as not covered in the test file.

### E2 (#249): the SD card, choices

18. **`SDFile`** (`sdk_augmentation/file.py`) is three functions on the SDK `File` in
    `sd_card.rs` (`add_node`, `add_directory`, `add_file`); `node.add(..., **attrs)` is `add`
    then `set_attrs`, the attributes in the call's order.
19. **`SDCardData.files` is `Option<File>`** (was a JSON `Value`): PrusaLink keeps the `SDFile`
    tree object there, and `sd_attached_signal` hands the same object. `dict()` gives its
    `to_dict()`; `SDCardData` lost `PartialEq`. The module data test's case changed with it.
20. **`pathlib.Path`** is a small `PurePath` (POSIX parts, `name`, `parent`, `joinpath`, `str`),
    only what the module uses. **`calendar.timegm`** is computed (days from the civil date).
21. **Tests**: the real helpers (`enqueue_matchable`, `enqueue_list_from_str`,
    `wait_for_instruction`) run on a fake queue that gives each instruction its scripted lines
    and confirms it, where the source patches the helpers. `test_file_tree.py` belongs to the web
    API (`file_tree.py`), not to E2; the `CommandHandler` tests of `test_sdk_augmentation.py`
    come with G2.

### F2 (#250): telemetry passer, MMU observer, special commands, choices

22. **Option 3 again** in `telemetry_passer.rs`: `pass_telemetry` without the
    `Settings.use_connect()` and `is_wizard_needed()` checks (difference 1); `is_initialised`
    and the queue limit (4) stay.
23. **Models and dicts by path**: the source walks pydantic models and dicts with the same
    paths. A `Telemetry` model is handled as its *tree* (`Telemetry::to_tree`/`from_tree`, new in
    `model_classes.rs`: the model's own layout, `slot.slots.N`), dicts as JSON; `_path_to_model`
    is ported as is. `model.latest_telemetry` is written back after each change.
24. **Seams** (as before): `TelemetryPrinter` (what the passer uses of the SDK `Printer`,
    implemented for it), `SetTelemetry` (what the MMU observer uses of the passer, implemented
    for it), `SetReadyQueue` (`command_queue.do_command(SetReady())`, comes with H1).
25. **`MyPrinter`** (G2) is not needed by the MMU observer yet: it uses only `event_cb`, which
    is the SDK `Printer`'s.
26. **Not covered**: `InterestingLogRotator.trigger` (a log rotation), the singleton test, and
    the tests that mix a dict and a model (the types keep them apart here).

### F1 (#251): printer polling, auto telemetry, keepalive, print stat doubler, choices

27. **Typed watched items**: each `WatchedItem` has the type its gatherer returns (as
    `item_updater.rs` already did): `printer_type` `i64`, `byte_position` `(i64, i64)`,
    `print_state` `Option<PrintState>`, `network_info` and `mbl` JSON (they are `dict`s).
    `WatchedValue` is now implemented for `PrintMode`, `Sheet` and `serde_json::Value`.
28. **`ItemUpdater` got `disable_dyn`/`enable_dyn`** (and `Tracked::disable`/`enable`), as it had
    `invalidate_dyn`: `printer_polling` disables and enables whole groups of mixed types.
29. **`PollingPrinter`** is what the polling uses of `MyPrinter` (G2): type, sn, fingerprint,
    firmware, network info, `nozzle_diameter` (a `MyPrinter` attribute) and
    `event_cb(**get_info())`. It is implemented for the SDK `Printer` until G2, which keeps no
    `nozzle_diameter`.
30. **`packaging.Version`** (firmware check) is a release-segment compare (`N(.N)*`, trailing
    zeros ignored); a version `packaging` reads beyond that (`3.14.0rc1`) is not covered.
31. **`Match::has_group`** (new): `"btemp" in match.groupdict()` is true for every named group of
    the pattern, set or not (auto_telemetry relies on it).
32. **No unit tests for `printer_polling.rs`**: PrusaLink has none; the plan proves it with the
    harness. The other three have their PrusaLink tests ported.

### G2 (#252): MyPrinter and CommandHandler, choices

33. **`MyPrinter` holds the SDK `Printer`** (composition, not a subclass) and sets its own
    `SEND_INFO` and `SEND_FILE_INFO` handlers on it, as Python's method lookup makes the SDK call
    the subclass's `get_info`/`get_file_info`.
34. *(Taken back with option 3, choice 61: `connection_from_settings` and the `loop` thread are
    ported; only the camera snapshot thread is not.)* **Option 3**: `connection_from_settings`, the Connect `loop` thread and the camera snapshot
    thread are not ported; `start`/`indicate_stop`/`wait_stopped` handle the inotify and
    download threads and the command handler.
35. **`replace_sd_tree`**: the SDK port's `Storage` keeps its tree, so the storage is made again
    with the new tree and the same parameters (its `last_updated` restarts).
36. **Fixed in G1 (`printer.rs`)**: SEND_FILE_INFO of a missing path is REJECTED with the exact
    reason ("File not found", "Forbidden path"), as the SDK's `CommandRejected`; it was a FAILED.
37. `file_to_dict_legacy` (`file_tree.py`) is ported beside `MyPrinter`, the one function it
    needs; the rest of `file_tree.py` is the web API.

### I (#253): the controls' G-code, choices

38. **`controls.rs`** ports `web/controls.py` `:22-233` (the plan's range): the limit checks,
    jog, home, speed, steppers, extrude and the three endpoints' logic. The web layer (poorwsgi
    routes, `check_api_digest`, `JSONResponse`) is not ported (plan §3.4): an endpoint is a
    function of the request JSON and the state/telemetry it reads, returning `204` or the
    `LinkError` class it raises; a non-`LinkError` exception is `ControlError::Py` (a 500).
39. Numbers in the G-code are written as Python's `str` writes them (`10`, `10.5`); the limits
    are `LimitsMK3` (`consts.rs`).

### H1 (#254): commands and the command queue, choices

40. **`CommandContext`** replaces `Command.__init__`'s singletons: each component is a trait of
    what the commands use (`CommandSerialQueue`, `CommandSerialAdapter`, `CommandPrinter`,
    `CommandStateManager`, `FilePrinterOps`, `CommandJob`); the real components implement them,
    the tests use fakes (`command/fakes.rs`). `FilePrinterOps` is implemented in H2.
41. **A command is a `CommandRun`** (`command_name`, `_run_command`, `run_command`, `stop`);
    the subclass chains share their code in functions (`try_until_state`,
    `prepare_for_load_unload`); `RePrint` wraps a `StartPrint`.
42. **`CommandFailed` / `NotStateToPrint` / `FileNotFound`** are `CommandError` variants; any
    other exception is `CommandError::Py`.
43. **Ported beyond the plan's line ranges** (they looked stale against `171148ce`):
    `change_reset_mode`, Load/UnloadFilament, ResetPrinter and PPRecovery are ported, since the
    commands the plan lists use them. **Not ported:** the `pip` self-update (`check_update_prusalink`,
    `update_prusalink`, `UpgradeLink`).
44. `SetReadyThroughQueue` gives `special_commands` its `do_command(SetReady())` (F2's seam).

### H2 (#255): file printer, PrintStats, storage, choices

45. **`file_printer.rs`** ports `FilePrinter` to the letter: M75/M76/M77 around the print,
    numbered (checksummed) lines, the queue of 4, inlined `M73` stats, pause on M601/M25,
    stop with `flush_print_queue` + M603, power panic recovery with `replenish_history`, the pp
    file. It implements H1's `FilePrinterOps`. Its collaborators are traits
    (`FilePrinterQueue`, `PrintStatsOps`, `FilePrinterEnv` for `Thread`/`sleep`).
46. **The file is read as Python reads text** (UTF-8, universal newlines `\n`/`\r\n`/`\r`,
    `UniversalLines`); `file.tell()` is the bytes read so far.
47. **PrusaLink's `PrintStats` class is a new module, `link_print_stats.rs`**: the existing
    `print_stats.rs` is the OctoPrint port's variant (owner's #187 differences) and stays as it
    is. `PrintStatsData.segment_start` became `Option<f64>` (Python sets it to `None`).
48. **The pp file** is written with the SDK port's `py_json_dumps` (Python's `json.dumps`
    format), in `PPData`'s field order; a `None` `connect_path` fails as pydantic would.
49. **`storage.rs`**: `Storage` + `FolderStorage` and `StorageController` (SD card + folder);
    **not ported**: `FilesystemStorage` (mtab/epoll), which the controller does not make.
    `BLACKLISTED_PATHS` is a parameter for the tests (it holds `/tmp`).

### K (#258): the IP updater, choices

50. **`ip_updater.rs`**: `M552 P<ip>` / `M552 P0.0.0.0` to the MK3's support menu, the LAN
    condition, IPv4/IPv6 lookup (`get_local_ip`/`get_local_ip6`, the UDP-socket trick). pyric
    (the Wi-Fi card over netlink) is an `Env` seam; the real one lists no interfaces, so mac,
    SSID and the wireless flag stay empty (not covered).

### J1 part 1: the SDK `Printer`'s Connect link back, choices

51. **Option 3 taken back** (decision of 2026-11-20): `printer.rs` again has the token checks in
    `event_cb`/`telemetry`, `Token` in `make_headers`, `set_connection`, `connect_url`,
    `get_connection_details`, the full `start_connect_download`, `ws_url`,
    `ensure_ws_connected`, `handle_ws_message` (`J`/`G`/`F`/`T` frames), `register`, `loop`
    (`run_loop`), `loop_step`, `deduce_state_from_code`, `stop_loop`. The socket is the SDK
    port's existing `PrinterWs`, the session its `RetryingSession`.
52. **Remaining differences in `printer.rs`**: `conn` is `RetryingSession(1)`; no camera
    controller (the MK3 has none in PrusaLink's MK3 setup); handler errors are `HandlerError`;
    `set_register_handler` in place of the `register_handler` attribute.
53. **Tests**: the fixtures call `set_connection(SERVER, TOKEN)` as `conftest.py` does;
    `test_telemetry_headers` checks `Token`; `test_handle_ws_message_no_fingerprint`,
    `test_gcode` and `test_gcode_force` ported, the frame given to `handle_ws_message` (no fake
    socket). The `my_printer` and `mmu_observer` test fixtures get a connection, since events
    need a token now.
54. **Still to revisit (J1 part 2):** `telemetry_passer.rs` difference 1 (the `use_connect` and
    wizard checks left out under option 3) — under the decision of 2026-11-20 they may belong
    back; decided when the top edge (`prusa_link.py`) sets those settings.
55. **Scope of J1/J2 (for the owner):** `prusa_link.py`'s constructor wires about 50 of J2's
    methods, so J1 and J2 are built together. It also needs PrusaLink's own `LCDPrinter` class
    (`lcd_printer.py`, 585 lines): the existing `lcd_printer.rs` is the Marlin (#189) variant,
    not that class. Section L is therefore not done for the MK3.

### L: PrusaLink's `LCDPrinter` class, choices

56. **`link_lcd_printer.rs`**: `lcd_printer.py` ported to the letter as the class itself (thread,
    event queue, `_print` over the serial queue, `stop`), beside `lcd_printer.rs` (the #189
    Marlin variant, which stays as it is). Both use the same `carousel.rs`.
57. **Texts**: PrusaLink's own ("PrusaLink OK", "PrusaLink started", ...), to the letter.
58. **Seams**: the module's own `Conditions` (with `NET_TRACKER`) and the SDK's `CHAIN`;
    `Shared<Settings>`; one lock over the changing state, not held while `_print` waits; an
    exception ends the thread, as in the source. `test_carousel.py` ported
    (`carousel/tests.rs`); `lcd_printer.py` has no tests of its own in PrusaLink.

### J1 + J2: `prusa_link.py` (the PrusaLink class), choices

59. **`prusa_link.rs`**: the constructor (wiring, in the source's order) and every callback of
    `prusa_link.py`, plus `stop`. The handlers reach the `PrusaLink` through a cell set at the
    end of the constructor (a handler firing earlier does nothing; in the source it would meet
    unset attributes). A command's result dict becomes the SDK's `Finish` (`source`/`event` by
    value, the rest kwargs); its exception `HandlerError::Failed(repr)`.
60. **Not covered** in `prusa_link.rs`: `ServiceDiscovery` (announces PrusaLink's web server,
    not ported), the cameras (no camera controller in the SDK port), `UPGRADE`/`UpgradeLink`
    (pip), `debug_shell` (`debug = False`), log rotation/logging.
61. **Option 3 undone in the rest**: `MyPrinter` has `connection_from_settings` and the `loop`
    thread again, `indicate_stop` calls `stop_loop()` and `queue.put(None)` (new
    `PrinterQueue::put_none`); `telemetry_passer.rs` has its `use_connect`/wizard checks again
    through a `PasserSettings` seam (the tests' `connect` and `wizard` cases are ported).
62. **SDK port changes**: `DownloadMgr.buffer_size`/`throttle` are settable from another thread
    (`state_changed` sets them); `Printer::set_state` binds `command_id`/`timestamp` from its
    kwargs to `event_cb`'s parameters, as Python's `**kwargs` does.
63. **Tests**: `test_prusa_link.py` (both SD tests, on the methods' bodies) and
    `test_connection_from_settings` (`use_connect_errors` given as a seam, as the test patches it).
64. **One MK3 per process**: `Conditions::new` works once per process (`conditions.rs`,
    difference 1), so one agent process can hold one `PrusaLink`.
65. **What J1 still needs** (in the J1 row): the agent creating the `PrusaLink` for an MK3 (its
    `Config`/`Settings` with the hub as Connect server). Not started; nothing decided on how.

### The tests run on macOS (2026-12-01), what was fixed

All of `ports::prusalink` (514) and the SDK (152) pass on macOS, each module first with a 60 s
limit. Fixed on the way:

66. **Real bugs in the port**: `Printer::get_connection_details` (SDK) held the `attrs` lock
    while `make_headers` took it again, a deadlock (the download manager calls it too).
    `CommandQueue` had its own queue in place of the ported `queue.Queue` (`py_queue`), which
    is not a blocking point for `Thread.start()`: replaced by `py_queue::Queue`.
    `CommandHandler`'s wait on the SDK's event is marked a blocking point (`Condition wait`).
67. **Test fakes**: the fake serial queues confirmed instructions that were never `sent()`
    (the real queue always marks them sent first): `sd_card`, `auto_telemetry`, `keepalive`,
    `ip_updater`, `command/fakes`. The `job` test held one lock twice in one statement. The
    `my_printer` `caller` helper reused one SDK command, so the second call kept the first
    kwargs: it makes a new command each time, as the source's `MagicMock` does.
68. **`ResetPrinter.change_reset_mode`** is a field (difference 5 in `command_handlers.rs`), as
    the source's tests patch `change_reset_mode`; `test_reset_printer_ignores_failing_reset_mode`
    sets it to raise `CommandFailed` as the source's test does.

### Own fill-ins taken out (2026-12-01)

69. **Errors as Python makes them**: a command's failure goes to the hub as `repr(err)`
    (`Class('message')`, `Class()` without one); `KeyError(key)`, `AssertionError()` and
    `float()`'s and `groupdict`'s errors with CPython's texts; the SDK's file errors by their
    class. `source`/`event` of a command's result are always set by `run_command`/the command
    (unreachable otherwise).
70. **No own fallbacks**: `connection_from_settings` reads its settings strictly (an error, as
    the source, where it would fail) and `connect_url` takes Python's int; `baudrate` has no
    fallback of ours. `mmu_enabled` is `Option<bool>` in the SDK port, as PrusaLink sets `None`
    while the MMU is not known: `"enabled": null` as PrusaLink sends it (was `false`).
71. **What is ours stays marked**: inputs the source never gets (a non-str `gcode`/`path`, a
    transfer without a path, an SD card without files, an int beyond an `i64`) fail with an
    error that says `(ours)`, listed under not covered in `prusa_link.rs`/`my_printer.rs`.
    Tests after the change: macOS 514 + SDK 152, Linux 529 (1 ignored), all pass.

### After on-track (2026-12-01)

72. **Fixed**: `download_finished_cb` may raise again (`DownloadFinishedCallback` returns a
    `Result`), so a print that cannot start after a download sends TRANSFER_ABORTED with
    `str(err)`, as the SDK does (`download.py:376-382`); the agent's label callback answers
    `Ok(())`. The SDK `loop` catches a failing step and goes on (`__init__.py:762-775`).
    `send_info` takes the event `get_info` sets, with no default of ours. The stale
    `impl PollingPrinter for Printer` (until G2) is removed. A non-str `path` of
    SEND_FILE_INFO fails with an error marked `(ours)`; a non-str command name in a `J` frame is
    marked `(ours)` (it names no command, so it is rejected as in Python).
73. **For the owner** (documented, not approved): `replace_sd_tree` rebuilds the storage
    (`last_updated` restarts); no pyric (Wi-Fi/MAC/SSID stay empty in INFO); no WiringPi (no GPIO
    reset); handlers that fire before the constructor is done do nothing; UPGRADE not
    registered; `RetryingSession(1)` for `Session()` (not compared on the wire).
74. The owner, 2026-12-01: "ter info. marlin en prusa zijn straks gescheiden modules in de
    agent" (Marlin and Prusa become separate modules in the agent), so the Marlin
    `lcd_printer.rs` stays beside `link_lcd_printer.rs`.
75. **After the second on-track**: the SDK printer's locks go on after a panic
    (`PoisonError::into_inner`), so the loop's catch of a failed step (choice 72) cannot leave
    every later step failing at once on a poisoned lock.

### Owner-proxy verdicts, agreed by the owner (2026-12-01)

76. Asked of an owner-proxy (`.claude/agents/owner-proxy.md`, sonnet); the owner: "ik ben het
    eens met de proxy maar 4b en 4c zijn pi zero w only". Verdicts:
    - APPROVE as ours: the non-str command name (`printer.rs` difference 5), the non-str `path`
      error (`my_printer.rs`, CPython's exact text may follow from home), the `catch_unwind`
      in the SDK loop (`printer.rs` difference 6), handlers before the constructor is done,
      UPGRADE not registered, `RetryingSession(1)` (one try, as `Session()`).
    - FIX, done: `replace_sd_tree` replaces the storage's tree in place (`Storage::set_tree`),
      as `storage.tree = tree`; the storage and its `last_updated` stay.
    - Out of scope for now: pyric (Wi-Fi flag, MAC, SSID in `network_info`) and WiringPi (the
      GPIO reset in `_reset_pi`), for the MK3 on a Pi Zero W on the Einsy only. The owner:
      "ik zou ze voor nu our of scope houden als nice to have/later" (out of scope). Until then the port does
      what PrusaLink does without them: no interfaces listed, and "WiringPi missing, cannot
      reset using pins" (`serial_adapter.py:379`).

### OPEN for the owner before J1/J2 (2026-12-01)

The plan's §3.1 makes the MK3 port an engine `Port` (Order/Event); §3.4 and OQ-45 say
otherwise: OQ-45 was **decided (a)** on 2026-11-20 ("every device on the agent talks the Prusa
Connect printer protocol", `docs/design/decisions/20261120-agent-link-is-prusa-connect-protocol.md`):
each device is one SDK `Printer` with its own registration, token and `/p/ws` to the hub. Under
that decision the MK3's `MyPrinter` would talk `/p/ws` itself, and option 3 (no token checks,
no Connect link) chosen today may not be needed. J1/J2 (`prusa_link.py`) wait for the owner's
choice; nothing of the top edge is built.

**Decided by the owner, 2026-12-01: the decision of 2026-11-20 (OQ-45 (a))** ("ja, het besluit
van 20-11, ga door met J1"). The MK3's `MyPrinter` talks the Prusa Connect printer protocol to
the hub itself (registration, token, `/p/ws`). This takes back option 3 of the same day where it
removed the SDK's token checks and its Connect link: those are ported after all.

### Deviation from `CLAUDE.md` to tell the owner about

- Rule 1 says reference files are read by `ref-scout`, not in the main context. Today the
  PrusaLink files were read directly, for speed, without an explicit "ja" on that point.

### Deferred: the proof batch (to do before anything is pushed)

- [ ] `cargo test -p maker-connect-engine` for `serial_adapter`, `job`, `state_manager`,
      `serial`, `module_data_classes` (no test has run yet).
- [ ] `cargo test -p maker-connect-sdk printer` (G1, not run yet).
- [ ] `cargo test -p maker-connect-engine sd_card` (E2, not run yet); the `SDCardData` case of the
      module data test against Python (its `files` is now a tree).
- [ ] `cargo test -p maker-connect-engine telemetry_passer mmu_observer special_commands` (F2, not
      run yet).
- [ ] `cargo test -p maker-connect-engine auto_telemetry keepalive print_stat_doubler item_updater`
      (F1, not run yet); `printer_polling` only through the harness.
- [ ] `cargo test -p maker-connect-engine my_printer` and `-p maker-connect-sdk printer` (G2, not
      run yet).
- [ ] `cargo test -p maker-connect-engine controls` (I, not run yet).
- [ ] `cargo test -p maker-connect-engine command` (H1, not run yet).
- [ ] `cargo test -p maker-connect-engine file_printer link_print_stats storage` (H2, not run
      yet).
- [ ] `cargo test -p maker-connect-engine ip_updater` (K, not run yet).
- [ ] `cargo test -p maker-connect-sdk printer`, `-p maker-connect-engine my_printer mmu_observer`
      again (J1 part 1, not run yet).
- [ ] `cargo test -p maker-connect-engine carousel` (L, not run yet).
- [ ] `cargo test -p maker-connect-engine prusa_link my_printer telemetry_passer` and
      `-p maker-connect-sdk printer` (J1/J2, not run yet).
- [x] The tests on Linux (2026-12-01): `scripts/linux-test.sh ports::prusalink::` in Colima,
      529 passed, 1 ignored (`test_scheduled_invalidation`, flaky as PrusaLink's own), the 12
      `serial` tests and the 15 comparisons against PrusaLink on CPython 3.13 included. On macOS
      the comparisons are not made (no `reference/.venv-prusalink` on this MacBook).
- [ ] Python comparison drivers (`driver_*.py`, as the other modules have) where a module has
      deterministic output: `parse_error_reason`, `get_job_info_data`, `_get_info`.
- [x] Audit rows for D to K in `docs/audits/prusalink-port.md` (2026-12-01): ported tests pass,
      **not proven** by comparison (no drivers yet); differences not yet approved by the owner.
- [ ] `scripts/quote-check.py` over the ported files: 195 quotes in comments without their source
      file named in the same block (logging kept as comments, docstrings). 185 stand letter for
      letter in PrusaLink/the SDK, the rest are CPython messages (no CPython source on this
      MacBook) and one docstring with an added `.` (fixed). The modules of sections A to C give
      the same kind (44 in three files). Open for the owner: name the source in each block?
- [ ] `on-track` watchdog over the two commits.
- [ ] `scripts/quick-check.sh` with Postgres (the hub is not touched, but before any push).
- [ ] Issue comments on #246 and #247 (only when the owner says so).

### Tools on this MacBook

- Linux `cargo check` without Docker: a zig wrapper as the C compiler (it drops cc's
  `--target=` flag, which zig does not take):
  `CC_x86_64_unknown_linux_gnu=<wrapper> AR_x86_64_unknown_linux_gnu=<zig ar wrapper> cargo check -p maker-connect-engine --tests --target x86_64-unknown-linux-gnu`,
  wrapper: `zig cc -target x86_64-linux-gnu "$@"` with every `--target=*` argument removed. Zig
  0.13.0 is at `~/.local/zig-macos-aarch64-0.13.0`.
- `reference/` here lacks libbgcode, inkscape-silhouette and pathvalidate (not needed for the MK3).
- `scripts/linux-test.sh` expects the SDK at `reference/Prusa-Connect-SDK-Printer-c0d7d233`; on
  this MacBook it is `reference/Prusa-Connect-SDK-Printer` (at `c0d7d233`), so a symlink with the
  expected name was made (outside git). Without it the 15 comparisons fail with
  `No module named 'prusa.connect'`. `zig` must be on `PATH` for `cargo zigbuild`
  (`~/.local/zig-macos-aarch64-0.13.0`).

## Remaining steps (plan §4 order)

| # | Sec. | What | Size (reference lines) | State |
|---|---|---|---|---|
| #248 | G1 | SDK `Printer` core (`__init__.py`) with option 3 | ~1,100 | ported (local commit); the sink moves to J1 |
| #249 | E2 | `sd_card.py`, `sdk_augmentation/file.py` | ~480 | ported (local commit) |
| #250 | F2 | `telemetry_passer.py`, `mmu_observer.py`, `special_commands.py` | ~660 | ported (local commit) |
| #251 | F1 | `printer_polling.py`, `auto_telemetry.py`, `keepalive.py`, `print_stat_doubler.py` | ~1,340 | ported (local commit) |
| #252 | G2 | `sdk_augmentation/printer.py` (`MyPrinter`), `command_handler.py` | ~240 | ported (local commit) |
| #253 | I | `web/controls.py` (the controls' G-code) | ~200 | ported (local commit) |
| #254 | H1 | `command.py`, `command_queue.py`, `command_handlers.py` | ~900 | ported (local commit) |
| #255 | H2 | `file_printer.py`, `storage.py`, `storage_controller.py` (+ `print_stats.py`'s class) | ~900 | ported (local commit) |
| #256 | J1 | wiring (`prusa_link.py` constructor), incl. the SDK `Printer`'s Connect link back and PrusaLink's `LCDPrinter` | ~600 | ported (local commits); the agent starting it is still open (choice 65) |
| #257 | J2 | callbacks (`prusa_link.py`) | ~900 | ported (local commit) |
| #258 | K | `ip_updater.py` | ~200 | ported (local commit) |
| #241 | A0 | `config.py` on Windows | — | parked until #79 works on Linux |

Then: the proof batch over everything, a harness run against the fake MK3S
(`scripts/mk3-harness/`), and a real print on the AtomX MK3.

*(Taken back the same day by the decision of 2026-11-20, choice 51.)* **Decided by the owner, 2026-12-01: plan §7 option 3** ("ja optie 3"): the SDK `Printer`'s
token, `use_connect` and wizard checks (`__init__.py:315`, `:337`; `telemetry_passer.py:151-161`)
are left out of the port, each listed as a numbered difference in the file's header;
`is_initialised` and the `qsize` check stay; our top edge's drain thread takes from
`printer.queue` in place of `loop`/`loop_step`.
