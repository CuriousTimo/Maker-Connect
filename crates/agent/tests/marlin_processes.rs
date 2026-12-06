//! Two Marlins on one agent, each in its own process (`src/child.rs`): each with its own settings
//! and its own serial log; Remove stops only that one's process.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_maker-connect-agent");

fn root(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("mc-marlins-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

/// A Marlin's folder: off, its own serial, OctoPrint's serial log on.
fn marlin(dir: &Path, folder: &str, serial: &str) {
    let d = dir.join(folder);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(
        d.join("prusa_printer_settings.ini"),
        format!("[printer]\ntype = marlin.fdm\nserial = {serial}\n\n[module]\non = False\n\n[octoprint]\nserial.log = true\n"),
    )
    .unwrap();
}

fn wait_for(what: &str, mut ok: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(20);
    while !ok() {
        assert!(Instant::now() < until, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn serial_log(dir: &Path, folder: &str) -> String {
    std::fs::read_to_string(dir.join(folder).join("logs/serial.log")).unwrap_or_default()
}

/// Each process: its own settings file and its own serial log, a form to one changes only it.
#[test]
fn two_marlins_run_apart() {
    let dir = root("apart");
    marlin(&dir, "marlin", "MCAAAA");
    marlin(&dir, "marlin-2", "MCBBBB");
    let mut kids: Vec<_> = ["marlin", "marlin-2"]
        .iter()
        .map(|f| {
            Command::new(BIN)
                .arg("--dir")
                .arg(&dir)
                .args(["--marlin", f])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    for (kid, serial) in kids.iter_mut().zip(["MCAAAA", "MCBBBB"]) {
        let mut line = String::new();
        BufReader::new(kid.stdout.as_mut().unwrap())
            .read_line(&mut line)
            .unwrap();
        let snap: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert!(
            snap["settings"]
                .as_str()
                .unwrap()
                .contains(&format!("serial = {serial}")),
            "{snap}"
        );
    }
    // Turn on, each with a port of its own (none there: OctoPrint logs the try and fails)
    for (kid, port) in kids
        .iter_mut()
        .zip(["/nonexistent/tty-a", "/nonexistent/tty-b"])
    {
        let form = serde_json::json!({"path": "/module", "form": {"on": "1", "port": port, "baudrate": "115200"}});
        writeln!(kid.stdin.as_mut().unwrap(), "{form}").unwrap();
    }
    wait_for("each serial log", || {
        serial_log(&dir, "marlin").contains("Connecting to port /nonexistent/tty-a")
            && serial_log(&dir, "marlin-2").contains("Connecting to port /nonexistent/tty-b")
    });
    assert!(!serial_log(&dir, "marlin").contains("tty-b"));
    assert!(!serial_log(&dir, "marlin-2").contains("tty-a"));
    // the main process gone (stdin closed): each ends
    for mut kid in kids {
        drop(kid.stdin.take());
        let mut rest = String::new();
        let _ = kid.stdout.take().unwrap().read_to_string(&mut rest);
        wait_for("the process ends", || kid.try_wait().unwrap().is_some());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The whole agent: a process per listed Marlin; Remove ends only that one.
#[cfg(unix)]
#[test]
fn remove_stops_only_its_process() {
    let dir = root("remove");
    marlin(&dir, "marlin", "MCCCCC");
    marlin(&dir, "marlin-2", "MCDDDD");
    std::fs::write(
        dir.join("devices.ini"),
        "[hub]\nhostname = \nport = 0\ntls = False\n\n[devices]\nmarlin\nmarlin-2\n",
    )
    .unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let listen = format!("127.0.0.1:{port}");
    let mut agent = Command::new(BIN)
        .arg("--dir")
        .arg(&dir)
        .args(["--listen", &listen])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let running = |folder: &str| {
        let pattern = format!("{}.*--marlin {folder}$", dir.display());
        Command::new("pgrep")
            .args(["-f", &pattern])
            .output()
            .unwrap()
            .status
            .success()
    };
    wait_for("both processes", || {
        running("marlin") && running("marlin-2")
    });
    wait_for("the page", || std::net::TcpStream::connect(&listen).is_ok());
    let mut s = std::net::TcpStream::connect(&listen).unwrap();
    let body = "device=marlin-2";
    write!(s, "POST /remove HTTP/1.1\r\nHost: x\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    let mut answer = String::new();
    let _ = s.read_to_string(&mut answer);
    assert!(answer.starts_with("HTTP/1.1 303"), "{answer}");
    wait_for("marlin-2's process ends", || !running("marlin-2"));
    std::thread::sleep(Duration::from_secs(2));
    assert!(running("marlin"), "the other Marlin's process runs on");
    assert!(!dir.join("marlin-2").exists() && dir.join("marlin").exists());
    let _ = agent.kill();
    let _ = agent.wait();
    wait_for("the other process ends with the agent", || {
        !running("marlin")
    });
    let _ = std::fs::remove_dir_all(&dir);
}
