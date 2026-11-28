//! HS13: the LaserFoundry web fork, served by the hub (docs/archive/briefs/hs13-laserfoundry-web.md).
//!
//! The fork (`apps/laserfoundry-web` of our LaserFoundry fork, built without Web Serial by
//! `scripts/laserfoundry-web.sh`) is packed gzip into the binary (feature `laser-design`) and served from the hub's own
//! origin under `/laser-design/`, so its page talks to the hub with the person's session, no token. Ours (UI only):
//!
//! - who may open it: a member of the space (not a guest) who may use at least one laser of it;
//! - `Content-Encoding: gzip` on every file, the right content types, `Cache-Control: no-cache`, and
//!   `Permissions-Policy: serial=(), usb=(), hid=()` (the page must not reach a machine itself: only the agent does);
//! - `GET /api/laser-design/lasers`: the lasers the person may use, each as the apps API's `machines` gives it (Apps API v1
//!   ignores cookies on purpose, so the page uses this read-only route of the hub's own).
//!
//! What the page sends goes through the hub's existing routes (`POST /api/files`, `POST /files/{id}/print`): a laser's job is
//! only LOADED (HS7b); nothing here starts a burn.

use crate::access::{Access, Level, Role};
use crate::{Store, failed};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{StatusCode, header},
    response::{IntoResponse, Redirect, Response},
    routing::get,
};
use maker_connect_protocol::MachineKind;

/// What the page must not do itself (ours).
pub const PERMISSIONS_POLICY: &str = "serial=(), usb=(), hid=()";

/// One packed file: its path under `/laser-design/`, its content type, and its gzip bytes.
pub struct Asset {
    pub path: &'static str,
    pub content_type: &'static str,
    pub gzip: &'static [u8],
}

/// The files built into this hub: none without the `laser-design` feature.
#[cfg(feature = "laser-design")]
pub const ASSETS: &[Asset] = &[
    Asset {
        path: "index.html",
        content_type: "text/html; charset=utf-8",
        gzip: include_bytes!("../laser-design/index.html.gz"),
    },
    Asset {
        path: "pkg/laserfoundry_web.js",
        content_type: "text/javascript; charset=utf-8",
        gzip: include_bytes!("../laser-design/pkg/laserfoundry_web.js.gz"),
    },
    Asset {
        path: "pkg/laserfoundry_web_bg.wasm",
        content_type: "application/wasm",
        gzip: include_bytes!("../laser-design/pkg/laserfoundry_web_bg.wasm.gz"),
    },
];
#[cfg(not(feature = "laser-design"))]
pub const ASSETS: &[Asset] = &[];

pub fn routes() -> Router<Store> {
    Router::new()
        .route(
            "/laser-design",
            get(|| async { Redirect::to("/laser-design/") }),
        )
        .route("/laser-design/", get(index))
        .route("/laser-design/{*file}", get(file))
        .route("/api/laser-design/lasers", get(lasers))
}

/// The lasers of the space the person may use (use or more), as the apps API's `machines` lists them.
/// `machines`: the space's ([`crate::Store::machines`]).
fn usable_lasers(
    store: &crate::store::Legacy,
    machines: &[crate::store::Machine],
    access: &Access,
    grants: &crate::access::Grants,
) -> Vec<serde_json::Value> {
    machines
        .iter()
        .filter(|m| m.kind == MachineKind::Laser)
        .filter_map(|m| {
            let level = store.machine_level(access, &m.id, grants)?;
            (level >= Level::Use).then(|| crate::apps::machine_json(m, Some(level)))
        })
        .collect()
}

async fn lasers(access: Access, State(store): State<Store>) -> Response {
    let grants = match store.grants_of(&access).await {
        Ok(grants) => grants,
        Err(error) => return failed(error),
    };
    let machines = match store.machines(access.space).await {
        Ok(machines) => machines,
        Err(error) => return failed(error),
    };
    Json(usable_lasers(
        &store.lock().unwrap(),
        &machines,
        &access,
        &grants,
    ))
    .into_response()
}

/// Whether the laser design tool is there for this person (Prepare, a laser's page): derived from
/// the space's lasers and the person's permissions on them (Space), nothing of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Availability {
    Open,
    /// This hub was built without the page (feature `laser-design`).
    NotBuilt,
    /// A guest: looks, does not send.
    Guest,
    /// The space has no laser.
    NoLaser,
    /// There are lasers, none the person may use.
    NotPermitted,
}

pub(crate) fn availability(
    store: &crate::store::Legacy,
    machines: &[crate::store::Machine],
    access: &Access,
    grants: &crate::access::Grants,
) -> Availability {
    availability_of(store, machines, access, grants, !ASSETS.is_empty())
}

fn availability_of(
    store: &crate::store::Legacy,
    machines: &[crate::store::Machine],
    access: &Access,
    grants: &crate::access::Grants,
    built: bool,
) -> Availability {
    if !built {
        return Availability::NotBuilt;
    }
    if access.role < Role::Member {
        return Availability::Guest;
    }
    if !machines.iter().any(|m| m.kind == MachineKind::Laser) {
        return Availability::NoLaser;
    }
    if usable_lasers(store, machines, access, grants).is_empty() {
        Availability::NotPermitted
    } else {
        Availability::Open
    }
}

/// Whether this person may open the page: a member who may use a laser.
fn may_open(
    store: &crate::store::Legacy,
    machines: &[crate::store::Machine],
    access: &Access,
    grants: &crate::access::Grants,
) -> Result<(), Box<Response>> {
    if access.role < Role::Member {
        return Err(Box::new(
            (
                StatusCode::FORBIDDEN,
                "a guest may look, not send: ask an admin for a member role",
            )
                .into_response(),
        ));
    }
    if usable_lasers(store, machines, access, grants).is_empty() {
        return Err(Box::new(
            (
                StatusCode::FORBIDDEN,
                "there is no laser in this space that you may use",
            )
                .into_response(),
        ));
    }
    Ok(())
}

/// `/laser-design/`: the tool inside the hub's own page (owner, 2026-11-27: not "een aparte pagina zonder
/// onze huisstijl"; 2026-11-28: no frame, "voelt totaal niet native"): the hub's sidebar and bar around
/// it, the fork's canvas started in the page itself from its `pkg/` (as the fork's own `index.html` does).
async fn index(access: Access, State(store): State<Store>) -> Response {
    if let Err(refused) = allowed(&access, &store, ASSETS).await {
        return *refused;
    }
    let space = match store.space_name(access.space).await {
        Ok(name) => name,
        Err(error) => return failed(error),
    };
    (
        [
            (header::CACHE_CONTROL, "no-cache"),
            (
                header::HeaderName::from_static("permissions-policy"),
                PERMISSIONS_POLICY,
            ),
        ],
        axum::response::Html(format!(
            r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Laser design · Maker Connect</title>
<link rel="icon" href="../logo.svg" type="image/svg+xml">
<style>
{style}
  .ld-frame {{ --cut: var(--cut-l); clip-path: polygon(0 0, calc(100% - var(--cut)) 0, 100% var(--cut), 100% 100%, 0 100%); display: block; width: 100%; height: calc(100dvh - 190px); min-height: 420px; border: 0; outline: none; background: var(--bg); touch-action: none; -webkit-user-select: none; user-select: none; -webkit-touch-callout: none; -webkit-tap-highlight-color: transparent; }}
  .ld-bar {{ margin-bottom: var(--s-2); }}
  .ld-frame:fullscreen {{ clip-path: none; height: 100%; }}
  @media (max-width: 760px) {{ .ld-frame {{ height: calc(100dvh - 250px); }} }}
</style>
</head>
<body>
{header}
<main id="main" tabindex="-1" class="wide">
  <div class="page-head">
    <div><h2>Laser design</h2><p class="subtitle">Lay out artwork, set each layer's cut, preview it. <i>Send to</i> a laser loads it there; you frame and start it on the laser's page.</p></div>
    <span class="fw"><button type="button" class="btn ghost" id="ld-full" title="Esc leaves full screen">Full screen</button></span>
  </div>
  <div class="row ld-bar">
    <label>Laser<select id="ld-laser"><option value="">Loading…</option></select></label>
    <label>Design in Files<select id="ld-file"><option value="">Loading…</option></select></label>
    <span class="fw"><button type="button" class="btn" id="ld-open">Open</button></span>
    <label>Name<input id="ld-name" value="design" maxlength="60"></label>
    <span class="fw"><button type="button" class="btn" id="ld-save">Save to Files</button></span>
    <span class="fw"><button type="button" class="btn primary" id="ld-send">Send to laser</button></span>
  </div>
  <p class="subtitle" id="ld-note" role="status" aria-live="polite"></p>
  <canvas class="ld-frame" id="ld-frame" aria-label="Laser design (LaserFoundry)"></canvas>
  <script type="module">{bar}</script>
  <script>
    document.getElementById("ld-full").addEventListener("click", () => {{
      const frame = document.getElementById("ld-frame");
      (frame.requestFullscreen ? frame.requestFullscreen() : Promise.reject()).then(() => frame.focus()).catch(() => {{}});
    }});
  </script>
</main>
</body>
</html>"##,
            style = crate::STYLE,
            bar = BAR_JS,
            header = crate::header(&space, "../", "prepare"),
        )),
    )
        .into_response()
}

/// The hub's bar above the canvas (owner, 2026-11-28, "doe 1 en 2"): the laser, a design from Files, saving to Files and
/// sending to a laser, through the hub's own routes; the app only hands over the bed, the project and the G-code.
const BAR_JS: &str = r#"
import init, { start, Hub } from "./pkg/laserfoundry_web.js";
const $ = (id) => document.getElementById(id);
const note = (text, bad) => { $("ld-note").textContent = text; $("ld-note").style.color = bad ? "var(--st-bad)" : ""; };
const DESIGNS = [".laserfoundry", ".svg", ".dxf", ".jpg"];
const post = (url, body, type) => fetch(url, { method: "POST", body, headers: { "x-requested-with": "fetch", ...(type ? { "content-type": type } : {}) } });
let lasers = [];
await init();
start("ld-frame");
const ready = new Promise((ok) => { const t = setInterval(() => { try { Hub.gcode(); clearInterval(t); ok(); } catch (_) {} }, 100); });
async function list() {
  const [l, f] = await Promise.all([fetch("/api/laser-design/lasers"), fetch("/api/files")]);
  lasers = l.ok ? await l.json() : [];
  $("ld-laser").innerHTML = "";
  for (const m of lasers) $("ld-laser").add(new Option(m.online ? m.name : `${m.name} (offline)`, m.id));
  if (!lasers.length) $("ld-laser").add(new Option("No laser you may use", ""));
  const files = f.ok ? (await f.json()).filter((x) => DESIGNS.some((e) => x.name.toLowerCase().endsWith(e))) : [];
  $("ld-file").innerHTML = "";
  for (const x of files) $("ld-file").add(new Option(x.name, x.id));
  if (!files.length) $("ld-file").add(new Option("No designs in Files", ""));
  $("ld-open").disabled = !files.length;
  $("ld-send").disabled = !lasers.length;
}
const laser = () => lasers.find((m) => m.id === $("ld-laser").value);
const pick = async () => { await ready; const m = laser(); if (m) Hub.set_laser(JSON.stringify(m)); };
$("ld-laser").addEventListener("change", pick);
$("ld-open").addEventListener("click", async () => {
  const option = $("ld-file").selectedOptions[0];
  if (!option || !option.value) return;
  const r = await fetch(`/files/${encodeURIComponent(option.value)}/download`);
  if (!r.ok) return note(await r.text(), true);
  try { await ready; Hub.open(option.text, new Uint8Array(await r.arrayBuffer())); $("ld-name").value = option.text.replace(/\.[^.]+$/, ""); note(`Opened ${option.text}`); }
  catch (e) { note(String(e), true); }
});
const keep = async (ext, body, type) => {
  const name = ($("ld-name").value.trim() || "design").replace(/[^\p{L}\p{N} _-]/gu, "_") + ext;
  const r = await post(`/api/files?name=${encodeURIComponent(name)}`, body, type);
  if (r.status !== 201) throw new Error(await r.text());
  return { id: (await r.json()).id, name };
};
$("ld-save").addEventListener("click", async () => {
  try { await ready; const bytes = Hub.project(); if (!bytes) return; const f = await keep(".laserfoundry", bytes, "application/octet-stream"); note(`${f.name} is in Files`); list(); }
  catch (e) { note(e.message || String(e), true); }
});
$("ld-send").addEventListener("click", async () => {
  const m = laser();
  if (!m) return;
  try {
    await ready;
    const gcode = Hub.gcode();
    if (!gcode) return note("Draw something first: there is nothing to send.", true);
    const f = await keep(".gcode", gcode, "text/plain");
    const load = (replace) => post(`/files/${encodeURIComponent(f.id)}/print`, new URLSearchParams(replace ? { machine: m.id, replace: "true" } : { machine: m.id }));
    let r = await load(false);
    if (r.status === 409) {
      const { confirm: question } = await r.json();
      if (!confirm(question)) return note("Not sent.");
      r = await load(true);
    }
    if (!r.ok) return note(await r.text(), true);
    note(`${f.name} is loaded on ${m.name}. Frame it and start it on the laser's page.`);
  } catch (e) { note(e.message || String(e), true); }
});
await list();
pick();
"#;

async fn file(access: Access, State(store): State<Store>, Path(file): Path<String>) -> Response {
    serve(&access, &store, ASSETS, &file).await
}

/// Whether this person may open the tool, and whether this hub has it built in.
async fn allowed(
    access: &Access,
    store: &Store,
    assets: &'static [Asset],
) -> Result<(), Box<Response>> {
    let grants = store
        .grants_of(access)
        .await
        .map_err(|error| Box::new(failed(error)))?;
    let machines = store
        .machines(access.space)
        .await
        .map_err(|error| Box::new(failed(error)))?;
    may_open(&store.lock().unwrap(), &machines, access, &grants)?;
    if assets.is_empty() {
        return Err(Box::new(
            (
                StatusCode::NOT_FOUND,
                "this hub was built without the laser design page (feature laser-design)",
            )
                .into_response(),
        ));
    }
    Ok(())
}

/// The packed file `name`, as the browser takes it: gzip, its type, never cached without asking, and the page's
/// Permissions-Policy.
async fn serve(access: &Access, store: &Store, assets: &'static [Asset], name: &str) -> Response {
    if let Err(refused) = allowed(access, store, assets).await {
        return *refused;
    }
    let Some(asset) = assets.iter().find(|a| a.path == name) else {
        return (StatusCode::NOT_FOUND, "no such file").into_response();
    };
    (
        [
            (header::CONTENT_TYPE, asset.content_type),
            (header::CONTENT_ENCODING, "gzip"),
            (header::CACHE_CONTROL, "no-cache"),
            (
                header::HeaderName::from_static("permissions-policy"),
                PERMISSIONS_POLICY,
            ),
        ],
        asset.gzip,
    )
        .into_response()
}

#[cfg(test)]
mod tests;
