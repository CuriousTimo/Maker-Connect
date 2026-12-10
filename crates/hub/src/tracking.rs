//! Opt-in usage statistics (#318), after OctoPrint 1.11.8's `tracking` plugin
//! (`src/octoprint/plugins/tracking/__init__.py`): off until the instance admin says yes
//! (`"enabled": None`, r. 56), a random id made only at that yes (r. 227-230), events to
//! `{server}/track/{id}/{event}/` with a 3.05 s timeout, a failed send dropped silently and the id
//! never logged (r. 544-559); `ping` every 15 min, `pong` every 24 h (r. 59-60); off with `CI` or
//! `MAKER_CONNECT_DISABLE_TRACKING` in the environment (r. 544). Ours: two questions (share, and
//! also job totals); the hub sends for its agents too, each under a hash of the hub's id and the
//! agent's (never the agent's own id), from what their devices told it. What is sent:
//! [`PAGE`].

use crate::store::pg::Bypass;
use crate::store::{BUILD, Details, Store};
use axum::{
    Form, Router,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::time::Duration;

const SERVER: &str = "https://stats.maker-connect.xyz/track/{id}/{event}/";
/// What is sent and what happens with it: the receiver's privacy page.
pub const PAGE: &str = "https://stats.maker-connect.xyz/privacy";
const PING: Duration = Duration::from_secs(15 * 60);
const PONG: Duration = Duration::from_secs(24 * 60 * 60);

type Fields = Vec<(String, String)>;

/// What the instance admin chose.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Choice {
    pub asked: bool,
    pub share: bool,
    pub jobs: bool,
    id: Option<String>,
}

pub fn routes() -> Router<Store> {
    Router::new().route("/instance/tracking", post(set))
}

#[derive(Deserialize)]
struct ChoiceForm {
    share: Option<String>,
    jobs: Option<String>,
}

async fn set(State(store): State<Store>, Form(form): Form<ChoiceForm>) -> Response {
    let share = form.share.is_some();
    match store
        .set_tracking(share, share && form.jobs.is_some())
        .await
    {
        Ok(()) => {
            // A yes counts from now: what `startup` sends, at once.
            if share {
                tokio::spawn(
                    async move { send_round(&store, SERVER, "startup", Vec::new()).await },
                );
            }
            StatusCode::NO_CONTENT.into_response()
        }
        Err(error) => crate::failed(error),
    }
}

impl Store {
    pub async fn tracking(&self) -> Choice {
        let rows: Vec<(String, String)> =
            sqlx::query_as("SELECT key, value FROM meta WHERE key LIKE 'tracking%'")
                .fetch_all(self.pg().admin(Bypass::InstanceAdmin))
                .await
                .unwrap_or_default();
        let get = |k: &str| {
            rows.iter()
                .find(|(key, _)| key == k)
                .map(|(_, v)| v.as_str())
        };
        Choice {
            asked: get("tracking").is_some(),
            share: get("tracking") == Some("1"),
            jobs: get("tracking_jobs") == Some("1"),
            id: get("tracking_id").map(str::to_owned),
        }
    }

    /// The two answers; the id is made at the first yes and kept.
    pub async fn set_tracking(&self, share: bool, jobs: bool) -> sqlx::Result<()> {
        let flag = |on: bool| if on { "1" } else { "0" };
        sqlx::query(
            "INSERT INTO meta (key, value) VALUES ('tracking', $1), ('tracking_jobs', $2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        )
        .bind(flag(share))
        .bind(flag(jobs))
        .execute(self.pg().admin(Bypass::InstanceAdmin))
        .await?;
        if share {
            sqlx::query(
                "INSERT INTO meta (key, value) VALUES ('tracking_id', $1) ON CONFLICT DO NOTHING",
            )
            .bind(uuid(rand::random()))
            .execute(self.pg().admin(Bypass::InstanceAdmin))
            .await?;
        }
        Ok(())
    }

    /// Every device: its kind, link, details, and whether it was seen in the last day.
    async fn tracked_devices(&self) -> sqlx::Result<Vec<(String, String, Option<String>, bool)>> {
        sqlx::query_as(
            "SELECT kind, link, details, coalesce(last_seen > now() - interval '1 day', false)
                 FROM machines",
        )
        .fetch_all(self.pg().admin(Bypass::TaskList))
        .await
    }

    /// Every e-paper tag heard in the last day: its radio's details and its hwType. Not its MAC.
    async fn tracked_tags(&self) -> Vec<(Option<String>, i16)> {
        sqlx::query_as(
            "SELECT m.details, t.hw_type FROM oepl_tag t
                 JOIN machines m ON m.id = t.machine_id AND m.space_id = t.space_id
                 WHERE t.last_seen > now() - interval '1 day'",
        )
        .fetch_all(self.pg().admin(Bypass::TaskList))
        .await
        .unwrap_or_default()
    }

    /// Every camera by how it is reached: ONVIF (`onvif`), RTSP (`rtsp`), or a USB camera on an
    /// agent (`agent`) that sent a still in the last day. Not its name: that may be one a person gave.
    async fn tracked_cameras(&self) -> Vec<String> {
        sqlx::query_scalar(
            "SELECT CASE WHEN url LIKE 'onvif:%' THEN 'onvif' ELSE source END FROM cameras
                 WHERE source <> 'agent' OR snapshot_at > now() - interval '1 day'",
        )
        .fetch_all(self.pg().admin(Bypass::TaskList))
        .await
        .unwrap_or_default()
    }

    /// Yesterday (UTC), and its ended jobs per machine kind, link, details and outcome: how many,
    /// and their seconds.
    async fn tracked_jobs(
        &self,
    ) -> sqlx::Result<(
        String,
        Vec<(String, String, Option<String>, String, i64, i64)>,
    )> {
        let pool = self.pg().admin(Bypass::TaskList);
        let day: String = sqlx::query_scalar("SELECT ((now() AT TIME ZONE 'UTC')::date - 1)::text")
            .fetch_one(pool)
            .await?;
        let rows = sqlx::query_as(
            "SELECT m.kind, m.link, m.details, j.state, count(*)::bigint,
                    coalesce(sum(extract(epoch FROM j.ended_at - j.started_at)), 0)::bigint
                 FROM jobs j JOIN machines m ON m.id = j.machine_id
                 WHERE j.state IN ('finished', 'stopped', 'failed')
                   AND (j.ended_at AT TIME ZONE 'UTC')::date = $1::date
                 GROUP BY 1, 2, 3, 4",
        )
        .bind(&day)
        .fetch_all(pool)
        .await?;
        Ok((day, rows))
    }
}

/// 16 random bytes as a version 4 UUID.
fn uuid(mut b: [u8; 16]) -> String {
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    )
}

/// An agent's id as sent: a hash of the hub's id and the agent's.
fn agent_uuid(hub: &str, agent: &str) -> String {
    use sha2::Digest;
    let d = sha2::Sha256::digest(format!("{hub}{agent}"));
    uuid(d[..16].try_into().unwrap())
}

/// A value as the receiver takes it: no `|`, no control characters, at most 64 characters.
fn clean(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .map(|c| if c == '|' { '/' } else { c })
        .take(64)
        .collect()
}

/// A release as one name: `0.5.0-beta.1`, whether it came as `v0.5.0-beta.1` (a release's tag) or
/// `Maker Connect agent 0.5.0-beta.1`.
fn version(r: &str) -> String {
    let r = r.strip_prefix("Maker Connect agent ").unwrap_or(r);
    clean(r.strip_prefix('v').unwrap_or(r))
}

/// A device's kind and driver: an agent's device type (`grbl.laser`), else its link and type.
fn kind_driver(kind: &str, link: &str, d: &Details) -> (String, String) {
    let kind = clean(kind.trim_matches('"'));
    let driver = match (&d.agent_id, &d.printer_type) {
        (Some(_), Some(t)) => clean(t),
        (_, Some(t)) => clean(&format!("{link}:{t}")),
        _ => clean(link),
    };
    (kind, driver)
}

/// The model as the hub's profiles know it from what the device said (`Original Prusa MINI`), else
/// a Marlin printer's own `MACHINE_TYPE` (`AtomX MK3`), or nothing.
fn model(d: &Details) -> String {
    let machine_type = d
        .firmware_info
        .as_ref()
        .and_then(|i| i.get("MACHINE_TYPE")?.as_str())
        .map(str::to_owned);
    let identity = maker_connect_protocol::Identity {
        printer_type: d.printer_type.clone(),
        machine_type: machine_type.clone(),
        ..Default::default()
    };
    crate::profiles::detect(&identity)
        .map(|p| format!("{} {}", p.brand, p.model))
        .or(machine_type)
        .map(|m| clean(&m))
        .unwrap_or_default()
}

fn environment() -> Fields {
    let c = maker_connect_system::computer();
    let mut f: Fields = vec![
        ("version".into(), version(BUILD)),
        ("os".into(), std::env::consts::OS.into()),
        ("platform".into(), std::env::consts::ARCH.into()),
        ("bits".into(), usize::BITS.to_string()),
    ];
    if let Some(n) = c.cores {
        f.push(("cores".into(), n.to_string()));
    }
    if let Some(n) = c.memory {
        f.push(("ram".into(), n.to_string()));
    }
    if let Some(system) = c.system {
        f.push(("system".into(), clean(&system)));
    }
    if let Some(board) = c.board {
        f.push(("board".into(), clean(&board)));
    }
    f
}

/// An agent's `computer` (part 6a) as the receiver's environment keys.
fn computer_fields(c: &serde_json::Map<String, serde_json::Value>) -> Fields {
    ["os", "system", "platform", "bits", "cores", "ram", "board"]
        .iter()
        .filter_map(|k| {
            let v = c.get(*k)?;
            let v = v
                .as_str()
                .map(clean)
                .or_else(|| v.as_u64().map(|n| n.to_string()))?;
            Some(((*k).to_owned(), v))
        })
        .collect()
}

fn off_by_environment() -> bool {
    // The tests send to their own stand-in, also on CI.
    !cfg!(test)
        && (std::env::var_os("CI").is_some()
            || std::env::var_os("MAKER_CONNECT_DISABLE_TRACKING").is_some())
}

fn send(server: &str, id: &str, event: &str, fields: &Fields) {
    let url = server.replace("{id}", id).replace("{event}", event);
    let form: Vec<(&str, &str)> = fields
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let _ = ureq::AgentBuilder::new()
        .timeout(Duration::from_millis(3050))
        .build()
        .post(&url)
        .set("user-agent", &format!("Maker Connect hub/{BUILD}"))
        .send_form(&form);
}

/// One event from the hub and, but for `shutdown` and update events, from every agent seen in the
/// last day. Nothing unless the admin said yes.
pub async fn send_round(store: &Store, server: &str, event: &str, extra: Fields) {
    let choice = store.tracking().await;
    let (true, Some(id)) = (choice.share, choice.id) else {
        return;
    };
    if off_by_environment() {
        return;
    }
    let full = matches!(event, "startup" | "pong");
    let devices = store.tracked_devices().await.unwrap_or_default();
    let mut hub: Fields = extra;
    // Per agent: its release and its devices.
    let mut agents: BTreeMap<String, (Option<String>, Fields, Fields)> = BTreeMap::new();
    for (kind, link, details, recent) in &devices {
        let Some(d) = details
            .as_deref()
            .and_then(|d| serde_json::from_str::<Details>(d).ok())
        else {
            continue;
        };
        let (kind, driver) = kind_driver(kind, link, &d);
        // The device that carries an agent's cameras is no camera: they are counted below.
        if driver == "maker-connect.cameras" {
            continue;
        }
        // The agent's own release is not the device's firmware.
        let firmware = d
            .firmware
            .as_deref()
            .filter(|f| Some(*f) != d.agent_release.as_deref());
        let device = (
            "device".to_owned(),
            format!(
                "{kind}|{driver}|{}|{}",
                model(&d),
                clean(firmware.unwrap_or(""))
            ),
        );
        match &d.agent_id {
            Some(agent) if *recent => {
                let entry = agents.entry(agent.clone()).or_default();
                entry.0 = entry.0.take().or(d.agent_release.clone());
                if entry.2.is_empty()
                    && let Some(c) = &d.computer
                {
                    entry.2 = computer_fields(c);
                }
                entry.1.push(device);
            }
            Some(_) => {}
            None if *recent => hub.push(device),
            None => {}
        }
    }
    // Per e-paper tag (#316): its OpenEPaperLink type name, under its radio's agent.
    for (details, hw) in store.tracked_tags().await {
        let d: Details = details
            .as_deref()
            .and_then(|d| serde_json::from_str(d).ok())
            .unwrap_or_default();
        let name = crate::etag::tag_name(hw as u8).unwrap_or_else(|| format!("id {hw:X}"));
        let device = ("device".to_owned(), format!("etag|oepl|{}|", clean(&name)));
        match d.agent_id.as_ref().and_then(|a| agents.get_mut(a)) {
            Some(entry) => entry.1.push(device),
            None => hub.push(device),
        }
    }
    if full {
        for source in store.tracked_cameras().await {
            let model = match source.as_str() {
                "agent" => "USB camera",
                "onvif" => "ONVIF camera",
                _ => "RTSP camera",
            };
            hub.push((
                "device".into(),
                format!("camera|{}|{model}|", clean(&source)),
            ));
        }
        hub.extend(environment());
        let spaces: i64 = sqlx::query_scalar("SELECT count(*) FROM spaces")
            .fetch_one(store.pg().admin(Bypass::TaskList))
            .await
            .unwrap_or(0);
        let seen = devices.iter().filter(|d| d.3).count();
        hub.push(("machines".into(), seen.to_string()));
        hub.push(("agents".into(), agents.len().to_string()));
        hub.push(("spaces".into(), spaces.to_string()));
    } else {
        hub.retain(|(k, _)| k != "device");
    }
    if event == "pong"
        && choice.jobs
        && let Ok((day, rows)) = store.tracked_jobs().await
    {
        {
            let mut jobs: BTreeMap<(String, String, String), (i64, i64)> = BTreeMap::new();
            for (kind, link, details, outcome, n, s) in rows {
                let d = details
                    .as_deref()
                    .and_then(|d| serde_json::from_str(d).ok())
                    .unwrap_or_default();
                let (kind, driver) = kind_driver(&kind, &link, &d);
                let t = jobs.entry((kind, driver, outcome)).or_default();
                *t = (t.0 + n, t.1 + s.max(0));
            }
            if !jobs.is_empty() {
                hub.push(("day".into(), day));
            }
            for ((kind, driver, outcome), (n, s)) in jobs {
                hub.push(("job".into(), format!("{kind}|{driver}|{outcome}|{n}|{s}")));
            }
        }
    }
    let mut sends = vec![(event.to_owned(), hub)];
    if !matches!(event, "shutdown" | "update_successful" | "update_failed") {
        for (agent, (release, devices, computer)) in agents {
            let mut f: Fields = vec![("agent".into(), agent_uuid(&id, &agent))];
            if full {
                if let Some(r) = release {
                    f.push(("version".into(), version(&r)));
                }
                f.extend(computer);
                f.extend(devices);
            }
            sends.push((event.to_owned(), f));
        }
    }
    let server = server.to_owned();
    let _ = tokio::task::spawn_blocking(move || {
        for (event, fields) in sends {
            send(&server, &id, &event, &fields);
        }
    })
    .await;
}

/// The hub's statistics while it runs: `startup` (and how its last update went), `pong` at once and
/// every 24 h, `ping` every 15 min.
pub async fn run(store: Store) {
    send_round(&store, SERVER, "startup", Vec::new()).await;
    let exe = std::env::current_exe().ok();
    if let Some(o) = exe.as_deref().and_then(maker_connect_update::last)
        && crate::store::now() - o.at < 600
    {
        let event = if o.ok {
            "update_successful"
        } else {
            "update_failed"
        };
        let f = vec![("from".into(), clean(&o.from)), ("to".into(), clean(&o.to))];
        send_round(&store, SERVER, event, f).await;
    }
    let mut pong = tokio::time::interval(PONG);
    let mut ping = tokio::time::interval_at(tokio::time::Instant::now() + PING, PING);
    loop {
        tokio::select! {
            _ = pong.tick() => send_round(&store, SERVER, "pong", Vec::new()).await,
            _ = ping.tick() => send_round(&store, SERVER, "ping", Vec::new()).await,
        }
    }
}

/// `shutdown`, from the hub only, within the reference's timeout.
pub async fn shutdown(store: &Store) {
    let round = send_round(store, SERVER, "shutdown", Vec::new());
    let _ = tokio::time::timeout(Duration::from_millis(3100), round).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_values_are_as_the_receiver_takes_them() {
        let id = uuid([0xff; 16]);
        assert_eq!(id, "ffffffff-ffff-4fff-bfff-ffffffffffff");
        let a = agent_uuid(&id, "0123456789abcdef0123456789abcdef");
        assert_eq!((a.len(), a.matches('-').count()), (36, 4));
        assert!(!a.contains("0123456789abcdef"));
        assert_eq!(clean("a|b\nc"), "a/bc");
        assert_eq!(version("v0.5.0-beta.1"), "0.5.0-beta.1");
        assert_eq!(version("Maker Connect agent 0.5.0"), "0.5.0");
        assert_eq!(clean(&"x".repeat(80)).len(), 64);
        let mini = Details {
            printer_type: Some("2.1.0".into()),
            ..Details::default()
        };
        assert!(model(&mini).contains("MINI"), "{}", model(&mini));
        assert_eq!(model(&Details::default()), "");
        let marlin = Details {
            firmware_info: serde_json::json!({"MACHINE_TYPE": "Some Printer 9"})
                .as_object()
                .cloned(),
            ..Details::default()
        };
        assert_eq!(model(&marlin), "Some Printer 9");
    }

    /// Nothing is sent before a yes, nor after a no; after a yes the hub and its agent are.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn sends_only_after_yes(pool: sqlx::PgPool) {
        let store =
            Store::with_legacy(&pool, crate::store::Legacy::open(":memory:").unwrap()).await;
        let details = Details {
            printer_type: Some("grbl.laser".into()),
            agent_id: Some("0123456789abcdef0123456789abcdef".into()),
            firmware: Some("Grbl 1.1f".into()),
            agent_release: Some("Maker Connect agent 0.5.0".into()),
            computer: serde_json::json!({"os": "linux", "cores": 4})
                .as_object()
                .cloned(),
            ..Details::default()
        };
        sqlx::query(
            "INSERT INTO machines (id, space_id, name, kind, agent_version, token, registered_at, details, last_seen, link)
                 SELECT 'm1', min(id), 'Laser', '\"laser\"', '', 't1', now(), $1, now(), 'prusa-connect' FROM spaces",
        )
        .bind(serde_json::to_string(&details).unwrap())
        .execute(store.pg().admin_in_tests())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO oepl_tag (space_id, mac, machine_id, hw_type, battery_mv, rssi, lqi,
                 temperature, wakeup_reason, capabilities, sw_version, channel, last_seen)
                 SELECT space_id, '782502569B8FD400', id, 87, 2969, 0, 0, 0, 0, 0, 0, 0, now()
                 FROM machines WHERE id = 'm1'",
        )
        .execute(store.pg().admin_in_tests())
        .await
        .unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let server = format!(
            "http://{}/track/{{id}}/{{event}}/",
            listener.local_addr().unwrap()
        );
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                use std::io::{BufRead, Read, Write};
                let mut r = std::io::BufReader::new(&stream);
                let (mut head, mut len) = (String::new(), 0);
                loop {
                    let mut line = String::new();
                    r.read_line(&mut line).unwrap();
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap();
                    }
                    if head.is_empty() {
                        head = line.clone();
                    }
                    if line == "\r\n" {
                        break;
                    }
                }
                let mut body = vec![0; len];
                r.read_exact(&mut body).unwrap();
                (&stream)
                    .write_all(b"HTTP/1.1 204 No Content\r\n\r\n")
                    .unwrap();
                tx.send((head, String::from_utf8(body).unwrap())).unwrap();
            }
        });
        send_round(&store, &server, "startup", Vec::new()).await;
        store.set_tracking(false, false).await.unwrap();
        send_round(&store, &server, "startup", Vec::new()).await;
        assert!(
            rx.recv_timeout(Duration::from_millis(500)).is_err(),
            "sent without a yes"
        );
        assert!(store.tracking().await.id.is_none());

        store.set_tracking(true, false).await.unwrap();
        send_round(&store, &server, "startup", Vec::new()).await;
        let (hub, hub_body) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let (agent, agent_body) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(
            hub.contains("/startup/")
                && hub_body.contains("machines=1")
                && !hub_body.contains("agent=")
        );
        assert!(agent.contains("/startup/") && agent_body.contains("agent="));
        assert!(
            agent_body.contains("device=laser%7Cgrbl.laser%7C%7CGrbl+1.1f"),
            "{agent_body}"
        );
        // The tag by its OpenEPaperLink type name, never its MAC.
        assert!(
            agent_body.contains("device=etag%7Coepl%7CTLSR+BWR+1.54%22%7C"),
            "{agent_body}"
        );
        assert!(!agent_body.contains("782502569B8FD400"));
        assert!(agent_body.contains("version=0.5.0"), "{agent_body}");
        assert!(agent_body.contains("os=linux&cores=4"), "{agent_body}");
        assert!(!agent_body.contains("0123456789abcdef"));
    }
}
