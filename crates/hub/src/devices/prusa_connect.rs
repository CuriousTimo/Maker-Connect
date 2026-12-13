//! The printer side of Prusa Connect: a Prusa with the Buddy firmware (a MINI) whose
//! Connect settings point here registers and reports to this hub itself, with no agent
//! next to it. The protocol is described in `docs/archive/prusa-connect-protocol.md`, learned from
//! Prusa-Firmware-Buddy's `src/connect` (GPL-3.0); nothing of it is copied.
//!
//! 1. `POST /p/register` (its serial number, fingerprint, printer type, firmware): the
//!    machine is created, and its pairing code goes back in the `Code` header. The printer
//!    shows it; the owner enters it on the website, as for an agent.
//! 2. `GET /p/register` with that `Code`: `202` while it waits, then `200` with the
//!    machine's token in the `Token` header, for as long as the printer has not reported
//!    with that token (its first report spends the code).
//! 3. `POST /p/telemetry` and `POST /p/events` with `Token` (and `Fingerprint`).
//! 4. `GET /p/ws` with `Fingerprint`, `Token` and `Sec-WebSocket-Protocol: prusa-connect`: one
//!    WebSocket for everything after registration, as Buddy 9.1.0 dials it
//!    (`reference/buddy-9.1.0` `src/connect/connect.cpp:151-189`) and the Connect SDK dials it
//!    (`reference/Prusa-Connect-SDK-Printer` branch `feat/ws-connect-local` @ `04c5bd59`,
//!    `prusa/connect/printer/ws.py`). Up: a text frame is one JSON object, an event when it has an
//!    `event` key (Buddy writes it on every event, `render.cpp:885`), else telemetry; each is taken
//!    in exactly as its HTTP twin above. Down: a command as `J` (JSON) or `G` (G-code), its id as 8
//!    hex digits, then the body (the SDK's `handle_ws_message`, "BuddyEncoder"). A Buddy printer
//!    fetches a file over it: a text frame `{"transfer":"inline", ...}` asks for a segment, and
//!    the bytes go back in `T` frames (`inline_download.rs`, `segment`). A printer shows online
//!    while it is heard (`Legacy::linked`); a newer socket of it ends the older (`Attached`).

use crate::store::{CommandState, Details, Network, Storage};
use crate::{Store, failed};
use axum::{
    Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::post,
};
use maker_connect_protocol::{Identity, JobProgress, MachineKind, MachineState, Telemetry};
use serde_json::Value;

/// Logs what a printer asks under `/p/` (and anything not found), its secrets left out:
/// how we learn what a firmware expects.
pub async fn log(request: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let path = request.uri().path().to_owned();
    let watched = path.starts_with("/p/");
    let method = request.method().clone();
    if !watched {
        // Everything else passes untouched: an upload is streamed, never held here.
        let response = next.run(request).await;
        let status = response.status();
        if status == StatusCode::NOT_FOUND || method == axum::http::Method::POST {
            println!("{method} {path} -> {}", status.as_u16());
        }
        return response;
    }
    // A Prusa's messages, logged with their bodies (small JSON).
    let (parts, body) = request.into_parts();
    let bytes = match axum::body::to_bytes(body, 1 << 20).await {
        Ok(bytes) => bytes,
        Err(_) => return (StatusCode::PAYLOAD_TOO_LARGE, "too large").into_response(),
    };
    let shown = watched.then(|| {
        let headers: Vec<String> = parts
            .headers
            .iter()
            .filter(|(k, _)| !matches!(k.as_str(), "token" | "authorization" | "fingerprint"))
            .map(|(k, v)| format!("{k}: {}", v.to_str().unwrap_or("?")))
            .collect();
        let body = serde_json::from_slice::<Value>(&bytes)
            .map(|mut v| {
                redact(&mut v);
                v.to_string()
            })
            .unwrap_or_else(|_| format!("{} bytes", bytes.len()));
        format!("[{}] {body}", headers.join(", "))
    });
    let response = next
        .run(axum::extract::Request::from_parts(
            parts,
            axum::body::Body::from(bytes),
        ))
        .await;
    let status = response.status();
    if watched || status == StatusCode::NOT_FOUND || method == axum::http::Method::POST {
        println!(
            "{method} {path} -> {} {}",
            status.as_u16(),
            shown.unwrap_or_default()
        );
    }
    response
}

/// Leaves secrets out of a logged body.
fn redact(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (key, v) in map.iter_mut() {
                if ["token", "api_key", "password", "fingerprint", "pass"].contains(&key.as_str()) {
                    *v = Value::String("…".into());
                } else {
                    redact(v);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(redact),
        _ => {}
    }
}

pub fn routes() -> Router<Store> {
    Router::new()
        .route("/p/register", post(register).get(registered))
        // PrusaLink checks the server with `urlopen(f'{connect_url}/info')` before it registers
        // (`web/connection.py:114`, `web/lib/wizard.py:172`, 3eb1917), then shows the user
        // `{connect_url}/add-printer/connect/{type}/{code}` (`:20`). Connect Local has neither
        // (docs/notes/connect-registration.md); ours (owner 2026-12-02, "ja, bouw dat"): a 200,
        // and the code onto Machines → Add.
        .route("/info", axum::routing::get(|| async { StatusCode::OK }))
        .route(
            "/add-printer/connect/{printer_type}/{code}",
            axum::routing::get(
                |axum::extract::Path((_, code)): axum::extract::Path<(String, String)>| async move {
                    axum::response::Redirect::to(&format!(
                        "/machines/add?code={}",
                        crate::auth::encode(&code)
                    ))
                },
            ),
        )
        .route("/p/telemetry", post(telemetry))
        .route("/p/events", post(event))
        .route("/p/ws", axum::routing::get(ws))
        .route(
            "/p/teams/{team}/files/{hash}/raw",
            axum::routing::get(raw_file),
        )
        .route(
            "/p/door-controller/firmware",
            axum::routing::get(door_controller_build),
        )
}

/// Part 7 "Updating the firmware": a door controller takes the build its hub carries
/// ([`crate::access_page::firmware_build`]), with its `Token`, after `UPGRADE`.
async fn door_controller_build(State(store): State<Store>, headers: HeaderMap) -> Response {
    match store.machine_by_token(header(&headers, "token")).await {
        Ok(Some((m, _))) if m.kind == MachineKind::DoorController => {}
        Ok(_) => return (StatusCode::UNAUTHORIZED, "not a door controller").into_response(),
        Err(error) => return failed(error),
    }
    let Some(path) = crate::access_page::firmware_build(&store) else {
        return (
            StatusCode::NOT_FOUND,
            "no build for door controllers on this hub",
        )
            .into_response();
    };
    match tokio::fs::read(&path).await {
        Ok(bytes) => (
            [(axum::http::header::CONTENT_TYPE, "application/octet-stream")],
            bytes,
        )
            .into_response(),
        Err(error) => failed(error),
    }
}

/// A file of the printer's space, as the SDK fetches it for START_CONNECT_DOWNLOAD
/// (`__init__.py:468`: `/p/teams/{team_id}/files/{hash}/raw`), with its `Token`; or a file of an
/// agent update going through it, by its sha256 (part 6b, [`crate::instance::release_file`]): the
/// release is no file of the space, and nothing of it is copied there.
async fn raw_file(
    State(store): State<Store>,
    headers: HeaderMap,
    axum::extract::Path((team, hash)): axum::extract::Path<(i64, String)>,
) -> Response {
    let token = header(&headers, "token");
    match store.placed(token).await {
        Ok(Some((_, space))) if space == team => {}
        Ok(_) => return StatusCode::FORBIDDEN.into_response(),
        Err(error) => return failed(error),
    }
    // An e-paper tag's picture made for this radio (#316 step 2).
    let picture = store
        .lock()
        .unwrap()
        .tag_pictures
        .get(&hash)
        .filter(|(space, radio, ..)| *space == team && radio == token)
        .map(|(.., png)| png.clone());
    if let Some(png) = picture {
        return (StatusCode::OK, png).into_response();
    }
    let release = crate::instance::release_file(&store.lock().unwrap(), token, team, &hash);
    if let Some(path) = release {
        return match tokio::fs::read(&path).await {
            Ok(bytes) => (StatusCode::OK, bytes).into_response(),
            Err(_) => StatusCode::NOT_FOUND.into_response(),
        };
    }
    let file = match store.file(team, &hash).await {
        Ok(Some(file)) => file,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(error) => return failed(error),
    };
    // Only the agent downloads here (a Buddy printer over its socket, `inline_download.rs`):
    // a `.bgcode` goes as the text G-code libbgcode converts it to (#279).
    match crate::printer_files::bytes_for_agent(&store.file_path(&hash), &file.name).await {
        Ok(bytes) => (StatusCode::OK, bytes).into_response(),
        Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
            (StatusCode::UNPROCESSABLE_ENTITY, error.to_string()).into_response()
        }
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

/// A label printer on the protocol (the agent's DYMO): a job waiting for it goes out as
/// START_CONNECT_DOWNLOAD with `printing` and `tape_size_mm` (docs/design/wire.md, "The first
/// device"), when it is idle, nothing else is in flight and no label of it is still open
/// ("When the hub calls a label printed").
async fn label_job(
    store: &Store,
    token: &str,
    machine: &crate::store::Machine,
    space: i64,
) -> Result<(), crate::store::BoxError> {
    {
        let store = store.lock().unwrap();
        if !store.open_commands(&machine.id).is_empty()
            || store.label_jobs.values().any(|j| j.token == token)
        {
            return Ok(());
        }
    }
    let of = crate::agent_of(store, token).await?;
    let report = Telemetry {
        state: MachineState::Idle,
        ..Telemetry::default()
    };
    let (Some(order), _) = crate::agent_job(store, &of, &report).await? else {
        return Ok(());
    };
    let hash = order
        .download
        .trim_start_matches("/files/")
        .trim_end_matches("/download")
        .to_owned();
    let mut kwargs = serde_json::json!({
        "path": format!("/labels/{}.png", order.id),
        "team_id": space,
        "hash": hash,
        "printing": true,
    });
    // The tape printer's `tape_size_mm`, the CUPS driver's `page_size` (the roll set as loaded;
    // none: the PPD's default), a Brother QL's `page_size` (brother_ql's label, #307), docs/design/prusa-sdk-extension.md parts 2 and 3.
    let labelwriter = machine
        .profile
        .as_deref()
        .and_then(crate::profiles::find)
        .is_some_and(|p| {
            matches!(
                p.firmware.as_deref(),
                Some("dymo-lw" | "brother-ql" | "star-tsp143")
            )
        });
    if labelwriter {
        if let Some(page_size) = &order.page_size {
            kwargs["page_size"] = page_size.clone().into();
        }
    } else {
        kwargs["tape_size_mm"] = order.tape_mm.into();
    }
    let command = serde_json::json!({"command": "START_CONNECT_DOWNLOAD", "kwargs": kwargs});
    let mut legacy = store.lock().unwrap();
    if let Some(id) = legacy.queue_connect_command(
        Some(&machine.link),
        &machine.id,
        "Print the label",
        &command,
        false,
    ) {
        legacy.label_jobs.insert(
            id,
            crate::store::LabelJob {
                space,
                job: order.id,
                token: token.to_owned(),
                downloaded: false,
                error: None,
                stop_sent: false,
                given_at: crate::store::now(),
            },
        );
    }
    Ok(())
}

/// An OpenEPaperLink radio's tags (#316 step 2, part 15's `tag_mac`): one tag whose machine
/// shows something new gets its picture as START_CONNECT_DOWNLOAD, while nothing else is in
/// flight to the radio (it takes one picture at a time, as a label).
async fn tag_pictures(
    store: &Store,
    token: &str,
    radio: &crate::store::Machine,
    space: i64,
) -> Result<(), crate::store::BoxError> {
    if !store.lock().unwrap().open_commands(&radio.id).is_empty() {
        return Ok(());
    }
    let tz = store.space_times(space).await?.time_zone;
    let now = crate::store::now();
    for (mac, hw, shows, shown) in store.oepl_shows(space, &radio.id).await? {
        let Some((w, h)) = crate::etag::tag_size(hw) else {
            continue;
        };
        let card = if shows == crate::etag::SHOWS_SPACE {
            let s = store.spaceapi(space).await?;
            crate::etag::space_card(&s.name, s.open, s.lastchange, &tz)
        } else {
            let Some(machine) = store.machine(space, &shows).await? else {
                continue;
            };
            crate::etag::card(&machine, now, &tz)
        };
        let key = card.key();
        if shown.as_deref() == Some(key.as_str()) {
            continue;
        }
        let png = crate::etag::draw(&card, w, h);
        let hash = format!("{:x}", <sha2::Sha256 as sha2::Digest>::digest(&png));
        let command = serde_json::json!({"command": "START_CONNECT_DOWNLOAD", "kwargs": {
            "path": format!("/labels/{mac}.png"),
            "team_id": space,
            "hash": hash,
            "printing": true,
            "tag_mac": mac,
        }});
        {
            let mut legacy = store.lock().unwrap();
            legacy
                .tag_pictures
                .retain(|_, (s, r, m, _)| !(*s == space && r == token && *m == mac));
            legacy
                .tag_pictures
                .insert(hash, (space, token.to_owned(), mac.clone(), png));
            legacy.queue_connect_command(
                Some(&radio.link),
                &radio.id,
                "Show on the tag",
                &command,
                false,
            );
        }
        store.set_oepl_shown(space, &mac, &key).await?;
        return Ok(());
    }
    Ok(())
}

/// Label jobs of this printer it no longer has, as `lost` tells by each job and its command's
/// state: out of `label_jobs` and Failed as an agent's job it does not run
/// ([`crate::link::LOST`]), so the next label goes out. Hub-only: nothing is sent.
async fn lost_labels(
    store: &Store,
    token: &str,
    machine: &str,
    lost: impl Fn(&crate::store::LabelJob, Option<CommandState>) -> bool,
) -> Result<(), crate::store::BoxError> {
    let gone: Vec<_> = {
        let mut legacy = store.lock().unwrap();
        let ids: Vec<u32> = legacy
            .label_jobs
            .iter()
            .filter(|(id, j)| j.token == token && lost(j, legacy.command_state(machine, **id)))
            .map(|(id, _)| *id)
            .collect();
        ids.iter()
            .filter_map(|id| legacy.label_jobs.remove(id))
            .collect()
    };
    for job in gone {
        store
            .set_job(
                job.space,
                job.job,
                crate::store::JobState::Failed,
                Some(crate::link::LOST),
            )
            .await?;
    }
    Ok(())
}

/// A printer's socket again: its labels already taken up are lost.
async fn relinked(store: &Store, token: &str, machine: &str) -> Result<(), crate::store::BoxError> {
    lost_labels(store, token, machine, |_, c| answered(c)).await
}

/// A label job whose command the printer already answered (not waiting, not sent again).
fn answered(state: Option<CommandState>) -> bool {
    !matches!(state, Some(CommandState::Queued | CommandState::Sent))
}

/// A Marlin printer's type on the agent (`docs/design/prusa-sdk-extension.md`, part 9).
pub(crate) const MARLIN_AGENT: &str = "marlin.fdm";

/// Whether a machine is a Marlin printer on the agent: its files go to the agent's `gcodes`
/// storage by the SDK's `START_CONNECT_DOWNLOAD`, not to a stick by Buddy's download over its socket.
pub(crate) fn marlin_agent(machine: &crate::store::Machine) -> bool {
    machine
        .details
        .as_ref()
        .and_then(|d| d.printer_type.as_deref())
        == Some(MARLIN_AGENT)
}

/// A GRBL laser's type on the agent (`docs/design/prusa-sdk-extension.md`, part 4).
pub(crate) const LASER_AGENT: &str = "grbl.laser";

/// The device that carries an agent's USB cameras (`docs/design/prusa-sdk-extension.md`, part 5):
/// not a machine ([`MachineKind::Cameras`]).
pub(crate) const CAMERAS_AGENT: &str = "maker-connect.cameras";

/// A board that opens locks, on its own firmware (`docs/design/prusa-sdk-extension.md`, part 7): not
/// a machine ([`MachineKind::DoorController`]), and not on the agent (it sends no `agent_id`).
pub(crate) const DOOR_CONTROLLER: &str = "maker-connect.door-controller";

/// A Riden bench power supply on the agent (`docs/design/prusa-sdk-extension.md`, part 11).
pub(crate) const PSU_AGENT: &str = "riden.rd6006";

/// A DYMO M-series scale on the agent (`docs/design/prusa-sdk-extension.md`, part 8).
pub(crate) const SCALE_AGENT: &str = "dymo.m-scale";

/// A MegaCell Charger on the agent (`docs/design/prusa-sdk-extension.md`, part 12).
pub(crate) const CELLS_AGENT: &str = "megacell.charger";

/// A Silhouette cutter on the agent (`docs/design/prusa-sdk-extension.md`, part 13).
pub(crate) const CUTTER_AGENT: &str = "silhouette.cutter";

/// An SCPI instrument on the agent (`docs/design/prusa-sdk-extension.md`, part 14, #319).
pub(crate) const SCPI_AGENT: &str = "scpi.instrument";

/// An OpenEPaperLink radio on the agent (`docs/design/prusa-sdk-extension.md`, part 15, #316).
pub(crate) const OEPL_AGENT: &str = "oepl.radio";

/// A ZOYI ZT702S/703S/706S on OpenOSC on the agent (`docs/design/prusa-sdk-extension.md`, part 16).
pub(crate) const OPENOSC_AGENT: &str = "openosc.meter";

/// Part 6a: the names of `docs/design/prusa-sdk-extension.md` this hub's code uses. Not
/// `camera.stream`: no code here reads a camera's `stream_url` yet.
pub(crate) const SERVER_EXTENSIONS: &[&str] = &[
    "type.string",
    "pnp.telemetry",
    "label.tape_size_mm",
    "cups.states",
    "label.page_size",
    "label.stop",
    "grbl.telemetry",
    "grbl.commands",
    "agent.id",
    "server.info",
    "door.lock",
    "scale.telemetry",
    "marlin.fdm",
    "gcode.output",
    "riden.telemetry",
    "riden.set_value",
    "megacell.telemetry",
    "megacell.slot_action",
    "silhouette.cutter",
    "scpi.idn",
    "oepl.tag_mac",
    "openosc.info",
    "openosc.telemetry",
    "openosc.set_value",
];

/// Part 6a's `wants`: exactly the names this hub's code uses for a device of this type (owner
/// 2026-12-06). Every agent type: its string type ([`printer_type`]) and `agent_id` ([`to_details`]).
pub(crate) fn wants(printer_type: &str) -> &'static [&'static str] {
    match printer_type {
        // `tape_size_mm` ([`label_job`]); `media_loaded`, `battery_percent`, `raw_status` (telemetry).
        "dymo.labelmanager-pnp" => &[
            "type.string",
            "agent.id",
            "pnp.telemetry",
            "label.tape_size_mm",
        ],
        // the PPD's text as `reason` (events), `page_size` ([`label_job`]), `STOP_PRINT` ([`stop_label`]).
        t if t.starts_with("dymo.labelwriter-") => &[
            "type.string",
            "agent.id",
            "cups.states",
            "label.page_size",
            "label.stop",
        ],
        // brother_ql's label as `page_size` ([`label_job`]).
        t if t.starts_with("brother.ql-") => &["type.string", "agent.id", "label.page_size"],
        // the type ([`marlin_agent`]), `gcode_output` (`printer_files`).
        MARLIN_AGENT => &["type.string", "agent.id", "marlin.fdm", "gcode.output"],
        // `machine_state`, the settings in INFO ([`grbl_settings`]); HOME, JOG, … (`commands`).
        LASER_AGENT => &["type.string", "agent.id", "grbl.telemetry", "grbl.commands"],
        CAMERAS_AGENT => &["type.string", "agent.id"],
        // its telemetry keys; `SET_VALUE`'s kwargs (`commands`).
        PSU_AGENT => &[
            "type.string",
            "agent.id",
            "riden.telemetry",
            "riden.set_value",
        ],
        // `weight` and its two keys.
        SCALE_AGENT => &["type.string", "agent.id", "scale.telemetry"],
        // `cells`; `SLOT_ACTION` (`commands`).
        CELLS_AGENT => &[
            "type.string",
            "agent.id",
            "megacell.telemetry",
            "megacell.slot_action",
        ],
        // the type ([`cutter_agent`]).
        CUTTER_AGENT => &["type.string", "agent.id", "silhouette.cutter"],
        // `idn` in INFO ([`to_details`]).
        SCPI_AGENT => &["type.string", "agent.id", "scpi.idn"],
        // `idn`, `scpi_capabilities`, `instrument_mode` in INFO ([`to_details`]).
        // and its answers in telemetry; `SET_VALUE`'s kwargs (`commands`).
        OPENOSC_AGENT => &[
            "type.string",
            "agent.id",
            "scpi.idn",
            "openosc.info",
            "openosc.telemetry",
            "openosc.set_value",
            "openosc.stream",
        ],
        // the type; its state is the protocol's own (part 15).
        OEPL_AGENT => &["type.string", "agent.id"],
        // `lock_count`, `locks`, `OPEN_LOCK`.
        DOOR_CONTROLLER => &["door.lock"],
        _ => &[],
    }
}

/// Part 6a's `release`: the hub's version and the commit its build stamp carries (owner 2026-12-06).
pub(crate) fn server_release() -> String {
    format!("{} · build {}", crate::store::BUILD, env!("MC_COMMIT"))
}

/// Part 6a: `SET_SERVER_INFO` for a device whose INFO's `extensions` hold `server.info`, once per
/// INFO; none for any other.
fn set_server_info(store: &Store, link: &str, machine: &str, details: &crate::store::Details) {
    if !details.extensions.iter().any(|e| e == "server.info") {
        return;
    }
    let command = serde_json::json!({"command": "SET_SERVER_INFO", "kwargs": {
        "release": server_release(),
        "extensions": SERVER_EXTENSIONS,
        "wants": wants(details.printer_type.as_deref().unwrap_or_default()),
    }});
    store.lock().unwrap().queue_connect_command(
        Some(link),
        machine,
        "Tell it what the hub knows",
        &command,
        true,
    );
}

/// Whether a machine is a cutter on the agent: its job files go to the agent's `cuts` storage.
pub(crate) fn cutter_agent(machine: &crate::store::Machine) -> bool {
    machine
        .details
        .as_ref()
        .and_then(|d| d.printer_type.as_deref())
        == Some(CUTTER_AGENT)
}

/// Whether a machine's files go to the agent's own storage by the SDK's `START_CONNECT_DOWNLOAD`
/// with `printing: false`, then `START_PRINT` (a Marlin printer, part 9; a cutter, part 13).
pub(crate) fn sdk_storage(machine: &crate::store::Machine) -> bool {
    marlin_agent(machine) || cutter_agent(machine) || prusalink(machine)
}

/// The types PrusaLink's SDK gives the MK2.5, MK2.5S, MK3 and MK3S (`PrinterType`, SDK `const.py:50-55`,
/// `dea3ad5`; `crates/connect-sdk/src/consts.rs`); Buddy gives none of them.
pub(crate) const PRUSALINK_TYPES: [&str; 4] = ["1.2.5", "1.2.6", "1.3.0", "1.3.1"];

/// Whether a machine is a printer on PrusaLink: its files go to PrusaLink's own storage.
pub(crate) fn prusalink(machine: &crate::store::Machine) -> bool {
    machine
        .details
        .as_ref()
        .and_then(|d| d.printer_type.as_deref())
        .is_some_and(|t| PRUSALINK_TYPES.contains(&t))
}

/// Whether a machine is a power supply on the agent: its controls go as part 11's `SET_VALUE`.
pub(crate) fn psu_agent(machine: &crate::store::Machine) -> bool {
    machine
        .details
        .as_ref()
        .and_then(|d| d.printer_type.as_deref())
        == Some(PSU_AGENT)
}

/// Whether a machine is a ZOYI meter on the agent: its controls go as part 16's `SET_VALUE`.
pub(crate) fn meter_agent(machine: &crate::store::Machine) -> bool {
    machine
        .details
        .as_ref()
        .and_then(|d| d.printer_type.as_deref())
        == Some(OPENOSC_AGENT)
}

/// Whether a machine is a cell tester on the agent: its controls go as part 12's `SLOT_ACTION`.
pub(crate) fn cells_agent(machine: &crate::store::Machine) -> bool {
    machine
        .details
        .as_ref()
        .and_then(|d| d.printer_type.as_deref())
        == Some(CELLS_AGENT)
}

/// Whether a machine is a GRBL laser on the agent: its controls go as Part 4's commands.
pub(crate) fn laser_agent(machine: &crate::store::Machine) -> bool {
    machine
        .details
        .as_ref()
        .and_then(|d| d.printer_type.as_deref())
        == Some(LASER_AGENT)
}

/// Part 11's nine telemetry keys, as the agent sends them (`crates/agent/src/psu.rs`); None
/// unless all nine are there with their types.
fn psu_reading(report: &Value) -> Option<maker_connect_protocol::PsuReading> {
    let n = |key: &str| report.get(key)?.as_f64();
    let u = |key: &str| u16::try_from(report.get(key)?.as_u64()?).ok();
    Some(maker_connect_protocol::PsuReading {
        voltage_set: n("voltage_set")?,
        current_set: n("current_set")?,
        voltage_out: n("voltage_out")?,
        current_out: n("current_out")?,
        power_out: n("power_out")?,
        voltage_in: n("voltage_in")?,
        output_on: report.get("output_on")?.as_bool()?,
        output_mode: u("output_mode")?,
        protection: u("protection")?,
        over_voltage_protection: n("over_voltage_protection"),
        over_current_protection: n("over_current_protection"),
    })
}

fn answer(report: &Value, key: &str) -> Option<String> {
    report.get(key)?.as_str().map(str::to_owned)
}

/// A key whose answers came as an object of strings, each under its query.
fn answers(report: &Value, key: &str) -> Option<std::collections::BTreeMap<String, String>> {
    serde_json::from_value(report.get(key)?.clone()).ok()
}

/// Part 8's three keys, as the agent sends them (`crates/agent/src/psu.rs` `scale`); None unless
/// all three are there. The report's unit byte, exponent and raw weight are not sent: left 0.
fn scale_reading(report: &Value) -> Option<maker_connect_protocol::ScaleReading> {
    let status = u8::try_from(report.get("scale_status")?.as_u64()?).ok()?;
    Some(maker_connect_protocol::ScaleReading {
        status,
        // Not sent; the page shows the weight and its unit.
        status_text: String::new(),
        unit: 0,
        unit_name: report.get("weight_unit")?.as_str()?.to_owned(),
        exponent: 0,
        raw: 0,
        weight: report.get("weight")?.as_f64()?,
    })
}

/// Part 4's settings in a laser's `INFO`: `max_power` (`$30`), `laser_mode` (`$32`), `travel_x`,
/// `travel_y`, `travel_z` (`$130`-`$132`); None when it told none of them.
pub(crate) fn grbl_settings(info: &Value) -> Option<maker_connect_protocol::GrblSettings> {
    let travel = match (
        info["travel_x"].as_f64(),
        info["travel_y"].as_f64(),
        info["travel_z"].as_f64(),
    ) {
        (Some(x), Some(y), Some(z)) => Some([x, y, z]),
        _ => None,
    };
    let s = maker_connect_protocol::GrblSettings {
        laser_mode: info["laser_mode"].as_bool(),
        max_power: info["max_power"].as_f64(),
        travel_mm: travel,
    };
    (s != maker_connect_protocol::GrblSettings::default()).then_some(s)
}

/// A label job a person stopped: `STOP_TRANSFER` while it downloads, `STOP_PRINT` once it prints
/// (docs/design/wire.md, "The second device"), once.
async fn stop_label(
    store: &Store,
    token: &str,
    machine: &crate::store::Machine,
) -> Result<(), crate::store::BoxError> {
    let open = {
        let store = store.lock().unwrap();
        store
            .label_jobs
            .iter()
            .find(|(_, j)| j.token == token && !j.stop_sent)
            .map(|(id, j)| (*id, j.clone()))
    };
    let Some((id, job)) = open else {
        return Ok(());
    };
    let state = store.job(job.space, job.job).await?.map(|j| j.state);
    if state != Some(crate::store::JobState::Stopping) {
        return Ok(());
    }
    let command = if job.downloaded {
        serde_json::json!({"command": "STOP_PRINT"})
    } else {
        serde_json::json!({"command": "STOP_TRANSFER"})
    };
    let mut legacy = store.lock().unwrap();
    legacy.queue_connect_command(
        Some(&machine.link),
        &machine.id,
        "Stop the label",
        &command,
        false,
    );
    if let Some(job) = legacy.label_jobs.get_mut(&id) {
        job.stop_sent = true;
    }
    Ok(())
}

/// The subprotocol Buddy asks for (`connect.cpp:169`).
const SUBPROTOCOL: &str = "prusa-connect";
// No ping and no read deadline from the hub (owner, 2026-11-24, #212): Buddy pings after 15 s of
// sending nothing (`connect.cpp:49-50`, `:828-829`) and answers a server's ping
// (`connect.cpp:386-404`); the agent's SDK pings every 30 s (`ws.py:62-63`).

/// The upgrade, refused with `401` when the credentials are missing or unknown and `403` when the
/// hub does not take the printer (not paired into a space): Buddy reads either as an
/// authentication error (`connect.cpp:625-627`, `:777-779`); which one is ours.
async fn ws(
    State(store): State<Store>,
    headers: HeaderMap,
    extensions: axum::http::Extensions,
    upgrade: axum::extract::ws::WebSocketUpgrade,
) -> Response {
    let fingerprint = header(&headers, "fingerprint");
    let token = header(&headers, "token").to_owned();
    // Which socket this is, numbered as the upgrades arrive: the newest of a printer's ends the
    // older ones (`Attached`).
    let order = NEXT_SOCKET.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    let refused = || {
        (
            StatusCode::UNAUTHORIZED,
            "the printer's credentials were refused\n",
        )
            .into_response()
    };
    if fingerprint.is_empty() || token.is_empty() {
        return refused();
    }
    match store.knows(&token).await {
        Ok(true) => {}
        Ok(false) => return refused(),
        Err(error) => return failed(error),
    }
    let machine = match store.placed(&token).await {
        Ok(Some((machine, _))) => machine,
        Ok(None) => {
            return (
                StatusCode::FORBIDDEN,
                "the host does not accept this printer\n",
            )
                .into_response();
        }
        Err(error) => return failed(error),
    };
    // The newest socket of the printer from here on, before the upgrade is answered: an older
    // socket takes no command once this one is on its way (`Attached::replaced`).
    {
        let mut legacy = store.lock().unwrap();
        let newest = legacy
            .newest_link
            .get(&machine)
            .copied()
            .unwrap_or(0)
            .max(order);
        legacy.newest_link.insert(machine, newest);
    }
    upgrade
        .protocols([SUBPROTOCOL])
        .on_upgrade(move |socket| link(store, headers, extensions, token, order, socket))
}

/// How long after a socket is accepted Connect asks the printer for its INFO (`infoDelay`,
/// prusa3d/prusa-connect 2e8c62b `internal/connector/xbuddy/inbound.go:47`).
const INFO_DELAY: std::time::Duration = std::time::Duration::from_millis(100);

/// `SEND_INFO` for a printer whose socket number `order` was accepted, [`INFO_DELAY`] later, unless
/// a newer socket of it came meanwhile (Connect's `requestInfo`, see [`link`]).
async fn ask_info(store: Store, machine: String, order: u64) {
    tokio::time::sleep(INFO_DELAY).await;
    let mut legacy = store.lock().unwrap();
    if legacy.newest_link.get(&machine).copied() == Some(order) {
        legacy.queue_connect_command(
            Some("prusa-connect"),
            &machine,
            "Send info",
            &serde_json::json!({"command": "SEND_INFO"}),
            true,
        );
    }
}

/// The number of the last `/p/ws` upgrade ([`ws`]).
static NEXT_SOCKET: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A command as the SDK reads it: type letter, 8 hex digits of its id, the body.
fn frame(id: u32, body: &str, json: bool) -> String {
    format!("{}{id:08x}{body}", if json { 'J' } else { 'G' })
}

/// The command a telemetry answer carries over HTTP, as a frame for the socket.
async fn command_of(response: Response) -> Option<String> {
    if response.status() != StatusCode::OK {
        return None;
    }
    let id: u32 = response
        .headers()
        .get("Command-Id")?
        .to_str()
        .ok()?
        .parse()
        .ok()?;
    let json = response
        .headers()
        .get("Content-Type")
        .is_some_and(|v| v.as_bytes().starts_with(b"application/json"));
    let body = axum::body::to_bytes(response.into_body(), 16 << 20)
        .await
        .ok()?;
    Some(frame(id, &String::from_utf8_lossy(&body), json))
}

async fn link(
    store: Store,
    headers: HeaderMap,
    extensions: axum::http::Extensions,
    token: String,
    order: u64,
    mut socket: axum::extract::ws::WebSocket,
) {
    use axum::extract::ws::Message;
    // Counted while the socket is open; online while it is heard (`Legacy::linked`, ours: what
    // the page shows).
    // A command goes out as soon as it is queued (Buddy takes a command over the socket at any
    // time, `connect.cpp:386-420`): the store's change signal wakes the link. Subscribed before
    // the socket counts, so that what its start queues (a command sent again, `Attached::new`)
    // wakes it.
    let mut changes = store.subscribe();
    let (attached, machine_id) = match store.caller(&token).await {
        Ok(Some(caller)) => (
            Attached::new(&store, caller.id.clone(), order),
            Some(caller.id),
        ),
        _ => return,
    };
    // Connect asks every printer that connects what it is, 100 ms after its socket is accepted,
    // unless that connection is gone by then (prusa3d/prusa-connect 2e8c62b,
    // internal/connector/xbuddy/link.go:134 and :153-162, `infoDelay = 100 *
    // time.Millisecond` inbound.go:47): "Buddy firmware says nothing about its storages until it
    // is asked" (link.go:141-142). The INFO it answers says what it is and, from an agent, whose
    // device it is (part 6a).
    if let Some(machine) = machine_id.clone() {
        tokio::spawn(ask_info(store.clone(), machine, order));
    }
    // Its socket again: a label it had taken up (its command answered; one never answered goes
    // again, `Attached::new`) is gone with the agent's restart, its events will not come.
    if let Some(machine) = &machine_id
        && !attached.replaced()
        && let Err(error) = relinked(&store, &token, machine).await
    {
        eprintln!("prusa-connect: the lost labels of {machine}: {error}");
    }
    // The downloads asked for on this socket: Buddy's `file_id` for each, and the file it is
    // (the `team_id` and `hash` of its first request, `inline_download.rs`).
    let mut downloads: std::collections::HashMap<u32, (i64, String)> = Default::default();
    // When the page is told the printer went quiet ([`crate::store::SILENT_SECONDS`]); the
    // socket stays open, it only takes no command until the printer is heard again (D12).
    let quiet = std::time::Duration::from_secs(crate::store::SILENT_SECONDS as u64 + 1);
    let mut quiet_at = tokio::time::Instant::now() + quiet;
    loop {
        tokio::select! {
            incoming = socket.recv() => {
                let Some(Ok(message)) = incoming else { break };
                // A newer socket of this printer: this one ends; nothing it says is taken and
                // nothing is answered on it (owner, 2026-11-24, B).
                if attached.replaced() {
                    break;
                }
                quiet_at = tokio::time::Instant::now() + quiet;
                if let Some(id) = &machine_id {
                    let mut legacy = store.lock().unwrap();
                    let was = legacy.linked(id);
                    legacy.last_frame.insert(id.clone(), crate::store::now());
                    // Heard again after a silence: shown online at once.
                    if !was {
                        legacy.changed();
                    }
                }
                let Message::Text(text) = message else { continue };
                let body = text.to_string();
                let parsed = serde_json::from_str::<Value>(&body).ok();
                if let Some(asked) = parsed.as_ref().and_then(crate::devices::inline_download::request) {
                    let frames = segment(&store, &token, &mut downloads, asked).await;
                    let mut sent = true;
                    for frame in frames {
                        if socket.send(Message::Binary(frame.into())).await.is_err() {
                            sent = false;
                            break;
                        }
                    }
                    if !sent {
                        break;
                    }
                    continue;
                }
                let is_event = parsed.is_some_and(|v| v.get("event").is_some());
                let mut up = headers.clone();
                up.insert("token", token.parse().expect("token came from a header"));
                let answer = if is_event {
                    event(State(store.clone()), up, body).await
                } else {
                    telemetry(State(store.clone()), up, extensions.clone(), body).await
                };
                if answer.status() == StatusCode::UNAUTHORIZED {
                    break;
                }
                if let Some(command) = command_of(answer).await
                    && socket.send(Message::Text(command.into())).await.is_err()
                {
                    break;
                }
            }
            _ = tokio::time::sleep_until(quiet_at) => {
                store.lock().unwrap().changed();
                quiet_at = tokio::time::Instant::now() + std::time::Duration::from_secs(24 * 3600);
            }
            changed = changes.recv() => {
                if matches!(changed, Err(tokio::sync::broadcast::error::RecvError::Closed)) {
                    break;
                }
                // A newer socket of this printer: this one ends, and takes no command.
                if attached.replaced() {
                    break;
                }
                // Silent for more than `SILENT_SECONDS` (a socket that died without closing):
                // no command goes into it; it waits for the printer to be heard again, or for its
                // next socket (owner, 2026-11-24, B).
                if machine_id.as_ref().is_some_and(|id| !store.lock().unwrap().linked(id)) {
                    continue;
                }
                let caller = match store.caller(&token).await {
                    Ok(Some(caller)) => caller,
                    _ => break,
                };
                let next = store.lock().unwrap().next_command_of_any_kind(Some(&caller));
                if let Some((id, body, json)) = next {
                    // A row before it is sent (#17).
                    store.commands_stored().await;
                    println!("command {id} to the printer over /p/ws: {}", crate::printer_files::for_the_log(&body));
                    if socket.send(Message::Text(frame(id, &body, json).into())).await.is_err() {
                        break;
                    }
                }
            }
        }
    }
}

/// The `T` frames that answer a segment request (`inline_download.rs`): the segment's bytes, or
/// one empty frame (audit D9: Buddy marks the download failed and drops its socket; it then ends
/// the download or, after the reconnect, tries it again, a first request with the details again;
/// which comes first is not checked) when the request is broken, names a `file_id` without a first
/// request on this socket, names no file this printer may have, or the file has no such bytes. A
/// request without a `file_id` gets no frame.
pub(crate) async fn segment(
    store: &Store,
    token: &str,
    downloads: &mut std::collections::HashMap<u32, (i64, String)>,
    asked: Result<crate::devices::inline_download::Request, Option<u32>>,
) -> Vec<Vec<u8>> {
    use crate::devices::inline_download::{failed, frames};
    let request = match asked {
        Ok(request) => request,
        Err(file_id) => return file_id.map(failed).into_iter().collect(),
    };
    let id = request.file_id;
    if let Some(first) = request.first {
        downloads.insert(id, (first.1, first.0));
    }
    let Some((team, hash)) = downloads.get(&id).cloned() else {
        return vec![failed(id)];
    };
    let allowed = matches!(store.placed(token).await, Ok(Some((_, space))) if space == team)
        && matches!(store.file(team, &hash).await, Ok(Some(_)));
    if !allowed {
        return vec![failed(id)];
    }
    match read_segment(&store.file_path(&hash), request.start, request.end).await {
        Some(bytes) => frames(id, &bytes, request.chunk),
        None => vec![failed(id)],
    }
}

/// The bytes `start..=end` of a file, when the file has them all.
async fn read_segment(path: &std::path::Path, start: u64, end: u64) -> Option<Vec<u8>> {
    use crate::devices::inline_download::segment_len;
    use tokio::io::{AsyncReadExt, AsyncSeekExt};
    let mut file = tokio::fs::File::open(path).await.ok()?;
    let size = file.metadata().await.ok()?.len();
    let len = segment_len(start, end, size)?;
    file.seek(std::io::SeekFrom::Start(start)).await.ok()?;
    let mut bytes = vec![0; usize::try_from(len).ok()?];
    file.read_exact(&mut bytes).await.ok()?;
    Some(bytes)
}

/// A printer's `/p/ws` socket, counted in [`crate::store::Legacy::attached`] while it is open.
struct Attached {
    store: Store,
    machine: String,
    /// Which of the printer's sockets this is ([`crate::store::Legacy::newest_link`]).
    link: u64,
}

impl Attached {
    fn new(store: &Store, machine: String, order: u64) -> Self {
        let mut legacy = store.lock().unwrap();
        *legacy.attached.entry(machine.clone()).or_default() += 1;
        legacy
            .last_frame
            .insert(machine.clone(), crate::store::now());
        // The newest socket of this printer, by when its upgrade came ([`ws`]); an older one
        // ends when it next wakes (`link`).
        let link = order;
        let newest = legacy
            .newest_link
            .get(&machine)
            .copied()
            .unwrap_or(0)
            .max(order);
        legacy.newest_link.insert(machine.clone(), newest);
        // What went into an older socket and was never answered goes again on this one (D12).
        if link == newest {
            legacy.send_unanswered_again(&machine);
        }
        legacy.changed();
        drop(legacy);
        Self {
            store: store.clone(),
            machine,
            link,
        }
    }

    /// Whether a newer socket of the same printer took over.
    fn replaced(&self) -> bool {
        self.store.lock().unwrap().newest_link.get(&self.machine) != Some(&self.link)
    }
}

impl Drop for Attached {
    fn drop(&mut self) {
        let mut legacy = self.store.lock().unwrap();
        if let Some(n) = legacy.attached.get_mut(&self.machine) {
            *n -= 1;
            if *n == 0 {
                legacy.attached.remove(&self.machine);
                legacy.last_frame.remove(&self.machine);
                // Part 7 (ours): a lock opens only while its board's socket is up.
                legacy.drop_waiting_open_locks(&self.machine);
            }
        }
        legacy.changed();
    }
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> &'a str {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
}

/// The body as JSON, whatever content type it came with.
fn parse(body: &str) -> Result<Value, (StatusCode, String)> {
    serde_json::from_str(body)
        .map_err(|error| (StatusCode::BAD_REQUEST, format!("not JSON: {error}")))
}

fn text(value: &Value, key: &str) -> String {
    match &value[key] {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// Whether a printer type is Buddy's (`"2.1.0"`: digits and dots), not an agent device's.
fn buddy_type(printer_type: Option<&str>) -> bool {
    printer_type.is_some_and(|t| !t.is_empty() && t.chars().all(|c| c.is_ascii_digit() || c == '.'))
}

/// The printer type as a profile knows it: Buddy 9.1.0 writes `"2.1.0"` as one string
/// (`render.cpp:346`, `registrator.cpp:63`, "%hhu.%hhu.%hhu"), and only that is read.
fn printer_type(value: &Value) -> Option<String> {
    value.as_str().filter(|s| !s.is_empty()).map(str::to_owned)
}

async fn register(State(store): State<Store>, body: String) -> Response {
    let about = match parse(&body) {
        Ok(about) => about,
        Err(refused) => return refused.into_response(),
    };
    let serial = text(&about, "sn");
    let identity = Identity {
        printer_type: printer_type(&about["printer_type"]),
        ..Identity::default()
    };
    let profile = crate::profiles::detect(&identity);
    // A Marlin printer on the agent (`docs/design/prusa-sdk-extension.md`, part 9): no profile
    // knows its model from the type; the space chooses one on its Machine tab.
    let marlin = identity.printer_type.as_deref() == Some(MARLIN_AGENT);
    // A GRBL laser on the agent (part 4): a laser; no profile knows its model from the type.
    let laser = identity.printer_type.as_deref() == Some(LASER_AGENT);
    // An agent's cameras (part 5): a device, no machine.
    let cameras = identity.printer_type.as_deref() == Some(CAMERAS_AGENT);
    // A door controller (part 7): a device on its own firmware, no machine.
    let door = identity.printer_type.as_deref() == Some(DOOR_CONTROLLER);
    // A bench power supply on the agent (part 11): no profile knows its model from the type.
    let psu = identity.printer_type.as_deref() == Some(PSU_AGENT);
    // A scale on the agent (part 8).
    let scale = identity.printer_type.as_deref() == Some(SCALE_AGENT);
    // A cell tester on the agent (part 12).
    let cells = identity.printer_type.as_deref() == Some(CELLS_AGENT);
    // A cutter on the agent (part 13): its model comes in `INFO`.
    let cutter = identity.printer_type.as_deref() == Some(CUTTER_AGENT);
    // An SCPI instrument on the agent (part 14): known by its `*IDN?` answer, no profile.
    let scpi = identity.printer_type.as_deref() == Some(SCPI_AGENT);
    // A ZOYI meter on the agent (part 16): an instrument, known by its `SYST:CAP?` answer.
    let meter = identity.printer_type.as_deref() == Some(OPENOSC_AGENT);
    // An OpenEPaperLink radio on the agent (part 15): no machine of a kind we have, no profile.
    let oepl = identity.printer_type.as_deref() == Some(OEPL_AGENT);
    let fallback = if marlin {
        "Marlin printer"
    } else if laser {
        "GRBL laser"
    } else if cameras {
        "Cameras"
    } else if door {
        "Door controller"
    } else if psu {
        "Riden RD6006"
    } else if cells {
        "MegaCell Charger"
    } else if cutter {
        "Silhouette cutter"
    } else if scale {
        "DYMO M-series scale"
    } else if scpi {
        "SCPI instrument"
    } else if meter {
        "ZOYI meter"
    } else if oepl {
        "OpenEPaperLink radio"
    } else {
        // No profile knows the type (owner, 2026-11-24: "Prusa printer" is no good fallback): the
        // type as the device gives it.
        identity.printer_type.as_deref().unwrap_or("Unknown device")
    };
    let model = profile.map_or(fallback, |p| p.model.as_str());
    let tail: String = serial
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let name = if tail.is_empty() {
        model.to_owned()
    } else {
        format!("{model} {tail}")
    };
    let firmware = text(&about, "firmware");
    let kind = match profile {
        Some(p) => p.kind,
        None if laser => MachineKind::Laser,
        None if cameras => MachineKind::Cameras,
        None if door => MachineKind::DoorController,
        None if psu => MachineKind::Psu,
        None if cells => MachineKind::CellTester,
        None if cutter => MachineKind::Cutter,
        None if scale => MachineKind::Scale,
        None if scpi || meter => MachineKind::Instrument,
        None if oepl => MachineKind::Display,
        // A type no profile knows: a printer only when Buddy's own ("2.1.0", digits), or the
        // agent's Marlin; an agent's other device ("brother.ql-580n") is no 3D printer (owner
        // 2026-12-03: "stoppen met dat 3d printer profiel als default").
        None if marlin || buddy_type(identity.printer_type.as_deref()) => MachineKind::Fdm,
        None => MachineKind::Other,
    };
    let agent_version = if door {
        format!("Door controller firmware {firmware}")
    } else if kind == MachineKind::Fdm && !marlin {
        format!("Prusa firmware {firmware} (built-in Connect)").replace("  ", " ")
    } else {
        format!("Maker Connect agent {firmware}")
    };
    let registered: sqlx::Result<_> = async {
        let (id, token, code) = store
            .register_linked(&name, kind, &agent_version, "prusa-connect")
            .await?;
        if let Some(profile) = profile {
            store.recognise(&token, &profile.id).await?;
        }
        let on_prusalink = identity
            .printer_type
            .as_deref()
            .is_some_and(|t| PRUSALINK_TYPES.contains(&t));
        if marlin || laser || door || psu || cells || scpi || meter || oepl || on_prusalink {
            let details = Details {
                serial: Some(serial.clone()).filter(|s| !s.is_empty()),
                printer_type: identity.printer_type.clone(),
                ..Details::default()
            };
            store.set_details(&token, &details).await?;
        }
        Ok((id, code))
    }
    .await;
    match registered {
        Ok((_, code)) => {
            println!("Prusa Connect printer registered: {name}, code {code}");
            (StatusCode::OK, [("Code", code)]).into_response()
        }
        Err(error) => failed(error),
    }
}

/// The printer asks with its code whether it has been added yet.
async fn registered(State(store): State<Store>, headers: HeaderMap) -> Response {
    match store.token_for_code(header(&headers, "code")).await {
        Ok(Some(Some(token))) => (StatusCode::OK, [("Token", token)]).into_response(),
        Ok(Some(None)) => StatusCode::ACCEPTED.into_response(),
        Ok(None) => (StatusCode::NOT_FOUND, "unknown code: register again").into_response(),
        Err(error) => failed(error),
    }
}

/// A telemetry frame taken in over the machine's last telemetry: a frame writes only the members
/// it carries, and everything it leaves out stays as it was. Buddy sends a Reduced frame most of
/// the time, without the temperatures, targets, speed, flow and position, and a Full one only when
/// its fingerprint changes or every 5 minutes (Buddy 9.1.0 `planner.cpp:113-115`, `:554-574`;
/// `render.cpp:181`), so the last Full frame's values stand until the next.
///
/// - The job's members (`progress`, `time_printing`, `time_remaining`) are kept when a frame leaves
///   them out, also after the print (ours: what a page shows of the last print);
///   [`current_job`] shows a job only while the frame names it (`job_id`). The file never comes
///   here (JOB_INFO tells it).
/// - Each axis is kept as told last: while it prints Buddy tells only `axis_z`
///   (`render.cpp:216-221`), so X and Y stay as told last, and unknown when never told.
/// - The tools: a Buddy printer's as Buddy 9.1.0 writes them, a device on the agent's as
///   PrusaLink sends them (`crate::devices::connect_tools`).
/// - A transfer is in every frame, Reduced or Full, while one runs (`render.cpp:150-163`, before
///   the `Mode::Full` part): a frame without `transfer_id` has none, so none is kept.
fn take_in(
    report: &Value,
    last: Option<Telemetry>,
    session: &mut crate::devices::connect_tools::Session,
    agent: bool,
) -> Telemetry {
    let mut t = last.unwrap_or_default();
    // A member the frame carries, as a number (a null: none).
    let carried = |key: &str| report.get(key).map(|v| v.as_f64().map(|n| n as f32));
    let set = |field: &mut Option<f32>, key: &str| {
        if let Some(v) = carried(key) {
            *field = v;
        }
    };
    // A label printer (the agent's DYMO, docs/design/wire.md "The first device"): whether a
    // cassette is in, its charge and its status bytes, as the agent reads them.
    if let Some(v) = report.get("media_loaded") {
        t.cassette = v.as_bool();
    }
    if let Some(v) = report.get("battery_percent") {
        t.battery_percent = v.as_u64().map(|b| b.min(100) as u8);
    }
    if let Some(v) = report.get("raw_status") {
        t.raw_status = v.as_str().map(str::to_owned);
    }
    // Part 4's `machine_state`, the machine's own word for its state (a laser's, a cutter's, an
    // OpenEPaperLink radio's), as sent.
    if let Some(v) = report.get("machine_state") {
        t.comm_state = v.as_str().map(str::to_owned);
    }
    // A network Brother QL on the agent (#309): the roll's name and the conditions it reports
    // over SNMP, in each frame that carries them.
    if let Some(v) = report.get("media_name") {
        t.media_name = v.as_str().map(str::to_owned);
    }
    if let Some(v) = report.get("problem") {
        t.problem = v.as_str().filter(|p| !p.is_empty()).map(str::to_owned);
    }
    // A label printer on DYMO's CUPS driver (docs/design/prusa-sdk-extension.md, part 3): the
    // reason of its last `STATE_CHANGED`, the PPD's own text, is its problem.
    if let Some(reason) = &session.label_reason {
        t.problem = reason.clone();
    }
    // A door controller (part 7): its locks, in lock order, as the frame tells them; a lock whose
    // input cannot be read has `door` null.
    if let Some(locks) = report.get("locks") {
        t.locks = serde_json::from_value(locks.clone()).ok();
    }
    // A bench power supply on the agent (part 11): its nine keys, all in each frame the agent
    // sends while it has a reading; a frame without them leaves the last reading.
    if let Some(psu) = psu_reading(report) {
        t.psu = Some(psu);
    }
    // A scale on the agent (part 8): its three keys; a frame without them leaves the last.
    if let Some(scale) = scale_reading(report) {
        t.scale = Some(scale);
    }
    // A cell tester on the agent (part 12): its slots, as the charger sent them; a frame without
    // them leaves the last.
    if let Some(cells) = report
        .get("cells")
        .and_then(|c| serde_json::from_value(c.clone()).ok())
    {
        t.cells = Some(cells);
    }
    // A ZOYI meter on the agent (part 16, step 3): its answers as read; a frame with none of them
    // leaves the last.
    let meter = maker_connect_protocol::OpenOscReading {
        dmm_result: answer(report, "dmm_result"),
        dmm_statistics: answer(report, "dmm_statistics"),
        dmm_ranges: answer(report, "dmm_ranges"),
        dmm_temperature_unit: answer(report, "dmm_temperature_unit"),
        generator: answers(report, "generator"),
        scope_state: answers(report, "scope_state"),
        scope_measurements: answers(report, "scope_measurements"),
        scope_analysis: answers(report, "scope_analysis"),
        scope_calibration: answers(report, "scope_calibration"),
    };
    if meter != maker_connect_protocol::OpenOscReading::default() {
        t.openosc = Some(meter);
    }
    // An OpenEPaperLink radio on the agent (part 15): its tags, in each frame that has any.
    t.oepl_tags = report
        .get("oepl_tags")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    // A GRBL laser on the agent (part 4): its settings are in its `INFO`.
    if let Some(grbl) = &session.grbl {
        t.grbl = Some(grbl.clone());
    }
    // A file on its way: `transfer_id`, `transfer_transferred`, `transfer_time_remaining`,
    // `transfer_progress` (`render.cpp:159-162`).
    t.transfer =
        report["transfer_id"]
            .as_u64()
            .map(|id| maker_connect_protocol::TransferProgress {
                id,
                transferred: report["transfer_transferred"].as_u64().unwrap_or(0),
                percent: report["transfer_progress"].as_f64().unwrap_or(0.0) as f32,
                remaining_s: report["transfer_time_remaining"].as_u64().unwrap_or(0),
            });
    // The state comes in every frame (`render.cpp:307`).
    t.state = match report["state"].as_str().unwrap_or("") {
        "PRINTING" | "BUSY" => MachineState::Busy,
        "PAUSED" => MachineState::Paused,
        "ATTENTION" => MachineState::Attention,
        "ERROR" => MachineState::Error,
        _ => MachineState::Idle,
    };
    match report.get("progress").map(Value::as_f64) {
        Some(Some(percent)) => {
            t.job
                .get_or_insert_with(|| JobProgress {
                    file: String::new(),
                    done: 0,
                    total: 100,
                    elapsed_s: None,
                    remaining_s: None,
                })
                .done = percent.clamp(0.0, 100.0) as u64;
        }
        // `/job/progress` removed: no progress to show.
        Some(None) => t.job = None,
        None => {}
    }
    if let Some(job) = t.job.as_mut() {
        if let Some(v) = report.get("time_printing") {
            job.elapsed_s = v.as_u64();
        }
        if let Some(v) = report.get("time_remaining") {
            job.remaining_s = v.as_u64();
        }
    }
    set(&mut t.bed_c, "temp_bed");
    set(&mut t.bed_target_c, "target_bed");
    set(&mut t.speed_percent, "speed");
    // A flow of 0 is none read: Buddy's `flow_factor` is 0 until a tool is selected and its flow
    // read (`printer.hpp:180`, `marlin_printer.cpp:348-350`).
    if let Some(flow) = carried("flow") {
        t.flow_percent = flow.filter(|f| *f != 0.0);
    }
    let axes = [carried("axis_x"), carried("axis_y"), carried("axis_z")];
    if axes.iter().any(Option::is_some) {
        let mut position = t.position_mm.unwrap_or([None; 3]);
        for (at, axis) in position.iter_mut().zip(axes) {
            if let Some(v) = axis {
                *at = v;
            }
        }
        t.position_mm = position.iter().any(Option::is_some).then_some(position);
    }
    // The CORE One's chamber (`chamber.temp`, `target_temp`, every Full frame, `render.cpp:206-214`)
    // or the XL's enclosure (`enclosure.temp`, only while one is present, `:197-204`), as Buddy
    // writes them; a Full frame (it carries `temp_bed`) with neither block has none. Not on the
    // MINI.
    let number = |block: &Value, key: &str| block[key].as_f64().map(|n| n as f32);
    if let Some(chamber) = report.get("chamber") {
        if let Some(temp) = number(chamber, "temp") {
            t.chamber_c = Some(temp);
        }
        if let Some(target) = number(chamber, "target_temp") {
            t.chamber_target_c = Some(target);
        }
    } else if let Some(enclosure) = report.get("enclosure") {
        if let Some(temp) = number(enclosure, "temp") {
            t.chamber_c = Some(temp);
        }
    } else if report.get("temp_bed").is_some() {
        t.chamber_c = None;
    }
    // Our agent's Marlin: its `busy:` keepalive since the last `ok` (crates/agent marlin::telemetry).
    if agent && let Some(busy) = report.get("firmware_busy").and_then(Value::as_bool) {
        t.firmware_busy = busy;
    }
    // Our agent's Marlin: the byte of the file it streams (part 9, #112); gone with the job.
    if agent && let Some(v) = report.get("printing_file_byte") {
        t.printing_file_byte = v.as_u64();
    }
    if t.job.is_none() {
        t.printing_file_byte = None;
    }
    session.telemetry(&mut t, report, agent);
    // The job, in every frame while there is one (`crate::devices::connect_job`).
    t.job_id = report["job_id"].as_i64();
    t
}

/// The job as a reader of the machine sees it: the stored telemetry keeps the job's progress after
/// the print ([`take_in`]), and a print is current only while the frame names its job
/// ([`crate::devices::connect_job::is_running`]: Buddy's and PrusaLink's `job_id`). Every reader of
/// [`crate::store::Machine`] goes through this (`MachineRow::into_machine`), and so does the
/// following of a print the printer runs itself (`telemetry`); what a job used is counted off the
/// stored telemetry instead.
pub(crate) fn current_job(t: &mut Telemetry) {
    if !crate::devices::connect_job::is_running(t) {
        t.job = None;
    }
}

/// One storage as an `INFO` `storages` entry names it, and as the SDK's MEDIUM_INSERTED carries it
/// (`Storage.to_dict`, `Prusa-Connect-SDK-Printer` `files.py:311-324`, sent by `attach`, :398-401).
fn storage_of(s: &Value) -> Storage {
    let some = |value: &Value| value.as_str().filter(|s| !s.is_empty()).map(str::to_owned);
    Storage {
        kind: some(&s["type"]).unwrap_or_default(),
        path: some(&s["mountpoint"]).unwrap_or_default(),
        free_bytes: s["free_space"].as_u64(),
        read_only: s["read_only"].as_bool().unwrap_or(false),
    }
}

/// A medium that came or went (the SDK's `Filesystem.attach` and `detach`, `files.py:398-419`):
/// MEDIUM_INSERTED's storage added, or put in place of the one with its `mountpoint`;
/// MEDIUM_EJECTED's `mountpoint` taken away. Ours: kept in the details INFO gave.
/// PrusaLink's `MESH_BED_DATA` (`prusa_link.py:680-685`) and INFO: `mbl` is the flat list of
/// `_get_mbl` (`printer_polling.py:622-640`), the `M420` rows in the order the firmware prints
/// them, back row first (`mesh_bed_leveling.cpp:94-99`, `for (uint8_t y = MESH_NUM_Y_POINTS;
/// y-- > 0;)`). The shape is not sent; every Prusa variant's grid is square (7 x 7,
/// `variants/MK3S.h:460-461`), so a list that is not a square is no mesh. Returned front row first.
fn mbl_rows(mbl: &Value) -> Option<Vec<Vec<Option<f32>>>> {
    let values: Vec<f32> = mbl
        .as_array()?
        .iter()
        .map(|v| v.as_f64().map(|v| v as f32))
        .collect::<Option<_>>()?;
    let side = (values.len() as f64).sqrt() as usize;
    if side == 0 || side * side != values.len() {
        return None;
    }
    Some(
        values
            .chunks(side)
            .rev()
            .map(|row| row.iter().copied().map(Some).collect())
            .collect(),
    )
}

async fn medium(shared: &Store, token: &str, name: &str, data: &Value) -> sqlx::Result<bool> {
    let Some(mut details) = shared.details_of(token).await? else {
        return shared.knows(token).await;
    };
    let mountpoint = data["mountpoint"].as_str().unwrap_or_default();
    details.storages.retain(|s| s.path != mountpoint);
    if name == "MEDIUM_INSERTED" && !mountpoint.is_empty() {
        details.storages.push(storage_of(data));
    }
    shared.set_details(token, &details).await
}

/// What an `INFO` event tells about the printer, its secrets (the Prusa Link key) left out.
pub(crate) fn to_details(info: &Value) -> Details {
    let some = |value: &Value| value.as_str().filter(|s| !s.is_empty()).map(str::to_owned);
    let network = &info["network_info"];
    Details {
        serial: some(&info["sn"]),
        // Buddy's `printer_type`; the SDK's `get_info` names it `type` (the agent's devices).
        printer_type: printer_type(&info["printer_type"]).or_else(|| printer_type(&info["type"])),
        firmware: some(&info["firmware"]),
        // At the top level of INFO as PrusaLink sends it for the agent's printers
        // (`Prusa-Link` `sdk_augmentation/printer.py:55`; owner, 2026-11-24: the fallback stays),
        // else per head as Buddy 9.1.0 writes it under `tools.<id>.features` (`render.cpp:476-477`).
        nozzle_mm: info["nozzle_diameter"].as_f64().or_else(|| {
            info["tools"]
                .as_object()?
                .values()
                .find_map(|t| t["features"]["nozzle_diameter"].as_f64())
        }),
        // Buddy 9.1.0: `tools.<id>.material_package_instance.package.material.abbreviation`, written
        // only when the spool has a name (`render.cpp:518-557`); a null instance is no spool.
        material: info["tools"].as_object().and_then(|tools| {
            tools.values().find_map(|t| {
                t["material_package_instance"]["package"]["material"]["abbreviation"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
            })
        }),
        storages: info["storages"]
            .as_array()
            .map(|storages| storages.iter().map(storage_of).collect())
            .unwrap_or_default(),
        // As Buddy 9.1.0 writes it (`render.cpp:419-452`): a MAC as `JSON_MAC`, upper-case pairs
        // with colons, an IPv4 as `JSON_IP`, dotted (`render.cpp:55-56`), the SSID and hostname as
        // text; a key it leaves out (an interface that is down) is none.
        network: network.is_object().then(|| Network {
            hostname: some(&network["hostname"]),
            lan_ipv4: some(&network["lan_ipv4"]),
            lan_mac: some(&network["lan_mac"]),
            wifi_ipv4: some(&network["wifi_ipv4"]),
            wifi_mac: some(&network["wifi_mac"]),
            wifi_ssid: some(&network["wifi_ssid"]),
        }),
        // Part 6a of the extension: 32 lower-case hex digits, or not the agent's id.
        agent_id: some(&info["agent_id"]).filter(|id| {
            id.len() == 32
                && id
                    .chars()
                    .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
        }),
        extensions: info["extensions"]
            .as_array()
            .map(|names| {
                names
                    .iter()
                    .filter_map(|n| n.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default(),
        // Set from the request's header by the caller (part 6a).
        agent_release: None,
        // Part 6a (#318): the agent's computer.
        computer: info["computer"].as_object().cloned(),
        // Part 9: what a Marlin printer answered M115.
        firmware_info: info["firmware_info"].as_object().cloned(),
        firmware_capabilities: info["firmware_capabilities"].as_object().cloned(),
        firmware_area: info["firmware_area"].as_object().cloned(),
        // Part 14: an SCPI instrument's `*IDN?` answer, as sent.
        idn: info["idn"].as_str().map(str::to_owned),
        // Part 16: a ZOYI meter's `SYST:CAP?` and `SYST:MODE?` answers, as sent.
        scpi_capabilities: info["scpi_capabilities"].as_str().map(str::to_owned),
        instrument_mode: info["instrument_mode"].as_str().map(str::to_owned),
        stream_url: info["stream_url"].as_str().map(str::to_owned),
        // #284: each tool's `material_package_instance` as Buddy wrote it, or no key.
        tool_reports: info["tools"].as_object().map(|tools| {
            tools
                .iter()
                .map(|(id, t)| {
                    let report = t.get("material_package_instance").map_or_else(
                        || serde_json::json!({}),
                        |r| serde_json::json!({ "material_package_instance": r }),
                    );
                    (id.clone(), report)
                })
                .collect()
        }),
        // Part 7: a door controller's locks.
        lock_count: info["lock_count"].as_u64().map(|n| n as u32),
    }
}

/// The doors that changed between two reports, on locks with a switch fitted: (lock, what it reads
/// now). A door that could not be read before or now is no change; nor is the first report.
pub(crate) fn door_changes(
    before: Option<&[maker_connect_protocol::LockState]>,
    now: Option<&[maker_connect_protocol::LockState]>,
    fitted: &[u32],
) -> Vec<(u32, maker_connect_protocol::DoorReading)> {
    let (Some(before), Some(now)) = (before, now) else {
        return Vec::new();
    };
    now.iter()
        .filter(|l| fitted.contains(&l.lock))
        .filter_map(|l| {
            let was = before.iter().find(|b| b.lock == l.lock)?.door?;
            let is = l.door?;
            (was != is).then_some((l.lock, is))
        })
        .collect()
}

async fn telemetry(
    State(store): State<Store>,
    headers: HeaderMap,
    extensions: axum::http::Extensions,
    body: String,
) -> Response {
    let report = match parse(&body) {
        Ok(report) => report,
        Err(refused) => return refused.into_response(),
    };
    let token = header(&headers, "token");
    // Its first report with the token: the code is spent (`registrator.cpp:233`).
    if let Err(error) = store.code_spent(token).await {
        return failed(error);
    }
    // A printer not seen for longer than ONLINE_SECONDS: what it was given and had not
    // answered failed, before this report is taken in (K18 (b), `docs/archive/plans/agent-engine.md`).
    let caller = match store.caller(token).await {
        Ok(Some(caller)) => caller,
        // An unknown token: refused, and nothing of it kept (no session).
        Ok(None) => {
            return (StatusCode::UNAUTHORIZED, "unknown printer: register again").into_response();
        }
        Err(error) => return failed(error),
    };
    let machine = caller.id.clone();
    let caller = Some(caller);
    store
        .lock()
        .unwrap()
        .fail_commands_of_gone_printer(caller.as_ref());
    // The last report, from the session when it has one (the frame before this one, under the
    // lock), else as stored (after a restart); one it cannot read back: taken in over nothing.
    let kept = store
        .lock()
        .unwrap()
        .connect_tools
        .get(&machine)
        .is_some_and(|s| s.last.is_some());
    let stored = if kept {
        None
    } else {
        store.last_telemetry(token).await.ok().flatten()
    };
    let job_id = report["job_id"].as_u64();
    // A printer runs Prusa's firmware; any other kind on this protocol, and a Marlin printer
    // (extension part 9), is our agent.
    let found = store.machine_by_token(token).await.ok().flatten();
    let kind = found.as_ref().map(|(m, _)| (m.kind, marlin_agent(m)));
    let agent = matches!(kind, Some((k, marlin)) if k != MachineKind::Fdm || marlin);
    // PrusaLink sends its head as the SDK does, as the agent does (`sdk_tools`).
    let sdk_keys = agent || found.as_ref().is_some_and(|(m, _)| prusalink(m));
    // A door controller runs its own firmware, not the agent (part 7).
    let door = matches!(kind, Some((MachineKind::DoorController, _)));
    let telemetry = {
        let mut store = store.lock().unwrap();
        let file = store.printing_file.get(token).cloned();
        let session = store.connect_tools.entry(machine).or_default();
        if let Some(state) = report["state"].as_str() {
            session.state = Some(state.to_owned());
        }
        let last = session.last.take().or(stored);
        let doors_before = last.as_ref().and_then(|t| t.locks.clone());
        let mut telemetry = take_in(&report, last, session, sdk_keys);
        // Every request says the firmware's version; none said, none shown (as before).
        let version = header(&headers, "user-agent-version");
        telemetry.firmware = (!version.is_empty()).then(|| {
            if door {
                format!("Door controller firmware {version}")
            } else if agent {
                format!("Maker Connect agent {version}")
            } else {
                format!("Prusa firmware {version}")
            }
        });
        // The file it prints, as its JOB_INFO said for this print (not the last report's, which
        // may be the print before).
        if let Some(job) = telemetry.job.as_mut() {
            match file {
                Some((known, name)) if known.is_none() || known == job_id => job.file = name,
                _ if job_id.is_some() => job.file.clear(),
                _ => {}
            }
        }
        session.last = Some(telemetry.clone());
        (telemetry, doors_before)
    };
    let (telemetry, doors_before) = telemetry;
    // Part 7: the door log, a door's change on a lock with a switch fitted.
    if door && let Some((board, Some(space))) = &found {
        for (lock, now) in door_changes(
            doors_before.as_deref(),
            telemetry.locks.as_deref(),
            &board.locks_switch,
        ) {
            let kind = match now {
                maker_connect_protocol::DoorReading::Open => crate::store::events::DOOR_OPENED,
                maker_connect_protocol::DoorReading::Closed => crate::store::events::DOOR_CLOSED,
            };
            let _ = store
                .add_event(
                    *space,
                    kind,
                    &board.id,
                    Some(serde_json::json!({"device": board.id})),
                    serde_json::json!({"lock": lock}),
                )
                .await;
        }
    }
    if let Some(peer) = crate::peer_address(&headers, &extensions) {
        let _ = store.set_peer(token, &peer).await;
    }
    // G-code still running in the background: its command is not given up on.
    if let Some(id) = report["command_id"].as_u64() {
        store
            .lock()
            .unwrap()
            .command_still_running(caller.as_ref(), id as u32);
    }
    let reported = store.report(token, &telemetry).await;
    // A network Brother QL names its roll (#309): the one medium of its profile that fits is
    // set as loaded (owner 2026-12-04: only on exactly one match).
    if let Some((machine, Some(space))) = &found
        && let Some(name) = telemetry.media_name.as_deref()
        && let Some(profile) = machine.profile.as_deref().and_then(crate::profiles::find)
        && let Some(media) = crate::profiles::media_by_name(profile, name)
        && machine.media.as_deref() != Some(media.id.as_str())
    {
        let _ = store.set_media(*space, &machine.id, Some(&media.id)).await;
    }
    // A print it runs itself (from its stick, or started at its screen): recorded as a job
    // when it ends, as it says (FINISHED, STOPPED, ERROR).
    if let Ok(Some(_)) = reported
        && let Err(error) = store
            .follow_own_print(
                token,
                &{
                    let mut current = telemetry.clone();
                    current_job(&mut current);
                    current
                },
                report["state"].as_str(),
                agent,
            )
            .await
    {
        return failed(error);
    }
    // A print from the stick is over once the printer is idle again (a minute on: it may
    // still be starting).
    if let Ok(Some(_)) = reported
        && matches!(
            report["state"].as_str(),
            Some("IDLE" | "READY" | "FINISHED" | "STOPPED")
        )
        && let Ok(Some((machine, space))) = store.placed(token).await
        && let Err(error) = store.usb_print_over(space, &machine).await
    {
        return failed(error);
    }
    // An OpenEPaperLink radio: each of its tags that shows a machine gets a new picture when
    // that changed (#316 step 2).
    if let Ok(Some(_)) = reported
        && report["state"].as_str() == Some("IDLE")
        && let Some((radio, Some(space))) = &found
        && radio.kind == MachineKind::Display
        && let Err(error) = tag_pictures(&store, token, radio, *space).await
    {
        return failed(error);
    }
    // A label printer: its job goes out as a download to print.
    let label = match store.machine_by_token(token).await {
        Ok(Some((m, Some(space)))) if m.kind == MachineKind::Label => Some((m, space)),
        _ => None,
    };
    if let Ok(Some(_)) = reported
        && let Some((machine, _)) = label.as_ref()
        && let Err(error) = stop_label(&store, token, machine).await
    {
        return failed(error);
    }
    // Idle, downloading nothing (the SDK sends `transfer_id` while one runs,
    // Prusa-Connect-SDK-Printer `prusa/connect/printer/__init__.py:347-348`),
    // a label taken up more than 30 s ago and not downloaded: it no longer has it (as an agent's
    // job, `crate::link::agent_job`).
    if let Ok(Some(_)) = reported
        && let Some((machine, _)) = label.as_ref()
        && report["state"].as_str() == Some("IDLE")
        && report.get("transfer_id").is_none()
        && let Err(error) = lost_labels(&store, token, &machine.id, |j, c| {
            !j.downloaded && answered(c) && crate::store::now() - j.given_at > 30
        })
        .await
    {
        return failed(error);
    }
    if let Ok(Some(_)) = reported
        && let Some((machine, space)) = label.as_ref()
        && report["state"].as_str() == Some("IDLE")
        && let Err(error) = label_job(&store, token, machine, *space).await
    {
        return failed(error);
    }
    // A job for it goes to its stick when it is free; one printing follows its state.
    if let Ok(Some(_)) = reported
        && label.is_none()
        && let Some(state) = report["state"].as_str()
    {
        let active = match store.placed(token).await {
            Ok(Some((machine, space))) => store.active_job(space, &machine).await,
            Ok(None) => Ok(None),
            Err(error) => Err(error),
        };
        let active = match active {
            Ok(active) => active,
            Err(error) => return failed(error),
        };
        if let Err(error) =
            crate::printer_files::on_report(&store, token, state, job_id, active).await
        {
            return failed(error);
        }
    }
    let next = match reported {
        Ok(Some(_)) => store
            .lock()
            .unwrap()
            .next_command_of_any_kind(caller.as_ref()),
        _ => None,
    };
    match reported {
        // A command goes back as the answer, G-code as text or JSON; none: an empty answer.
        Ok(Some(_)) => match next {
            Some((id, body, json)) => {
                // A row before it is sent (#17).
                store.commands_stored().await;
                println!(
                    "command {id} to the printer: {}",
                    crate::printer_files::for_the_log(&body)
                );
                let kind = if json {
                    "application/json"
                } else {
                    "text/x.gcode"
                };
                (
                    StatusCode::OK,
                    [
                        ("Command-Id", id.to_string()),
                        ("Content-Type", kind.to_owned()),
                    ],
                    body,
                )
                    .into_response()
            }
            None => StatusCode::NO_CONTENT.into_response(),
        },
        Ok(None) => (StatusCode::UNAUTHORIZED, "unknown printer: register again").into_response(),
        Err(error) => failed(error),
    }
}

/// A `STATE_CHANGED` as one line for the hub's log: the state, then what Buddy 9.1.0 sends with
/// it, unchanged and only when it sends it: `reason`, `machine_reason` (`render.cpp:379-383`),
/// `dialog_id` (`:875-876`) and the dialog in `data`, `code`, `title`, `text`, `buttons`
/// (`:800-873`). Buddy sends the event when its state or dialog changes, so a frame whose
/// state stays gives no line. Nothing for another event.
fn state_line(event: &Value) -> Option<String> {
    if event["event"] != "STATE_CHANGED" {
        return None;
    }
    let mut line = event["state"].as_str().unwrap_or("?").to_owned();
    let data = &event["data"];
    for (key, value) in [
        ("reason", &event["reason"]),
        ("machine_reason", &event["machine_reason"]),
        ("dialog_id", &event["dialog_id"]),
        ("code", &data["code"]),
        ("title", &data["title"]),
        ("text", &data["text"]),
        ("buttons", &data["buttons"]),
    ] {
        if !value.is_null() {
            line += &format!(" {key}={value}");
        }
    }
    // Each value as JSON: a text's line breaks stay `\n`, so it is one line.
    Some(line)
}

async fn event(State(store): State<Store>, headers: HeaderMap, body: String) -> Response {
    let event = match parse(&body) {
        Ok(event) => event,
        Err(refused) => return refused.into_response(),
    };
    let token = header(&headers, "token");
    if let Err(error) = store.code_spent(token).await {
        return failed(error);
    }
    let shared = store;
    let name = text(&event, "event");
    let caller = match shared.caller(token).await {
        Ok(caller) => caller,
        Err(error) => return failed(error),
    };
    // A change of its state in the hub's log, with Buddy's reason and dialog (#226).
    if let (Some(line), Some(caller)) = (state_line(&event), caller.as_ref()) {
        println!("state of {}: {line}", caller.id);
    }
    // A label printer, whose `STATE_CHANGED` reason is its problem (part 3).
    let label = matches!(
        shared.machine_by_token(token).await,
        Ok(Some((m, _))) if m.kind == MachineKind::Label
    );
    let mut ended_label = None;
    let mut mesh = None;
    {
        let mut store = shared.lock().unwrap();
        // A label printer's reason, the PPD's text, when a `STATE_CHANGED` carries one (part 3);
        // a state change without one clears it.
        if name == "STATE_CHANGED"
            && label
            && let Some(caller) = caller.as_ref()
        {
            store
                .connect_tools
                .entry(caller.id.clone())
                .or_default()
                .label_reason = Some(event["reason"].as_str().map(str::to_owned));
        }
        if let Some(id) = event["command_id"].as_u64() {
            let state = match name.as_str() {
                "ACCEPTED" => Some(CommandState::Accepted),
                // A command that asked for something is done when the answer comes. Deleting a
                // file or folder and making a folder answer with FILE_CHANGED, not FINISHED
                // (Buddy 9.1.0's connect/planner.cpp:913: "the result is generated through the
                // FILE_CHANGED event indirectly").
                // SET_PRINTER_READY answers with FINISHED or REJECTED (`planner.cpp:767`), SEND_STATE_INFO with STATE_CHANGED,
                // CANCEL_OBJECT and UNCANCEL_OBJECT with CANCELABLE_CHANGED.
                "FINISHED" | "FILE_INFO" | "FILE_CHANGED" | "JOB_INFO" | "INFO"
                | "TRANSFER_INFO" | "STATE_CHANGED" | "CANCELABLE_CHANGED" => {
                    Some(CommandState::Finished)
                }
                // Refused at once, or taken on and then failed (Buddy's FAILED): either way not done.
                "REJECTED" | "FAILED" => Some(CommandState::Rejected),
                _ => None,
            };
            if let Some(state) = state {
                let reason = event["reason"].as_str().map(str::to_owned);
                println!("command {id}: {name} {}", reason.as_deref().unwrap_or(""));
                // What the printer answered a G-code (extension part 9, `gcode.output`).
                let output: Vec<String> = event["data"]["gcode_output"]
                    .as_array()
                    .map(|lines| {
                        lines
                            .iter()
                            .filter_map(|l| l.as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default();
                // Probe bed's answer: each line through BedLevelVisualizer, as its Update Mesh
                // (#107; docs/audits/bed-level-visualizer.md), the mesh kept when one completes.
                if state == CommandState::Finished
                    && let Some(caller) = caller.as_ref()
                    && store.command_label(&caller.id, id as u32)
                        == Some(crate::devices::legacy_gcode::PROBE_LABEL)
                {
                    let blv = store
                        .bed_level_visualizers
                        .entry(caller.id.clone())
                        .or_default();
                    blv.enable_mesh_collection();
                    for line in &output {
                        if let Some(rows) = blv.process_gcode(line) {
                            mesh = Some(rows);
                        }
                    }
                }
                store.command_went(caller.as_ref(), id as u32, state, reason.clone(), output);
                // A label's command refused fails it; its answer only says the download started.
                if state == CommandState::Rejected
                    && let Some(job) = store.label_jobs.remove(&(id as u32))
                {
                    ended_label = Some((
                        job,
                        crate::store::JobState::Failed,
                        Some(reason.unwrap_or_else(|| "the label printer refused it".to_owned())),
                    ));
                }
            }
        }
        // An agent's update going through it (part 6b): the next file, or its end.
        crate::instance::on_event(&mut store, token, &name, &event);
        // A label's download, and then its printer's state (docs/design/wire.md, "When the hub
        // calls a label printed").
        let of_transfer = event["data"]["start_cmd_id"]
            .as_u64()
            .map(|id| id as u32)
            .filter(|id| store.label_jobs.get(id).is_some_and(|j| j.token == token));
        let downloaded = store
            .label_jobs
            .iter()
            .find(|(_, j)| j.token == token && j.downloaded)
            .map(|(id, _)| *id);
        match (name.as_str(), of_transfer, downloaded) {
            ("TRANSFER_FINISHED", Some(id), _) => {
                if let Some(job) = store.label_jobs.get_mut(&id) {
                    job.downloaded = true;
                }
            }
            ("TRANSFER_ABORTED" | "TRANSFER_STOPPED", Some(id), _) => {
                if let Some(job) = store.label_jobs.remove(&id) {
                    ended_label = Some(if job.stop_sent && name == "TRANSFER_STOPPED" {
                        (job, crate::store::JobState::Stopped, None)
                    } else {
                        (job, crate::store::JobState::Failed, Some(name.clone()))
                    });
                }
            }
            // An `ERROR` fails it only when `IDLE` comes next: the CUPS driver waits and prints
            // again after one (docs/design/wire.md, "The second device").
            ("STATE_CHANGED", _, Some(id)) => match event["state"].as_str() {
                Some("ERROR") => {
                    if let Some(job) = store.label_jobs.get_mut(&id) {
                        job.error = Some(event["reason"].as_str().unwrap_or("").to_owned());
                    }
                }
                Some("IDLE") => {
                    if let Some(job) = store.label_jobs.remove(&id) {
                        let ended = match (&job.error, job.stop_sent) {
                            (Some(_), true) => (crate::store::JobState::Stopped, None),
                            (Some(reason), false) => (
                                crate::store::JobState::Failed,
                                (!reason.is_empty()).then(|| reason.clone()),
                            ),
                            (None, _) => (crate::store::JobState::Finished, None),
                        };
                        ended_label = Some((job, ended.0, ended.1));
                    }
                }
                Some(_) => {
                    if let Some(job) = store.label_jobs.get_mut(&id) {
                        job.error = None;
                    }
                }
                None => {}
            },
            _ => {}
        }
    }
    // The mesh Probe bed's answer gave, or the one PrusaLink sends after the printer measured.
    // INFO carries the last one too (the SDK's `get_info`, `__init__.py:416`).
    if name == "MESH_BED_DATA" || name == "INFO" {
        mesh = mbl_rows(&event["data"]["mbl"]).or(mesh);
        // A mesh it already gave keeps the time it was first seen.
        if let (Some(rows), Ok(Some((machine, _)))) = (&mesh, shared.machine_by_token(token).await)
            && machine.mesh.is_some_and(|m| &m.rows == rows)
        {
            mesh = None;
        }
    }
    if let Some(rows) = mesh
        && let Err(error) = shared.set_mesh(token, rows).await
    {
        return failed(error);
    }
    // A label printed, or not.
    if let Some((job, state, reason)) = ended_label
        && let Err(error) = shared
            .set_job(job.space, job.job, state, reason.as_deref())
            .await
    {
        return failed(error);
    }
    // A cell tester's profiles, read per slot at an mCap start (part 12, owner 2026-12-04).
    if name == "FINISHED"
        && let Some(profiles) = event["data"]["profiles"].as_array()
        && let Ok(Some((machine, space))) = shared.placed(token).await
        && let Err(error) = shared.record_cell_profiles(space, &machine, profiles).await
    {
        return failed(error);
    }
    // Files on its stick, and transfers to it.
    if let Err(error) = crate::printer_files::on_event(&shared, token, &name, &event).await {
        return failed(error);
    }
    // Only a known printer has a session (an unknown token is refused below).
    if name == "INFO"
        && let Some(caller) = caller.as_ref()
    {
        let mut store = shared.lock().unwrap();
        // Buddy 9.1.0 names the spool only in INFO (`render.cpp:518-556`): kept for the telemetry.
        store
            .connect_tools
            .entry(caller.id.clone())
            .or_default()
            .material = to_details(&event["data"]).material;
        if header(&headers, "user-agent-printer") == LASER_AGENT {
            let session = store.connect_tools.entry(caller.id.clone()).or_default();
            session.grbl = grbl_settings(&event["data"]).or(session.grbl.take());
        }
    }
    let known = match name.as_str() {
        "INFO" => {
            // A Marlin printer's model, by the M115 name it gives (extension part 9,
            // `MACHINE_TYPE` of `firmware_info`): a profile only when exactly one is named so.
            // A cell tester's, by the `ChT` of its `who_am_i` (part 12; megacnc `tasks.py:176-178`).
            let info = &event["data"]["firmware_info"];
            let identity = Identity {
                machine_type: info["MACHINE_TYPE"]
                    .as_str()
                    .or(info["ChT"].as_str())
                    .map(str::to_owned),
                ..Identity::default()
            };
            // A laser's, by the `MODEL` of its `$I` answer (part 4, "What the laser is").
            let laser = event["data"]["firmware_info"]["MODEL"]
                .as_str()
                .and_then(crate::profiles::detect_laser);
            if let Some(profile) = crate::profiles::detect(&identity).or(laser)
                && let Err(error) = shared.recognise(token, &profile.id).await
            {
                eprintln!("prusa-connect: the profile of {}: {error}", profile.id);
            }
            let mut details = to_details(&event["data"]);
            // PrusaLink's INFO names its type only as numbers, which are no type (Buddy sends
            // them too): the type its register gave stays.
            if details.printer_type.is_none()
                && let Ok(Some((machine, _))) = shared.machine_by_token(token).await
                && prusalink(&machine)
            {
                details.printer_type = machine.details.and_then(|d| d.printer_type);
            }
            // Part 6a: the agent's release is its `User-Agent-Version`, not `firmware`.
            details.agent_release = Some(header(&headers, "user-agent-version"))
                .filter(|v| !v.is_empty())
                .map(str::to_owned);
            let known = shared.set_details(token, &details).await;
            if let (Ok(true), Some(caller)) = (&known, caller.as_ref()) {
                set_server_info(&shared, &caller.link, &caller.id, &details);
            }
            known
        }
        "MEDIUM_INSERTED" | "MEDIUM_EJECTED" => medium(&shared, token, &name, &event["data"]).await,
        _ => shared.knows(token).await,
    };
    match known {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => (StatusCode::UNAUTHORIZED, "unknown printer: register again").into_response(),
        Err(error) => failed(error),
    }
}

#[cfg(test)]
mod tests;
