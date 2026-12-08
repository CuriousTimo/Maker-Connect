# OctoPrint 2.0.2 Printer Layer Mapping

**Approved Reference Tree & Commit:** `reference/OctoPrint-2.0.2 @ 38fd87601464ec921eacab28315b2d7944f13f07`

---

## Part 1: `impl Printer` methods (from `crates/engine/src/ports/octoprint/standard.rs`)

Each row: Rust method | 1.11.8 `standard.py` line (from doc comment) | 2.0.2 location (file:line, def line verbatim) | Notes

| # | Rust method | 1.11.8 line | 2.0.2 location | 2.0.2 def line (verbatim) |
|---|-------------|-------------|----------------|----------------------------|
| 1 | `Printer::new` | :52 `__init__` | `printer/standard.py:85` | `def __init__(self, file_manager: FileManager, analysis_queue: AnalysisQueue, printer_profile_manager):` |
| 2 | `Printer::connect` | :380 | `printer/standard.py:447` | `def connect(self, connector=None, parameters=None, profile=None, *args, **kwargs):` |
| 3 | `Printer::disconnect` | :424 | `printer/standard.py:504` | `def disconnect(self, *args, **kwargs):` |
| 4 | `Printer::commands` | :463 | `printer/standard.py:549` | `def commands(self, *commands, tags=None, force=False, **kwargs):` |
| 5 | `Printer::script` | :480 | `printer/standard.py:565` | `def script(self, name, context=None, tags=None, must_be_set=True, part_of_job=False, *args, **kwargs):` |
| 6 | `Printer::jog` | :510 | `printer/standard.py:646` | `def jog(self, axes, relative=True, speed=None, tags=None, *args, **kwargs):` |
| 7 | `Printer::home` | :553 | `printer/standard.py:680` | `def home(self, axes, tags=None, *args, **kwargs):` |
| 8 | `Printer::extrude` | :575 | `printer/standard.py:702` | `def extrude(self, amount, speed=None, tags=None, *args, **kwargs):` |
| 9 | `Printer::change_tool` | :596 | `printer/standard.py:715` | `def change_tool(self, tool, tags=None, *args, **kwargs):` |
| 10 | `Printer::set_temperature` | :606 | `printer/standard.py:728` | `def set_temperature(self, heater, value, tags=None, *args, **kwargs):` |
| 11 | `Printer::_convert_rate_value` | :668 | `printer/standard.py:783` | `def _convert_rate_value(self, factor, min_val=None, max_val=None):` |
| 12 | `Printer::feed_rate` | :682 | `printer/standard.py:797` | `def feed_rate(self, factor, tags=None, *args, **kwargs):` |
| 13 | `Printer::flow_rate` | :689 | `printer/standard.py:809` | `def flow_rate(self, factor, tags=None, *args, **kwargs):` |
| 14 | `Printer::select_file` | :696 | `printer/standard.py:826` | `def set_job(self, job: PrintJob, print_after_select=False, pos=None, tags=None, user=None, *args, **kwargs):` |
| 15 | `Printer::unselect_file` | :744 | `printer/standard.py:826` | `def set_job(self, job: PrintJob, print_after_select=False, pos=None, tags=None, user=None, *args, **kwargs):` (called with `job=None`) |
| 16 | `Printer::start_print` | :765 | `printer/standard.py:908` | `def start_print(self, pos=None, user=None, tags=None, params: dict = None, *args, **kwargs):` |
| 17 | `Printer::pause_print` | :792 | `printer/standard.py:937` | `def pause_print(self, user=None, tags=None, params: dict = None, *args, **kwargs):` |
| 18 | `Printer::resume_print` | :808 | `printer/standard.py:953` | `def resume_print(self, user=None, tags=None, params: dict = None, *args, **kwargs):` |
| 19 | `Printer::cancel_print` | :824 | `printer/standard.py:966` | `def cancel_print(self, user=None, tags=None, params: dict = None, *args, **kwargs):` |
| 20 | `Printer::get_state_string` | :843 | `printer/standard.py:976` | `def get_state_string(self, state=None, *args, **kwargs):` |
| 21 | `Printer::get_state_id` | :849 | `printer/standard.py:985` | `def get_state_id(self, state=None, *args, **kwargs):` |
| 21 | `Printer::get_error` | :855 | `printer/standard.py:990` | `def get_error(self):` |
| 22 | `Printer::get_current_connection` | :891 | `printer/standard.py:255` | `@property def connection_state(self) -> dict:` |
| 23 | `Printer::is_closed_or_error` | :899 | `printer/standard.py:1028` | `def is_closed_or_error(self, *args, **kwargs):` |
| 24 | `Printer::is_operational` | :902 | `printer/standard.py:1031` | `def is_operational(self, *args, **kwargs):` |
| 25 | `Printer::is_printing` | :905 | `printer/standard.py:1034` | `def is_printing(self, *args, **kwargs):` |
| 26 | `Printer::is_cancelling` | :908 | `printer/standard.py:1037` | `def is_cancelling(self, *args, **kwargs):` |
| 27 | `Printer::is_pausing` | :911 | `printer/standard.py:1040` | `def is_pausing(self, *args, **kwargs):` |
| 28 | `Printer::is_paused` | :914 | `printer/standard.py:1043` | `def is_paused(self, *args, **kwargs):` |
| 29 | `Printer::is_resuming` | :917 | `printer/standard.py:1046` | `def is_resuming(self, *args, **kwargs):` |
| 30 | `Printer::is_finishing` | :920 | `printer/standard.py:1049` | `def is_finishing(self, *args, **kwargs):` |
| 31 | `Printer::is_error` | :923 | `printer/standard.py:1052` | `def is_error(self, *args, **kwargs):` |
| 32 | `Printer::is_ready` | :926 | `printer/standard.py:1055` | `def is_ready(self, *args, **kwargs):` |
| 33 | `Printer::is_sd_ready` | :934 | `printer/standard.py:1086` | `def is_storage_mounted(self, *args, **kwargs):` |
| 34 | `Printer::get_sd_files` | :942 | `printer/standard.py:1101` | `def get_sd_files(self, *args, **kwargs):` (deprecated) |
| 35 | `Printer::add_sd_file` | :954 | `printer/standard.py:1119` | `def add_sd_file(self, filename, path, on_success=None, on_failure=None, *args, **kwargs):` (deprecated) |
| 36 | `Printer::_get_free_remote_name` | :1020 | `connector.py:570` | `def available_file_name(self, path: str, name: str, keep_case: bool = False, *args, **kwargs) -> str:` |
| 37 | `Printer::_add_sd_file` | :1038 | `connector.py:570` | `def upload_printer_file(self, source, target, progress_callback: callable = None, *args, **kwargs) -> str:` |
| 38 | `Printer::delete_sd_file` | :1052 | `printer/standard.py:1196` | `def delete_sd_file(self, filename, *args, **kwargs):` (deprecated) |
| 39 | `Printer::init_sd_card` | :1060 | `printer/standard.py:1217` | `def refresh_sd_files(self, blocking=False, *args, **kwargs):` → calls `connector.py:615` `def mount_printer_files(self, *args, **kwargs):` |
| 40 | `Printer::release_sd_card` | :1067 | `connector.py:624` | `def unmount_printer_files(self, *args, **kwargs):` |
| 41 | `Printer::refresh_sd_files` | :1074 | `printer/standard.py:1207` | `def refresh_sd_files(self, blocking=False, *args, **kwargs):` (deprecated) → `connector.py:533` `def refresh_printer_files(self, blocking=False, timeout=10, *args, **kwargs):` |
| 42 | `Printer::_set_current_z` (private) | :1093 | `printer/standard.py:1726` | `def _set_offsets(self, offsets):` (different) — Z handling in `on_printer_position_changed` at `printer/standard.py:1584` |
| 43 | `Printer::_set_state` (private) | :1097 | `printer/standard.py:1729` | `def _set_state(self, state, state_string=None, error_string=None):` |
| 44 | `Printer::_validate_job` (public) | :1236 | `connector.py:368` | `def supports_job(self, job: PrintJob) -> bool:` |
| 45 | `Printer::_set_job_data` (private) | :1257 | `printer/standard.py:1884` | `def _set_job_data(self, job: PrintJob, user: str = None, data: dict = None):` |
| 46 | `Printer::_update_job_user` (private) | :1383 | `printer/standard.py:1947` | `def _update_job_user(self, user):` |
| 47 | `Printer::_payload_for_print_job_event` (public) | :1918 | `printer/standard.py:2000` | `def _payload_for_print_job_event(self, job=None, position=None, fileposition=None, progress=None, action_user=None):` |
| 48 | `Printer::firmware_info` (property) | :196 | `printer/standard.py:236` | `@property def firmware_info(self):` |
| 49 | `Printer::error_info` (property) | :200 | `printer/standard.py:245` | `@property def error_info(self):` |

### `MachineComPrintCallback` impl methods (`on_comm_*`)

| # | Rust method | 1.11.8 line | 2.0.2 location | 2.0.2 def line (verbatim) |
|---|-------------|-------------|----------------|----------------------------|
| 50 | `on_comm_log` | :1443 | `connector.py:663` | `def on_comm_log(self, message):` |
| 51 | `on_comm_temperature_update` | :1449 | `connector.py:666` | `def on_comm_temperature_update(self, tools, bed, chamber, custom=None):` |
| 52 | `on_comm_position_update` | :1459 | `connector.py:686` | `def on_comm_position_update(self, position, reason=None):` |
| 53 | `on_comm_state_change` | :1464 | `connector.py:689` | `def on_comm_state_change(self, state):` |
| 54 | `on_comm_error` | :1543 | `connector.py:711` | `def on_comm_error(self, error, reason, consequence=None, faq=None, logs=None):` |
| 55 | `on_comm_sd_files` | :1585 | `connector.py:728` | `def on_comm_sd_files(self, files):` |
| 56 | `on_comm_file_selected` | :1588 | `connector.py:731` | `def on_comm_file_selected(self, full_path, size, sd, user=None, data=None):` |
| 57 | `on_comm_print_job_started` | :1626 | `connector.py:752` | `def on_comm_print_job_started(self, suppress_script=False, user=None):` |
| 58 | `on_comm_print_job_done` | :1658 | `connector.py:756` | `def on_comm_print_job_done(self, suppress_script=False):` |
| 59 | `on_comm_print_job_cancelling` | :1723 | `connector.py:759` | `def on_comm_print_job_cancelling(self, firmware_error=None, user=None):` |
| 60 | `on_comm_print_job_cancelled` | :1730 | `connector.py:767` | `def on_comm_print_job_cancelled(self, suppress_script=False, user=None):` |
| 61 | `on_comm_print_job_paused` | :1788 | `connector.py:772` | `def on_comm_print_job_paused(self, suppress_script=False, user=None):` |
| 62 | `on_comm_print_job_resumed` | :1823 | `connector.py:775` | `def on_comm_print_job_resumed(self, suppress_script=False, user=None):` |
| 63 | `on_comm_file_transfer_started` | :1848 | `connector.py:778` | `def on_comm_file_transfer_started(self, local_filename, remote_filename, filesize, user=None):` |
| 64 | `on_comm_file_transfer_done` | :1868 | `connector.py:793` | `def on_comm_file_transfer_done(self, local_filename, remote_filename, elapsed, failed=False):` |
| 65 | `on_comm_file_transfer_failed` | :1899 | `connector.py:807` | `def on_comm_file_transfer_failed(self, local_filename, remote_filename, elapsed):` |
| 66 | `on_comm_force_disconnect` | :1904 | `connector.py:812` | `def on_comm_force_disconnect(self):` |
| 67 | `on_comm_record_fileposition` | :1907 | `connector.py:815` | `def on_comm_record_fileposition(self, origin, name, pos):` |
| 68 | `on_comm_firmware_info` | :1915 | `connector.py:818` | `def on_comm_firmware_info(self, firmware_name, firmware_data):` |

**NOT ported in 2.0.2 (gone or moved):**
- `on_comm_message` (:1549) → `connector.py:716` does nothing (`pass`), log-only path removed
- `on_comm_sd_state_change` (:1576) → replaced by `on_printer_files_available` at `connector.py:725`
- `on_comm_progress` (:1556) → `connector.py:720` calls listener + progress callback

---

## Part 2: 2.0.2 methods with no row (new in 2.0.2)

### `printer/standard.py` (Printer class)

| File:line | Def line (verbatim) | Purpose |
|-----------|---------------------|---------|
| 236 | `@property def firmware_info(self):` | Returns connector's firmware_info model_dump |
| 245 | `@property def error_info(self):` | Returns connector's error_info model_dump |
| 254 | `@property def connection_state(self) -> dict:` | New structured connection state |
| 447 | `def connect(self, connector=None, parameters=None, profile=None, *args, **kwargs):` | Now takes `connector` + `parameters` dict |
| 521 | `@property def current_connection(self) -> Optional[ConnectedPrinter]:` | Direct access to connection |
| 525 | `def emergency_stop(self, *args, **kwargs):` | New M112 emergency stop |
| 533 | `def job_on_hold(self, blocking=True, *args, **kwargs):` | Job hold query |
| 538 | `def set_job_on_hold(self, value, blocking=True, *args, **kwargs):` | Job hold set |
| 543 | `def repair_communication(self, *args, **kwargs):` | Calls comm.fakeOk() |
| 593 | `def get_additional_controls(self) -> list[...]:` | Custom controls from connector + config + hooks |
| 748 | `def set_temperature_offset(self, offsets=None, tags=None, *args, **kwargs):` | Temperature offsets |
| 821 | `@property def current_job(self):` | Returns `_selected_job` |
| 826 | `def set_job(self, job: PrintJob, ...):` | Replaces `select_file`/`unselect_file` |
| 891 | `def get_file_position(self):` | Returns job progress pos |
| 905 | `def get_markings(self):` | Chart markings |
| 996 | `def get_current_data(self, *args, **kwargs):` | Full state from StateMonitor |
| 999 | `def get_current_job(self, *args, **kwargs):` | Job slice of current data |
| 1003 | `def get_current_temperatures(self, *args, **kwargs):` | Temperatures with offsets |
| 1025 | `def get_temperature_history(self, *args, **kwargs):` | Temperature history |
| 1058 | `def log_lines(self, *lines, **kwargs):` | Adds to log |
| 1064 | `def mount_storage(self, *args, **kwargs):` | Mounts printer file storage |
| 1076 | `def unmount_storage(self, *args, **kwargs):` | Unmounts printer file storage |
| 1086 | `def is_storage_mounted(self, *args, **kwargs):` | Checks if SD mounted |
| 1217 | `def on_printer_state_changed(self, state: ConnectedPrinterState, state_str: str = None, error_str: str = None):` | Listener for state changes |
| 1317 | `def on_printer_job_changed(self, job, user=None, data=None):` | Listener for job changes |
| 1359 | `def on_printer_job_started(self, suppress_script=False, user=None):` | Listener for job started |
| 1388 | `def on_printer_job_paused(self, suppress_script=False, user=None):` | Listener for job paused |
| 1428 | `def on_printer_job_resumed(self, suppress_script=False, user=None):` | Listener for job resumed |
| 1453 | `def on_printer_job_progress(self):` | Listener for job progress |
| 1456 | `def on_printer_job_done(self, suppress_script=False):` | Listener for job done |
| 1522 | `def on_printer_job_cancelled(self, suppress_script=False, user=None):` | Listener for job cancelled |
| 1584 | `def on_printer_position_changed(self, position, reason: str = None):` | Listener for position |
| 1599 | `def on_printer_temperature_update(self, temperatures):` | Listener for temp update |
| 1602 | `def on_printer_controls_updated(self, controls: list[dict[str, Any]]):` | Listener for controls |
| 1608 | `def on_printer_logs(self, *lines):` | Listener for logs |
| 1611 | `def on_printer_disconnect(self):` | Listener for disconnect |
| 1614 | `def on_printer_record_recovery_position(self, job: PrintJob, pos: int):` | Recovery position |
| 1622 | `def on_printer_files_available(self, available):` | SD availability |
| 1639 | `def on_printer_files_refreshed(self, files):` | SD files refreshed |
| 1642 | `def on_printer_files_upload_start(self, job: UploadJob):` | Upload started |
| 1663 | `def on_printer_files_upload_done(self, job: UploadJob, elapsed: float, failed: bool = False):` | Upload done/failed |
| 1699 | `def trigger_printjob_event(self, event, job: PrintJob = None, print_head_position: dict = None, job_position: dict = None, progress: float = None, user: str = None, payload: dict = None):` | Generic print job event |

### `printer/connection.py` (ConnectedPrinter base)

| File:line | Def line (verbatim) | Purpose |
|-----------|---------------------|---------|
| 270 | `@property def firmware_info(self) -> Union[FirmwareInformation, None]:` | Getter |
| 286 | `@firmware_info.setter def firmware_info(self, value: Union[FirmwareInformation, None]) -> None:` | Setter fires event + listener |
| 296 | `@property def error_info(self) -> Union[ErrorInformation, None]:` | Getter |
| 300 | `@error_info.setter def error_info(self, value: Union[ErrorInformation, None]) -> None:` | Setter fires event + listener |
| 312 | `@property def state(self) -> ConnectedPrinterState:` | State getter |
| 316 | `@state.setter def state(self, value: ConnectedPrinterState) -> None:` | State setter calls listener |
| 320 | `def set_state(self, state: ConnectedPrinterState, error: str = None):` | Sets state + error string |
| 324 | `def get_state_string(self, state: ConnectedPrinterState = None):` | State string |
| 329 | `@property def job_status_interval(self):` | Default 1.0, overridden by connector |
| 503 | `def is_ready(self, *args, **kwargs):` | Base = operational |

### `plugins/serial_connector/connector.py` (ConnectedSerialPrinter)

| File:line | Def line (verbatim) | Purpose |
|-----------|---------------------|---------|
| 57 | `@classmethod def connection_options(cls) -> dict:` | Port/baudrate lists |
| 61 | `@classmethod def connection_preconditions_met(cls, params: dict[str, Any]) -> bool:` | Precondition check |
| 85 | `def __init__(self, *args, **kwargs):` | Stores port/baudrate, creates _comm |
| 104 | `@property def current_storage_capabilities(self):` | Dynamic write_file based on setting |
| 113 | `@property def connection_parameters(self):` | Includes port/baudrate |
| 124 | `@property def job_status_interval(self):` | From settings `timeout.sdStatus` |
| 128 | `def connect(self, *args, **kwargs):` | Creates MachineCom, starts it |
| 155 | `def disconnect(self, *args, **kwargs):` | Closes comm |
| 159 | `def emergency_stop(self, *args, **kwargs):` | Sends M112 |
| 162 | `def job_on_hold(self, blocking=True, *args, **kwargs):` | comm.job_put_on_hold |
| 167 | `def set_job_on_hold(self, value, blocking=True, *args, **kwargs):` | comm.set_job_on_hold |
| 172 | `def repair_communication(self, *args, **kwargs):` | comm.fakeOk() |
| 178 | `@property def communication_health(self) -> CommunicationHealth:` | Resend ratio health |
| 196 | `def commands(self, *commands, tags=None, force=False, **kwargs):` | Sends to comm |
| 209 | `def script(self, name, context=None, must_be_set=True, part_of_job=False, *args, **kwargs):` | Runs gcode script |
| 239 | `def jog(self, axes, relative=True, speed=None, *args, **kwargs):` | Builds G0 command |
| 257 | `def home(self, axes, *args, **kwargs):` | Builds G28 command |
| 265 | `def extrude(self, amount, speed=None, *args, **kwargs):` | Builds G1 E... |
| 285 | `def change_tool(self, tool, *args, **kwargs):` | Sends T<tool> |
| 292 | `def set_temperature(self, heater, value, tags=None, *args, **kwargs):` | M104/M140/M141 |
| 313 | `def set_temperature_offset(self, offsets=None, tags=None, *args, **kwargs):` | comm.setTemperatureOffset |
| 319 | `@property def temperature_offsets(self) -> dict:` | comm.getOffsets() |
| 326 | `def feed_rate(self, factor, tags=None, *args, **kwargs):` | M220 |
| 332 | `def flow_rate(self, factor, tags=None, *args, **kwargs):` | M221 |
| 338 | `def set_job(self, job: PrintJob, tags=None, user=None, *args, **kwargs):` | comm.selectFile/unselectFile |
| 368 | `def supports_job(self, job: PrintJob) -> bool:` | Validates file type, storage, existence |
| 382 | `@property def job_progress(self) -> Optional[JobProgress]:` | Builds JobProgress from comm |
| 407 | `def get_file_position(self):` | comm.getFilePosition() |
| 416 | `def start_print(self, pos=None, user=None, tags=None, *args, **kwargs):` | comm.startPrint |
| 423 | `def pause_print(self, user=None, tags=None, *args, **kwargs):` | comm.setPause(True) |
| 439 | `def resume_print(self, user=None, tags=None, *args, **kwargs):` | comm.setPause(False) |
| 455 | `def cancel_print(self, user=None, tags=None, *args, **kwargs):` | comm.cancelPrint |
| 466 | `def log_lines(self, *lines):` | Logs to serial logger + listener |
| 473 | `def get_state_string(self, state: ConnectedPrinterState = None):` | Connector-specific state strings |
| 497 | `def get_error(self):` | comm.getErrorString() |
| 503 | `def is_ready(self, *args, **kwargs):` | Operational + not printing + not transferring + not paused |
| 511 | `@property def cancel_position(self) -> dict:` | comm.cancel_position.as_dict() |
| 518 | `@property def pause_position(self) -> dict:` | comm.pause_position.as_dict() |
| 527 | `@property def printer_files_mounted(self):` | comm.isSdReady() |
| 533 | `def refresh_printer_files(self, blocking=False, timeout=10, *args, **kwargs):` | comm.refreshSdFiles |
| 536 | `def get_printer_files(self, refresh=False, *args, **kwargs) -> list[PrinterFile]:` | Returns PrinterFile list |
| 558 | `def get_printer_file(self, path: str, refresh: bool = False, *args, **kwargs) -> PrinterFile:` | Single file lookup |
| 570 | `def upload_printer_file(self, source, target, progress_callback: callable = None, *args, **kwargs) -> str:` | comm.startFileTransfer |
| 605 | `def delete_printer_file(self, path, *args, **kwargs):` | comm.deleteSdFile |
| 615 | `def mount_printer_files(self, *args, **kwargs):` | comm.initSdCard |
| 624 | `def unmount_printer_files(self, *args, **kwargs):` | comm.releaseSdCard |
| 633 | `def refresh_sd_files(self, blocking=False, timeout=10, *args, **kwargs):` | Deprecated wrapper |
| 643 | `def sanitize_file_name(self, name, *args, **kwargs):` | comm.get_remote_name |
| 649 | `def available_file_name(self, path: str, name: str, keep_case: bool = False, *args, **kwargs) -> str:` | comm.get_remote_name(free=True) |

---

## Part 3: Verbatim quotes from `connector.py` (requested methods)

### `set_job` (lines 338-367)
```python
def set_job(
    self,
    job: PrintJob,
    tags=None,
    user=None,
    *args,
    **kwargs,
):
    if self._comm is None or not self.is_ready():
        self._logger.info(
            "Cannot change job: printer not connected or currently busy"
        )
        return

    if job is None:
        # shortcut for deselecting
        self._comm.unselectFile()
        super().set_job(job)
        return

    if user is None:
        user = job.owner

    self._comm.selectFile(
        job.path if job.storage != FileDestinations.LOCAL else job.path_on_disk,
        job.storage != FileDestinations.LOCAL,
        user=user,
        tags=tags,
    )
```

### `get_printer_files` (lines 535-555 in my read — actually 536-556)
```python
def get_printer_files(self, refresh=False, *args, **kwargs) -> list[PrinterFile]:
    if not self.printer_files_mounted:
        return []

    if refresh:
        self.refresh_printer_files(blocking=True)

    files = self._comm.getSdFiles()

    result = []
    for f in files:
        pf = PrinterFile(path=f[0], display=f[2], size=f[1], date=f[3])
        if (
            pf.size is None
            and self._job
            and self._job.storage == FileDestinations.PRINTER
            and self._job.path == pf.path
        ):
            pf.size = self._job.size
        result.append(pf)
    return result
```

### `delete_printer_file` (lines 605-613)
```python
def delete_printer_file(self, path, *args, **kwargs):
    if not self._comm or not self._comm.isSdReady():
        raise PrinterFilesUnavailableError(
            "No connection to printer or printer storage unavailable"
        )
    self._comm.deleteSdFile(
        path,
        tags=kwargs.get("tags", set()) | {"trigger:printer.delete_sd_file"},
    )
```

### `job_status_interval` (lines 124-126)
```python
@property
def job_status_interval(self):
    return self._plugin_settings.get_float(["timeout", "sdStatus"])
```

### All `on_comm_*` methods in `connector.py` (lines 663-821)

| Line | Method | Verbatim def line |
|------|--------|-------------------|
| 663 | `on_comm_log` | `def on_comm_log(self, message):` |
| 666 | `on_comm_temperature_update` | `def on_comm_temperature_update(self, tools, bed, chamber, custom=None):` |
| 686 | `on_comm_position_update` | `def on_comm_position_update(self, position, reason=None):` |
| 689 | `on_comm_state_change` | `def on_comm_state_change(self, state):` |
| 711 | `on_comm_error` | `def on_comm_error(self, error, reason, consequence=None, faq=None, logs=None):` |
| 716 | `on_comm_message` | `def on_comm_message(self, message):` |
| 720 | `on_comm_progress` | `def on_comm_progress(self):` |
| 725 | `on_comm_sd_state_change` | `def on_comm_sd_state_change(self, sdReady):` |
| 728 | `on_comm_sd_files` | `def on_comm_sd_files(self, files):` |
| 731 | `on_comm_file_selected` | `def on_comm_file_selected(self, full_path, size, sd, user=None, data=None):` |
| 752 | `on_comm_print_job_started` | `def on_comm_print_job_started(self, suppress_script=False, user=None):` |
| 756 | `on_comm_print_job_done` | `def on_comm_print_job_done(self, suppress_script=False):` |
| 759 | `on_comm_print_job_cancelling` | `def on_comm_print_job_cancelling(self, firmware_error=None, user=None):` |
| 767 | `on_comm_print_job_cancelled` | `def on_comm_print_job_cancelled(self, suppress_script=False, user=None):` |
| 772 | `on_comm_print_job_paused` | `def on_comm_print_job_paused(self, suppress_script=False, user=None):` |
| 775 | `on_comm_print_job_resumed` | `def on_comm_print_job_resumed(self, suppress_script=False, user=None):` |
| 778 | `on_comm_file_transfer_started` | `def on_comm_file_transfer_started(self, local_filename, remote_filename, filesize, user=None):` |
| 793 | `on_comm_file_transfer_done` | `def on_comm_file_transfer_done(self, local_filename, remote_filename, elapsed, failed=False):` |
| 807 | `on_comm_file_transfer_failed` | `def on_comm_file_transfer_failed(self, local_filename, remote_filename, elapsed):` |
| 812 | `on_comm_force_disconnect` | `def on_comm_force_disconnect(self):` |
| 815 | `on_comm_record_fileposition` | `def on_comm_record_fileposition(self, origin, name, pos):` |
| 818 | `on_comm_firmware_info` | `def on_comm_firmware_info(self, firmware_name, firmware_data):` |

---

## Part 4: Edge Cases & Unknowns

| Item | Status |
|------|--------|
| `Printer::fake_ack` (1.11.8 :457) | **not present in 2.0.2** — moved to `ConnectedPrinter.repair_communication` → `comm.fakeOk()` |
| `Printer::set_temperature_offset` (1.11.8 :640) | **not ported in Rust** — present in 2.0.2 at `standard.py:748` and `connector.py:313` |
| `Printer::job_on_hold` / `set_job_on_hold` (1.11.8 :447/:452) | **not ported in Rust** — present in 2.0.2 at `standard.py:533/538` and `connector.py:162/167` |
| `Printer::get_file_position` (1.11.8 :752) | **not ported in Rust** — present in 2.0.2 at `standard.py:891` and `connector.py:407` |
| `Printer::get_markings` (1.11.8 :762) | **not ported in Rust** — present in 2.0.2 at `standard.py:905` |
| `Printer::log_lines` (1.11.8 :837) | **not ported in Rust** — present in 2.0.2 at `standard.py:1058` and `connector.py:466` |
| `StateMonitor` full (temps, logs, messages, resends, health) | **not ported in Rust** — only `ProgressMonitor` subset |
| `DataHistory` (temps, markings) | **not ported in Rust** |
| Callback registry (`register_callback`, `unregister_callback`, `send_initial_callback`, `_sendAdd*Callbacks`, `_get_additional_plugin_data`) | **not ported in Rust** — module doc "Callbacks left out" |
| Analysis queue integration (`_on_event_MetadataAnalysisFinished`, `_on_event_MetadataStatisticsUpdated`, `_analysisQueue.resume/pause`) | **not ported in Rust** |
| `Printer._lastProgressReport` and `_reportPrintProgressToPlugins` | **not ported in Rust** |
| `on_comm_message` in connector | **intentionally disabled** — `connector.py:716-718` does `pass` |
| `job_status_interval` source | **settings** `timeout.sdStatus` (float) — `connector.py:124-126` |
| `ConnectedPrinterState` enum | **new in 2.0.2** — `connection.py:40-57` with `TRANSFERRING_FILE` state |
| `PrinterFilesMixin` / `PrinterFile` / `UploadJob` / `PrintJob` | **new structured types** in 2.0.2 (`printer/job.py`, `printer/__init__.py`) |
| `FileDestinations.PRINTER` vs `SDCARD` | **2.0.2 uses `PRINTER`** (was `SDCARD` in 1.11.8) — `filemanager/destinations.py` |
| `MachineCom.STATE_TRANSFERING_FILE` → `ConnectedPrinterState.TRANSFERRING_FILE` | **spelling fix** — `connection.py:56`, `connector.py:82` |

---

## Part 5: Target Rust Crates & Types

| Area | Current Rust location | Existing types/traits to reuse |
|------|----------------------|--------------------------------|
| `Printer` struct | `crates/engine/src/ports/octoprint/standard.rs` | `Printer`, `ProgressMonitor`, `SelectedFile`, `ProgressData`, `ErrorInformation`, `FileManager` trait, `LocalFileManager` |
| `MachineComPrintCallback` trait | `crates/engine/src/ports/octoprint/comm.rs` | `MachineComPrintCallback` (all `on_comm_*` methods) |
| `ConnectedPrinter` base | **not yet in Rust** | Need new `connection.rs` with `ConnectedPrinter`, `ConnectedPrinterState`, `ConnectedPrinterListenerMixin` |
| `ConnectedSerialPrinter` | **not yet in Rust** | Need new `serial_connector.rs` with `ConnectedSerialPrinter` implementing `ConnectedPrinter` + `PrinterFilesMixin` |
| `PrintJob` / `UploadJob` / `JobProgress` | **not yet in Rust** | Need `job.rs` with structs matching 2.0.2 |
| `PrinterFile` / `PrinterFilesMixin` | **not yet in Rust** | Need `files.rs` for printer storage |
| `FirmwareInformation` / `ErrorInformation` | `comm.rs` has `ErrorInformation`; `FirmwareInformation` partial | Need to align with 2.0.2 models |
| `FileDestinations` | `filemanager.rs` has `FileDestinations` enum | Add `PRINTER` variant (currently has `LOCAL`, `SDCARD`) |
| Settings access | `settings.rs` | `settings().get_float(["timeout", "sdStatus"])` for `job_status_interval` |
| Events | `events.rs` | `Events::PRINTER_STATE_CHANGED`, `FILE_SELECTED`, `PRINT_STARTED`, `PRINT_DONE`, `PRINT_FAILED`, `PRINT_CANCELLED`, `PRINT_PAUSED`, `PRINT_RESUMED`, `PRINT_CANCELLING`, `TRANSFER_STARTED`, `TRANSFER_DONE`, `TRANSFER_FAILED`, `UPDATED_FILES`, `POSITION_UPDATE`, `FIRMWARE_DATA`, `ERROR`, `CONNECTING`, `DISCONNECTING`, `DISCONNECTED`, `CHART_MARKED` |
| Hooks | `plugin.rs` | `handle_connect`, `sdcardupload`, `estimation.factory`, `additional_state_data`, `additional_custom_controls` |

**Design convention:** Follow `docs/design/prusa-sdk-extension.md` — traits for interfaces, structs for data, `Arc` for shared ownership, `RLock`/`Mutex` for interior mutability matching Python's `threading.RLock`.

---

## Summary: What the port to 2.0.2 entails

1. **Split `Printer`** into `Printer` (printer/standard.py) + `ConnectedPrinter` (connection.py) + `ConnectedSerialPrinter` (connector.py)
2. **Replace `select_file`/`unselect_file`** with `set_job(PrintJob)` / `set_job(None)`
3. **Add `ConnectedPrinterState` enum** with `TRANSFERRING_FILE`
4. **Add `PrintJob`/`UploadJob`/`JobProgress`/`PrinterFile`** structs
5. **Wire `job_status_interval`** from settings `timeout.sdStatus`
6. **Implement `PrinterFilesMixin`** on `ConnectedSerialPrinter` for SD card file ops
7. **Move `on_comm_*` handling** from `Printer` to `ConnectedSerialPrinter`, which calls `ConnectedPrinterListenerMixin` on `Printer`
8. **Add `emergency_stop`, `job_on_hold`, `set_job_on_hold`, `repair_communication`, `set_temperature_offset`, `get_file_position`, `get_markings`, `log_lines`, `mount_storage`, `unmount_storage`** to `Printer`/`ConnectedPrinter`
9. **Keep `ProgressMonitor`** as-is (already matches `StateMonitor` progress subset)