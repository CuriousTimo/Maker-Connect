//! More than one Marlin per agent (owner 2026-12-06: "bouw meerdere Marlins"): each Marlin
//! instance runs in a process of its own, as PrusaLink runs one process per printer
//! (`prusa/link/multi_instance/const.py:42-43`), because the OctoPrint port keeps its settings,
//! serial log, events and plugins once per process, as OctoPrint does.
//!
//! The main process keeps the page and the instance list and starts `<exe> --dir <agent's folder>
//! --marlin <instance folder>` per Marlin; that process is the device as before (its link to the
//! hub, its port, its settings file). Ours, between the two processes only (nothing on the wire
//! to the printer or the hub): one JSON line a second on the child's stdout with what the card
//! shows ([`snapshot`]), and on its stdin the page's forms for it and the WireGuard tunnel's local
//! hub. Its stdin closing (the main process gone) ends it; a child that ends while its device is
//! listed is started again after a second (ours).

use super::{Agent, HubLink, Settings, instances, server_info::ServerInfo};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The hidden flag a Marlin's process is started with.
pub(crate) const FLAG: &str = "--marlin";

/// A running child: the process and its stdin.
pub(crate) struct Link {
    process: Child,
    stdin: ChildStdin,
}

/// Main process: the device's process, started now and again whenever it ends, until the device
/// is removed ([`stop`]).
pub(crate) fn supervise(agent: &Arc<Agent>) {
    // ponytail: unit tests have no agent binary to start (an integration test runs the real one).
    if cfg!(test) {
        return;
    }
    let agent = agent.clone();
    std::thread::spawn(move || {
        while !agent.gone() {
            if let Err(e) = run_once(&agent) {
                log::warn!("{}: its process: {e}", agent.title());
            }
            if !agent.gone() {
                std::thread::sleep(Duration::from_secs(1));
            }
        }
    });
}

fn run_once(agent: &Arc<Agent>) -> std::io::Result<()> {
    let root = agent.dir.parent().unwrap_or(Path::new("."));
    let mut process = Command::new(std::env::current_exe()?)
        .arg("--dir")
        .arg(root)
        .arg(FLAG)
        .arg(agent.id())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let (stdin, stdout) = (process.stdin.take(), process.stdout.take());
    let (Some(stdin), Some(stdout)) = (stdin, stdout) else {
        let _ = process.kill();
        return Ok(());
    };
    *agent.child.lock().unwrap() = Some(Link { process, stdin });
    if agent.gone() {
        stop(agent);
    }
    let mut told: Option<Option<String>> = None;
    for line in BufReader::new(stdout).lines() {
        let Ok(snap) = serde_json::from_str::<Value>(&line?) else {
            continue;
        };
        // an `UPGRADE` to this Marlin put the new build in place: the agent hands over
        if snap["hand_over"] == true {
            super::update::hand_over(&std::env::current_exe()?);
        }
        mirror(agent, &snap);
        let local = super::wireguard::local_hub();
        if told.as_ref() != Some(&local) {
            send(agent, &json!({ "local_hub": local }));
            told = Some(local);
        }
    }
    if let Some(mut link) = agent.child.lock().unwrap().take() {
        let status = link.process.wait()?;
        log::warn!("{}: its process ended ({status})", agent.title());
    }
    Ok(())
}

/// Main process: the device's process ended, when it is removed.
pub(crate) fn stop(agent: &Agent) {
    if let Some(mut link) = agent.child.lock().unwrap().take() {
        let _ = link.process.kill();
        let _ = link.process.wait();
    }
}

/// Main process: a form of the page for this device (`/module`, `/reset`, `/hub`), done by its
/// process.
pub(crate) fn forward(agent: &Agent, path: &str, form: &HashMap<String, String>) {
    send(agent, &json!({ "path": path, "form": form }));
}

fn send(agent: &Agent, message: &Value) {
    if let Some(link) = agent.child.lock().unwrap().as_mut() {
        let _ = writeln!(link.stdin, "{message}");
    }
}

/// What the card shows, as the child has it.
pub(crate) fn snapshot(agent: &Agent) -> Value {
    let link = *agent.hub.lock().unwrap();
    let ago = |t: Option<Instant>| t.map(|t| t.elapsed().as_secs_f64());
    json!({
        "settings": agent.settings().text(),
        "code": agent.code.lock().unwrap().clone(),
        "status": agent.status.lock().unwrap().clone(),
        "since": ago(link.since),
        "last": ago(link.last),
        "server": agent.server.lock().unwrap().as_ref().map(|s| json!({
            "release": s.release,
            "extensions": s.extensions,
            "wants": s.wants,
        })),
    })
}

/// Main process: the card's fields from a child's [`snapshot`].
pub(crate) fn mirror(agent: &Agent, snap: &Value) {
    if let Some(text) = snap["settings"].as_str() {
        *agent.settings.lock().unwrap() = Settings::parse(text);
    }
    *agent.code.lock().unwrap() = snap["code"].as_str().map(str::to_owned);
    if let Some(status) = snap["status"].as_str() {
        agent.set_status(status);
    }
    let at = |key: &str| {
        snap[key]
            .as_f64()
            .and_then(|s| Instant::now().checked_sub(Duration::from_secs_f64(s)))
    };
    *agent.hub.lock().unwrap() = HubLink {
        since: at("since"),
        last: at("last"),
    };
    if agent.hub.lock().unwrap().since.is_some() {
        // this build on trial reached the hub through its Marlin (`update.rs`)
        super::update::reached_hub();
    }
    let names = |v: &Value| -> Vec<String> {
        v.as_array()
            .into_iter()
            .flatten()
            .filter_map(|n| n.as_str().map(str::to_owned))
            .collect()
    };
    *agent.server.lock().unwrap() = snap["server"].as_object().map(|s| ServerInfo {
        release: s["release"].as_str().unwrap_or_default().to_owned(),
        extensions: names(&s["extensions"]),
        wants: names(&s["wants"]),
    });
}

/// Child process: the one Marlin in `<dir>/<folder>`, run as the main process ran it before;
/// its card's fields to stdout each second, the page's forms from stdin.
pub(crate) fn run(dir: &Path, folder: &str) {
    super::update::IN_CHILD.store(true, std::sync::atomic::Ordering::SeqCst);
    super::AGENT_ID.get_or_init(|| super::load_agent_id(dir));
    let d = dir.join(folder);
    let s = Settings::load(&d, super::Kind::Marlin.printer_type());
    let engine = Arc::new(std::sync::Mutex::new(maker_connect_engine::Engine::new()));
    let agent = Arc::new(Agent::new(super::Kind::Marlin, d, s, engine));
    super::start(&agent);
    let me = agent.clone();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if let Ok(message) = serde_json::from_str::<Value>(&line) {
                apply(&me, &message);
            }
        }
        // the main process is gone
        std::process::exit(0);
    });
    let mut out = std::io::stdout();
    loop {
        if writeln!(out, "{}", snapshot(&agent))
            .and_then(|_| out.flush())
            .is_err()
        {
            std::process::exit(0);
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// Child process: a message from the main process.
fn apply(agent: &Arc<Agent>, message: &Value) {
    if let Some(local) = message.get("local_hub") {
        super::wireguard::set_local_hub(local.as_str().map(str::to_owned));
        // the hub's address changed: as `set_wireguard` does for each device
        if let Some(ws) = agent.ws.lock().unwrap().clone() {
            ws.disconnect();
        }
        return;
    }
    let form: HashMap<String, String> = message["form"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
        .collect();
    match message["path"].as_str() {
        Some("/module") => super::set_module(agent, &form),
        Some("/reset") => super::reset(agent),
        Some("/hub") => {
            let hub: instances::Hub = super::hub_from_form(&form);
            let mut s = agent.settings.lock().unwrap();
            super::set_hub(&mut s, &hub);
            s.save(&agent.dir);
        }
        _ => {}
    }
}
