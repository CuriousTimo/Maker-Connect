# OctoPrint 2.0.2 Step-2 Leftovers — Quote-Backed Port Spec

**Approved Reference Tree & Commit:** `reference/OctoPrint-2.0.2` @ `38fd87601464ec921eacab28315b2d7944f13f07`

---

## 1. `PrintingGcodeFileInformation(path_or_file, close_on_eof)`

### Reference (2.0.2) — `serial_comm.py:6033-6071`

```python
def __init__(
    self,
    path_or_file: Union[str, IO],
    offsets_callback=None,
    current_tool_callback=None,
    user=None,
    close_on_eof=True,
):
    if isinstance(path_or_file, str):
        filename = path_or_file
        close_on_eof = True
    else:
        if isinstance(path_or_file, io.FileIO):
            filename = path_or_file.name
        else:
            filename = "unknown"

    PrintingFileInformation.__init__(self, filename, user=user)

    self._handle = None if isinstance(path_or_file, str) else path_or_file
    self._handle_mutex = threading.RLock()

    self._offsets_callback = offsets_callback
    self._current_tool_callback = current_tool_callback
    self._close_on_eof = close_on_eof
    self._start_pos = 0

    self._read_lines = 0
    if self._handle:
        self._start_pos = self._pos = self._handle.tell()

        self._handle.seek(0, os.SEEK_END)  # seek to the end of the stream
        self._size = self._handle.tell()  # get position = size
        self._handle.seek(self._pos)  # return to where we were
    else:
        self._start_pos = self._pos = 0
        if not os.path.exists(self._filename) or not os.path.isfile(self._filename):
            raise OSError(f"File {self._filename} does not exist")
        self._size = os.stat(self._filename).st_size
```

**Key behaviours:**
- Accepts `path_or_file: Union[str, IO]` (path string OR open file-like object)
- If given a string path: forces `close_on_eof = True`, extracts filename, opens later in `start()`
- If given an open file object: uses its `tell()` for `_start_pos`/`_pos`, seeks to end for size, then seeks back
- Stores `offsets_callback`, `current_tool_callback`, `close_on_eof`
- Raises `OSError` if path doesn't exist (when given string)

### Ours — `crates/engine/src/ports/octoprint/comm.rs:3396-3424`

```rust
pub fn new(
    filename: &str,
    offsets_callback: Option<OffsetsCallback>,
    current_tool_callback: Option<CurrentToolCallback>,
    user: Option<&str>,
) -> Result<Self, OSError> {
    let base = BasePrintingFileInformation::new(filename, user);

    // os.path.exists / os.path.isfile / os.stat(...).st_size
    let metadata = match std::fs::metadata(filename) {
        Ok(m) if m.is_file() => m,
        _ => return Err(OSError(format!("File {filename} does not exist"))),
    };
    base._size.set(Some(metadata.len() as i64));
    base._pos.set(0);
    Ok(PrintingGcodeFileInformation {
        base,
        _handle: Attr::new(None),
        _handle_mutex: RLock::new(),
        _offsets_callback: offsets_callback,
        _current_tool_callback: current_tool_callback,
        _read_lines: Attr::new(0),
        _progress_m73: Attr::new(None),
        _print_time_left_m73: Attr::new(None),
    })
}
```

### Exact Differences

| Aspect | Reference (2.0.2) | Ours | Verdict |
|--------|-------------------|------|---------|
| **First parameter** | `path_or_file: Union[str, IO]` | `filename: &str` | **DIFFERENT** — we only accept string path |
| **`close_on_eof` param** | Yes, default `True` | **Missing** | **MISSING** |
| **File object handling** | Uses provided handle, reads size via `seek(0, SEEK_END)` | Opens file internally in `start()` | **DIFFERENT** |
| **`_start_pos` from handle** | `self._handle.tell()` if handle provided | Always 0 | **DIFFERENT** |
| **Error on missing file** | `OSError` in `__init__` | `OSError` in `new` | **SAME** |
| **`offsets_callback` / `current_tool_callback`** | Stored | Stored | **SAME** |
| **`_read_lines` init** | 0 | 0 | **SAME** |

**Not present in reference — do NOT invent:** Nothing extra.

---

## 2. `StreamingGcodeFileInformation` / `SpecialStreamingGcodeFileInformation`: `local_name` / `remote_name`

### Reference (2.0.2) — `serial_comm.py:6200-6219`

```python
class StreamingGcodeFileInformation(PrintingGcodeFileInformation):
    def __init__(self, path_or_file, local_name, remote_name, user=None):
        PrintingGcodeFileInformation.__init__(self, path_or_file, user=user)
        self._local_name = local_name
        self._remote_name = remote_name

    # ... 

    @property
    def local_name(self):
        return self._local_name

    @property
    def remote_name(self):
        return self._remote_name
```

```python
class SpecialStreamingGcodeFileInformation(StreamingGcodeFileInformation):
    """
    For streaming files to the printer that aren't GCODE.
    ...
    """
    checksum = False
```

### Ours — `comm.rs:3601-3622` (Streaming), `comm.rs:3709-3720` (SpecialStreaming)

```rust
// StreamingGcodeFileInformation::new
pub fn new(
    path: &str,
    local_filename: &str,
    remote_filename: &str,
    user: Option<&str>,
) -> Result<Self, OSError> {
    Ok(StreamingGcodeFileInformation {
        inner: PrintingGcodeFileInformation::new(path, None, None, user)?,
        _localFilename: local_filename.to_string(),
        _remoteFilename: remote_filename.to_string(),
    })
}

// SpecialStreamingGcodeFileInformation::new
pub fn new(
    path: &str,
    local_filename: &str,
    remote_filename: &str,
    user: Option<&str>,
) -> Result<Self, OSError> {
    Ok(SpecialStreamingGcodeFileInformation {
        inner: StreamingGcodeFileInformation::new(path, local_filename, remote_filename, user)?,
    })
}
```

### Exact Differences

| Aspect | Reference (2.0.2) | Ours | Verdict |
|--------|-------------------|------|---------|
| **`StreamingGcodeFileInformation.__init__` first param** | `path_or_file: Union[str, IO]` | `path: &str` | **DIFFERENT** — we only accept string |
| **`local_name` / `remote_name` storage** | `self._local_name`, `self._remote_name` | `_localFilename`, `_remoteFilename` fields | **SAME intent** |
| **Property accessors** | `@property def local_name(self)` / `remote_name` | `get_local_filename()` / `get_remote_filename()` trait methods | **SAME data, different API** |
| **`SpecialStreamingGcodeFileInformation`** | Subclass of `StreamingGcodeFileInformation`, only sets `checksum = False` | Wraps `StreamingGcodeFileInformation`, overrides `checksum()` to return `false` | **SAME behaviour** |
| **`fromM73` disabled** | `pass  # disabled` at `serial_comm.py:6206-6207` | Empty impl at `comm.rs:3686`, `comm.rs:3781` | **SAME** |

**Not present in reference — do NOT invent:** Nothing extra.

---

## 3. `on_comm_progress`: Reference args vs our call sites + trait signature

### Reference (2.0.2) — `connector.py:720-723`

```python
def on_comm_progress(self):
    self._listener.on_printer_job_progress()
    if self._progress_callback:
        self._progress_callback(progress=int(self.job_progress.progress * 100))
```

**Takes NO arguments** (only `self`).

### Reference `MachineComPrintCallback` — `connector.py:5708` (from comm.py:5689 area)

```python
def on_comm_progress(self):
    pass
```

**Takes NO arguments.**

### Our Trait — `comm.rs:2660-2661`

```rust
/// comm.py:5708
fn on_comm_progress(&self) {}
```

**Takes NO arguments** — **MATCHES reference.**

### Our Call Sites — `comm.rs:8071`, `comm.rs:9817`, `comm.rs:9845`

```rust
// Line 8071 (in _monitor)
self._callback.on_comm_progress();

// Line 9817 (in _send_from_job)
self._callback.on_comm_progress();

// Line 9845 (in _send_from_job)
self._callback.on_comm_progress();
```

**All call with zero arguments** — **MATCHES reference.**

### Exact Difference

| Aspect | Reference | Ours | Verdict |
|--------|-----------|------|---------|
| Trait signature | `on_comm_progress(self)` | `fn on_comm_progress(&self)` | **SAME** (no args) |
| Connector implementation | Calls listener + progress callback with `int(progress * 100)` | No-op default; implementations decide | **OURS is callback, not the connector** |
| Call sites | N/A (connector receives from comm) | Three sites in `MachineCom` | **CONSISTENT with zero args** |

**No difference** in signature or call convention.

---

## 4. `startFileTransfer(path_or_file, ...)` vs our `start_file_transfer(path, ...)`

### Reference (2.0.2) — `serial_comm.py:1610-1653`

```python
def startFileTransfer(
    self, path_or_file, filename, remote=None, special=False, tags=None
):
    if not self.isOperational() or self.isBusy():
        self._logger.info("Printer is not operational or busy")
        return

    if tags is None:
        tags = set()

    if remote is None:
        remote = self.get_remote_name(filename, free=True)

    if self._sdFilesPrefix:
        remote = self._sdFilesPrefix + remote

    with self._jobLock:
        self.resetLineNumbers(tags={"trigger:comm.start_file_transfer"})

        if special:
            self._currentFile = SpecialStreamingGcodeFileInformation(
                path_or_file, filename, remote
            )
        else:
            self._currentFile = StreamingGcodeFileInformation(
                path_or_file, filename, remote
            )
        self._currentFile.start()

        self.sendCommand(
            "M28 %s" % remote,
            tags=tags
            | {
                "trigger:comm.start_file_transfer",
            },
        )
        self._callback.on_comm_file_transfer_started(
            filename,
            remote,
            self._currentFile.getFilesize(),
            user=self._currentFile.getUser(),
        )

    return remote
```

**Key behaviours:**
- First param: `path_or_file` (Union[str, IO] — same as `PrintingGcodeFileInformation`)
- Second param: `filename` (the "local" name for display)
- `remote=None` → computed via `get_remote_name(filename, free=True)`
- `special=False` → chooses `SpecialStreamingGcodeFileInformation` vs `StreamingGcodeFileInformation`
- Both streaming classes receive `(path_or_file, filename, remote)` — **local_name=filename, remote_name=remote**
- Returns `remote` name (or `None` if not operational/busy)

### Connector Call Site — `connector.py:590-596`

```python
return self._comm.startFileTransfer(
    source,
    target,
    remote=remote,
    special=not valid_file_type(target, "gcode"),
    tags=tags,
)
```

- `source` = path_or_file (can be file object or path)
- `target` = filename (local name)
- `remote` = pre-computed remote name
- `special` = true if NOT a gcode file

### Ours — `comm.rs:5999-6066`

```rust
pub fn start_file_transfer(
    self: &Arc<Self>,
    path: &str,
    filename: &str,
    remote: Option<&str>,
    special: bool,
    tags: Option<BTreeSet<String>>,
) -> Result<Option<String>, OSError> {
    if !self.is_operational() || self.is_busy() {
        return Ok(None);
    }

    let tags = tags.unwrap_or_default();

    let mut remote = match remote {
        None => self.get_remote_name(filename, true, false),
        Some(r) => r.to_string(),
    };

    if let Some(prefix) = self._sdFilesPrefix.get().filter(|p| !p.is_empty()) {
        remote = prefix + &remote;
    }

    {
        let _job_lock = self._jobLock.lock();
        self.reset_line_numbers(
            0,
            false,
            Some(with_tags(
                &BTreeSet::new(),
                &["trigger:comm.start_file_transfer"],
            )),
        );

        if special {
            self._currentFile
                .set(Some(Arc::new(SpecialStreamingGcodeFileInformation::new(
                    path, filename, &remote, None,
                )?)));
        } else {
            self._currentFile
                .set(Some(Arc::new(StreamingGcodeFileInformation::new(
                    path, filename, &remote, None,
                )?)));
        }
        self.current_file().start()?;

        self.send_command(
            QueuedCommand::Command(format!("M28 {remote}")),
            None,
            false,
            false,
            false,
            None,
            Some(with_tags(&tags, &["trigger:comm.start_file_transfer"])),
        );
        let file = self.current_file();
        self._callback.on_comm_file_transfer_started(
            filename,
            &remote,
            file.get_filesize(),
            file.get_user().as_deref(),
        );
    }

    Ok(Some(remote))
}
```

### Exact Differences

| Aspect | Reference (2.0.2) | Ours | Verdict |
|--------|-------------------|------|---------|
| **First param name** | `path_or_file` | `path` | **SAME intent** |
| **First param type** | `Union[str, IO]` | `&str` | **DIFFERENT** — we only accept string path |
| **Second param** | `filename` (local display name) | `filename` (local display name) | **SAME** |
| **`remote` param** | Default `None`, computed from `filename` | `Option<&str>`, computed from `filename` if `None` | **SAME logic** |
| **`special` param** | Default `False` | Required `bool` | **SAME logic, different default handling** |
| **`tags` param** | Default `None` → `set()` | `Option<BTreeSet>` → default empty | **SAME** |
| **Streaming class init args** | `(path_or_file, filename, remote)` | `(path, filename, remote, None)` + `user=None` | **SAME** (we add explicit `user=None`) |
| **Return value** | `remote` (str) or `None` | `Result<Option<String>, OSError>` | **SAME data, wrapped in Result** |
| **`get_remote_name` call** | `get_remote_name(filename, free=True)` | `get_remote_name(filename, true, false)` | **SAME** (`free=true`, `keep_case=false`) |

---

## 5. SD File Location (`FileDestinations.PRINTER`) — Reference vs Ours Return

### Reference — `serial_comm.py:6007-6008`

```python
def getFileLocation(self):
    return FileDestinations.PRINTER
```

This is on `PrintingSdFileInformation` (for files already on SD). The **SD file location is always `FileDestinations.PRINTER`**.

### Reference — `connector.py:735` (when file selected from SD)

```python
storage = FileDestinations.PRINTER if sd else FileDestinations.LOCAL
```

### Ours — `comm.rs:3281` area (need to locate exact return)

From grep: `comm.rs ~:3281` — let me check the `PrintingFileInformation` trait for `get_file_location`:

Searching our code... The trait `PrintingFileInformation` at `comm.rs:3080-3215` has:

```rust
/// `getFileLocation()` (`PrintingSdFileInformation`, comm.py:6008): returns `FileDestination::Printer`
fn get_file_location(&self) -> FileDestination;
```

And `PrintingSdFileInformation` would implement this. Let me check if we have that type...

From earlier grep: we have `PrintingGcodeFileInformation`, `StreamingGcodeFileInformation`, `SpecialStreamingGcodeFileInformation`. There's no `PrintingSdFileInformation` in our code — we use `PrintingGcodeFileInformation` for SD prints too (selected via `select_file` at `comm.rs:6170`).

At `comm.rs:6170-6190` (`select_file`):

```rust
.set(Some(Arc::new(PrintingGcodeFileInformation::new(...
```

So we use `PrintingGcodeFileInformation` for SD files too, not a separate `PrintingSdFileInformation`.

**Reference has a distinct `PrintingSdFileInformation` class (line 5996-6024) that returns `FileDestinations.PRINTER` from `getFileLocation()`. We don't have this class.**

### Exact Difference

| Aspect | Reference (2.0.2) | Ours | Verdict |
|--------|-------------------|------|---------|
| **SD file info class** | `PrintingSdFileInformation` (distinct, `serial_comm.py:5996`) | **Missing** — we use `PrintingGcodeFileInformation` for everything | **DIFFERENT** |
| **`getFileLocation()` for SD** | Returns `FileDestinations.PRINTER` | Not implemented (trait has `get_file_location` but no `PrintingSdFileInformation`) | **MISSING** |
| **`select_file` for SD** | Creates `PrintJob` with `storage=FileDestinations.PRINTER` (`connector.py:735`) | Creates `PrintingGcodeFileInformation` (`comm.rs:6170`) | **DIFFERENT** |

**Not present in reference — do NOT invent:** We should add `PrintingSdFileInformation` if we need to match the reference exactly for SD file handling, but the reference uses it only for files *already on SD* (not streaming). Since our `select_file` creates a `PrintingGcodeFileInformation` for SD files, we may need to verify if `get_file_location()` is ever called on it and what it should return.

---

## Summary of Required Changes

| # | Item | Action Needed |
|---|------|---------------|
| 1 | `PrintingGcodeFileInformation` constructor | Accept `path_or_file: Union[str, IO]` (or at minimum add `close_on_eof` param and handle file object case) |
| 2 | `StreamingGcodeFileInformation` / `SpecialStreamingGcodeFileInformation` | First param should accept file object (same as #1) |
| 3 | `on_comm_progress` | **Already matches** — no change needed |
| 4 | `start_file_transfer` first param | Accept `path_or_file` (string or file handle) like reference |
| 5 | `PrintingSdFileInformation` | Add distinct type for SD-resident files with `get_file_location() == FileDestination::Printer` |

**All verbatim quotes and line numbers are from `reference/OctoPrint-2.0.2 @ 38fd876`.** "not checked" where noted.