# OctoPrint 2.0.2 Job Model Mapping (SelectedFile → PrintJob)

**Approved Reference Tree & Commit:** `reference/OctoPrint-2.0.2 @ 38fd87601464ec921eacab28315b2d7944f13f07`

---

## 1. File-by-file / method-by-method mapping from `crates/engine/src/ports/octoprint/standard.rs`

Each row: **our standard.rs location** → **2.0.2 counterpart** (file:line, verbatim def line, key behaviour).

| # | Our standard.rs (file:line) | 2.0.2 counterpart (file:line, verbatim def) | Notes |
|---|-----------------------------|---------------------------------------------|-------|
| 1 | `struct SelectedFile` (391-398) | `printer/job.py:18-41` `class PrintJob(BaseModel):` | **No 1:1 struct** — `SelectedFile` (`filename, filesize, sd, estimated_print_time, estimated_print_time_type, user`) is replaced by `PrintJob` (`storage, path, plate, display, size, date, owner, duration_estimate, filament_estimate, path_on_disk, params`) + `UploadJob` subclass. Our `SelectedFile.sd` → `PrintJob.storage == FileDestinations.PRINTER` (2.0.2 uses `PRINTER`, not `SDCARD`). `estimated_print_time` → `duration_estimate.estimate`; `estimated_print_time_type` → `duration_estimate.source`. |
| 2 | `_selected_file_mutex` (576) | `printer/standard.py:131` `self._selected_job_mutex = threading.RLock()` | Same purpose, same name. |
| 3 | `_selected_file: Attr<Option<SelectedFile>>` (578) | `printer/standard.py:132` `self._selected_job: PrintJob = None` | Field renamed `_selected_job`, type `PrintJob`. |
| 4 | `_create_estimator` (673-695) | `printer/standard.py:223-234` `def _create_estimator(self, job_type=None):` | **Verbatim 2.0.2**:<br>```python<br>def _create_estimator(self, job_type=None):<br>    if job_type is None:<br>        with self._selected_job_mutex:<br>            if self._selected_job is None:<br>                return<br>            job_type = self._selected_job.storage<br>    kwargs = {}<br>    if "job_status_interval" in inspect.signature(self._estimator_factory).parameters:<br>        kwargs["job_status_interval"] = self._connection.job_status_interval<br>    self._estimator = self._estimator_factory(job_type, **kwargs)<br>```<br>Our port at 682-686 passes `FileDestinations::PRINTER` or `LOCAL` based on `selected_file.sd`; 2.0.2 uses `self._selected_job.storage` (string `"local"` or `"printer"`). `job_status_interval` from `connector.py:125-126` (settings `timeout.sdStatus`). |
| 5 | `select_file` (1336-1400) | `printer/standard.py:826-889` `def set_job(self, job: PrintJob, print_after_select=False, pos=None, tags=None, user=None, *args, **kwargs):` | **Replaced entirely**. 1.11.8 `select_file(path, sd, printAfterSelect, user, pos)` → 2.0.2 `set_job(PrintJob, print_after_select, pos, tags, user)`. `select_file` builds `path_on_disk`/`path_in_storage`, validates, cleans recovery data, then calls `comm.selectFile(path_on_disk, sd, user, tags)`. 2.0.2 `set_job` canonicalizes `job.path = file_manager.path_in_storage(job.storage, job.path)`, sets `job.path_on_disk` if capability, checks `connection.supports_job(job)`, cleans recovery data, stores `print_after_select`/`pos`, then calls `super().set_job(...)` and `self._connection.set_job(...)`. Our `unselect_file` (1402-1415) → `set_job(None, ...)`. |
| 6 | `unselect_file` (1402-1415) | `printer/standard.py:826-889` `def set_job(self, job: PrintJob, ...)` called with `job=None` | **Verbatim 2.0.2 `set_job` when `job is None`** (lines 844-848):<br>```python<br>if job is None:<br>    super().set_job(None, tags=tags, user=user)<br>    self._connection.set_job(None, tags=tags, user=user)<br>    self._update_progress_data()<br>    return<br>```<br>`connector.py:352-356` then does `self._comm.unselectFile(); super().set_job(job)`. |
| 7 | `_set_job_data` (1847-1890) | `printer/standard.py:1884-1945` `def _set_job_data(self, job: PrintJob, user: str = None, data: dict = None):` | **Verbatim 2.0.2**:<br>```python<br>def _set_job_data(self, job: PrintJob, user: str = None, data: dict = None):<br>    with self._selected_job_mutex:<br>        if job is None:<br>            self._selected_job = None<br>            self._stateMonitor.set_job_data(<empty dict>)<br>            return<br>        _, name = self._file_manager.split_path(job.storage, job.path)<br>        estimatedPrintTime = None<br>        filament = None<br>        display_name = job.display or name<br>        if user is None: user = job.owner<br>        if job.duration_estimate: estimatedPrintTime = job.duration_estimate.estimate<br>        if job.filament_estimate: filament = {k: v.model_dump() for k, v in job.filament_estimate.items()}<br>        self._stateMonitor.set_job_data({file: {...}, estimatedPrintTime, filament, user, plate: job.plate})<br>        self._selected_job = job<br>```<br>Our version (1857-1884) manually builds `SelectedFile` from `path_on_disk`/`path_in_storage`, reads `estimated_print_time` from `FileManager`, sets `estimated_print_time_type: "analysis"`. 2.0.2 gets `estimatedPrintTime` from `job.duration_estimate.estimate` (which comes from analysis queue / file metadata) and `filament` from `job.filament_estimate`. **No `data` argument used** in 2.0.2 (present in signature but unused). |
| 8 | `_update_job_user` (1892-1902) | `printer/standard.py:1947-1960` `def _update_job_user(self, user):` | **Verbatim 2.0.2**:<br>```python<br>def _update_job_user(self, user):<br>    with self._selected_job_mutex:<br>        if self._selected_job and self._selected_job.owner != user:<br>            self._selected_job.owner = user<br>            job_data = self.get_current_job()<br>            self._stateMonitor.set_job_data({file: job_data["file"], estimatedPrintTime: job_data["estimatedPrintTime"], filament: job_data["filament"], user: user})<br>```<br>Our version updates `SelectedFile.user`; 2.0.2 mutates `self._selected_job.owner` then pushes full job data to StateMonitor. |
| 9 | `_payload_for_print_job_event` (1904-2010) | `printer/standard.py:2000-2048` `def _payload_for_print_job_event(self, job=None, position=None, fileposition=None, progress=None, action_user=None):` | **Verbatim 2.0.2**:<br>```python<br>def _payload_for_print_job_event(self, job=None, position=None, fileposition=None, progress=None, action_user=None):<br>    if job is None:<br>        with self._selected_job_mutex:<br>            if not self._selected_job: return {}\n            job = self._selected_job\n    path = job.path; storage = job.storage; size = job.size\n    name = path.rsplit("/", 1)[1] if "/" in path else path\n    result = {"connector": self._last_connected_connector, "name": name, "path": path, "origin": storage, "size": size}\n    if self._connection and self._connection.connector: result["connector"] = self._connection.connector\n    if position is not None: result["position"] = position\n    if fileposition is not None: result["fileposition"] = fileposition\n    if progress is not None: result["progress"] = int(progress * 100)\n    if job.owner is not None: result["owner"] = job.owner\n    if action_user is not None: result["user"] = action_user\n    return result\n```<br>**Key differences vs our 1.11.8 version**:<br>- 1.11.8: `location`, `print_job_file`, `print_job_size`, `print_job_user`, `fileposition`, `progress`, `action_user` (8 args)<br>- 2.0.2: `job` (PrintJob or None), `position`, `fileposition`, `progress`, `action_user` (5 args)<br>- 2.0.2 derives `name`, `path`, `origin`, `size` from `job` (PrintJob) — no `FileManager` calls<br>- 2.0.2 `progress` multiplied by 100 and cast to `int` (same as ours line 1998)<br>- 2.0.2 has **no `location` param** — `origin` comes from `job.storage` (`"local"` or `"printer"`)<br>- 2.0.2 has **no `print_job_user` param** — `owner` comes from `job.owner`<br>- 2.0.2 adds `"connector"` field (from `self._last_connected_connector` or `self._connection.connector`) |
| 10 | `on_comm_file_selected` (2282-2324) | `connector.py:731-750` `def on_comm_file_selected(self, full_path, size, sd, user=None, data=None):` | **Verbatim 2.0.2**:<br>```python<br>def on_comm_file_selected(self, full_path, size, sd, user=None, data=None):\n    if full_path is None:\n        job = None\n    else:\n        storage = FileDestinations.PRINTER if sd else FileDestinations.LOCAL\n        path = self._file_manager.path_in_storage(storage, full_path)\n        try:\n            job = self._file_manager.create_job(storage, path, owner=user)\n        except ValueError:\n            _, name = path.rsplit("/", 1) if "/" in path else (path, path)\n            job = PrintJob(storage=storage, path=path, display=name, size=size, owner=user)\n    super().set_job(job)\n    self._listener.on_printer_job_changed(job, user=user, data=data)\n```<br>Then `Printer.on_printer_job_changed` (standard.py:1317-1357) fires `FILE_SELECTED`, calls `_set_job_data`, `_create_estimator`, and if `print_after_select` calls `start_print`. Our version (2292-2323) builds payload manually, fires `FILE_SELECTED`, calls `_set_job_data(full_path, size, sd, user)`, `_create_estimator`, and handles `print_after_select`. **2.0.2 uses `create_job` factory** (filemanager) which attaches metadata/analysis; our port has no such layer. |
| 11 | `on_comm_file_transfer_started` (2548-2566) | `connector.py:778-791` `def on_comm_file_transfer_started(self, local_filename, remote_filename, filesize, user=None):` | **Verbatim 2.0.2**:<br>```python<br>def on_comm_file_transfer_started(self, local_filename, remote_filename, filesize, user=None):\n    job = UploadJob(storage=FileDestinations.PRINTER, path=remote_filename, display=remote_filename, size=filesize, owner=user)\n    super().set_job(job)\n    self._listener.on_printer_files_upload_start(job)\n    if self._progress_callback: self._progress_callback(progress=0)\n```<br>Our version (2563) calls `_set_job_data(Some(remote_filename), filesize, true, user)` + `_update_progress_data(Some(0.0), Some(0), Some(0.0), None, None)`. 2.0.2 creates an `UploadJob` (subclass of `PrintJob`), calls `super().set_job(job)` (which stores it), then notifies listener. |
| 12 | `on_comm_file_transfer_done` (2568-2576) | `connector.py:793-805` `def on_comm_file_transfer_done(self, local_filename, remote_filename, elapsed, failed=False):` | **Verbatim 2.0.2**:<br>```python<br>def on_comm_file_transfer_done(self, local_filename, remote_filename, elapsed, failed=False):\n    self._listener.on_printer_files_upload_done(self.current_job, elapsed, failed=failed)\n    if self._progress_callback:\n        if failed: self._progress_callback(failed=True)\n        else: self._progress_callback(done=True)\n        self._progress_callback = None\n    super().set_job(None)\n```<br>Our `on_comm_file_transfer_done_failed` (2050-2077) fires `TRANSFER_DONE`/`TRANSFER_FAILED`, calls callbacks, then `_set_job_data(None, None, false, None)`, `_update_progress_data(None...)`, `_set_current_z(None)`. 2.0.2 delegates to listener (`Printer.on_printer_files_upload_done` at standard.py:1663-1697) which fires `TRANSFER_DONE`/`TRANSFER_FAILED`, then `super().set_job(None)` clears the job. |
| 13 | `on_comm_file_transfer_failed` (2578-2586) | `connector.py:807-810` `def on_comm_file_transfer_failed(self, local_filename, remote_filename, elapsed):` | **Verbatim 2.0.2**:<br>```python<br>def on_comm_file_transfer_failed(self, local_filename, remote_filename, elapsed):\n    self.on_comm_file_transfer_done(local_filename, remote_filename, elapsed, failed=True)\n```<br>Same delegation pattern. |

---

## 2. Event Payload Differences: 1.11.8 `_payload_for_print_job_event` vs 2.0.2

### 1.11.8 (our port, standard.rs:1904-2010, originally standard.py:1918)
```python
def _payload_for_print_job_event(
    self,
    location=None,              # "local" | "sdcard"
    print_job_file=None,        # path
    print_job_size=None,        # int
    print_job_user=None,        # owner
    position=None,              # dict
    fileposition=None,          # int
    progress=None,              # float 0-1
    action_user=None,           # user who triggered
):
```

**Keys produced** (in order inserted into `Map`):
1. `name` (basename of path)
2. `path` (full path, for SD: stripped leading `/`)
3. `origin` ("local" | "printer" — we use `FileDestinations::SDCARD` → `"printer"`)
4. `size` (int or null)
5. `position` (if provided)
6. `fileposition` (if provided)
7. `progress` (int = progress * 100)
8. `owner` (if `print_job_user` provided)
9. `user` (if `action_user` provided)

### 2.0.2 (printer/standard.py:2000-2048)
```python
def _payload_for_print_job_event(
    self,
    job=None,                   # PrintJob or None → uses self._selected_job
    position=None,              # dict
    fileposition=None,          # int
    progress=None,              # float 0-1
    action_user=None,           # user who triggered
):
```

**Keys produced** (in order):
1. `connector` (string — `self._last_connected_connector` or `self._connection.connector`)
2. `name` (basename of `job.path`)
3. `path` (`job.path` — already canonicalized via `path_in_storage`)
4. `origin` (`job.storage` — `"local"` or `"printer"`)
5. `size` (`job.size`)
6. `position` (if provided)
7. `fileposition` (if provided)
8. `progress` (int = `int(progress * 100)`)
9. `owner` (if `job.owner` not None)
10. `user` (if `action_user` not None)

**Exact diff**:
| Aspect | 1.11.8 (ours) | 2.0.2 |
|--------|---------------|-------|
| Parameters | 8 explicit args | 5 args + `job` (PrintJob) |
| `origin` derivation | `location` arg or `selected_file.sd` | `job.storage` (`"local"`/`"printer"`) |
| `name`/`path` derivation | `FileManager.split_path` + `path_in_storage` | `job.path.rsplit("/", 1)[1]` + `job.path` |
| `size` | `print_job_size` arg or `selected_file.filesize` | `job.size` |
| `owner` | `print_job_user` arg or `selected_file.user` | `job.owner` |
| Extra field | — | `connector` (always present) |
| `progress` scaling | `(progress * 100.0) as i64` | `int(progress * 100)` |
| `location` param | Explicit `"local"`/`"sdcard"` | **Removed** — inferred from `job.storage` |
| `print_job_user` param | Explicit | **Removed** — inferred from `job.owner` |

---

## 3. PrintJob fields our port can fill without 2.0.2 file manager storage layer

We have **no metadata/analysis storage** (no `AnalysisQueue`, no `create_job` factory). The `PrintJob` fields and what we can populate:

| PrintJob field | 2.0.2 source | Can we fill? | How / Notes |
|----------------|--------------|--------------|-------------|
| `storage: str` | `FileDestinations.LOCAL` / `PRINTER` | **Yes** | From `sd` bool: `sd → "printer"`, else `"local"` |
| `path: str` | `file_manager.path_in_storage(storage, path)` | **Yes** | Our `select_file` already computes `path_in_storage` |
| `plate: int = 1` | Not used for Marlin | **Yes** (default) | Hard-code `1` |
| `display: str` | `job.display` or basename | **Yes** | Basename of path |
| `size: int = 0` | `job.size` from file stat or analysis | **Yes** | From `filesize` arg / `comm` |
| `date: datetime` | `job.date` from file stat | **Not checked** | We have no file stat layer; could use `std::fs::metadata` if path_on_disk known |
| `owner: str` | `job.owner` (user who owns job) | **Yes** | From `user` arg in `select_file` / `set_job` |
| `duration_estimate: DurationEstimate` | `job.duration_estimate` from analysis | **Partial** | We have `FileManager.estimated_print_time` → slicer estimate; can wrap as `DurationEstimate { estimate: secs, source: "analysis" }`. No filament estimate. |
| `filament_estimate: dict[str, FilamentEstimate]` | `job.filament_estimate` from analysis | **No** | No analysis layer; leave empty dict |
| `path_on_disk: str` | `file_manager.path_on_disk(storage, path)` | **Yes for LOCAL** | Our `FileManager.path_on_disk` returns the path; for PRINTER (SD) it's `None` |
| `params: dict` | `job.params` (G-code params) | **Not checked** | Not in 1.11.8; 2.0.2 uses for print-time params |

**Fields that require the 2.0.2 storage/analysis layer (not available in our port):**
- `date` — needs filesystem metadata or analysis metadata
- `filament_estimate` — needs G-code analysis
- `duration_estimate.source` other than `"analysis"` (e.g., `"statistical"`) — needs statistics from previous prints
- `params` — needs G-code parameter extraction

**Our `SelectedFile` → `PrintJob` mapping (what we can implement):**
```rust
PrintJob {
    storage: if sd { "printer" } else { "local" },
    path: path_in_storage,
    plate: 1,
    display: basename(path_in_storage),
    size: filesize.unwrap_or(0),
    date: None,                    // not checked
    owner: user.map(|s| s.to_string()),
    duration_estimate: estimated_print_time.map(|t| DurationEstimate { 
        estimate: t, 
        source: Some("analysis".to_string()) 
    }),
    filament_estimate: {},         // empty — no analysis layer
    path_on_disk: if sd { None } else { Some(path_on_disk) },
    params: None,                  // not checked
}
```

---

## 4. Grep confirmations for "none in 2.0.2"

| Our 1.11.8 method | 2.0.2 search | Result |
|-------------------|--------------|--------|
| `_selectedFile` (dict property) | `grep -r "_selectedFile" reference/OctoPrint-2.0.2/src/octoprint/printer/` | Only `@property def _selectedFile` (standard.py:267-286) — **backwards compat shim** returning dict from `_selected_job` |
| `SelectedFile` struct | `grep -r "class SelectedFile" reference/OctoPrint-2.0.2/` | **No match** — replaced by `PrintJob` |
| `on_comm_file_selected` with `data` feeding StateMonitor | `grep -A 20 "on_comm_file_selected" reference/OctoPrint-2.0.2/src/octoprint/plugins/serial_connector/connector.py` | `data` param accepted but **only passed to `on_printer_job_changed`** — not used for StateMonitor (StateMonitor gets full job data via `_set_job_data`) |
| `_setJobData` with metadata/analysis/date | `grep -A 60 "_set_job_data" reference/OctoPrint-2.0.2/src/octoprint/printer/standard.py` | Uses `job.duration_estimate`, `job.filament_estimate`, `job.date` — **all from `PrintJob`** |
| `_create_estimator` using `job_type` string | `grep -A 15 "_create_estimator" reference/OctoPrint-2.0.2/src/octoprint/printer/standard.py` | Uses `self._selected_job.storage` (string `"local"`/`"printer"`) |

---

## 5. Target Rust Types to Adapt

| Current (1.11.8 port) | 2.0.2 Target | Location |
|------------------------|--------------|----------|
| `SelectedFile` struct | **Remove** — replace with `PrintJob` / `UploadJob` | New `crates/engine/src/ports/octoprint/job.rs` |
| `_selected_file: Attr<Option<SelectedFile>>` | `_selected_job: Attr<Option<PrintJob>>` | `standard.rs` |
| `_selected_file_mutex` | `_selected_job_mutex` (same) | `standard.rs` |
| `_set_job_data` building `SelectedFile` | `_set_job_data(job: PrintJob, user, data)` pushing to StateMonitor | `standard.rs` |
| `_update_job_user` mutating `SelectedFile.user` | `_update_job_user` mutating `PrintJob.owner` | `standard.rs` |
| `_payload_for_print_job_event` 8-arg | `_payload_for_print_job_event(job, position, fileposition, progress, action_user)` | `standard.rs` |
| `select_file` / `unselect_file` | `set_job(job: Option<PrintJob>, print_after_select, pos, tags, user)` | `standard.rs` |
| `on_comm_file_selected` manual payload | Delegate to `ConnectedPrinterListenerMixin::on_printer_job_changed` | Move to `connector.rs` → calls `Printer.on_printer_job_changed` |
| `on_comm_file_transfer_started` manual `_set_job_data` | Create `UploadJob`, call `super().set_job(job)` | Move to `connector.rs` |

**New types needed** (matching 2.0.2 `printer/job.py`):
```rust
// job.rs
pub struct DurationEstimate { pub estimate: f64, pub source: Option<String> }
pub struct FilamentEstimate { pub length: Option<f64>, pub volume: Option<f64>, pub weight: Option<f64> }
pub struct PrintJob {
    pub storage: String,                    // "local" | "printer"
    pub path: String,
    pub plate: i64,                         // default 1
    pub display: String,
    pub size: i64,
    pub date: Option<DateTime<Utc>>,
    pub owner: Option<String>,
    pub duration_estimate: Option<DurationEstimate>,
    pub filament_estimate: BTreeMap<String, FilamentEstimate>,
    pub path_on_disk: Option<String>,
    pub params: Option<Value>,
}
pub struct UploadJob { .. PrintJob fields .. }
pub struct JobProgress { pub job: PrintJob, pub progress: f64, pub pos: i64, pub elapsed: f64, pub cleaned_elapsed: f64, pub left_estimate: Option<f64> }
```

**StateMonitor job_data dict keys** (2.0.2 standard.py:1926-1943) — our `ProgressMonitor` only handles progress subset; full job data is for UI callbacks (not ported).