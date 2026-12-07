//! Instance: what spans the hub, for its instance admins (`docs/design/ui.md` "Instance",
//! mockup `docs/design/ui/mockups/instance.html`). Today its agents: every agent with its release,
//! computer, connection, last seen and devices, its devices grouped by the `agent_id` they send
//! (`docs/design/prusa-sdk-extension.md` part 6a).

use crate::access::Access;
use crate::pages::machine_page::ago;
use crate::store::{AgentOfHub, InstanceDevice};
use crate::{STYLE, Store, escape, failed, header};
use axum::{
    Form, Json, Router,
    extract::{Path, State},
    http::StatusCode,
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};

pub fn routes() -> Router<Store> {
    Router::new()
        .route("/instance", get(page))
        .route("/api/v1/instance/agents", get(agents))
        .route("/instance/devices/{id}/space", post(to_space))
        .route("/instance/agents/{id}/space", post(agent_to_space))
        .route("/instance/devices/{id}/forget", post(forget))
        .route(
            "/instance/devices/{id}/update",
            post(crate::access_page::update),
        )
        .route("/api/v1/instance/agents/{id}/update", post(update_agent))
}

/// The agent release this hub carries, its own (`docs/design/prusa-sdk-extension.md` 6b, "Which
/// release"; hub and agent share the workspace version): its tag, `agent-<BUILD>` as
/// `scripts/build-release.sh` names it, and its folder `<downloads>/<tag>/`, laid out as that
/// script's `dist/<tag>/`.
fn own_release(store: &Store) -> (String, std::path::PathBuf) {
    let tag = format!("agent-{}", crate::store::BUILD);
    let folder = crate::add_machine_page::downloads_dir(store.files_dir()).join(&tag);
    (tag, folder)
}

/// The builds of that release in its folder, when `SHA256SUMS` and `SHA256SUMS.sig` are there too.
fn carried(folder: &std::path::Path) -> Vec<&'static str> {
    if !folder.join("SHA256SUMS").is_file() || !folder.join("SHA256SUMS.sig").is_file() {
        return Vec::new();
    }
    crate::add_machine_page::RELEASED
        .into_iter()
        .filter(|name| folder.join(name).is_file())
        .collect()
}

/// Whether `build` (`maker-connect-agent-linux-armv6`) is the build for `system` (`linux-armv6`).
fn fits(build: &str, system: &str) -> bool {
    build
        .strip_prefix("maker-connect-agent-")
        .map(|b| b.trim_end_matches(".exe"))
        == Some(system)
}

#[derive(serde::Deserialize)]
struct UpdateForm {
    /// The build for the agent's system (`maker-connect-agent-linux-armv6`): the admin picks it,
    /// nothing on the wire says the agent's system (a wrong pick: the agent's `FAILED`).
    build: String,
}

/// What [`update_agent`] answers for an agent without a storage device (decision 2026-12-06).
const NO_STORAGE: &str = "this agent has no device with storage";

/// `POST /api/v1/instance/agents/{id}/update`: the agent updated to the hub's own release (part
/// 6b): its three files downloaded one by one (`START_CONNECT_DOWNLOAD`, `printing: false`) to a
/// storage device of the agent, then `UPGRADE` with the build's `path`. Only while every connected
/// device of the agent is idle (Connect's guard for `UPGRADE`, `states.go:59`, `VerbUpgrade:
/// {stateIdle, stateReady, stateStopped, stateFinished}`; the hub reads those four as idle). An
/// instance admin's (the route's gate); audited in that device's space.
async fn update_agent(
    access: Access,
    State(store): State<Store>,
    Path(id): Path<String>,
    Form(form): Form<UpdateForm>,
) -> Response {
    let (tag, folder) = own_release(&store);
    let Some(build) = carried(&folder)
        .into_iter()
        .find(|b| *b == form.build.as_str())
    else {
        return (
            StatusCode::NOT_FOUND,
            "this hub carries no such agent build",
        )
            .into_response();
    };
    let devices = match store.agent_machines(&id).await {
        Ok(devices) => devices,
        Err(error) => return failed(error),
    };
    if devices.is_empty() {
        return (StatusCode::NOT_FOUND, "no such agent").into_response();
    }
    // An agent that sent its computer (part 6a) gets only its own system's build: the agent refuses
    // another anyway, after all three files have gone (ours).
    let system = devices.iter().find_map(|(m, ..)| {
        let c = m.details.as_ref()?.computer.as_ref()?;
        maker_connect_update::system(c.get("os")?.as_str()?, c.get("platform")?.as_str()?)
    });
    if system.is_some_and(|s| !fits(build, &s)) {
        return (
            StatusCode::CONFLICT,
            "that build is not for this agent's system",
        )
            .into_response();
    }
    if devices.iter().any(|(m, ..)| {
        m.online
            && m.details.as_ref().and_then(|d| d.agent_release.as_deref())
                == Some(crate::store::BUILD)
    }) {
        return (StatusCode::CONFLICT, "the agent already runs this release").into_response();
    }
    if devices.iter().any(|(m, ..)| {
        m.online
            && m.telemetry
                .as_ref()
                .is_some_and(|t| t.state != maker_connect_protocol::MachineState::Idle)
    }) {
        return (StatusCode::CONFLICT, "a device of the agent is not idle").into_response();
    }
    // The device it goes through: connected, in a space (the download's `team_id`), with a storage.
    let through = devices.iter().find_map(|(m, space, token)| {
        let storage = m
            .details
            .as_ref()?
            .storages
            .iter()
            .find(|s| !s.read_only && !s.path.is_empty())?;
        (m.online && m.link == "prusa-connect").then_some(())?;
        Some((m, (*space)?, token, storage.path.clone()))
    });
    let Some((machine, space, token, mountpoint)) = through else {
        return (StatusCode::CONFLICT, NO_STORAGE).into_response();
    };
    let mut files = Vec::new();
    // Ours: the build, then its list and signature; `UPGRADE` reads all three only once named.
    for name in [build, "SHA256SUMS", "SHA256SUMS.sig"] {
        match tokio::fs::read(folder.join(name)).await {
            Ok(bytes) => files.push((name.to_owned(), sha256(&bytes))),
            Err(error) => return failed(error),
        }
    }
    let mut update = crate::store::AgentUpdate {
        machine: machine.id.clone(),
        link: machine.link.clone(),
        token: token.clone(),
        space,
        tag: tag.clone(),
        folder,
        mountpoint,
        build: build.to_owned(),
        files,
        next: 0,
        command: None,
        by: access.actor.clone(),
        failed: None,
    };
    {
        let mut legacy = store.lock().unwrap();
        send_next(&mut legacy, &mut update);
        if update.command.is_none() {
            return (StatusCode::CONFLICT, "the device takes no commands").into_response();
        }
        legacy.agent_updates.insert(id, update);
    }
    let there = Access {
        space,
        ..access.clone()
    };
    let _ = store
        .audit(
            &there,
            "updated an agent",
            &machine.name,
            &format!("to {tag}, {build}, on the Instance page"),
        )
        .await;
    StatusCode::ACCEPTED.into_response()
}

/// A file's sha256, in hex: the download's `hash`.
fn sha256(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Queues an update's next command: the next file's download, after the last `UPGRADE`.
fn send_next(legacy: &mut crate::store::Legacy, update: &mut crate::store::AgentUpdate) {
    let (label, command) = match update.files.get(update.next) {
        // The SDK's `START_CONNECT_DOWNLOAD` (`__init__.py:457-483`) as a Marlin's file goes
        // (`printer_files.rs`), `printing` off: the release is a file like any other (6b).
        Some((name, hash)) => (
            format!("Send {name} for the agent's update"),
            serde_json::json!({"command": "START_CONNECT_DOWNLOAD", "kwargs": {
                "path": update.path(name),
                "team_id": update.space,
                "hash": hash,
                "printing": false,
            }}),
        ),
        // Connect's form (`verbs.go:265-280`): `path` names the build in the release's folder.
        None => (
            format!("Update the agent to {}", update.tag),
            serde_json::json!({"command": "UPGRADE", "kwargs": {"path": update.path(&update.build)}}),
        ),
    };
    update.command =
        legacy.queue_connect_command(Some(&update.link), &update.machine, &label, &command, false);
    match update.command {
        Some(id) => legacy.command_by(&update.machine, id, &update.by),
        None => update.failed = Some("the device takes no commands".to_owned()),
    }
}

/// An event of a device an update goes through: a download done sends the next file (the SDK takes
/// one transfer at a time, "Another transfer in progress", `download.py:296`); its command refused
/// or failed, or its download aborted or stopped, ends it with the reason.
pub(crate) fn on_event(
    legacy: &mut crate::store::Legacy,
    token: &str,
    name: &str,
    event: &serde_json::Value,
) {
    let Some(agent) = legacy
        .agent_updates
        .iter()
        .find(|(_, u)| u.token == token && u.failed.is_none())
        .map(|(id, _)| id.clone())
    else {
        return;
    };
    let Some(mut update) = legacy.agent_updates.remove(&agent) else {
        return;
    };
    let Some(command) = update.command.map(u64::from) else {
        legacy.agent_updates.insert(agent, update);
        return;
    };
    let command = Some(command);
    let reason = event["reason"].as_str().unwrap_or(name);
    let reason = match event["data"]["error"].as_str() {
        Some(error) => format!("{reason}: {error}"),
        None => reason.to_owned(),
    };
    match name {
        "REJECTED" | "FAILED" if event["command_id"].as_u64() == command => {
            update.failed = Some(reason);
        }
        "TRANSFER_FINISHED" if event["data"]["start_cmd_id"].as_u64() == command => {
            update.next += 1;
            send_next(legacy, &mut update);
        }
        "TRANSFER_ABORTED" | "TRANSFER_STOPPED"
            if event["data"]["start_cmd_id"].as_u64() == command =>
        {
            update.failed = Some(reason);
        }
        _ => {}
    }
    legacy.agent_updates.insert(agent, update);
}

/// A file of an update under way through this device, by its sha256 (`raw_file`): where it is.
pub(crate) fn release_file(
    legacy: &crate::store::Legacy,
    token: &str,
    team: i64,
    hash: &str,
) -> Option<std::path::PathBuf> {
    legacy
        .agent_updates
        .values()
        .filter(|u| u.token == token && u.space == team)
        .find_map(|u| {
            u.files
                .iter()
                .find(|(_, h)| h == hash)
                .map(|(name, _)| u.folder.join(name))
        })
}

/// An agent's update, under its release: how the last one goes, and the form to start one.
fn update_cell(
    agent: &AgentOfHub,
    builds: &[&str],
    update: Option<&crate::store::AgentUpdate>,
) -> String {
    let status = match update {
        Some(u) => match &u.failed {
            Some(why) => format!(
                r#"<br><span class="st bad">Update failed</span> <small>{}</small>"#,
                escape(why)
            ),
            None if u.next < u.files.len() => format!(
                r#"<br><small class="muted">Updating: file {} of {} on its way</small>"#,
                u.next + 1,
                u.files.len()
            ),
            None if agent.release.as_deref() == Some(crate::store::BUILD) => String::new(),
            None => {
                r#"<br><small class="muted">Updating: the agent installs it</small>"#.to_owned()
            }
        },
        None => String::new(),
    };
    // Once it runs this release, an earlier failed try is history.
    if agent.release.as_deref() == Some(crate::store::BUILD) {
        return r#"<br><small class="muted">This hub's release</small>"#.to_owned();
    }
    if !agent.devices.iter().any(|d| d.storage) {
        return format!(
            r#"{status}<br><small class="muted">This agent has no device with storage</small>"#
        );
    }
    let tag = format!("agent-{}", crate::store::BUILD);
    if builds.is_empty() {
        return format!(
            r#"{status}<br><small class="muted">This hub carries no agent builds of {}</small>"#,
            escape(&tag)
        );
    }
    let options: String = builds
        .iter()
        .filter(|name| agent.system.as_deref().is_none_or(|s| fits(name, s)))
        .filter_map(|name| {
            let build = crate::add_machine_page::agent_build(name)?;
            Some(format!(
                r#"<option value="{name}">{} · {}</option>"#,
                build.title(),
                build.arch_title()
            ))
        })
        .collect();
    let computer = agent.computer.as_deref().unwrap_or("this agent");
    let confirm = format!(
        "Update {computer} to {tag}? Pick the build for its computer; the agent refuses another. It restarts, and its devices with it; only while they are idle."
    );
    format!(
        r#"{status}<form method="post" action="api/v1/instance/agents/{id}/update" data-async data-done="Update started" data-then="reload" data-confirm="{confirm}" class="switch"><select name="build" aria-label="The build for its computer" required>{options}</select><button class="ghost">Update to {release}</button></form>"#,
        id = escape(&agent.id),
        confirm = escape(&confirm),
        release = escape(crate::store::BUILD),
    )
}

/// `POST /instance/devices/{id}/space`: a waiting device into a space (what pairing with its code
/// there does), or one in a space moved to another (the machine page's move). An instance admin's
/// (the route's gate). Wiki Design: Devices and Rights, "Instance: every device, per space".
async fn to_space(
    access: Access,
    State(store): State<Store>,
    Path(id): Path<String>,
    Form(form): Form<crate::web::machines::MoveForm>,
) -> Response {
    match store.space_by_uid(form.space.trim()).await {
        Ok(Some(to)) => place(&access, &store, &id, to).await,
        Ok(None) => (StatusCode::NOT_FOUND, "no such space").into_response(),
        Err(error) => failed(error),
    }
}

/// `POST /instance/devices/{id}/forget`: a device waiting for a space is forgotten (owner,
/// 2026-12-02: a stray code could not be removed). One in a space is removed from its space.
async fn forget(State(store): State<Store>, Path(id): Path<String>) -> Response {
    match store.forget_waiting(&id).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => (StatusCode::NOT_FOUND, "no device waits with that id").into_response(),
        Err(error) => failed(error),
    }
}

/// `POST /instance/agents/{id}/space`: an agent placed as a whole, every device of it into the
/// space (owner, 2026-11-27: "die hangen er onder en hebben geen keuze"); one that cannot move (a
/// job not finished) stays, and the answer names it.
async fn agent_to_space(
    access: Access,
    State(store): State<Store>,
    Path(id): Path<String>,
    Form(form): Form<crate::web::machines::MoveForm>,
) -> Response {
    let to = match store.space_by_uid(form.space.trim()).await {
        Ok(Some(to)) => to,
        Ok(None) => return (StatusCode::NOT_FOUND, "no such space").into_response(),
        Err(error) => return failed(error),
    };
    let devices = match store.instance_devices().await {
        Ok(devices) => devices,
        Err(error) => return failed(error),
    };
    let mine: Vec<&InstanceDevice> = devices
        .iter()
        .filter(|d| d.agent_id.as_deref() == Some(id.as_str()))
        .collect();
    if mine.is_empty() {
        return (StatusCode::NOT_FOUND, "no such agent").into_response();
    }
    let mut stayed: Vec<String> = Vec::new();
    for device in mine {
        if place(&access, &store, &device.id, to).await.status() != StatusCode::NO_CONTENT {
            stayed.push(device.name.clone());
        }
    }
    if stayed.is_empty() {
        StatusCode::NO_CONTENT.into_response()
    } else {
        (
            StatusCode::CONFLICT,
            format!(
                "the rest went; these stayed where they were (a job not finished): {}",
                stayed.join(", ")
            ),
        )
            .into_response()
    }
}

/// One device into space `to`: added when it waits, moved when it is in another space, nothing
/// when it is there already (a second click, a page not yet reloaded). 204 when it is there.
async fn place(access: &Access, store: &Store, id: &str, to: i64) -> Response {
    let (name, from, code) = match store.space_of_device(id).await {
        Ok(Some(found)) => found,
        Ok(None) => return (StatusCode::NOT_FOUND, "no such device").into_response(),
        Err(error) => return failed(error),
    };
    if from == Some(to) {
        return StatusCode::NO_CONTENT.into_response();
    }
    if let Some(from) = from {
        return crate::web::machines::moved(access, store, (from, to), id, &name).await;
    }
    let Some(code) = code else {
        return (StatusCode::CONFLICT, "it waits without a code").into_response();
    };
    match store.pair(to, &code).await {
        Ok(Some(_)) => {
            let there = Access {
                space: to,
                ..access.clone()
            };
            let _ = store
                .audit(&there, "added a machine", &name, "on the Instance page")
                .await;
            StatusCode::NO_CONTENT.into_response()
        }
        // Another pairing took it first.
        Ok(None) => (StatusCode::CONFLICT, "it is in a space already").into_response(),
        Err(error) => failed(error),
    }
}

/// `GET /api/v1/instance/agents`.
async fn agents(State(store): State<Store>) -> Response {
    match store.agents().await {
        Ok(agents) => Json(agents).into_response(),
        Err(error) => failed(error),
    }
}

/// When it was last seen, as the table says it.
fn seen(online: bool, seconds: Option<i64>) -> String {
    match seconds {
        _ if online => "now".to_owned(),
        Some(s) => ago(s),
        None => "never".to_owned(),
    }
}

/// The agent's own page's port (the agent's `[web]` default; `add_machine_page` names it too).
const AGENT_PORT: u16 = 8470;

/// One agent's row; `update` its update ([`update_cell`]).
fn row(agent: &AgentOfHub, spaces: &[(i64, String, String)], update: &str) -> String {
    let short = format!(
        "{}…{}",
        &agent.id[..4.min(agent.id.len())],
        &agent.id[agent.id.len().saturating_sub(4)..]
    );
    let (state, class) = if agent.online {
        ("Connected", "wait")
    } else {
        ("Not connected", "warn")
    };
    let devices: Vec<String> = agent
        .devices
        .iter()
        .map(|d| {
            let mut notes: Vec<String> = Vec::new();
            notes.push(
                d.space
                    .as_deref()
                    .map_or("not added yet".to_owned(), escape),
            );
            if agent.online && !d.online {
                notes.push("not connected".to_owned());
            }
            let name = if d.space.is_some() {
                format!(
                    r#"<a href="machines/{}">{}</a>"#,
                    escape(&d.id),
                    escape(&d.name)
                )
            } else {
                escape(&d.name)
            };
            format!("{name} <small>({})</small>", notes.join(", "))
        })
        .collect();
    format!(
        r#"<tr><td><b>{computer}</b><br><small class="muted" title="{id}">id {short}</small>{page}</td><td>{release}{update}</td><td><span class="st {class}">{state}</span></td><td>{seen}</td><td>{devices}</td><td>{place}</td></tr>"#,
        place = place_form(agent, spaces),
        computer = agent
            .computer
            .as_deref()
            .map_or("A computer without a name".to_owned(), escape),
        id = escape(&agent.id),
        short = escape(&short),
        release = agent
            .release
            .as_deref()
            .map(|r| escape(r.strip_prefix("Maker Connect agent ").unwrap_or(r)))
            .unwrap_or_else(|| "—".to_owned())
            // The build it runs, by its system (part 6a): "Linux ARM 32-bit".
            + &agent
                .system
                .as_deref()
                .and_then(|s| crate::add_machine_page::agent_build(&format!("maker-connect-agent-{s}{}", if s.starts_with("windows") { ".exe" } else { "" })))
                .map(|b| format!(r#"<br><small class="muted">{}</small>"#, b.title()))
                .unwrap_or_default(),
        seen = seen(agent.online, agent.seen_seconds_ago),
        devices = devices.join("<br>"),
        // Its own page, on the computer beside the machines (same network as the browser).
        page = agent
            .address
            .as_deref()
            .map(|a| format!(
                r#"<br><a href="{url}" target="_blank" rel="noopener">Its page ↗</a>"#,
                url = escape(&crate::access_page::device_url(a, Some(AGENT_PORT)))
            ))
            .unwrap_or_default(),
    )
}

/// What a device is, for its row.
fn kind_label(device: &InstanceDevice) -> &'static str {
    use maker_connect_protocol::MachineKind;
    match device.kind {
        Some(MachineKind::DoorController) => "Door controller",
        Some(MachineKind::Cameras) => "Cameras",
        Some(kind) => kind.label(),
        None => "Unknown",
    }
}

/// Where a device is placed: one select over the other spaces and *Add to space* or *Move*; for a
/// device of an agent, which agent it goes with.
fn place_action(device: &InstanceDevice, spaces: &[(i64, String, String)]) -> String {
    let options: String = spaces
        .iter()
        .filter(|(id, ..)| Some(*id) != device.space)
        .map(|(_, uid, label)| {
            format!(
                r#"<option value="{}">{}</option>"#,
                escape(uid),
                escape(label)
            )
        })
        .collect();
    let here = spaces
        .iter()
        .find(|(id, ..)| Some(*id) == device.space)
        .map_or("", |(_, _, label)| label.as_str());
    // What a move does (decisions/20261119-device-move.md, Store::move_machine), said plainly.
    let (button, confirm) = if device.space.is_some() {
        (
            "Move",
            format!(
                "Move {name} to the space you chose? Its name and settings go along. In {here} it loses: who may use it, its place in groups, open requests and its queue; a spool loaded in it and a camera watching it are unlinked. Its past jobs stay in {here}. It cannot move while it prints or has a job not yet finished.",
                name = device.name,
            ),
        )
    } else {
        (
            "Add to space",
            format!(
                "Add {name} to the space you chose? Only if its screen shows code {code}.",
                name = device.name,
                code = device.code.as_deref().unwrap_or("—"),
            ),
        )
    };
    let confirm = escape(&confirm);
    if let Some(agent) = &device.agent {
        // It hangs under its agent and goes where the agent goes (Agents, below).
        format!(
            r#"<span class="muted">With its agent {}</span>"#,
            escape(agent)
        )
    } else {
        let place = if options.is_empty() {
            // One space only: nowhere else to go.
            r#"<span class="muted">No other space</span>"#.to_owned()
        } else {
            format!(
                r#"<form method="post" action="instance/devices/{id}/space" data-async data-done="Done" data-then="reload" data-confirm="{confirm}" class="switch"><select name="space" aria-label="To which space" required>{options}</select><button class="ghost">{button}</button></form>"#,
                id = escape(&device.id),
            )
        };
        // A device waiting for a space can be forgotten (a stray code).
        let forget = if device.space.is_none() {
            format!(
                r#" <form method="post" action="instance/devices/{id}/forget" data-async data-done="Forgotten" data-then="reload" data-confirm="{confirm}" class="switch"><button class="ghost danger">Forget</button></form>"#,
                id = escape(&device.id),
                confirm = escape(&format!(
                    "Forget {}? It waits for a space; when it registers again it gets a new code.",
                    device.name
                )),
            )
        } else {
            String::new()
        };
        place + &forget
    }
}

/// One device's row: what it is, how it connects, and the one select to add or move it.
fn device_row(device: &InstanceDevice, spaces: &[(i64, String, String)]) -> String {
    let (state, class) = if device.online {
        ("Connected", "wait")
    } else {
        ("Not connected", "warn")
    };
    let action = place_action(device, spaces);
    let code = device
        .code
        .as_deref()
        .map(|c| format!(r#"<br><small class="muted">Code {}</small>"#, escape(c)))
        .unwrap_or_default();
    format!(
        r#"<tr><td><b>{name}</b>{code}</td><td>{kind}</td><td>{via}</td><td><span class="st {class}">{state}</span></td><td>{seen}</td><td>{action}</td></tr>"#,
        name = escape(&device.name),
        kind = kind_label(device),
        via = device.agent.as_deref().map_or("Direct".to_owned(), escape),
        seen = seen(device.online, device.seen_seconds_ago),
    )
}

/// The devices, a card per space: those waiting for one first, then every space, also an empty one.
fn device_cards(devices: &[InstanceDevice], spaces: &[(i64, String, String)]) -> String {
    let table = |rows: String| {
        format!(
            r#"<div class="table-wrap dense"><table><thead><tr><th>Device</th><th>Type</th><th>Through</th><th>State</th><th>Last seen</th><th>Space</th></tr></thead><tbody>{rows}</tbody></table></div>"#
        )
    };
    let rows = |space: Option<i64>| -> String {
        devices
            .iter()
            // A door controller is in its own card (owner, 2026-11-27).
            .filter(|d| {
                d.space == space
                    && d.kind != Some(maker_connect_protocol::MachineKind::DoorController)
            })
            .map(|d| device_row(d, spaces))
            .collect()
    };
    let mut out = String::new();
    let waiting = rows(None);
    if !waiting.is_empty() {
        out.push_str(&format!(
            r#"<div class="card"><div class="head"><h2>Waiting for a space</h2></div>
<p class="muted">These have registered and are in no space yet. Check the code against the one the device shows.</p>{}</div>
"#,
            table(waiting)
        ));
    }
    for (id, _, label) in spaces {
        let these = rows(Some(*id));
        let body = if these.is_empty() {
            r#"<p class="muted">No devices.</p>"#.to_owned()
        } else {
            table(these)
        };
        out.push_str(&format!(
            r#"<div class="card"><div class="head"><h2>{}</h2></div>
{body}</div>
"#,
            escape(label)
        ));
    }
    out
}

/// An agent's placement: one select over every space; its devices go with it.
fn place_form(agent: &AgentOfHub, spaces: &[(i64, String, String)]) -> String {
    let options: String = spaces
        .iter()
        .map(|(_, uid, label)| {
            format!(
                r#"<option value="{}">{}</option>"#,
                escape(uid),
                escape(label)
            )
        })
        .collect();
    let computer = agent.computer.as_deref().unwrap_or("this agent");
    let confirm = format!(
        "Place {computer} and its {n} devices in the space you chose? A device waiting is added there. A device in another space is moved: there it loses who may use it, its place in groups, open requests and its queue; a spool loaded in it and a camera watching it are unlinked; its past jobs stay there. A device with a job not yet finished stays where it is.",
        n = agent.devices.len(),
    );
    format!(
        r#"<form method="post" action="instance/agents/{id}/space" data-async data-done="Placed" data-then="reload" data-confirm="{confirm}" class="switch"><select name="space" aria-label="To which space" required>{options}</select><button class="ghost">Place in space</button></form>"#,
        id = escape(&agent.id),
        confirm = escape(&confirm),
    )
}

/// The Door controllers card (owner, 2026-11-27: "hoort onder een eigen kopje, net als agents. het
/// is geen agent maar een controller"): per controller its space, connection and its own
/// management ([`crate::access_page::management`]). Where it is placed stays in its space's card.
fn controllers_card(
    store: &Store,
    boards: &[crate::store::Machine],
    devices: &[InstanceDevice],
    spaces: &[(i64, String, String)],
) -> String {
    if boards.is_empty() {
        return String::new();
    }
    let blocks: String = boards
        .iter()
        .map(|board| {
            let device = devices.iter().find(|d| d.id == board.id);
            let space = device
                .and_then(|d| d.space)
                .and_then(|id| spaces.iter().find(|(s, ..)| *s == id))
                .map_or("Waiting for a space", |(_, _, label)| label.as_str());
            let (state, class) = if device.is_some_and(|d| d.online) {
                ("Connected", "wait")
            } else {
                ("Not connected", "warn")
            };
            let code = device
                .and_then(|d| d.code.as_deref())
                .filter(|_| device.is_some_and(|d| d.space.is_none()))
                .map(|c| format!(r#"<small class="muted">Code {}</small>"#, escape(c)))
                .unwrap_or_default();
            let place = device.map(|d| place_action(d, spaces)).unwrap_or_default();
            format!(
                r#"<div class="ctl"><div class="bh"><b>{name}</b>{code}<span class="muted">{space}</span><span class="st {class}">{state}</span><span class="grow"></span>{place}</div>{manage}</div>"#,
                name = escape(&board.name),
                space = escape(space),
                manage = crate::access_page::management(store, board),
            )
        })
        .collect();
    let n = boards.len();
    format!(
        r#"<div class="card"><div class="head"><h2>Door controllers</h2><span class="muted">{n} {word}</span></div>
{blocks}</div>"#,
        word = if n == 1 { "controller" } else { "controllers" },
    )
}

/// Home Assistant, a place held on Instance (owner, 2026-11-27: "in instances hoort ook de
/// placeholder voor Home Assistant alvast thuis"); what it will do is the Roadmap's line, nothing
/// to set yet.
const HOME_ASSISTANT: &str = r#"<div class="card"><div class="head"><h2>Home Assistant</h2><span class="st">Not built yet</span></div>
<p class="muted">Planned (Roadmap): Home Assistant through MQTT discovery, every device as entities. Nothing to set yet.</p></div>"#;

/// The Agents card; `update` gives an agent's update ([`update_cell`]).
fn agents_card(
    agents: &[AgentOfHub],
    spaces: &[(i64, String, String)],
    update: &dyn Fn(&AgentOfHub) -> String,
) -> String {
    let count: usize = agents.iter().map(|a| a.devices.len()).sum();
    let plural =
        |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let body = if agents.is_empty() {
        r#"<p>No agent has reported yet. An agent is a computer beside the machines, running the Maker Connect agent; its devices then appear here.</p>"#.to_owned()
    } else {
        format!(
            r#"<div class="table-wrap dense"><table><thead><tr><th>Agent</th><th>Release</th><th>State</th><th>Last seen</th><th>Devices</th><th>Space</th></tr></thead><tbody>{}</tbody></table></div>"#,
            agents
                .iter()
                .map(|a| row(a, spaces, &update(a)))
                .collect::<String>()
        )
    };
    format!(
        r#"<div class="card"><div class="head"><h2>Agents</h2><span class="muted">{agents} · {devices}</span></div>
{body}</div>"#,
        agents = plural(agents.len(), "agent", "agents"),
        devices = plural(count, "device", "devices"),
    )
}

async fn page(access: Access, State(store): State<Store>) -> Response {
    let space = match store.space_name(access.space).await {
        Ok(name) => name,
        Err(error) => return failed(error),
    };
    let agents = match store.agents().await {
        Ok(agents) => agents,
        Err(error) => return failed(error),
    };
    let devices = match store.instance_devices().await {
        Ok(devices) => devices,
        Err(error) => return failed(error),
    };
    let spaces = match store.all_spaces().await {
        Ok(spaces) => spaces,
        Err(error) => return failed(error),
    };
    let controllers = match store.all_door_controllers().await {
        Ok(boards) => controllers_card(&store, &boards, &devices, &spaces),
        Err(error) => return failed(error),
    };
    let card = {
        let builds = carried(&own_release(&store).1);
        let legacy = store.lock().unwrap();
        agents_card(&agents, &spaces, &|a| {
            update_cell(a, &builds, legacy.agent_updates.get(&a.id))
        })
    };
    Html(format!(
        r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Instance · Maker Connect</title>
<link rel="icon" href="logo.svg" type="image/svg+xml">
<style>
{STYLE}
  /* Door controllers: a block per controller. */
  .ctl {{ padding: var(--s-3) 0; border-top: 1px solid var(--line); }}
  .ctl:first-of-type {{ border-top: 0; }}
  .bh .grow {{ flex: 1; }}
  .bh {{ display: flex; flex-wrap: wrap; align-items: center; gap: var(--s-2) var(--s-4); margin-bottom: var(--s-2); }}
  .facts {{ display: flex; flex-wrap: wrap; gap: var(--s-2) var(--s-5); margin: 0; padding: 0; list-style: none; }}
  .facts li {{ display: grid; }} .facts small {{ font-size: var(--fs-1); text-transform: uppercase; letter-spacing: .04em; }}
  .upd {{ display: flex; flex-wrap: wrap; align-items: center; gap: var(--s-3); margin-top: var(--s-3); }}
  .upd .grow {{ flex: 1 1 220px; }}
</style>
</head>
<body>
{header}
<main id="main" tabindex="-1">
<div class="head"><h1>Instance</h1></div>
{devices}
{controllers}
{card}
{HOME_ASSISTANT}
</main>
<script>
  // A door controller's Update window.
  document.addEventListener("click", (e) => {{
    const open = e.target.closest("[data-open-perm]");
    if (open) document.querySelector(`[data-perm="${{open.dataset.openPerm}}"]`).showModal();
    if (e.target.closest("[data-close]")) e.target.closest("dialog")?.close();
  }});
</script>
</body>
</html>
"##,
        header = header(&space, "", "instance"),
        devices = device_cards(&devices, &spaces),
    ))
    .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::AgentDevice;

    fn agent(online: bool) -> AgentOfHub {
        AgentOfHub {
            id: "3f9a000000000000000000000000c21e".into(),
            release: Some("Maker Connect agent v0.3.0".into()),
            computer: Some("orangepipc".into()),
            system: Some("linux-armv6".into()),
            online,
            seen_seconds_ago: Some(3 * 86_400),
            address: Some("192.168.60.67".into()),
            devices: vec![
                AgentDevice {
                    id: "m1".into(),
                    name: "Labels-1".into(),
                    space: Some("Workshop North".into()),
                    online,
                    seen_seconds_ago: Some(0),
                    extensions: vec![],
                    storage: false,
                },
                AgentDevice {
                    id: "m2".into(),
                    name: "Tape-1".into(),
                    space: None,
                    online: false,
                    seen_seconds_ago: None,
                    extensions: vec![],
                    storage: false,
                },
            ],
        }
    }

    /// Two devices whose `INFO` names one agent are one agent; a Prusa (no `agent_id`) is not one.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn devices_are_grouped_by_their_agent(pool: sqlx::PgPool) {
        use maker_connect_protocol::MachineKind;
        let store = Store::for_test(&pool).await;
        let id = "0123456789abcdef0123456789abcdef";
        // A Marlin's `firmware` is its own (part 9): the release is the request's
        // `User-Agent-Version`, kept beside it (part 6a).
        let info = |extensions: serde_json::Value| {
            let mut details = crate::devices::prusa_connect::to_details(&serde_json::json!({
                "firmware": "Marlin 2.0.9.3", "agent_id": id, "extensions": extensions,
                "network_info": {"hostname": "orangepipc"},
                "computer": {"os": "linux", "platform": "arm"},
            }));
            details.agent_release = Some("v0.3.0".to_owned());
            details
        };
        let (_, lw, lw_token) = store
            .register_test_machine("LW450", MachineKind::Label)
            .await;
        let (_, pnp, pnp_token) = store.register_test_machine("PnP", MachineKind::Label).await;
        let (_, _, mini_token) = store.register_test_machine("MINI", MachineKind::Fdm).await;
        assert!(
            store
                .set_details(&lw_token, &info(serde_json::json!(["label.page_size"])))
                .await
                .unwrap()
        );
        assert!(
            store
                .set_details(&pnp_token, &info(serde_json::json!([])))
                .await
                .unwrap()
        );
        let prusa = crate::devices::prusa_connect::to_details(
            &serde_json::json!({"firmware": "6.3.0", "agent_id": "not an id"}),
        );
        assert!(store.set_details(&mini_token, &prusa).await.unwrap());
        let agents = store.agents().await.unwrap();
        assert_eq!(agents.len(), 1, "{agents:?}");
        let agent = &agents[0];
        assert_eq!(agent.id, id);
        assert_eq!(agent.release.as_deref(), Some("v0.3.0"));
        assert_eq!(agent.computer.as_deref(), Some("orangepipc"));
        assert_eq!(agent.system.as_deref(), Some("linux-armv6"));
        let ids: Vec<&str> = agent.devices.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, [lw.as_str(), pnp.as_str()]);
        assert_eq!(agent.devices[0].extensions, ["label.page_size"]);
        assert!(agent.devices[0].space.is_some());
    }

    /// An agent whose system is known is offered only its own build (the owner sent a Windows build
    /// to a Pi, 2026-12-07); one before #318 gets every build.
    #[test]
    fn only_the_agent_s_own_build_is_offered() {
        let mut a = agent(true);
        a.devices[0].storage = true;
        let builds = [
            "maker-connect-agent-linux-armv6",
            "maker-connect-agent-windows-x86_64.exe",
        ];
        let cell = update_cell(&a, &builds, None);
        assert!(
            cell.contains(r#"value="maker-connect-agent-linux-armv6""#),
            "{cell}"
        );
        assert!(!cell.contains("windows"), "{cell}");
        a.system = None;
        assert!(update_cell(&a, &builds, None).contains("windows"));
        assert!(fits(
            "maker-connect-agent-windows-x86_64.exe",
            "windows-x86_64"
        ));
        assert!(!fits(
            "maker-connect-agent-windows-x86_64.exe",
            "linux-armv6"
        ));
        a.system = Some("linux-armv6".into());
        let row = agents_card(&[a], &[], &|_| String::new());
        assert!(row.contains("Linux ARM 32-bit"), "{row}");
    }

    /// A device waiting shows its code and Add to space; one in a space Move, without its own space
    /// among the choices; a space without devices says so.
    #[test]
    fn devices_are_listed_per_space_waiting_first() {
        use maker_connect_protocol::MachineKind;
        let device = |id: &str, space: Option<i64>, code: Option<&str>| InstanceDevice {
            id: id.into(),
            name: format!("{id}-name"),
            kind: Some(MachineKind::Fdm),
            space,
            code: code.map(Into::into),
            agent: None,
            agent_id: None,
            online: false,
            seen_seconds_ago: None,
        };
        let spaces = vec![
            (1, "u1".to_owned(), "Org · North".to_owned()),
            (2, "u2".to_owned(), "Org · South".to_owned()),
        ];
        let html = device_cards(
            &[
                device("d1", None, Some("ABC123")),
                device("d2", Some(1), None),
            ],
            &spaces,
        );
        let waiting = html.find("Waiting for a space").unwrap();
        let north = html.find("Org · North</h2>").unwrap();
        let south = html.find("Org · South</h2>").unwrap();
        assert!(waiting < north && north < south, "{html}");
        assert!(html[waiting..north].contains("Code ABC123"), "{html}");
        assert!(
            html[waiting..north].contains(">Add to space</button>"),
            "{html}"
        );
        assert!(
            html[waiting..north].contains("<td>3D printer</td><td>Direct</td>"),
            "{html}"
        );
        let d2 = &html[north..south];
        assert!(d2.contains(">Move</button>"), "{d2}");
        assert!(
            !d2.contains(r#"value="u1""#) && d2.contains(r#"value="u2""#),
            "{d2}"
        );
        assert!(html[south..].contains("No devices."), "{html}");
        // A door controller is in its own card, not in its space's list (owner, 2026-11-27).
        let door = InstanceDevice {
            kind: Some(MachineKind::DoorController),
            ..device("d3", Some(2), None)
        };
        assert!(!device_cards(&[door], &spaces).contains("d3-name"));
        // One space only: nowhere to move to, and it says so.
        assert!(
            device_cards(&[device("d2", Some(1), None)], &spaces[..1],).contains("No other space")
        );
        // Nothing waiting: no such card.
        assert!(!device_cards(&[device("d2", Some(1), None)], &spaces).contains("Waiting"));
    }

    /// A registered device waits with its code; once paired it is in that space, its code gone.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn every_device_is_listed_waiting_or_in_its_space(pool: sqlx::PgPool) {
        use maker_connect_protocol::MachineKind;
        let store = Store::for_test(&pool).await;
        let (id, _, code) = store
            .register_linked(
                "Door",
                MachineKind::DoorController,
                "Door controller firmware 0.1.3",
                "prusa-connect",
            )
            .await
            .unwrap();
        let find = |devices: Vec<InstanceDevice>| devices.into_iter().find(|d| d.id == id).unwrap();
        let waiting = find(store.instance_devices().await.unwrap());
        assert_eq!(waiting.space, None);
        assert_eq!(waiting.code.as_deref(), Some(code.as_str()));
        assert_eq!(waiting.kind, Some(MachineKind::DoorController));
        assert_eq!(
            store.space_of_device(&id).await.unwrap(),
            Some(("Door".to_owned(), None, Some(code.clone())))
        );
        let spaces = store.all_spaces().await.unwrap();
        let space = spaces[0].0;
        assert!(store.pair(space, &code).await.unwrap().is_some());
        let paired = find(store.instance_devices().await.unwrap());
        assert_eq!(paired.space, Some(space));
        assert_eq!(paired.code, None, "a device in a space shows no code");
        // One in a space is not forgotten from here; one waiting is.
        assert!(!store.forget_waiting(&id).await.unwrap());
        let (other, ..) = store
            .register_linked("Stray", MachineKind::Fdm, "", "prusa-connect")
            .await
            .unwrap();
        assert!(store.forget_waiting(&other).await.unwrap());
        assert!(store.space_of_device(&other).await.unwrap().is_none());
    }

    #[test]
    fn an_agent_row_says_its_computer_release_state_and_devices() {
        let row = row(&agent(true), &[], "");
        assert!(row.contains("<b>orangepipc</b>"), "{row}");
        assert!(row.contains("id 3f9a…c21e"), "{row}");
        assert!(
            row.contains(r#"<td>v0.3.0<br><small class="muted">Linux ARM 32-bit</small></td>"#),
            "{row}"
        );
        // Its own page, in a new tab, at the address it reached the hub from.
        assert!(
            row.contains(r#"<a href="http://192.168.60.67:8470/" target="_blank" rel="noopener">Its page ↗</a>"#),
            "{row}"
        );
        assert!(row.contains(r#"<span class="st wait">Connected</span></td><td>now</td>"#));
        assert!(row.contains(
            r#"<a href="machines/m1">Labels-1</a> <small>(Workshop North)</small><br>Tape-1 <small>(not added yet, not connected)</small>"#
        ), "{row}");
        let row = super::row(&agent(false), &[], "");
        assert!(
            row.contains(r#"Not connected</span></td><td>3 days ago</td>"#),
            "{row}"
        );
        assert!(
            agents_card(&[agent(true)], &[], &|_| String::new()).contains("1 agent · 2 devices")
        );
        assert!(agents_card(&[], &[], &|_| String::new()).contains("No agent has reported yet"));
    }
}
