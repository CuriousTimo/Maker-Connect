use super::*;

/// #59: the About tab's Update offers only the hub's own release; nothing without the hub's
/// release; the last result from the new build.
#[test]
fn update_card_offers_only_the_hubs_release() {
    let tags = Ok(vec!["agent-v0.4.0".to_owned(), "agent-v0.3.0".to_owned()]);
    let card = update_card(None, false, Some("v0.3.0 · build 1a2b3c4"), Some(&tags));
    assert_eq!(card.matches("name=tag").count(), 1);
    assert!(card.contains(r#"name=tag value="agent-v0.3.0""#), "{card}");
    assert!(card.contains("<dt>agent-v0.4.0</dt><dd>not this hub's release</dd>"));
    let card = update_card(None, false, None, Some(&tags));
    assert!(!card.contains("name=tag") && card.contains("does not say its release"));
    assert!(update_card(None, false, None, None).contains("Check for updates"));
    assert!(update_card(None, true, None, Some(&tags)).contains("under way"));
    let last = maker_connect_update::Outcome {
        at: 0,
        from: "v0.2.0".into(),
        to: "v0.3.0".into(),
        ok: true,
        note: String::new(),
    };
    assert!(update_card(Some(&last), false, None, None).contains("v0.2.0 → v0.3.0: works"));
}

fn dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "mc-agent-test-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// The agent's id is drawn once, kept in `agent.ini`, and drawn anew only when it is not one.
#[test]
fn the_agent_id_is_kept() {
    let root = dir();
    let id = load_agent_id(&root);
    assert_eq!(id.len(), 32);
    assert!(
        id.chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    );
    assert_eq!(
        std::fs::read_to_string(root.join("agent.ini")).unwrap(),
        format!("[agent]\nid = {id}\n")
    );
    assert_eq!(load_agent_id(&root), id);
    std::fs::write(root.join("agent.ini"), "[agent]\nid = nope\n").unwrap();
    let new = load_agent_id(&root);
    assert!(new != id && new.len() == 32);
    let _ = std::fs::remove_dir_all(&root);
}

/// A device's address on the page, on or off: an IP address for the Star and the charger, an
/// identifier `guess_backend` takes for a Brother; anything else is not taken.
#[test]
fn a_host_is_taken_only_when_the_device_takes_it() {
    let form = |h: &str| std::collections::HashMap::from([("host".to_owned(), h.to_owned())]);
    assert_eq!(
        form_host(Kind::Tsp143, &form(" 192.168.60.154 ")).as_deref(),
        Some("192.168.60.154")
    );
    assert_eq!(form_host(Kind::MegaCell, &form("printer.local")), None);
    assert_eq!(
        form_host(Kind::Ql580n, &form("tcp://192.168.60.152")).as_deref(),
        Some("tcp://192.168.60.152")
    );
    assert_eq!(form_host(Kind::Ql1060n, &form("192.168.60.152")), None);
    assert!(has_host(Kind::Tsp143) && !has_host(Kind::Marlin));
    // part 14: a pyvisa resource name of a class the port covers
    assert_eq!(
        form_host(Kind::Scpi, &form("TCPIP::192.168.1.20::5025::SOCKET")).as_deref(),
        Some("TCPIP::192.168.1.20::5025::SOCKET")
    );
    assert_eq!(
        form_host(Kind::Scpi, &form("ASRL/dev/ttyUSB0::INSTR")).as_deref(),
        Some("ASRL/dev/ttyUSB0::INSTR")
    );
    assert_eq!(
        form_host(Kind::Scpi, &form("TCPIP::192.168.1.20::INSTR")),
        None
    );
    assert_eq!(form_host(Kind::Scpi, &form("192.168.1.20")), None);
}

/// Part 14: an SCPI instrument's read termination is kept in `[pyvisa]`, written escaped;
/// none is pyvisa's default and writes nothing.
#[test]
fn an_scpi_read_termination_is_kept() {
    for t in [None, Some("\n"), Some("\r\n"), Some("\r")] {
        let s = Settings {
            printer_type: "scpi.instrument",
            host: "TCPIP::192.168.1.20::5025::SOCKET".to_owned(),
            read_termination: t.map(str::to_owned),
            ..Settings::default()
        };
        let text = s.text();
        assert_eq!(text.contains("[pyvisa]"), t.is_some());
        let back = Settings::parse(&text);
        assert_eq!(back.read_termination.as_deref(), t);
        assert_eq!(back.host, s.host);
    }
    assert!(
        Settings::parse("[pyvisa]\nread_termination = \\\\n\n")
            .read_termination
            .is_none()
    );
}

/// A Marlin's connection as chosen on the page is kept in `[connection]`; AUTO is empty and 0.
#[test]
fn the_marlin_connection_is_kept() {
    let dir = dir();
    let marlin = Kind::Marlin.printer_type();
    let mut s = Settings::load(&dir, marlin);
    assert_eq!((s.serial_port.as_str(), s.baudrate), ("", 0), "AUTO");
    s.serial_port = "/dev/ttyUSB4".into();
    s.baudrate = 250000;
    s.usb = "1a86:7523 if=0 at=8-1.3".into();
    s.save(&dir);
    assert!(
        std::fs::read_to_string(Settings::path(&dir))
            .unwrap()
            .ends_with(
                "\n[connection]\nport = /dev/ttyUSB4\nbaudrate = 250000\nusb = 1a86:7523 if=0 at=8-1.3\n"
            )
    );
    let back = Settings::load(&dir, marlin);
    assert_eq!(
        (back.serial_port.as_str(), back.baudrate, back.usb.as_str()),
        ("/dev/ttyUSB4", 250000, "1a86:7523 if=0 at=8-1.3")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// `[octoprint]` is read, kept on save, and given to OctoPrint as its config.yaml would be.
#[test]
fn the_octoprint_settings_are_kept() {
    let dir = dir();
    let marlin = Kind::Marlin.printer_type();
    Settings::load(&dir, marlin);
    let text = std::fs::read_to_string(Settings::path(&dir)).unwrap()
        + "\n[octoprint]\nserial.sdCancelCommand = M524\nserial.timeout.communication = 30\n";
    std::fs::write(Settings::path(&dir), text).unwrap();
    let mut s = Settings::load(&dir, marlin);
    s.on = true;
    s.save(&dir);
    let back = Settings::load(&dir, marlin);
    assert_eq!(
        back.octoprint,
        [
            ("serial.sdCancelCommand".to_owned(), "M524".to_owned()),
            ("serial.timeout.communication".to_owned(), "30".to_owned())
        ]
    );
    assert_eq!(
        octoprint_config(&back.octoprint),
        json!({"serial": {"sdCancelCommand": "M524", "timeout": {"communication": 30}}})
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The settings file is PrusaLink's `prusa_printer_settings.ini` as configparser writes it
/// (`key = value`, Python's `True`/`False`), read back as written; a serial is drawn once.
#[test]
fn the_settings_file_as_prusalink_keeps_it() {
    let dir = dir();
    let pnp = Kind::Pnp.printer_type();
    let drawn = Settings::load(&dir, pnp);
    assert!(drawn.serial.starts_with("MC") && drawn.serial.len() == 18);
    assert_eq!(Settings::load(&dir, pnp).serial, drawn.serial, "drawn once");
    let s = Settings {
        printer_type: pnp,
        hostname: "192.168.60.67".into(),
        tls: false,
        port: 8460,
        token: "t0k3n".into(),
        serial: "MC0011223344556677".into(),
        on: true,
        ..Settings::default()
    };
    s.save(&dir);
    assert_eq!(
        std::fs::read_to_string(Settings::path(&dir)).unwrap(),
        "[printer]\ntype = dymo.labelmanager-pnp\nserial = MC0011223344556677\n\n\
         [service::connect]\nhostname = 192.168.60.67\ntls = False\nport = 8460\ntoken = t0k3n\n\n\
         [module]\non = True\n"
    );
    let back = Settings::load(&dir, pnp);
    assert_eq!(
        (
            back.hostname.as_str(),
            back.tls,
            back.port,
            back.token.as_str(),
            back.serial.as_str(),
            back.on
        ),
        (
            "192.168.60.67",
            false,
            8460,
            "t0k3n",
            "MC0011223344556677",
            true
        )
    );
    assert_eq!(back.server().as_deref(), Some("http://192.168.60.67:8460"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(Settings::path(&dir))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "the token is not for others");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// `make_fingerprint` (`prusa/link/util.py:153-159`): `sha256(sn.encode()).hexdigest()`,
/// the value CPython 3.13 gives for this serial.
#[test]
fn the_fingerprint_is_prusalinks() {
    let s = Settings {
        serial: "MC0011223344556677".into(),
        ..Settings::default()
    };
    assert_eq!(
        s.fingerprint(),
        "0ca5a92567ae13a3864ac94beb9bca2997046b9a509fd138edbf6dc98fb06ed1"
    );
}

/// No hub address, no server; otherwise the address as the SDK makes it
/// (`Printer.connect_url`, `__init__.py:189-205`).
#[test]
fn the_server_from_the_settings() {
    assert_eq!(Settings::default().server(), None);
    let url = |host: &str, tls: bool, port: u16| {
        Settings {
            hostname: host.into(),
            tls,
            port,
            ..Settings::default()
        }
        .server()
        .unwrap()
    };
    // Its doctests.
    assert_eq!(url("connect", true, 0), "https://connect");
    assert_eq!(url("connect", false, 0), "http://connect");
    assert_eq!(url("connect", false, 8000), "http://connect:8000");
}

/// The DYMO's telemetry: what the port read goes out under the names the hub reads; what it
/// did not read is not sent.
#[test]
fn the_dymo_tells_what_the_port_read() {
    let t = maker_connect_protocol::Telemetry {
        cassette: Some(true),
        battery_percent: Some(80),
        raw_status: Some("00 00".into()),
        ..Default::default()
    };
    assert_eq!(
        Value::Object(dymo_telemetry(&t)),
        json!({"media_loaded": true, "battery_percent": 80, "raw_status": "00 00"})
    );
    assert!(dymo_telemetry(&maker_connect_protocol::Telemetry::default()).is_empty());
}

/// The LabelWriter during a job: its state by the driver's keyword (part 3).
#[test]
fn the_labelwriter_tells_the_drivers_state() {
    let t = |kw: Option<&str>| maker_connect_protocol::Telemetry {
        state_reason: kw.map(str::to_owned),
        ..Default::default()
    };
    assert_eq!(
        lw450_state(&t(Some("com.dymo.out-of-paper-error"))),
        State::Attention
    );
    assert_eq!(
        lw450_state(&t(Some("com.dymo.general-error"))),
        State::Error
    );
    assert_eq!(lw450_state(&t(None)), State::Printing);
}

/// #219: two of one kind, each its own folder, serial and registration, loaded back as they
/// were; a kind kept to one (a second Marlin) refused with why; Remove deletes only its own
/// folder and takes it off the list.
#[test]
fn devices_are_instances() {
    let root = dir().join("instances");
    let home = Home {
        dir: root.clone(),
        engine: Arc::new(Mutex::new(Engine::new())),
        devices: Default::default(),
    };
    let a = home.add(Kind::Ql580n).unwrap();
    let b = home.add(Kind::Ql580n).unwrap();
    assert_eq!(
        (a.id(), b.id()),
        ("brother-ql-580n-1".into(), "brother-ql-580n-2".into())
    );
    assert_eq!(b.title(), "Brother QL-580N 2");
    a.settings.lock().unwrap().token = "token-a".into();
    a.settings().save(&a.dir);
    b.settings.lock().unwrap().token = "token-b".into();
    b.settings().save(&b.dir);
    assert_ne!(a.settings().serial, b.settings().serial);
    let m = home.add(Kind::Marlin).unwrap();
    let m2 = home.add(Kind::Marlin).unwrap();
    assert_eq!(m2.id(), "marlin-2");
    assert_ne!(m.settings().serial, m2.settings().serial);
    let why = home.add(Kind::Cameras).and(home.add(Kind::Cameras));
    assert!(why.map(|_| ()).unwrap_err().contains("one per agent"));
    let list = instances::List::load(&root);
    assert_eq!(&list.folders[..3], [a.id(), b.id(), m.id()]);
    let back: Vec<(Kind, Settings)> = list
        .folders
        .iter()
        .map(|f| {
            let k = instances::kind_of(&root, f).unwrap();
            (k, Settings::load(&root.join(f), "x"))
        })
        .collect();
    assert_eq!(back[0].0, Kind::Ql580n);
    assert_eq!(
        back[0].1.printer_type, "brother.ql-580n",
        "read from the file"
    );
    assert_eq!(
        (back[0].1.token.as_str(), back[1].1.token.as_str()),
        ("token-a", "token-b")
    );
    assert_eq!(back[1].1.serial, b.settings().serial);
    home.remove(&a.id());
    assert!(a.gone() && !a.dir.exists() && b.dir.exists() && m.dir.exists());
    assert_eq!(
        instances::List::load(&root).folders[..3],
        [b.id(), m.id(), m2.id()]
    );
    // the next number past the highest listed
    assert_eq!(home.add(Kind::Ql580n).unwrap().id(), "brother-ql-580n-3");
    // #220: two LabelWriter 450s, each by its URI; the same URI again refused; a model with no PPD
    // refused
    let lw = |sn: &str, mdl: &str| Found {
        uri: format!("usb://DYMO/{}?serial={sn}", mdl.replace(' ', "%20")),
        device_id: format!("MFG:DYMO;CMD: ;MDL:{mdl};CLASS:PRINTER;"),
        mfg: "DYMO".into(),
        mdl: mdl.into(),
    };
    let la = home
        .add_labelwriter(&lw("a-serial", "LabelWriter 450"))
        .unwrap();
    let lb = home
        .add_labelwriter(&lw("b-serial", "LabelWriter 450"))
        .unwrap();
    assert_eq!(la.title(), "DYMO LabelWriter 450 · a-serial");
    assert_eq!(lb.settings().printer_type, "dymo.labelwriter-450");
    assert_ne!(la.id(), lb.id());
    let again = home.add_labelwriter(&lw("a-serial", "LabelWriter 450"));
    assert!(again.map(|_| ()).unwrap_err().contains("added already"));
    let none = home.add_labelwriter(&lw("c", "LabelWriter 550"));
    assert!(none.map(|_| ()).unwrap_err().contains("not supported"));
    for d in home.devices() {
        home.remove(&d.id());
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// Each device its own folder and type: the PnP keeps `dymo/`.
#[test]
fn each_device_its_own_settings_file() {
    assert_eq!(
        Kind::ALL.map(|k| (k.folder(), k.printer_type())),
        [
            ("dymo", "dymo.labelmanager-pnp"),
            ("dymo-labelwriter", "dymo.labelwriter-450"),
            ("marlin", "marlin.fdm"),
            ("laser", "grbl.laser"),
            ("cameras", "maker-connect.cameras"),
            ("riden", "riden.rd6006"),
            ("megacell", "megacell.charger"),
            ("silhouette", "silhouette.cutter"),
            ("scale", "dymo.m-scale"),
            ("brother-ql-580n", "brother.ql-580n"),
            ("brother-ql-1060n", "brother.ql-1060n"),
            ("star-tsp143", "star.tsp143"),
            ("scpi", "scpi.instrument"),
            ("oepl", "oepl.radio"),
            ("meter", "openosc.meter"),
        ]
    );
}

/// A form as the page posts it, `+` and `%XX` decoded.
#[test]
fn the_pages_form() {
    let form = parse_form("hostname=hub+one&port=8460&tls=on&x=%3C%26%3E");
    assert_eq!(form["hostname"], "hub one");
    assert_eq!(form["port"], "8460");
    assert_eq!(form["x"], "<&>");
}

/// The SDK's queue (`__init__.py:319-339`, `858-905`): an event waits in it while there is no
/// socket, and goes in its turn; with no token or no server it is skipped.
/// Turned off and on again (Turn off, Turn on), a device keeps its socket: the
/// next send dials it again.
#[test]
fn a_device_turned_off_and_on_keeps_its_socket() {
    let dir = std::env::temp_dir().join(format!("mc-agent-onoff-{}", std::process::id()));
    let agent = Arc::new(Agent::new(
        Kind::Pnp,
        dir.clone(),
        Settings::load(&dir, Kind::Pnp.printer_type()),
        Arc::new(Mutex::new(Engine::new())),
    ));
    setup_link(&agent);
    let ws = agent.ws.lock().unwrap().clone().expect("set up");
    agent.module_off();
    let kept = agent.ws.lock().unwrap().clone().expect("kept");
    assert!(Arc::ptr_eq(&ws, &kept));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_event_waits_for_the_socket() {
    let dir = std::env::temp_dir().join(format!("mc-agent-queue-{}", std::process::id()));
    let mut settings = Settings::load(&dir, Kind::Marlin.printer_type());
    settings.hostname = "127.0.0.1".into();
    settings.port = 8460;
    settings.token = "t".into();
    let agent = Arc::new(Agent::new(
        Kind::Marlin,
        dir.clone(),
        settings,
        Arc::new(Mutex::new(Engine::new())),
    ));
    assert!(!loop_step(&agent), "nothing queued");
    agent
        .queue
        .lock()
        .unwrap()
        .push_back(json!({"event": "INFO"}));
    agent
        .queue
        .lock()
        .unwrap()
        .push_back(json!({"event": "FINISHED"}));
    // No socket yet: the first is put back, behind the second.
    assert!(loop_step(&agent));
    let names = |a: &Agent| -> Vec<String> {
        a.queue
            .lock()
            .unwrap()
            .iter()
            .map(|e| e["event"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(names(&agent), ["FINISHED", "INFO"]);
    // No token: skipped.
    agent.settings.lock().unwrap().token.clear();
    assert!(loop_step(&agent));
    assert_eq!(names(&agent), ["INFO"]);
    // `event_cb` puts into the queue (it sends nothing itself).
    agent.settings.lock().unwrap().token = "t".into();
    info_changed(&agent);
    assert!(agent.event_cb.lock().unwrap().is_none(), "no link set up");
    // Attaching the storage sends MEDIUM_INSERTED (`Filesystem.attach`, `files.py`).
    setup_link(&agent);
    folder_update(&agent).unwrap();
    info_changed(&agent);
    assert_eq!(names(&agent), ["INFO", "MEDIUM_INSERTED", "INFO"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// #237: `INFO` carries `fs.storages()` (`__init__.py:413`): a Marlin's `gcodes`, attached
/// by `setup_link`; a laser has none.
#[test]
fn info_names_the_storages() {
    for (kind, expected) in [(Kind::Marlin, vec!["gcodes"]), (Kind::Laser, vec![])] {
        let dir = std::env::temp_dir().join(format!(
            "mc-agent-storages-{}-{}",
            kind.printer_type(),
            std::process::id()
        ));
        let settings = Settings::load(&dir, kind.printer_type());
        let agent = Arc::new(Agent::new(
            kind,
            dir.clone(),
            settings,
            Arc::new(Mutex::new(Engine::new())),
        ));
        setup_link(&agent);
        folder_update(&agent).unwrap();
        let info = send_info(&agent).unwrap().kwargs;
        let storages = info["storages"].as_array().unwrap();
        let names: Vec<&str> = storages
            .iter()
            .map(|s| s["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, expected);
        if let Some(s) = storages.first() {
            assert_eq!(s["mountpoint"], "/gcodes");
            assert_eq!(s["type"], "LOCAL");
            assert_eq!(s["read_only"], false);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// #237: the SDK's file handlers (`__init__.py:526-595`) on a Marlin's `gcodes`, each answer
/// as the SDK's `Command` sends it.
#[test]
fn the_file_handlers() {
    use maker_connect_sdk::consts::Event;
    let dir = std::env::temp_dir().join(format!("mc-agent-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let gcodes = dir.join("gcodes");
    std::fs::create_dir_all(gcodes.join("box/inner")).unwrap();
    std::fs::write(gcodes.join("a.gcode"), "G28\n").unwrap();
    std::fs::write(gcodes.join("box/b.gcode"), "G28\n").unwrap();
    let settings = Settings::load(&dir, Kind::Marlin.printer_type());
    let agent = Arc::new(Agent::new(
        Kind::Marlin,
        dir.clone(),
        settings,
        Arc::new(Mutex::new(Engine::new())),
    ));
    let quiet: EventCallback = Arc::new(|_, _, _, _, _| {});
    setup_storage(&agent, &quiet);
    folder_update(&agent).unwrap();
    type Sent = Arc<Mutex<Vec<(Event, Kwargs)>>>;
    let sent: Sent = Default::default();
    let to = sent.clone();
    let command = Command::new(Arc::new(move |event, _, _, _, kwargs| {
        to.lock().unwrap().push((event, kwargs));
    }));
    setup_files(&agent, &command);
    let mut id = 0;
    let mut run = |name: &str, kwargs: Option<Value>| {
        id += 1;
        command.accept(id, name, None, kwargs, false);
        command.run();
        sent.lock().unwrap().pop().unwrap()
    };
    // FAILED carries `error=repr(err)`, REJECTED its `reason` (`command.py:183-198`).
    let reason = |kwargs: &Kwargs| {
        kwargs
            .get("error")
            .or(kwargs.get("reason"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned()
    };

    // SEND_FILE_INFO
    let (event, kwargs) = run("SEND_FILE_INFO", Some(json!({"path": "/gcodes/a.gcode"})));
    assert_eq!(event, Event::FileInfo);
    assert_eq!(kwargs["path"], "/gcodes/a.gcode");
    let (event, kwargs) = run("SEND_FILE_INFO", None);
    assert_eq!(event, Event::Failed);
    assert_eq!(
        reason(&kwargs),
        "ValueError('SEND_FILE_INFO requires kwargs')"
    );
    let (event, kwargs) = run("SEND_FILE_INFO", Some(json!({"path": "/gcodes/none"})));
    assert_eq!(
        (event, reason(&kwargs)),
        (Event::Rejected, "File not found".into())
    );

    // CREATE_FOLDER, CREATE_DIRECTORY
    let (event, _) = run("CREATE_FOLDER", Some(json!({"path": "/gcodes/new/deep"})));
    assert_eq!(event, Event::Finished);
    assert!(gcodes.join("new/deep").is_dir());
    let (event, _) = run("CREATE_DIRECTORY", Some(json!({"path": "/gcodes/new"})));
    assert_eq!(event, Event::Finished, "exist_ok");
    let (event, kwargs) = run("CREATE_FOLDER", Some(json!({"path": 5})));
    assert_eq!(
        (event, reason(&kwargs)),
        (
            Event::Failed,
            "TypeError('expected str, bytes or os.PathLike object, not int')".into()
        )
    );

    // DELETE_FILE: not while it is printed, the job IN_PROGRESS (`prusa_link.py:512-516`).
    {
        let mut job = agent.job.lock().unwrap();
        job.select("/gcodes/a.gcode", 4, None, Some(1));
        job.state_changed(State::Printing);
    }
    let (event, kwargs) = run("DELETE_FILE", Some(json!({"path": "/gcodes/a.gcode"})));
    assert_eq!(
        (event, reason(&kwargs)),
        (
            Event::Failed,
            "ValueError('This file is currently printed')".into()
        )
    );
    let (event, kwargs) = run("DELETE_FOLDER", Some(json!({"path": "/gcodes"})));
    assert_eq!(
        (event, reason(&kwargs)),
        (
            Event::Failed,
            "ValueError('The file inside of this folder is currently printed')".into()
        )
    );
    // FINISHED: the job is ENDING, no longer IN_PROGRESS, so the file may go.
    agent.job.lock().unwrap().state_changed(State::Finished);
    assert_eq!(printed_file(&agent), None);
    let (event, _) = run("DELETE_FILE", Some(json!({"path": "/gcodes/a.gcode"})));
    assert_eq!(event, Event::Finished);
    assert!(!gcodes.join("a.gcode").exists());
    // Not in the tree (nothing watched it in): `None.to_dict()`.
    let (event, kwargs) = run("DELETE_FILE", Some(json!({"path": "/gcodes/zz"})));
    assert_eq!(
        (event, reason(&kwargs)),
        (
            Event::Failed,
            "AttributeError(\"'NoneType' object has no attribute 'to_dict'\")".into()
        )
    );
    let (event, kwargs) = run("DELETE_FILE", Some(json!({"nopath": 1})));
    assert_eq!(
        (event, reason(&kwargs)),
        (
            Event::Failed,
            "ValueError('DELETE_FILE requires kwargs')".into()
        )
    );

    // DELETE_FOLDER, DELETE_DIRECTORY: `os.rmdir` unless `force`.
    let (event, kwargs) = run("DELETE_FOLDER", Some(json!({"path": "/gcodes/box"})));
    assert_eq!(event, Event::Failed);
    // `repr` of the `OSError` of `os.rmdir`: ENOTEMPTY and the OS's text. On Windows
    // ERROR_DIR_NOT_EMPTY is ENOTEMPTY, 41 (`PC/errmap.h:126`), its text without the dot
    // (`Python/errors.c:964-965`).
    #[cfg(target_os = "linux")]
    let expected = "OSError(39, 'Directory not empty')";
    #[cfg(target_os = "macos")]
    let expected = "OSError(66, 'Directory not empty')";
    #[cfg(windows)]
    let expected = "OSError(41, 'The directory is not empty')";
    assert_eq!(reason(&kwargs), expected);
    let (event, _) = run(
        "DELETE_DIRECTORY",
        Some(json!({"path": "/gcodes/box", "force": true})),
    );
    assert_eq!(event, Event::Finished);
    assert!(!gcodes.join("box").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// #237: `FolderStorage.update` each `DIR_RESCAN_INTERVAL` (`storage.py:65-83`, `:255-279`):
/// a folder gone is made again and stays attached; one that cannot be read is detached
/// (`MEDIUM_EJECTED`), and attached again once it can (`MEDIUM_INSERTED`).
#[test]
fn the_folder_is_looked_at_again() {
    use maker_connect_sdk::consts::Event;
    let dir = std::env::temp_dir().join(format!("mc-agent-rescan-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let settings = Settings::load(&dir, Kind::Marlin.printer_type());
    let agent = Arc::new(Agent::new(
        Kind::Marlin,
        dir.clone(),
        settings,
        Arc::new(Mutex::new(Engine::new())),
    ));
    let events: Arc<Mutex<Vec<Event>>> = Default::default();
    let to = events.clone();
    let event_cb: EventCallback = Arc::new(move |event, _, _, _, _| {
        to.lock().unwrap().push(event);
    });
    let fs = Arc::new(Filesystem::new("/", Some(event_cb)));
    *agent.fs.lock().unwrap() = Some(fs.clone());
    let names = |fs: &Filesystem| -> Vec<String> {
        fs.storages()
            .unwrap()
            .iter()
            .map(|s| s["name"].as_str().unwrap().to_owned())
            .collect()
    };
    folder_update(&agent).unwrap();
    assert_eq!(names(&fs), ["gcodes"]);
    assert_eq!(*events.lock().unwrap(), [Event::MediumInserted]);

    std::fs::remove_dir_all(dir.join("gcodes")).unwrap();
    folder_update(&agent).unwrap();
    assert!(dir.join("gcodes").is_dir(), "ensure_directory");
    assert_eq!(names(&fs), ["gcodes"]);
    assert_eq!(events.lock().unwrap().len(), 1, "no event: still attached");

    // `os.access(R_OK)` of a folder that exists is always true on Windows.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let gcodes = dir.join("gcodes");
        std::fs::set_permissions(&gcodes, std::fs::Permissions::from_mode(0o000)).unwrap();
        // root reads it anyway (`os.access` says so), so the rest only for others.
        if !pyos::access(os_path_str(&gcodes).as_bytes(), pyos::R_OK).unwrap() {
            folder_update(&agent).unwrap();
            assert!(names(&fs).is_empty());
            assert_eq!(events.lock().unwrap().last(), Some(&Event::MediumEjected));
        }
        std::fs::set_permissions(&gcodes, std::fs::Permissions::from_mode(0o755)).unwrap();
        folder_update(&agent).unwrap();
        assert_eq!(names(&fs), ["gcodes"]);
        assert_eq!(events.lock().unwrap().last(), Some(&Event::MediumInserted));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// #237: `inotify_loop` takes a file put in `gcodes` into the tree and tells Connect
/// (`FILE_CHANGED`), so its handlers find it.
#[test]
fn the_loop_follows_the_folder() {
    use maker_connect_sdk::consts::Event;
    let dir = std::env::temp_dir().join(format!("mc-agent-watch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let settings = Settings::load(&dir, Kind::Marlin.printer_type());
    let agent = Arc::new(Agent::new(
        Kind::Marlin,
        dir.clone(),
        settings,
        Arc::new(Mutex::new(Engine::new())),
    ));
    let events: Arc<Mutex<Vec<Event>>> = Default::default();
    let to = events.clone();
    let event_cb: EventCallback = Arc::new(move |event, _, _, _, _| {
        to.lock().unwrap().push(event);
    });
    setup_storage(&agent, &event_cb);
    folder_update(&agent).unwrap();
    let me = agent.clone();
    std::thread::spawn(move || inotify_loop(&me));
    std::fs::write(dir.join("gcodes/new.gcode"), "G28\n").unwrap();
    let fs = agent.fs.lock().unwrap().clone().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    // The node goes into the tree first, then FILE_CHANGED (`_process_create`).
    while fs.get("/gcodes/new.gcode").is_none()
        || !events.lock().unwrap().contains(&Event::FileChanged)
    {
        assert!(Instant::now() < deadline, "not followed");
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// #69: a device's card says whether the hub takes its telemetry, and since when.
#[test]
fn the_card_says_the_link_to_the_hub() {
    let dir = std::env::temp_dir()
        .join(format!("mc-agent-card-{}", std::process::id()))
        .join("labelwriter-450");
    let mut settings = Settings::load(&dir, Kind::LabelWriter.printer_type());
    settings.token = "t".into();
    settings.on = true;
    let agent = Agent::new(
        Kind::LabelWriter,
        dir,
        settings,
        Arc::new(Mutex::new(Engine::new())),
    );
    let card = device_card(&agent);
    assert!(card.contains(">Not connected</span>"), "{card}");
    assert!(
        card.contains("<dt>Hub</dt><dd data-live=\"labelwriter-450.hub\">not connected</dd>"),
        "{card}"
    );
    agent.hub_seen(true);
    let card = device_card(&agent);
    assert!(card.contains(">Connected</span>"), "{card}");
    assert!(
        card.contains("<dt>Hub</dt><dd data-live=\"labelwriter-450.hub\">connected for 0 min · last contact now</dd>"),
        "{card}"
    );
    agent.hub_seen(false);
    let card = device_card(&agent);
    assert!(
        card.contains("<dt>Hub</dt><dd data-live=\"labelwriter-450.hub\">not connected · last contact 0 min ago</dd>"),
        "{card}"
    );
    // `/events`: the same text, and the page's shape; the shape changes with the card's
    // make-up (here: turned off), not with its text.
    let agent = Arc::new(agent);
    let devices = [agent.clone()];
    let now: serde_json::Value = serde_json::from_str(&live(&devices)).unwrap();
    assert_eq!(
        now["live"]["labelwriter-450.hub"],
        "not connected · last contact 0 min ago"
    );
    assert_eq!(now["live"]["labelwriter-450.state"]["class"], "warn");
    assert_eq!(now["live"]["hub.devices"], "0 of 1 connected");
    let before = now["shape"].clone();
    agent.hub_seen(true);
    let now: serde_json::Value = serde_json::from_str(&live(&devices)).unwrap();
    assert_eq!(now["shape"], before);
    agent.settings.lock().unwrap().on = false;
    let now: serde_json::Value = serde_json::from_str(&live(&devices)).unwrap();
    assert_ne!(now["shape"], before);
    agent.settings.lock().unwrap().on = true;
    // The hub's theme switch, the same button and script.
    let page = page(&devices, None);
    assert!(page.contains(r#"<body data-shape=""#) && page.contains(LIVE_JS));
    assert!(!page.contains("http-equiv=refresh"));
    assert!(page.contains(r#"class=theme data-theme-btn aria-label="Theme: Auto">Auto</button>"#));
    assert!(page.contains(THEME_SWITCH) && page.contains("localStorage.getItem(\"mc-theme\")"));
}

/// #191: Turn on / Turn off on every device's card, in the same place; a Marlin's or a laser's
/// port chosen in the Turn on form while it is off, shown while it is on; no Connect or
/// Disconnect.
#[test]
fn turn_on_and_off_on_every_card() {
    for kind in Kind::ALL {
        let dir = std::env::temp_dir().join(format!(
            "mc-agent-toggle-{}-{}",
            kind.folder(),
            std::process::id()
        ));
        let agent = Agent::new(
            kind,
            dir.clone(),
            Settings::load(&dir, kind.printer_type()),
            Arc::new(Mutex::new(Engine::new())),
        );
        let device = agent.id();
        let card = device_card(&agent);
        assert!(
            card.contains(r#"<input type=hidden name=on value="1">"#),
            "{card}"
        );
        assert!(
            card.contains(&format!(
                r#"<button class="btn primary" form="module-{device}">Turn on</button>"#
            )),
            "{card}"
        );
        assert_eq!(card.contains("<select name=port>"), kind.serial(), "{card}");
        assert!(
            !card.contains("Connect<") && !card.contains("Disconnect"),
            "{card}"
        );
        assert!(!card.contains("action=/connection"), "{card}");
        // Turned on (a laser with no port chosen, a Marlin on AUTO: the test opens nothing
        // when no port is there)
        agent.settings.lock().unwrap().on = true;
        let card = device_card(&agent);
        assert!(
            card.contains(&format!(
                r#"<button class="btn" form="module-{device}">Turn off</button>"#
            )),
            "{card}"
        );
        assert!(!card.contains("<select name=port>"), "{card}");
        assert_eq!(
            card.contains("<dt>Serial port</dt>"),
            kind.serial(),
            "{card}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// #191: a Marlin's Turn on keeps the port and baud rate it carries; Turn off keeps them for the
/// next Turn on; `KEEP` keeps the chosen device.
#[test]
fn turn_on_carries_the_port() {
    let dir = std::env::temp_dir().join(format!("mc-agent-port-{}", std::process::id()));
    let mut s = Settings::load(&dir, Kind::Marlin.printer_type());
    choose_port(
        &mut s,
        &parse_form("device=marlin&on=1&port=%2Fdev%2Fnot-there&baudrate=115200"),
    );
    assert_eq!(
        (s.serial_port.as_str(), s.baudrate),
        ("/dev/not-there", 115200)
    );
    choose_port(
        &mut s,
        &parse_form("device=marlin&on=1&port=KEEP&baudrate=250000"),
    );
    assert_eq!(
        (s.serial_port.as_str(), s.baudrate),
        ("/dev/not-there", 115200)
    );
    // Turn off carries no port: nothing changes
    choose_port(&mut s, &parse_form("device=marlin&on=0"));
    assert_eq!(
        (s.serial_port.as_str(), s.baudrate),
        ("/dev/not-there", 115200)
    );
    choose_port(
        &mut s,
        &parse_form("device=marlin&on=1&port=AUTO&baudrate=0"),
    );
    assert_eq!((s.serial_port.as_str(), s.baudrate), ("", 0));
    let agent = Agent::new(
        Kind::Marlin,
        dir.clone(),
        s,
        Arc::new(Mutex::new(Engine::new())),
    );
    assert_eq!(
        port_row(&agent, &agent.settings()),
        "<dt>Serial port</dt><dd>AUTO · AUTO</dd>"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
