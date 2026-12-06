//! Access: getting in, physical access, a thing of its own (machine use is crate::permissions_page).
//! Today: the space's door controllers (`docs/design/prusa-sdk-extension.md` part 7) and their locks,
//! opened by a Space admin. Who may open which door, badges and the door log are not built yet.

/// How long an `OPEN_LOCK` may still run after Open was pressed (`expires_at`, part 7; owner,
/// 2026-11-27: "ja 5s"). The doors spring open by themselves: a late open would leave one open.
pub(crate) const OPEN_EXPIRES_S: u64 = 5;

/// The build for door controllers this hub carries (part 7 "Updating the firmware"): an ESP-IDF app
/// image beside the hub's files folder, `door-controller-firmware.bin`. None: no update offered.
pub(crate) fn firmware_build(store: &crate::Store) -> Option<std::path::PathBuf> {
    let path = store
        .files_dir()
        .parent()?
        .join("door-controller-firmware.bin");
    path.is_file().then_some(path)
}

/// The version an ESP-IDF app image says of itself: `esp_app_desc_t.version` (32 bytes from offset
/// 16 of the descriptor, which follows the 24-byte image header and the first 8-byte segment header;
/// magic `0xABCD5432`).
pub(crate) fn build_version(image: &[u8]) -> Option<String> {
    let desc = image.get(32..32 + 48)?;
    if desc[..4] != 0xABCD_5432u32.to_le_bytes() {
        return None;
    }
    let version = &desc[16..48];
    let end = version.iter().position(|&b| b == 0).unwrap_or(32);
    std::str::from_utf8(&version[..end]).ok().map(str::to_owned)
}

/// Space → Devices (wiki Design: Devices and Rights): the space's devices by type, each door
/// controller with a link to its own page, then the cameras (`cameras`, the cameras part of the
/// hub, empty without it). No example rows (owner, 2026-11-27: "al die demo troep").
pub(crate) async fn devices_tab(store: &crate::Store, space: i64, cameras: &str) -> String {
    use crate::escape;
    let boards = match store.door_controllers(space).await {
        Ok(boards) => boards,
        Err(error) => {
            return format!(
                r#"<section class="section"><p class="muted">Door controllers could not be read: {}</p></section>"#,
                escape(&error.to_string()),
            );
        }
    };
    let rows: String = boards
        .iter()
        .map(|board| {
            let linked = store.lock().unwrap().linked(&board.id);
            let (class, state) = if linked {
                ("wait", "Connected")
            } else {
                ("bad", "Not connected")
            };
            let count = board
                .details
                .as_ref()
                .and_then(|d| d.lock_count)
                .unwrap_or(0);
            let in_use = (0..count).filter(|n| !board.locks_off.contains(n)).count();
            format!(
                r#"<tr><td><a href="space/devices/{id}"><b>{name}</b></a></td><td><span class="st {class}">{state}</span></td><td>{in_use} in use</td></tr>"#,
                id = escape(&board.id),
                name = escape(&board.name),
            )
        })
        .collect();
    let doors = if boards.is_empty() {
        r#"<p class="muted">None yet. Add one under <a href="machines/add#k-door">Add device → A door controller</a>: its setup page shows a code, typed in there.</p>"#.to_owned()
    } else {
        format!(
            r#"<div class="table-wrap dense"><table><thead><tr><th>Door controller</th><th>State</th><th>Locks</th></tr></thead><tbody>{rows}</tbody></table></div>"#
        )
    };
    format!(r#"<section class="card"><h2>Door controllers</h2>{doors}</section>{cameras}"#)
}

/// A door controller's own page in Space → Devices: its locks, each with Open, and the last Opens.
/// None: no door controller of that id in this space.
pub(crate) async fn device_page(store: &crate::Store, space: i64, id: &str) -> Option<String> {
    let boards = store.door_controllers(space).await.ok()?;
    let board = boards.iter().find(|b| b.id == id)?;
    let log = door_log(
        board,
        &store.events(space, Some(id), 30).await.unwrap_or_default(),
    );
    Some(format!(
        r#"<p><a href="space/devices">← Devices</a></p><div data-access-live>{}{log}</div>{LIVE}"#,
        board_card(store, board)
    ))
}

/// The door log (part 7, "When"): per lock when its door opened and closed, and who pressed Open,
/// newest first.
fn door_log(board: &crate::store::Machine, events: &[crate::store::events::Event]) -> String {
    use crate::escape;
    use crate::store::events::{DOOR_CLOSED, DOOR_OPENED, LOCK_OPEN};
    let rows: String = events
        .iter()
        .filter_map(|e| {
            let lock = u32::try_from(e.data["lock"].as_u64()?).ok()?;
            let what = match e.kind.as_str() {
                DOOR_OPENED => "door opened".to_owned(),
                DOOR_CLOSED => "door closed".to_owned(),
                LOCK_OPEN => format!(
                    "Open pressed by {}",
                    e.origin
                        .as_ref()
                        .and_then(|o| o["name"].as_str())
                        .unwrap_or("someone")
                ),
                _ => return None,
            };
            Some(format!(
                r#"<li><b>{}</b><span class="muted">{}</span><span class="out">{}</span></li>"#,
                escape(&lock_name(board, lock)),
                escape(&what),
                crate::space_page::local_minute(e.at)
            ))
        })
        .collect();
    let rows = if rows.is_empty() {
        r#"<li class="muted">Nothing yet. A door's opening and closing is logged for locks with a door switch fitted (Settings).</li>"#.to_owned()
    } else {
        rows
    };
    format!(
        r#"<section class="card" style="margin-top:14px"><h3>Door log</h3><ul class="lastlist">{rows}</ul></section>"#
    )
}

/// Live: on every change of the space's machines (the machine stream, as the Now page), the tab
/// is read again and put in place, so a lock's state and an Open's outcome show without a reload.
const LIVE: &str = r#"<script>
  (() => {
    const box = document.querySelector("[data-access-live]");
    let soon = null,
      last = box.innerHTML;
    const refresh = async () => {
      // Not while a window or Settings is open, or a field has the cursor: that would be lost.
      if (box.querySelector("dialog[open], details[open]") || box.contains(document.activeElement) && document.activeElement.matches("input, select, textarea")) return;
      try {
        const r = await fetch(location.pathname, { headers: { "x-requested-with": "fetch" } });
        if (!r.ok) return;
        const fresh = new DOMParser().parseFromString(await r.text(), "text/html").querySelector("[data-access-live]");
        // Only what changed on the hub: the same answer again would undo the countdown below.
        if (fresh && fresh.innerHTML !== last) box.innerHTML = last = fresh.innerHTML;
      } catch {}
    };
    // The board reports its rest every few seconds; between reports the page counts down itself.
    setInterval(() => {
      for (const el of box.querySelectorAll("[data-rest]")) {
        const left = Math.max(0, Number(el.dataset.rest) - 1);
        el.dataset.rest = left;
        el.textContent = left;
      }
    }, 1000);
    new EventSource("api/machines/stream").onmessage = () => {
      // At most one read per 200 ms, however fast the changes come.
      soon ??= setTimeout(() => {
        soon = null;
        refresh();
      }, 200);
    };
  })();
</script>"#;

/// A device's own page, at the address it reached the hub from (`peer`): an IPv6 address in
/// brackets, the port when it is not 80.
pub(crate) fn device_url(address: &str, port: Option<u16>) -> String {
    let host = if address.contains(':') {
        format!("[{address}]")
    } else {
        address.to_owned()
    };
    match port {
        Some(p) if p != 80 => format!("http://{host}:{p}/"),
        _ => format!("http://{host}/"),
    }
}

/// A lock's name: the one given on this page, or its number.
pub(crate) fn lock_name(board: &crate::store::Machine, lock: u32) -> String {
    board
        .lock_names
        .get(lock as usize)
        .filter(|n| !n.is_empty())
        .cloned()
        .unwrap_or_else(|| format!("Lock {}", lock + 1))
}

/// A door controller's own management, for Instance (owner, 2026-11-27, of firmware, update and
/// its page: "hoort niet in space/access maar in instance"): its firmware, its page, the update of
/// it with its window, and how the last update ended.
pub(crate) fn management(store: &crate::Store, board: &crate::store::Machine) -> String {
    use crate::escape;
    let linked = store.lock().unwrap().linked(&board.id);
    let telemetry = board.telemetry.as_ref();
    // The version the board says of itself (its INFO), else what its telemetry carries.
    let firmware = board
        .details
        .as_ref()
        .and_then(|d| d.firmware.as_deref())
        .or_else(|| telemetry.and_then(|t| t.firmware.as_deref()))
        .unwrap_or("–");
    let id = escape(&board.id);
    // The build this hub carries, offered while the board is there and idle (part 6b's guard).
    let build = firmware_build(store)
        .and_then(|p| std::fs::read(p).ok())
        .map(|image| build_version(&image).unwrap_or_else(|| "unknown version".to_owned()));
    let idle = telemetry.is_some_and(|t| t.state == maker_connect_protocol::MachineState::Idle);
    // Update: only when the hub's build is not the one on the board, and only after a window that
    // says what happens (owner, 2026-11-27: not "meteen iets doen zonder confirmation").
    let on_board = firmware;
    let update = match &build {
        Some(version) if version == on_board => format!(
            r#"<span class="grow muted">Up to date: the board runs <b>{}</b>, the build on this hub.</span>"#,
            escape(version)
        ),
        Some(version) if linked && idle => format!(
            r#"<span class="grow muted">Build on this hub: <b>{v}</b> (the board runs {now}).</span><span class="fw"><button type="button" class="btn small" data-open-perm="update-{id}">Update firmware…</button></span>
<dialog data-perm="update-{id}" aria-labelledby="update-title-{id}"><h3 id="update-title-{id}">Update {name} to {v}?</h3>
<p>The board runs <b>{now}</b>; this hub has <b>{v}</b>.</p>
<ol><li>The board fetches the build from this hub (about 1.5 MB, a few seconds).</li>
<li>It restarts into it. For about 15 seconds no lock can be opened; every relay stays off.</li>
<li>The new build is kept only once it reaches this hub again. If it does not, the board goes back to {now} by itself.</li></ol>
<p class="muted">Nothing else changes: Wi-Fi, the hub's address and the board's key stay.</p>
<form method="post" action="instance/devices/{id}/update" data-async data-done="Updating: the board restarts" class="dialog-actions"><button type="button" class="btn ghost" data-close>Cancel</button><button class="btn primary" data-close>Update to {v}</button></form></dialog>"#,
            v = escape(version),
            now = escape(on_board),
            name = escape(&board.name),
        ),
        Some(version) => format!(
            r#"<span class="grow muted">Build on this hub: <b>{}</b>. Update when the board is connected and idle.</span>"#,
            escape(version)
        ),
        None => r#"<span class="grow muted">No build for door controllers on this hub.</span>"#
            .to_owned(),
    };
    // How the last update ended.
    let last = board
        .commands
        .iter()
        .find(|c| c.label == UPDATE_LABEL)
        .map(|c| {
            use crate::store::CommandState;
            let how = match c.state {
                CommandState::Queued => "waiting".to_owned(),
                CommandState::Sent => "sent".to_owned(),
                CommandState::Accepted => "busy".to_owned(),
                CommandState::Finished => "updated".to_owned(),
                CommandState::Unknown => "outcome unknown".to_owned(),
                CommandState::Rejected => {
                    format!("not done: {}", c.reason.as_deref().unwrap_or("refused"))
                }
            };
            format!(
                r#"<li><small class="muted">Last update</small><b>{}</b></li>"#,
                escape(&how)
            )
        })
        .unwrap_or_default();
    // The board's own read-only page (same network as the browser).
    let page = board
        .peer
        .as_deref()
        .map(|a| {
            format!(
                r#"<li><small class="muted">Its page</small><a href="{url}" target="_blank" rel="noopener">{a} ↗</a></li>"#,
                url = escape(&device_url(a, None)),
                a = escape(a)
            )
        })
        .unwrap_or_default();
    format!(
        r#"<ul class="facts"><li><small class="muted">Firmware</small><b>{firmware}</b></li>{page}{last}</ul><div class="upd">{update}</div>"#,
        firmware = escape(firmware),
    )
}

/// One board (owner, 2026-11-27: mockup variant A): a card with its state, a tile per lock with
/// its door, rest, Open and Rename, and the last Opens. Its firmware and update are Instance's
/// ([`management`]).
fn board_card(store: &crate::Store, board: &crate::store::Machine) -> String {
    use crate::escape;
    use maker_connect_protocol::DoorReading;
    let linked = store.lock().unwrap().linked(&board.id);
    let telemetry = board.telemetry.as_ref();
    let link = if linked {
        r#"<span class="st wait">Connected</span>"#
    } else {
        r#"<span class="st bad">Not connected</span>"#
    };
    let locks = telemetry.and_then(|t| t.locks.clone()).unwrap_or_default();
    let count = board
        .details
        .as_ref()
        .and_then(|d| d.lock_count)
        .unwrap_or(locks.len() as u32);
    let id = escape(&board.id);
    let mut tiles = String::new();
    let mut unused = String::new();
    // Every lock the board has (its INFO), with what its telemetry last said of it.
    for n in 0..count {
        let reading = locks.iter().find(|l| l.lock == n);
        let door = reading.and_then(|l| l.door);
        let resting_s = reading.map_or(0, |l| l.resting_s);
        if board.locks_off.contains(&n) {
            unused.push_str(&format!(
                r#"<li><b>{name}</b><small class="muted">relay {shown}</small><form method="post" action="space/devices/in-use" data-async data-done="In use"><input type="hidden" name="machine" value="{id}"><input type="hidden" name="lock" value="{n}"><input type="hidden" name="in_use" value="1"><button class="btn small">Use</button></form></li>"#,
                name = escape(&lock_name(board, n)),
                shown = n + 1
            ));
            continue;
        }
        let shown = n + 1;
        let name = escape(&lock_name(board, n));
        let given = board
            .lock_names
            .get(n as usize)
            .map(|g| escape(g))
            .unwrap_or_default();
        let switch = board.locks_switch.contains(&n);
        let (class, now) = match door {
            // Part 7: without a switch the input reads "open"; the hub ignores it.
            _ if !switch => ("", "No door switch"),
            None => ("bad", "Door unknown"),
            Some(DoorReading::Closed) => ("wait", "Door closed"),
            Some(DoorReading::Open) => ("warn", "Door open"),
        };
        let rest = if resting_s > 0 {
            format!(r#"Resting <b data-rest="{0}">{0}</b> s"#, resting_s)
        } else {
            String::new()
        };
        let resting = if resting_s > 0 { " on" } else { "" };
        let fitted = if switch { " checked" } else { "" };
        let button = if linked {
            format!(
                r#"<form method="post" action="space/devices/open" data-async data-done="Sent"><input type="hidden" name="machine" value="{id}"><input type="hidden" name="lock" value="{n}"><span class="fw"><button class="btn small primary">Open</button></span></form>"#
            )
        } else {
            r#"<span class="fw"><button class="btn small primary" disabled title="The board is not connected">Open</button></span>"#.to_owned()
        };
        tiles.push_str(&format!(
            r#"<article class="card lk{resting}"><div class="tp"><h3>{name}</h3><small class="muted">relay {shown} · input {shown}</small></div><div><span class="st {class}">{now}</span></div><div class="rest">{rest}</div>{button}<details class="rn"><summary>Settings</summary><form method="post" action="space/devices/name" data-async data-done="Saved" class="a-form"><input type="hidden" name="machine" value="{id}"><input type="hidden" name="lock" value="{n}"><input name="name" value="{given}" maxlength="40" placeholder="Lock {shown}" aria-label="Name of lock {shown}"><button class="btn small">Save</button></form><form method="post" action="space/devices/switch" data-async data-done="Saved" class="a-form"><input type="hidden" name="machine" value="{id}"><input type="hidden" name="lock" value="{n}"><label><input type="checkbox" name="fitted" value="1"{fitted} onchange="this.form.requestSubmit()"> A door switch is fitted</label></form><form method="post" action="space/devices/in-use" data-async data-done="Not in use"><input type="hidden" name="machine" value="{id}"><input type="hidden" name="lock" value="{n}"><input type="hidden" name="in_use" value="0"><button class="btn small ghost">Not in use: hide this lock</button></form></details></article>"#
        ));
    }
    if count == 0 {
        tiles.push_str(r#"<p class="muted">No locks reported yet.</p>"#);
    }
    let unused = if unused.is_empty() {
        String::new()
    } else {
        format!(
            r#"<section class="card"><h3>Not in use</h3><p class="muted">Relays without a lock: hidden above, never opened.</p><ul class="lastlist">{unused}</ul></section>"#
        )
    };
    // The last Opens and how they ended: "Lock resting", "Expired" as the board says them.
    let last: String = board
        .commands
        .iter()
        .filter(|c| c.label.starts_with("Open lock"))
        .take(5)
        .map(|c| {
            use crate::store::CommandState;
            let (class, how) = match c.state {
                CommandState::Queued => ("", "waiting".to_owned()),
                CommandState::Sent => ("", "sent".to_owned()),
                CommandState::Accepted => ("", "busy".to_owned()),
                CommandState::Finished => ("ok", "opened".to_owned()),
                CommandState::Unknown => ("", "outcome unknown".to_owned()),
                CommandState::Rejected => (
                    "no",
                    format!("not done: {}", c.reason.as_deref().unwrap_or("refused")),
                ),
            };
            // "Open lock 3" with the lock's name as it is now.
            let label = c
                .label
                .strip_prefix("Open lock ")
                .and_then(|n| n.parse::<u32>().ok())
                .filter(|n| *n >= 1)
                .map_or_else(
                    || c.label.clone(),
                    |n| format!("Open {}", lock_name(board, n - 1)),
                );
            let by =
                c.by.as_deref()
                    .map(|by| format!(r#"<span class="muted">{}</span>"#, escape(by)))
                    .unwrap_or_default();
            format!(
                r#"<li><b>{}</b>{by}<span class="out {class}">{}</span></li>"#,
                escape(&label),
                escape(&how)
            )
        })
        .collect();
    let last = if last.is_empty() {
        String::new()
    } else {
        format!(
            r#"<section class="card"><h3>Last opens</h3><ul class="lastlist">{last}</ul></section>"#
        )
    };
    format!(
        r#"<div class="ac"><section class="card"><div class="bh"><h2>{name}</h2>{link}</div><ul class="facts"><li><small class="muted">Locks</small><b>{count}</b></li></ul></section><div class="locks">{tiles}</div>{unused}{last}</div>"#,
        name = escape(&board.name),
    )
}

#[derive(serde::Deserialize)]
pub(crate) struct InUseForm {
    machine: String,
    lock: u32,
    in_use: u8,
}

/// A relay that drives a lock, or not (6 relays, 4 lockers): one not in use is hidden and never
/// opened.
pub(crate) async fn lock_in_use(
    access: crate::access::Access,
    axum::extract::State(store): axum::extract::State<crate::Store>,
    axum::Form(form): axum::Form<InUseForm>,
) -> axum::response::Response {
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    if form.lock >= 64 {
        return (StatusCode::BAD_REQUEST, "no such lock").into_response();
    }
    match store
        .set_lock_in_use(access.space, &form.machine, form.lock, form.in_use != 0)
        .await
    {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => (StatusCode::NOT_FOUND, "no such door controller").into_response(),
        Err(error) => crate::failed(error),
    }
}

#[derive(serde::Deserialize)]
pub(crate) struct NameForm {
    machine: String,
    lock: u32,
    name: String,
}

/// Rename pressed: the lock's own name on this hub (empty: its number again). The board does not
/// know names; only the hub shows them.
pub(crate) async fn name_lock(
    access: crate::access::Access,
    axum::extract::State(store): axum::extract::State<crate::Store>,
    axum::Form(form): axum::Form<NameForm>,
) -> axum::response::Response {
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    if form.lock >= 64 {
        return (StatusCode::BAD_REQUEST, "no such lock").into_response();
    }
    match store
        .set_lock_name(access.space, &form.machine, form.lock, &form.name)
        .await
    {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => (StatusCode::NOT_FOUND, "no such door controller").into_response(),
        Err(error) => crate::failed(error),
    }
}

#[derive(serde::Deserialize)]
pub(crate) struct OpenForm {
    machine: String,
    lock: u32,
}

/// Open pressed (a Space admin: the route's rule): one `OPEN_LOCK` (part 7), valid for
/// [`OPEN_EXPIRES_S`], only while the board's socket is up.
pub(crate) async fn open_lock(
    access: crate::access::Access,
    axum::extract::State(store): axum::extract::State<crate::Store>,
    axum::Form(form): axum::Form<OpenForm>,
) -> axum::response::Response {
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    let boards = match store.door_controllers(access.space).await {
        Ok(boards) => boards,
        Err(error) => return crate::failed(error),
    };
    let Some(board) = boards.iter().find(|b| b.id == form.machine) else {
        return (StatusCode::NOT_FOUND, "no such door controller").into_response();
    };
    let count = board
        .details
        .as_ref()
        .and_then(|d| d.lock_count)
        .unwrap_or(0);
    if form.lock >= count {
        return (StatusCode::BAD_REQUEST, "no such lock").into_response();
    }
    if board.locks_off.contains(&form.lock) {
        return (StatusCode::CONFLICT, "this lock is not in use").into_response();
    }
    // Who may open it (wiki Design: Devices and Rights): an owner or admin always, a member when
    // it is open to every member or a group gives it to them. Today the route lets only a space
    // admin through; this holds once members may open (not decided yet).
    match store.may_open(&access, board, form.lock).await {
        Ok(true) => {}
        Ok(false) => {
            return (StatusCode::FORBIDDEN, "you may not open this lock").into_response();
        }
        Err(error) => return crate::failed(error),
    }
    // Outside the space's or the group's times a door does not open, with the reason.
    if let Err(refused) = crate::access::times::check_times(
        &store,
        &access,
        crate::access::times::Right::Lock(board, form.lock),
    )
    .await
    {
        return refused;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let command = serde_json::json!({
        "command": "OPEN_LOCK",
        "kwargs": {"lock": form.lock, "expires_at": now + OPEN_EXPIRES_S},
    });
    let label = format!("Open lock {}", form.lock + 1);
    let refused = {
        let mut legacy = store.lock().unwrap();
        if !legacy.linked(&board.id) {
            Some((StatusCode::CONFLICT, "the board is not connected"))
        } else {
            match legacy.queue_connect_command(
                Some(&board.link),
                &board.id,
                &label,
                &command,
                false,
            ) {
                Some(id) => {
                    legacy.command_by(&board.id, id, &access.actor);
                    None
                }
                None => Some((StatusCode::NOT_FOUND, "this board takes no commands")),
            }
        }
    };
    if let Some(refused) = refused {
        return refused.into_response();
    }
    // The door log: who pressed Open (part 7; the door's own change follows from its switch).
    let _ = store
        .add_event(
            access.space,
            crate::store::events::LOCK_OPEN,
            &board.id,
            Some(serde_json::json!({"person": access.user_id, "name": access.actor})),
            serde_json::json!({"lock": form.lock}),
        )
        .await;
    StatusCode::NO_CONTENT.into_response()
}

#[derive(serde::Deserialize)]
pub(crate) struct SwitchForm {
    machine: String,
    lock: u32,
    fitted: Option<String>,
}

/// Whether a lock has a door switch fitted (part 7, "Doors without a switch"): only then does its
/// door count, on its tile and in the door log.
pub(crate) async fn lock_switch(
    access: crate::access::Access,
    axum::extract::State(store): axum::extract::State<crate::Store>,
    axum::Form(form): axum::Form<SwitchForm>,
) -> axum::response::Response {
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    if form.lock >= 64 {
        return (StatusCode::BAD_REQUEST, "no such lock").into_response();
    }
    match store
        .set_lock_switch(
            access.space,
            &form.machine,
            form.lock,
            form.fitted.is_some(),
        )
        .await
    {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => (StatusCode::NOT_FOUND, "no such door controller").into_response(),
        Err(error) => crate::failed(error),
    }
}

const UPDATE_LABEL: &str = "Update firmware";

/// `POST /instance/devices/{id}/update`, Update pressed on Instance (an instance admin, the
/// route's gate): part 6b's `UPGRADE` without kwargs; the board takes this hub's build
/// ([`firmware_build`]). Only while its socket is up and it is idle.
pub(crate) async fn update(
    access: crate::access::Access,
    axum::extract::State(store): axum::extract::State<crate::Store>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> axum::response::Response {
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    let boards = match store.all_door_controllers().await {
        Ok(boards) => boards,
        Err(error) => return crate::failed(error),
    };
    let Some(board) = boards.iter().find(|b| b.id == id) else {
        return (StatusCode::NOT_FOUND, "no such door controller").into_response();
    };
    if firmware_build(&store).is_none() {
        return (
            StatusCode::NOT_FOUND,
            "no build for door controllers on this hub",
        )
            .into_response();
    }
    let build = firmware_build(&store)
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|image| build_version(&image));
    let on_board = board.details.as_ref().and_then(|d| d.firmware.clone());
    if build.is_some() && build == on_board {
        return (StatusCode::CONFLICT, "the board already runs this build").into_response();
    }
    let idle = board
        .telemetry
        .as_ref()
        .is_some_and(|t| t.state == maker_connect_protocol::MachineState::Idle);
    {
        let mut legacy = store.lock().unwrap();
        if !legacy.linked(&board.id) || !idle {
            return (StatusCode::CONFLICT, "the board is not connected and idle").into_response();
        }
        let command = serde_json::json!({ "command": "UPGRADE" });
        let queued = legacy.queue_connect_command(
            Some(&board.link),
            &board.id,
            UPDATE_LABEL,
            &command,
            false,
        );
        let Some(queued) = queued else {
            return (StatusCode::NOT_FOUND, "this board takes no commands").into_response();
        };
        legacy.command_by(&board.id, queued, &access.actor);
    }
    // In the audit log of the space the board is in (none while it waits).
    if let Ok(Some((name, Some(space), _))) = store.space_of_device(&board.id).await {
        let there = crate::access::Access {
            space,
            ..access.clone()
        };
        let _ = store
            .audit(
                &there,
                "updated a door controller",
                &name,
                "on the Instance page",
            )
            .await;
    }
    StatusCode::NO_CONTENT.into_response()
}

#[cfg(test)]
mod url_tests {
    #[test]
    fn a_device_url_is_its_address_with_the_port_when_not_80() {
        assert_eq!(
            super::device_url("192.168.60.144", None),
            "http://192.168.60.144/"
        );
        assert_eq!(super::device_url("10.0.0.2", Some(80)), "http://10.0.0.2/");
        assert_eq!(
            super::device_url("10.0.0.2", Some(8470)),
            "http://10.0.0.2:8470/"
        );
        assert_eq!(
            super::device_url("fe80::1", Some(8470)),
            "http://[fe80::1]:8470/"
        );
    }
}

#[cfg(test)]
mod tests {
    use crate::link::tests::call;
    use crate::store::{CommandState, Details, LINK_GONE};
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use maker_connect_protocol::MachineKind;

    fn open(machine: &str, lock: u32) -> Request<Body> {
        Request::post("/space/devices/open")
            .header("content-type", "application/x-www-form-urlencoded")
            .body(Body::from(format!("machine={machine}&lock={lock}")))
            .unwrap()
    }

    /// Who may open a lock (wiki Design: Devices and Rights): an admin always, a guest never, a
    /// member when it is open to every member or a group holding it gives them its right; a lock
    /// leaves the group again, and a group's right that has ended counts no more.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_lock_opens_for_who_has_it(pool: sqlx::PgPool) {
        use crate::access::{Access, Level, Role};
        let store = crate::store::Store::for_test(&pool).await;
        let (id, token, code) = store
            .register_linked(
                "Door controller 4B28",
                MachineKind::DoorController,
                "Door controller firmware 0.1.0",
                "prusa-connect",
            )
            .await
            .unwrap();
        let space = store.default_space().await.unwrap().0;
        store.pair(space, &code).await.unwrap().unwrap();
        let details = Details {
            lock_count: Some(2),
            ..Details::default()
        };
        store.set_details(&token, &details).await.unwrap();
        let who = |role: Role| Access {
            user_id: 999,
            actor: "mia".into(),
            space,
            role,
            token_id: None,
            session_id: None,
            instance_admin: false,
        };
        let board = || async {
            store
                .door_controllers(space)
                .await
                .unwrap()
                .into_iter()
                .find(|b| b.id == id)
                .unwrap()
        };
        let may = async |role: Role, lock: u32| {
            store
                .may_open(&who(role), &board().await, lock)
                .await
                .unwrap()
        };
        assert!(may(Role::Admin, 0).await, "an admin always");
        assert!(!may(Role::Member, 0).await, "a new lock needs permission");
        assert!(!may(Role::Guest, 0).await);

        // Open to every member: a member may, a guest still not.
        assert!(store.set_lock_open(space, &id, 0, true).await.unwrap());
        assert!(may(Role::Member, 0).await);
        assert!(!may(Role::Guest, 0).await);
        assert!(!may(Role::Member, 1).await, "only that lock");
        assert!(store.set_lock_open(space, &id, 0, false).await.unwrap());
        assert!(!may(Role::Member, 0).await);

        // Through a group that holds lock 1 and gives it to the member.
        let group = store.create_group(space, "Lockers", None).await.unwrap();
        assert!(
            store
                .set_group_lock(space, group, &id, 1, true)
                .await
                .unwrap()
        );
        assert!(
            !store
                .set_group_lock(space, group, &id, 5, true)
                .await
                .unwrap(),
            "no lock 5"
        );
        let groups = store.groups(space).await.unwrap();
        assert_eq!(groups[0].locks, [(id.clone(), 1, "Lock 2".to_owned())]);
        assert!(!may(Role::Member, 1).await, "not given yet");
        store
            .set_group_grant(space, group, 999, Level::Use, 999, None)
            .await
            .unwrap();
        assert!(may(Role::Member, 1).await);
        assert!(!may(Role::Member, 0).await, "lock 0 is not in the group");
        // A right that has ended counts no more.
        store
            .set_group_grant(
                space,
                group,
                999,
                Level::Use,
                999,
                Some(crate::store::now() - 1),
            )
            .await
            .unwrap();
        assert!(!may(Role::Member, 1).await);
        store
            .set_group_grant(space, group, 999, Level::Use, 999, None)
            .await
            .unwrap();
        // The group's times (wiki Design: Devices and Rights, "Times"): Mondays 09:00–12:00 in
        // Amsterdam; a Friday is outside, for a member, not for an admin; a lock open to every
        // member has only the space's times.
        assert!(
            store
                .add_window(space, Some(group), 0b1, 540, 720)
                .await
                .unwrap()
        );
        let friday: jiff::Timestamp = "2026-11-27T09:00:00Z".parse().unwrap();
        let monday: jiff::Timestamp = "2026-11-30T09:00:00Z".parse().unwrap();
        let not_at = async |role: Role, lock: u32, at| {
            store
                .not_at(
                    &who(role),
                    crate::access::times::Right::Lock(&board().await, lock),
                    at,
                )
                .await
                .unwrap()
        };
        assert!(not_at(Role::Member, 1, friday).await.is_some());
        assert_eq!(not_at(Role::Member, 1, monday).await, None);
        assert_eq!(not_at(Role::Admin, 1, friday).await, None);
        assert!(store.set_lock_open(space, &id, 1, true).await.unwrap());
        assert_eq!(not_at(Role::Member, 1, friday).await, None);
        assert!(store.set_lock_open(space, &id, 1, false).await.unwrap());
        // Out of the group, and the group removed with its locks.
        assert!(
            store
                .set_group_lock(space, group, &id, 1, false)
                .await
                .unwrap()
        );
        assert!(!may(Role::Member, 1).await);
        assert!(
            store
                .set_group_lock(space, group, &id, 1, true)
                .await
                .unwrap()
        );
        assert!(store.remove_group(space, group).await.unwrap());
        assert!(!may(Role::Member, 1).await);
    }

    /// Open queues one `OPEN_LOCK` for 5 s (part 7) only while the board's socket is up, refuses a
    /// lock the board does not have, and a waiting one leaves the queue when the socket goes.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn open_sends_one_short_lived_open_lock_while_the_board_is_there(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let app = crate::auth::signed_in_app(store.clone()).await;
        let (id, token, code) = store
            .register_linked(
                "Door controller 4B28",
                MachineKind::DoorController,
                "Door controller firmware 0.1.0",
                "prusa-connect",
            )
            .await
            .unwrap();
        let space = store.default_space().await.unwrap().0;
        store.pair(space, &code).await.unwrap().unwrap();
        let details = Details {
            lock_count: Some(2),
            ..Details::default()
        };
        store.set_details(&token, &details).await.unwrap();

        assert_eq!(
            call(&app, open(&id, 0)).await.0,
            StatusCode::CONFLICT,
            "no socket"
        );
        {
            let mut legacy = store.lock().unwrap();
            legacy.attached.insert(id.clone(), 1);
            legacy.last_frame.insert(id.clone(), crate::store::now());
        }
        assert_eq!(
            call(&app, open(&id, 2)).await.0,
            StatusCode::BAD_REQUEST,
            "lock 2 of 0-1"
        );
        let before = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        assert_eq!(call(&app, open(&id, 1)).await.0, StatusCode::NO_CONTENT);
        let sent = store.lock().unwrap().open_commands(&id);
        assert_eq!(sent.len(), 1);
        let sent: serde_json::Value = serde_json::from_str(&sent[0]).unwrap();
        assert_eq!(sent["command"], "OPEN_LOCK");
        assert_eq!(sent["kwargs"]["lock"], 1);
        let expires = sent["kwargs"]["expires_at"].as_u64().unwrap();
        assert!(
            (before + 5..=before + 6).contains(&expires),
            "{expires} vs {before}"
        );

        let (_, page) = call(
            &app,
            Request::get(format!("/space/devices/{id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert!(page.contains("Door controller 4B28"), "{page}");
        assert!(page.contains("Open Lock 2"), "{page}");

        // A name for lock 2: the page and its last Opens use it; an empty name gives the number back.
        let rename = |name: &str| {
            Request::post("/space/devices/name")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(format!("machine={id}&lock=1&name={name}")))
                .unwrap()
        };
        assert_eq!(
            call(&app, rename("Front+door")).await.0,
            StatusCode::NO_CONTENT
        );
        let boards = store.door_controllers(space).await.unwrap();
        assert_eq!(boards[0].lock_names, ["", "Front door"]);
        let (_, page) = call(
            &app,
            Request::get(format!("/space/devices/{id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert!(page.contains("Open Front door"), "{page}");
        assert!(
            page.contains("Door log") && page.contains("Open pressed by"),
            "{page}"
        );
        // Who pressed Open is kept with it and shown.
        let by = boards[0].commands[0].by.clone().expect("who opened it");
        // In the door log too, with who pressed it.
        let log = store.events(space, Some(&id), 5).await.unwrap();
        assert_eq!(log[0].kind, crate::store::events::LOCK_OPEN);
        assert_eq!(log[0].data["lock"], 1);
        assert!(
            page.contains(&format!(r#"<span class="muted">{by}</span>"#)),
            "{page}"
        );
        // Lock 2 not in use: hidden from the tiles, and Open is refused; in use again, it is back.
        let in_use = |on: u8| {
            Request::post("/space/devices/in-use")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(format!("machine={id}&lock=1&in_use={on}")))
                .unwrap()
        };
        assert_eq!(call(&app, in_use(0)).await.0, StatusCode::NO_CONTENT);
        assert_eq!(
            store.door_controllers(space).await.unwrap()[0].locks_off,
            [1]
        );
        let (_, page) = call(
            &app,
            Request::get(format!("/space/devices/{id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert!(page.contains("Not in use"), "{page}");
        assert!(!page.contains("<h3>Front door</h3>"), "{page}");
        assert_eq!(call(&app, open(&id, 1)).await.0, StatusCode::CONFLICT);
        assert_eq!(call(&app, in_use(1)).await.0, StatusCode::NO_CONTENT);
        assert!(
            store.door_controllers(space).await.unwrap()[0]
                .locks_off
                .is_empty()
        );
        assert_eq!(call(&app, rename("")).await.0, StatusCode::NO_CONTENT);
        let boards = store.door_controllers(space).await.unwrap();
        assert!(boards[0].lock_names.is_empty());

        // The socket goes: the waiting Open leaves the queue.
        {
            let mut legacy = store.lock().unwrap();
            legacy.attached.remove(&id);
            legacy.drop_waiting_open_locks(&id);
        }
        let boards = store.door_controllers(space).await.unwrap();
        let last = &boards[0].commands[0];
        assert_eq!(
            (last.state, last.reason.as_deref()),
            (CommandState::Rejected, Some(LINK_GONE))
        );
        assert!(store.lock().unwrap().open_commands(&id).is_empty());
    }
}
