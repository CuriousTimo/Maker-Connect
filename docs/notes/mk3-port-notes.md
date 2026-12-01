# MK3 port (PrusaLink): working notes for the handover

Kept up to date while the MK3 port (#79, the D-H issues) is being built. Read this together with
`docs/handoff.md` and the plan `docs/archive/plans/mk3-port-plan.md` (section order in its §4).
Newest session first.

## Session 2026-12-01 (second MacBook, the home AI off)

### How the owner wanted it done today

- "Zoveel mogelijk code geport eerst": port first, prove later. While porting only `cargo check`
  (macOS and Linux) runs, of the code and of the ported tests. The tests themselves, the audits,
  the Python comparison drivers, the `on-track` watchdog and `scripts/quick-check.sh` are left for
  one batch later (see "Deferred" below).
- One local commit per section; nothing pushed (this MacBook is a guest of the home dev).

### Done (local commits, not pushed)

| Commit | Issue | What |
|---|---|---|
| `c5e05f6` | #246 (D) | `serial_adapter.rs` + its tests; `Serial` usable from two threads; `Port`s shared |
| `601324d` | #247 (E) | `job.rs` and `state_manager.rs` + their tests; `JobData.selected_file_size` retyped |

With these, sections D and E of the plan are ported (`model.rs` and `print_stats.rs` were already
there).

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

### Deviation from `CLAUDE.md` to tell the owner about

- Rule 1 says reference files are read by `ref-scout`, not in the main context. Today the
  PrusaLink files were read directly, for speed, without an explicit "ja" on that point.

### Deferred: the proof batch (to do before anything is pushed)

- [ ] `cargo test -p maker-connect-engine` for `serial_adapter`, `job`, `state_manager`,
      `serial`, `module_data_classes` (no test has run yet).
- [ ] The tests on Linux (`serial.rs` and the `Serial` impl are Linux only).
- [ ] Python comparison drivers (`driver_*.py`, as the other modules have) where a module has
      deterministic output: `parse_error_reason`, `get_job_info_data`, `_get_info`.
- [ ] Audit rows for D and E (`docs/audits/`), `scripts/quote-check.py`.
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

## Remaining steps (plan §4 order)

| # | Sec. | What | Size (reference lines) | State |
|---|---|---|---|---|
| #248 | G1 | SDK `Printer` core (`__init__.py`, not yet ported) and its sink (plan §7: option 3 recommended, not yet decided) | ~1,100 | next |
| #249 | E2 | `sd_card.py`, `sdk_augmentation/file.py` | ~480 | |
| #250 | F2 | `telemetry_passer.py`, `mmu_observer.py`, `special_commands.py` | ~660 | |
| #251 | F1 | `printer_polling.py`, `auto_telemetry.py`, `keepalive.py`, `print_stat_doubler.py` | ~1,340 | |
| — | L | `lcd_printer.py` | — | done earlier (`lcd_printer.rs`) |
| #252 | G2 | `sdk_augmentation/printer.py` (`MyPrinter`), `command_handler.py` | ~240 | |
| #253 | I | `web/controls.py` (the controls' G-code) | ~200 | |
| #254 | H1 | `command.py`, `command_queue.py`, `command_handlers.py` | ~900 | |
| #255 | H2 | `file_printer.py`, `storage.py`, `storage_controller.py` | ~800 | |
| #256 | J1 | top edge, wiring (`prusa_link.py` 133-394) | ~600 | |
| #257 | J2 | top edge, callbacks (`prusa_link.py` 502-1100) | ~900 | |
| #258 | K | `ip_updater.py` | ~200 | |
| #241 | A0 | `config.py` on Windows | — | parked until #79 works on Linux |

Then: the proof batch over everything, a harness run against the fake MK3S
(`scripts/mk3-harness/`), and a real print on the AtomX MK3.

Open for the owner before G1: the sink design of plan §7 (option 3 is recommended there, "to be
decided (proxy)").
