use super::*;

/// PrusaLink's `inotify_loop` (`sdk_augmentation/printer.py:196-204`), started with the SDK's
/// other threads (`start`, `:154-161`): `self.inotify_handler()`, then `sleep(0.2)`; an
/// exception is logged and the loop goes on, without the sleep. The handler is read again each
/// time, as `attach` replaces it. Its events come from notify's own thread (`files.rs`), where
/// the reference's come from the kernel's queue. Ours: with no handler (notify could not start,
/// where the SDK's `InotifyHandler(self.fs)` raises in `Printer.__init__`), the loop ends; it has
/// no `__inotify_running` to stop it, as the agent's other threads run until it ends.
pub(crate) fn inotify_loop(agent: &Agent) {
    while !agent.gone() {
        let Some(handler) = agent.inotify.lock().unwrap().clone() else {
            log::error!("no file watcher: the folder's changes are not followed");
            return;
        };
        match handler.call(0) {
            Ok(()) => std::thread::sleep(Duration::from_secs_f64(0.2)),
            Err(err) => log::error!("Unhandled exception: {}", err.repr()),
        }
    }
}

/// The device's storage, the folder its files are in: `gcodes` for a Marlin, `labels` for a
/// label printer; none for a laser (#163) or the cameras device.
fn storage(kind: Kind) -> Option<&'static str> {
    match kind {
        Kind::Marlin => Some(marlin::STORAGE),
        Kind::Pnp | Kind::LabelWriter | Kind::Ql580n | Kind::Ql1060n | Kind::Tsp143 => {
            Some("labels")
        }
        // Part 15: a tag's picture, as a label.
        Kind::Oepl => Some("labels"),
        Kind::Cutter => Some(cutter::STORAGE),
        Kind::Laser
        | Kind::Cameras
        | Kind::Psu
        | Kind::MegaCell
        | Kind::Scale
        | Kind::Scpi
        | Kind::OpenOsc => None,
    }
}

/// PrusaLink's `DIR_RESCAN_INTERVAL` (`const.py:80`): how often `FolderStorage` looks at its
/// folder.
const DIR_RESCAN_INTERVAL: f64 = 1.0;

/// The SDK's `Filesystem` and `InotifyHandler` (`__init__.py:168-169`: `Filesystem(sep=os.sep,
/// event_cb=self.event_cb)`), and PrusaLink's `FolderStorage` of the device's folder in a thread of
/// its own (`storage_controller.py:95-99`), each `DIR_RESCAN_INTERVAL` from the start of the last
/// look (`ThreadedUpdatable`, `loop_until`, `updatable.py:39-57`, `util.py:51-73`).
///
/// Ours: `sep` stays `/`, as the paths Connect sends are split by it; the folder is the agent's
/// own (`storage`), never configured, so `BLACKLISTED_PATHS`/`BLACKLISTED_NAMES`
/// (`storage.py:46-60`) are not applied; a label printer's is its `labels` folder (no PrusaLink of
/// its own).
pub(crate) fn setup_storage(agent: &Arc<Agent>, event_cb: &EventCallback) {
    let fs = Arc::new(Filesystem::new("/", Some(event_cb.clone())));
    *agent.inotify.lock().unwrap() = new_handler(&fs);
    *agent.fs.lock().unwrap() = Some(fs);
    if storage(agent.kind).is_some() {
        let me = agent.clone();
        std::thread::spawn(move || {
            while !me.gone() {
                let last_called = Instant::now();
                if let Err(err) = folder_update(&me) {
                    // `loop_until` has no `try`: the exception ends the thread.
                    log::error!("Unhandled exception: {}", err.repr());
                    return;
                }
                let every = Duration::from_secs_f64(DIR_RESCAN_INTERVAL);
                std::thread::sleep(every.saturating_sub(last_called.elapsed()));
            }
        });
    }
}

/// `InotifyHandler(self.fs)`, `None` when notify cannot start.
fn new_handler(fs: &Arc<Filesystem>) -> Option<Arc<InotifyHandler>> {
    match InotifyHandler::new(fs.clone()) {
        Ok(handler) => Some(Arc::new(handler)),
        Err(err) => {
            log::error!("the file watcher: {}", err.repr());
            None
        }
    }
}

/// `Storage.update` (`storage.py:65-83`) of `FolderStorage`: what `get_storage` finds against
/// what was attached, each new folder attached (`folder_attach`, `prusa_link.py:934-936`), each
/// gone detached (`folder_detach`, `:938-940`), then the set kept. The lock keeps one update at a
/// time.
pub(crate) fn folder_update(agent: &Agent) -> Result<(), maker_connect_sdk::files::Error> {
    let mut attached = agent.folders.lock().unwrap();
    let new_storage_set = folder_get_storage(agent);
    let added: Vec<&String> = new_storage_set.difference(&attached).collect();
    let removed: Vec<&String> = attached.difference(&new_storage_set).collect();
    let fs = agent.fs.lock().unwrap().clone().expect("setup_storage");
    for path in added {
        log::info!("Newly attached {path}");
        // `printer.attach(path, os.path.basename(path))` (`__init__.py:888-904`).
        let name = Path::new(path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        fs.from_dir(path, &name, StorageType::Local, None)?;
        *agent.inotify.lock().unwrap() = new_handler(&fs);
    }
    for path in removed {
        log::info!("Detached {path}");
        // `printer.detach(os.path.basename(path))` (`__init__.py:906-912`).
        let name = Path::new(path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        fs.detach(&name)?;
        *agent.inotify.lock().unwrap() = new_handler(&fs);
    }
    *attached = new_storage_set;
    Ok(())
}

/// `FolderStorage.get_storage` (`storage.py:255-269`) of the device's one folder: made when it
/// does not exist (`ensure_directory`, `util.py:113-116`), logged when that fails, kept when it
/// exists and is readable (`dir_belongs`, `:271-279`).
fn folder_get_storage(agent: &Agent) -> std::collections::HashSet<String> {
    let mut new_directory_set = std::collections::HashSet::new();
    let Some(storage) = storage(agent.kind) else {
        return new_directory_set;
    };
    let path = agent.dir.join(storage);
    let directory = os_path_str(&path);
    if !pyos::exists(directory.as_bytes())
        && let Err(err) = std::fs::create_dir_all(&path)
    {
        log::error!("Cannot create a directory at {directory}: {err}");
    }
    let exists = pyos::exists(directory.as_bytes());
    let readable = exists && pyos::access(directory.as_bytes(), pyos::R_OK).unwrap_or(false);
    if exists && readable {
        new_directory_set.insert(directory);
    } else {
        log::warn!("Directory {directory} does not exist or isn't readable.");
    }
    new_directory_set
}

/// The SDK's file handlers, set in every `Printer` (`__init__.py:138-145`).
pub(crate) fn setup_files(agent: &Arc<Agent>, command: &Command) {
    let me = agent.clone();
    let info: CommandHandler = Arc::new(move |cmd| get_file_info(&me, cmd));
    command.set_handler(consts::Command::SendFileInfo, info);
    for name in [
        consts::Command::CreateFolder,
        consts::Command::CreateDirectory,
    ] {
        let me = agent.clone();
        let create: CommandHandler = Arc::new(move |cmd| create_folder(&me, cmd));
        command.set_handler(name, create);
    }
    let me = agent.clone();
    let delete: CommandHandler = Arc::new(move |cmd| delete_file(&me, cmd));
    command.set_handler(consts::Command::DeleteFile, delete);
    for name in [
        consts::Command::DeleteFolder,
        consts::Command::DeleteDirectory,
    ] {
        let me = agent.clone();
        let delete: CommandHandler = Arc::new(move |cmd| delete_folder(&me, cmd));
        command.set_handler(name, delete);
    }
}

/// `caller.kwargs["path"]` of a file handler, `message` raised when the kwargs lack it
/// (`if not caller.kwargs or "path" not in caller.kwargs`). A path that is not a `str` fails
/// as the handler's first use of it does: `attr` of it (`str.split`/`str.strip`), or, with no
/// `attr`, `os.path` (`TypeError`).
fn path_kwarg(cmd: &Command, message: &str, attr: Option<&str>) -> Result<String, HandlerError> {
    let failed = |e: String| HandlerError::Failed(e);
    let kwargs = cmd
        .kwargs()
        .filter(py_truthy)
        .filter(|k| k.get("path").is_some())
        .ok_or_else(|| failed(value_error(message)))?;
    let path = &kwargs["path"];
    match (path.as_str(), attr) {
        (Some(path), _) => Ok(path.to_owned()),
        (None, Some(attr)) => Err(failed(format!(
            "AttributeError({})",
            repr_str(&format!(
                "'{}' object has no attribute '{attr}'",
                py_type(path)
            ))
        ))),
        (None, None) => Err(failed(format!(
            "TypeError('expected str, bytes or os.PathLike object, not {}')",
            py_type(path)
        ))),
    }
}

/// The SDK's `self.fs` and `self.inotify_handler`, both set up by `setup_storage`.
pub(crate) fn fs_and_handler(agent: &Agent) -> (Arc<Filesystem>, Option<Arc<InotifyHandler>>) {
    let fs = agent.fs.lock().unwrap().clone().expect("setup_storage");
    (fs, agent.inotify.lock().unwrap().clone())
}

/// `self.inotify_handler.get_abs_os_path(path)`.
pub(crate) fn abs_os_path(
    handler: Option<&InotifyHandler>,
    path: &str,
) -> Result<String, HandlerError> {
    let Some(handler) = handler else {
        return Err(HandlerError::Failed(
            "AttributeError(\"'NoneType' object has no attribute 'get_abs_os_path'\")".into(),
        ));
    };
    handler
        .get_abs_os_path(path)
        .map_err(|err| HandlerError::Failed(err.repr()))
}

/// `get_file_info` (`__init__.py:526-538` at dea3ad5).
fn get_file_info(agent: &Agent, cmd: &Command) -> Result<Finish, HandlerError> {
    let path = path_kwarg(cmd, "SEND_FILE_INFO requires kwargs", Some("split"))?;
    let (fs, _) = fs_and_handler(agent);
    let mut finish = Finish::new(Source::Connect);
    finish.event = Some(consts::Event::FileInfo);
    // PrusaLink's `get_file_info` (`sdk_augmentation/printer.py:73-92`): a path on the card is
    // `sd_file_info`.
    finish.kwargs = if sd_card::file_is_on_sd(&path) {
        sd_card::sd_file_info(&fs, &path)
    } else {
        fs.file_info(&path)
    }
    .map_err(maker_connect_sdk::fileinfo::Error::into_handler_error)?;
    Ok(finish)
}

/// `self.fs.get(path).to_dict()["read_only"]`, `True` when truthy.
fn read_only(fs: &Filesystem, path: &str) -> Result<bool, HandlerError> {
    let Some(node) = fs.get(path) else {
        return Err(HandlerError::Failed(
            "AttributeError(\"'NoneType' object has no attribute 'to_dict'\")".into(),
        ));
    };
    match node.to_dict(true).get("read_only") {
        Some(value) => Ok(py_truthy(value)),
        None => Err(HandlerError::Failed("KeyError('read_only')".into())),
    }
}

/// `delete_file` (`__init__.py:549-564`).
fn delete_file(agent: &Agent, cmd: &Command) -> Result<Finish, HandlerError> {
    let name = cmd.command_name().unwrap_or_default();
    let path = path_kwarg(cmd, &format!("{name} requires kwargs"), Some("strip"))?;
    let (fs, handler) = fs_and_handler(agent);
    if read_only(&fs, &path)? {
        return Err(HandlerError::Failed(value_error("File is read only")));
    }
    if printed_file(agent).as_deref() == Some(path.as_str()) {
        return Err(HandlerError::Failed(value_error(
            "This file is currently printed",
        )));
    }
    let abs_path = abs_os_path(handler.as_deref(), &path)?;
    maker_connect_sdk::files::delete(&abs_path, false, false)
        .map_err(|err| HandlerError::Failed(err.repr()))?;
    Ok(Finish::new(Source::Connect))
}

/// `delete_folder` (`__init__.py:566-583`).
fn delete_folder(agent: &Agent, cmd: &Command) -> Result<Finish, HandlerError> {
    let name = cmd.command_name().unwrap_or_default();
    let path = path_kwarg(cmd, &format!("{name} requires kwargs"), Some("strip"))?;
    let (fs, handler) = fs_and_handler(agent);
    if read_only(&fs, &path)? {
        return Err(HandlerError::Failed(value_error("Folder is read only")));
    }
    // `if caller.kwargs["path"] in self.printed_file_cb()`: a substring.
    if printed_file(agent).is_some_and(|printed| printed.contains(&path)) {
        return Err(HandlerError::Failed(value_error(
            "The file inside of this folder is currently printed",
        )));
    }
    let abs_path = abs_os_path(handler.as_deref(), &path)?;
    let force = cmd
        .kwargs()
        .and_then(|k| k.get("force").cloned())
        .is_some_and(|f| py_truthy(&f));
    maker_connect_sdk::files::delete(&abs_path, true, force)
        .map_err(|err| HandlerError::Failed(err.repr()))?;
    Ok(Finish::new(Source::Connect))
}

/// `create_folder` (`__init__.py:585-595`): `os.makedirs(abs_path, exist_ok=True)`.
fn create_folder(agent: &Agent, cmd: &Command) -> Result<Finish, HandlerError> {
    let name = cmd.command_name().unwrap_or_default();
    let path = path_kwarg(cmd, &format!("{name} requires kwargs"), None)?;
    let (_, handler) = fs_and_handler(agent);
    let abs_path = abs_os_path(handler.as_deref(), &path)?;
    maker_connect_sdk::pyos::makedirs(abs_path.as_bytes(), true)
        .map_err(|err| HandlerError::Failed(err.repr()))?;
    Ok(Finish::new(Source::Connect))
}

/// The SDK's `printed_file_cb`: a Marlin's as PrusaLink sets it (`prusa_link.py:198`, `:512-516`,
/// [`job::Job::printed_file`]). Ours, for a label printer (no PrusaLink of its own): the Connect
/// path of the label being printed, `None` when none is.
pub(crate) fn printed_file(agent: &Agent) -> Option<String> {
    if agent.kind == Kind::Marlin {
        return agent.job.lock().unwrap().printed_file();
    }
    let label = agent.label.lock().unwrap();
    let (_, file) = label.as_ref()?;
    connect_path(agent, file)
}

/// The download handlers and manager (`__init__.py:149-154`, `:168-174`), the manager's loop in
/// a thread of its own as PrusaLink runs it (`sdk_augmentation/printer.py:40`, `:205-208`), on
/// the one `Filesystem` of [`setup_storage`].
pub(crate) fn setup_download(agent: &Arc<Agent>, command: &Command, event_cb: EventCallback) {
    let me = agent.clone();
    let download: CommandHandler = Arc::new(move |cmd| start_connect_download(&me, cmd));
    command.set_handler(consts::Command::StartConnectDownload, download);
    let me = agent.clone();
    let stop: CommandHandler = Arc::new(move |cmd| transfer_stop(&me, cmd));
    command.set_handler(consts::Command::StopTransfer, stop);
    let me = agent.clone();
    let info: CommandHandler = Arc::new(move |cmd| transfer_info(&me, cmd));
    command.set_handler(consts::Command::SendTransferInfo, info);
    if agent.kind.labelwriter() {
        let me = agent.clone();
        let stop: CommandHandler = Arc::new(move |_| stop_print(&me));
        command.set_handler(consts::Command::StopPrint, stop);
    }

    let fs = agent.fs.lock().unwrap().clone().expect("setup_storage");
    let me = agent.clone();
    let conn_details: ConnDetailsCallback =
        Arc::new(move || (me.settings().server(), me.headers(true)));
    let me = agent.clone();
    let printed_file: PrintedFileCallback = Arc::new(move || printed_file(&me));
    let me = agent.clone();
    let finished: DownloadFinishedCallback = Arc::new(move |t| {
        label_downloaded(&me, t);
        Ok(())
    });
    let mgr = Arc::new(DownloadMgr::new(
        fs,
        agent.transfer(),
        conn_details,
        event_cb,
        printed_file,
        finished,
    ));
    *agent.download.lock().unwrap() = Some(mgr.clone());
    std::thread::spawn(move || mgr.run_loop());
}

/// `if self.transfer.in_progress and self.transfer.start_ts: kwargs['transfer_id'] = ...`
/// (`event_cb`, `__init__.py:331-332`).
pub(crate) fn event_transfer_id(agent: &Agent, kwargs: &mut Kwargs) {
    let transfer = agent.transfer();
    let (in_progress, start_ts, transfer_id) = {
        let d = transfer.data();
        (
            d.type_ != TransferType::NoTransfer,
            d.start_ts,
            d.transfer_id,
        )
    };
    if in_progress && start_ts != 0.0 {
        kwargs.insert("transfer_id".into(), transfer_id.into());
    }
}

/// The transfer's telemetry (`telemetry`, `__init__.py:355-360`); `false` when it raises (a
/// `progress` of size 0), which leaves the telemetry out.
pub(crate) fn telemetry_transfer(agent: &Agent, kwargs: &mut Kwargs) -> bool {
    let transfer = agent.transfer();
    let (in_progress, start_ts, transfer_id) = {
        let d = transfer.data();
        (
            d.type_ != TransferType::NoTransfer,
            d.start_ts,
            d.transfer_id,
        )
    };
    if !(in_progress && start_ts != 0.0) {
        return true;
    }
    let (Ok(progress), Ok(remaining)) = (transfer.progress(), transfer.time_remaining()) else {
        return false;
    };
    kwargs.insert("transfer_id".into(), transfer_id.into());
    kwargs.insert("transfer_progress".into(), progress.into());
    kwargs.insert("transfer_time_remaining".into(), remaining.into());
    kwargs.insert("transfer_transferred".into(), transfer.transferred().into());
    kwargs.insert(
        "time_transferring".into(),
        transfer.time_transferring().into(),
    );
    true
}

/// `start_connect_download` (`__init__.py:457-483` at dea3ad5): the download goes to the
/// download loop; the command ends with what `DownloadMgr.start` gave. The tape the hub names
/// (`tape_size_mm`, the extension's) is kept for the print.
fn start_connect_download(agent: &Agent, cmd: &Command) -> Result<Finish, HandlerError> {
    let name = consts::Command::StartConnectDownload;
    let failed = |e: String| HandlerError::Failed(e);
    let kwargs = cmd.kwargs().filter(py_truthy).ok_or_else(|| {
        failed(value_error(&format!(
            "Command.{} requires kwargs",
            name.value()
        )))
    })?;

    let Some(server) = agent.settings().server() else {
        return Err(failed("RuntimeError('Printer.server must be set!')".into()));
    };

    let missing = |key: &str| {
        failed(value_error(&format!(
            "Command.{} requires kwarg {}.",
            name.value(),
            repr_str(key)
        )))
    };
    let arg = |key: &str| kwargs.get(key).ok_or_else(|| missing(key));
    // "/p/teams/{team_id}/files/{hash}/raw".format(**caller.kwargs)
    let uri = format!(
        "/p/teams/{}/files/{}/raw",
        py_str(arg("team_id")?),
        py_str(arg("hash")?)
    );
    let path = arg("path")?;
    let Some(path) = path.as_str() else {
        return Err(failed(format!(
            "TypeError('expected str, bytes or os.PathLike object, not {}')",
            py_type(path)
        )));
    };
    let printing = kwargs.get("printing").is_some_and(py_truthy);
    let selecting = kwargs.get("selecting").is_some_and(py_truthy);
    let hash = py_str(arg("hash")?);
    let team_id = arg("team_id")?.clone();
    // The extension's kwarg of each device (parts 2 and 3).
    let media = match agent.kind {
        Kind::Pnp => (
            kwargs["tape_size_mm"].as_u64().map(|t| t as u32),
            None,
            None,
        ),
        Kind::LabelWriter | Kind::Ql580n | Kind::Ql1060n | Kind::Tsp143 => {
            (None, kwargs["page_size"].as_str().map(str::to_owned), None)
        }
        // Part 15: the tag's address; without it the job is refused (`label_downloaded`).
        Kind::Oepl => (None, None, kwargs["tag_mac"].as_str().map(str::to_owned)),
        Kind::Marlin
        | Kind::Laser
        | Kind::Cameras
        | Kind::Psu
        | Kind::MegaCell
        | Kind::Cutter
        | Kind::Scale
        | Kind::Scpi
        | Kind::OpenOsc => (None, None, None),
    };
    let mgr = agent
        .download
        .lock()
        .unwrap()
        .clone()
        .expect("the download manager");
    let mut retval = mgr
        .start(
            TransferType::FromConnect,
            path,
            Some(&format!("{server}{uri}")),
            Some(printing),
            Some(selecting),
            Some(cmd.command_id()),
            Some(&hash),
            Some(team_id),
        )
        .map_err(|err| failed(err.repr()))?;
    if retval.event != Some(consts::Event::Rejected) {
        agent.media.lock().unwrap().insert(cmd.command_id(), media);
    }
    retval.source = Source::Connect;
    Ok(retval)
}

/// A path as the SDK's port takes it (`maker_connect_sdk::pyos::path_bytes`: on Windows with `/`).
pub(crate) fn os_path_str(path: &std::path::Path) -> String {
    String::from_utf8_lossy(&maker_connect_sdk::pyos::path_bytes(path)).into_owned()
}

/// `transfer_stop` (`__init__.py:485-492`).
fn transfer_stop(agent: &Agent, cmd: &Command) -> Result<Finish, HandlerError> {
    let transfer = agent.transfer();
    if let Some(id) = cmd.kwargs().and_then(|k| k.get("transfer_id").cloned())
        && py_truthy(&id)
        && !same_transfer(&id, &transfer)
    {
        return Err(HandlerError::Failed(
            "RuntimeError('Wrong transfer_id')".into(),
        ));
    }
    transfer.stop();
    Ok(Finish::new(Source::Connect))
}

/// `transfer_info` (`__init__.py:494-503`).
fn transfer_info(agent: &Agent, cmd: &Command) -> Result<Finish, HandlerError> {
    let transfer = agent.transfer();
    if let Some(id) = cmd.kwargs().and_then(|k| k.get("transfer_id").cloned())
        && py_truthy(&id)
        && !same_transfer(&id, &transfer)
    {
        return Err(HandlerError::Failed(
            "CommandFailed('Not current transfer.')".into(),
        ));
    }
    let info = transfer
        .to_dict()
        .map_err(|err| HandlerError::Failed(err.repr()))?;
    Ok(Finish {
        source: Source::Connect,
        event: Some(consts::Event::TransferInfo),
        kwargs: info,
    })
}

/// `transfer_id == self.transfer.transfer_id`, Python's `==` of a JSON number and an int.
fn same_transfer(id: &Value, transfer: &Transfer) -> bool {
    match (id.as_f64(), transfer.data().transfer_id) {
        (Some(id), Some(current)) => id == f64::from(current),
        _ => false,
    }
}

/// `repr(ValueError(message))`
fn value_error(message: &str) -> String {
    format!("ValueError({})", repr_str(message))
}

/// `str(value)` of a JSON value, as `str.format` writes it.
fn py_str(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => "None".into(),
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        Value::Number(n) if n.is_f64() => py_float_repr(n.as_f64().unwrap_or(0.0)),
        other => other.to_string(),
    }
}

/// The Python type name of a JSON value.
fn py_type(value: &Value) -> &'static str {
    match value {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(n) if n.is_f64() => "float",
        Value::Number(_) => "int",
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    }
}
