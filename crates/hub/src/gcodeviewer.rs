//! OctoPrint's G-code viewer (#111; design `docs/design/gcode-viewer.md`, owner 2026-12-12 "ja, akkoord,
//! bouw #113"): its files from OctoPrint 2.0.2 (`38fd876`), unchanged (`gcodeviewer/NOTICE`), served at
//! OctoPrint's own paths, so `worker.js` finds its base and `../lib/pako.js` as it computes them
//! (`worker.js:8-11`, `:58`).

use axum::{Router, extract::Path, http::header, response::IntoResponse, routing::get};

/// (path under `/plugin/gcodeviewer/static/` or `/static/js/lib/`, bytes, content type).
const PLUGIN: &[(&str, &str, &str)] = &[
    (
        "js/viewer/ui.js",
        include_str!("gcodeviewer/viewer/ui.js"),
        JS,
    ),
    (
        "js/viewer/reader.js",
        include_str!("gcodeviewer/viewer/reader.js"),
        JS,
    ),
    (
        "js/viewer/renderer.js",
        include_str!("gcodeviewer/viewer/renderer.js"),
        JS,
    ),
    (
        "js/viewer/worker.js",
        include_str!("gcodeviewer/viewer/worker.js"),
        JS,
    ),
    (
        "js/lib/pako.js",
        include_str!("gcodeviewer/lib/pako.js"),
        JS,
    ),
    (
        "css/gcodeviewer.css",
        include_str!("gcodeviewer/gcodeviewer.css"),
        "text/css",
    ),
];
const LIB: &[(&str, &str, &str)] = &[
    (
        "jquery/jquery.min.js",
        include_str!("gcodeviewer/lib/jquery.min.js"),
        JS,
    ),
    (
        "modernizr.custom.js",
        include_str!("gcodeviewer/lib/modernizr.custom.js"),
        JS,
    ),
    (
        "lodash.min.js",
        include_str!("gcodeviewer/lib/lodash.min.js"),
        JS,
    ),
    (
        "pusher.color.min.js",
        include_str!("gcodeviewer/lib/pusher.color.min.js"),
        JS,
    ),
    (
        "loglevel.min.js",
        include_str!("gcodeviewer/lib/loglevel.min.js"),
        JS,
    ),
];
const JS: &str = "text/javascript";

/// The page: the tab template's parts (`templates/gcodeviewer_tab.jinja2`, 2.0.2) in our markup, the
/// viewer's scripts in OctoPrint's order (`__init__.py` get_assets, after `server/__init__.py:1381-1421`'s
/// libraries), `GCODE_WORKER` as `gcodeviewer_initscript.jinja2` sets it, and the glue (`viewer.js`).
/// Shown in a frame by Files and by the machine page; `config` is the file and its machine's bed.
fn page(config: &str) -> String {
    format!(
        r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>G-code viewer</title>
<style>{style}{own}</style>
</head>
<body>
<main class="gcode" data-gcode-viewer="{config}">
<div data-viewer>
  <div class="stage">
  <div id="canvas_container" class="canvas_container" tabindex="0">
    <canvas id="gcode_canvas" width="568" height="568"></canvas>
    <input type="range" data-layer class="layer" min="0" max="1" step="1" value="0" disabled aria-label="Layer" orient="vertical">
  </div>
  <div class="commands"><input type="range" data-command-from min="0" max="1" value="0" disabled aria-label="First command"><input type="range" data-command-to min="0" max="1" value="1" disabled aria-label="Last command"></div>
  <div class="layer-buttons"><button type="button" class="ghost" data-layer-down disabled>&larr; Previous layer</button><button type="button" class="ghost" data-layer-up disabled>Next layer &rarr;</button></div>
  <div class="progress"><progress data-progress max="100" value="0"></progress><span data-progress-text role="status"></span></div>
  </div>
  <div class="cols">
    <div><h3>Model info</h3><p data-model-info></p><h3>Layer info</h3><p data-layer-info></p></div>
    <div>
      <h3>Renderer options</h3>
      <p><label><input type="checkbox" data-option="renderer_syncProgress"> Sync with job progress</label></p>
      <p><label><input type="checkbox" data-option="renderer_centerViewport"> Center viewport on model</label><label><input type="checkbox" data-option="renderer_zoomOnModel"> Zoom in on model</label></p>
      <p><label><input type="checkbox" data-option="renderer_showMoves"> Show moves</label><label><input type="checkbox" data-option="renderer_showRetracts"> Show retracts</label><label><input type="checkbox" data-option="renderer_showPrinthead"> Show approx. print head position</label></p>
      <p><label><input type="checkbox" data-option="renderer_showPrevious"> Also show previous layer</label><label><input type="checkbox" data-option="renderer_showCurrent"> Also show current layer</label><label><input type="checkbox" data-option="renderer_showNext"> Also show next layer</label></p>
      <p class="buttons"><button type="button" class="ghost" data-reload disabled>Reload</button><button type="button" class="ghost" data-reset-viewport>Reset viewport</button></p>
      <details><summary>Advanced options</summary>
        <p><label><input type="checkbox" data-option="renderer_showFullSize"> Show visited bounding box</label><label><input type="checkbox" data-option="renderer_showBoundingBox"> Show printed bounding box</label><label><input type="checkbox" data-option="renderer_showLayerBoundingBox"> Show layer bounding box</label><label><input type="checkbox" data-option="renderer_showSegmentStarts"> Show segment starts</label><label><input type="checkbox" data-option="renderer_showDebugArcs"> Show debug arcs</label><label><input type="checkbox" data-option="renderer_chromeArcFix"> Apply arc fix (Chrome)</label></p>
        <p><label><input type="checkbox" data-option="reader_hideEmptyLayers"> Hide empty layers (causes reload)</label></p>
        <p><button type="button" class="ghost" data-reset-options>Reset options</button></p>
      </details>
      <p class="muted"><small>Note that the time and usage values here are <strong>estimated</strong> by the G-code viewer in your browser and might differ from the values <strong>estimated</strong> elsewhere due to slightly different implementations.</small></p>
    </div>
  </div>
</div>
<div data-approval hidden>
  <h3>Warning</h3>
  <p>You've selected <strong data-approval-name></strong> which has a size of <strong data-approval-size></strong>. Depending on your machine this might be too large for rendering and cause your browser to become unresponsive or crash.</p>
  <p>Are you sure you want to visualize this file nevertheless?</p>
  <p><button type="button" data-approve>Yes, please visualize it regardless of its size</button></p>
  <p><label><input type="checkbox" data-option="reader_forceCompression"> Force compression</label></p>
</div>
</main>
<script src="../../static/js/lib/jquery/jquery.min.js"></script>
<script src="../../static/js/lib/modernizr.custom.js"></script>
<script src="../../static/js/lib/lodash.min.js"></script>
<script src="../../static/js/lib/pusher.color.min.js"></script>
<script src="../../static/js/lib/loglevel.min.js"></script>
<script>var GCODE_WORKER = "../../plugin/gcodeviewer/static/js/viewer/worker.js";</script>
<script src="../../plugin/gcodeviewer/static/js/viewer/ui.js"></script>
<script src="../../plugin/gcodeviewer/static/js/viewer/reader.js"></script>
<script src="../../plugin/gcodeviewer/static/js/viewer/renderer.js"></script>
<script src="../../plugin/gcodeviewer/static/js/lib/pako.js"></script>
<script>{glue}</script>
</body>
</html>"##,
        style = crate::STYLE,
        own = OWN_STYLE,
        config = crate::escape(config),
        glue = GLUE,
    )
}

/// The glue, ported (`gcodeviewer/viewer.js`).
const GLUE: &str = include_str!("gcodeviewer/viewer.js");

/// Ours: the page in the hub's look (the template's Bootstrap classes are not shipped).
const OWN_STYLE: &str = r#"
body { background: var(--bg); margin: 0; }
main.gcode { margin: 0; max-width: none; }
.gcode { padding: 12px; color: var(--ink); font-size: 14px; }
/* The canvas as large as fits the frame's height beside its controls (a laptop: no scrolling to reach them). */
.gcode { --canvas: min(568px, calc(100vw - 60px), calc(100vh - 150px)); }
@media (min-width: 760px) { .gcode { --canvas: min(568px, calc(100vw - 340px), calc(100vh - 150px)); } }
.canvas_container { position: relative; width: calc(var(--canvas) + 32px); outline: 0; }
#gcode_canvas { width: var(--canvas); height: auto; aspect-ratio: 1; background: var(--surface); border: 1px solid var(--line); display: block; }
.stage .commands, .stage .layer-buttons, .stage .progress { max-width: calc(var(--canvas) + 32px); }
@media (min-width: 760px) {
  [data-viewer]:not([hidden]) { display: grid; grid-template-columns: auto minmax(240px, 1fr); gap: 20px; align-items: start; }
  [data-viewer] .cols { margin-top: 0; grid-template-columns: 1fr; gap: 0; }
  [data-viewer] .cols h3 { margin-top: 0; }
}
.layer { position: absolute; right: 0; top: 0; height: 100%; writing-mode: vertical-lr; direction: rtl; width: 24px; }
.commands { display: flex; gap: 8px; max-width: 568px; margin-top: 6px; }
.commands input { flex: 1; min-width: 0; }
.layer-buttons, .buttons { display: flex; gap: 8px; max-width: 568px; margin: 8px 0; }
.layer-buttons button, .buttons button { flex: 1; }
.progress { display: flex; align-items: center; gap: 10px; max-width: 568px; }
.progress progress { flex: 1; }
.cols { display: grid; grid-template-columns: repeat(auto-fit, minmax(240px, 1fr)); gap: 16px; margin-top: 12px; }
.cols h3 { font-size: 15px; margin: 10px 0 4px; }
.cols label { display: block; margin: 3px 0; }
details summary { cursor: pointer; color: var(--muted); font-size: 13px; }
"#;

/// `GET /files/{id}/viewer`: the viewer of one file of the space, for whoever may download it (owner
/// 2026-12-12). The bed is that of the machine the file was sliced for, when a profile knows it
/// (`_retrieveBedDimensions`, `gcodeviewer.js:253-294`: a rectangle from the volume's width and depth);
/// else the renderer's own default (`renderer.js`, `bed: {x: 200, y: 200}`).
async fn viewer(
    access: crate::access::Access,
    axum::extract::State(store): axum::extract::State<crate::Store>,
    Path(id): Path<String>,
) -> axum::response::Response {
    let file = match store.file(access.space, &id).await {
        Ok(Some(file)) => file,
        Ok(None) => return (axum::http::StatusCode::NOT_FOUND, "no such file").into_response(),
        Err(error) => return crate::failed(error),
    };
    let bed = file.meta.printer_model.as_deref().and_then(|model| {
        crate::profiles::all()
            .iter()
            .find(|p| {
                p.printer_models
                    .iter()
                    .any(|m| crate::files::same_model(model, m))
            })
            .map(|p| {
                let [x, y, _] = p.build_volume_mm;
                serde_json::json!({"x": x, "y": y, "circular": false, "centeredOrigin": false})
            })
    });
    let config = serde_json::json!({
        "id": file.id, "name": file.name, "size": file.size, "date": file.uploaded_at,
        "bed": bed, "base": "../../",
    });
    axum::response::Html(page(&config.to_string())).into_response()
}

pub fn routes() -> Router<crate::Store> {
    let serve = |table: &'static [(&str, &str, &str)]| {
        get(move |Path(file): Path<String>| async move {
            match table.iter().find(|(path, ..)| *path == file) {
                Some((_, body, kind)) => ([(header::CONTENT_TYPE, *kind)], *body).into_response(),
                None => axum::http::StatusCode::NOT_FOUND.into_response(),
            }
        })
    };
    Router::new()
        .route("/plugin/gcodeviewer/static/{*file}", serve(PLUGIN))
        .route("/static/js/lib/{*file}", serve(LIB))
        .route("/files/{id}/viewer", get(viewer))
}

#[cfg(test)]
mod tests {
    /// The worker at OctoPrint's own path, so its base URL is the hub's root (`worker.js:8-11`), and
    /// pako where its `importScripts("../lib/pako.js")` (`:58`) looks; an unknown file is 404.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn the_viewer_is_served_at_octoprints_paths(pool: sqlx::PgPool) {
        use axum::{body::Body, http::Request};
        use http_body_util::BodyExt;
        use tower::ServiceExt;
        let store = crate::store::Legacy::open(":memory:").unwrap();
        let app =
            crate::auth::signed_in_app(crate::store::Store::with_legacy(&pool, store).await).await;
        let get = async |path: &str| {
            let r = app
                .clone()
                .oneshot(Request::get(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            let status = r.status().as_u16();
            (status, r.into_body().collect().await.unwrap().to_bytes())
        };
        let (status, worker) = get("/plugin/gcodeviewer/static/js/viewer/worker.js").await;
        assert_eq!(status, 200);
        assert!(
            String::from_utf8_lossy(&worker)
                .contains(r#""/plugin/gcodeviewer/static/js/viewer/worker.js".length"#)
        );
        assert_eq!(
            get("/plugin/gcodeviewer/static/js/lib/pako.js").await.0,
            200
        );
        assert_eq!(get("/static/js/lib/jquery/jquery.min.js").await.0, 200);
        assert_eq!(get("/static/js/lib/nope.js").await.0, 404);
    }

    /// A file's viewer page: the bed of the profile the file was sliced for, the worker URL and the
    /// libraries before the viewer (OctoPrint's order), and no page for another space's file.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_files_viewer_has_its_bed(pool: sqlx::PgPool) {
        use axum::{body::Body, http::Request};
        use http_body_util::BodyExt;
        use tower::ServiceExt;
        let store = crate::store::Store::for_test(&pool).await;
        let app = crate::auth::signed_in_app(store.clone()).await;
        let (space, _) = store.default_space().await.unwrap();
        let meta = crate::gcode::FileMeta {
            printer_model: Some("MINI".into()),
            ..Default::default()
        };
        store
            .add_file(space, "f1", "cube.gcode", 10, &meta)
            .await
            .unwrap();
        let get = async |path: &str| {
            let r = app
                .clone()
                .oneshot(Request::get(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            let status = r.status().as_u16();
            (
                status,
                String::from_utf8_lossy(&r.into_body().collect().await.unwrap().to_bytes())
                    .into_owned(),
            )
        };
        let (status, html) = get("/files/f1/viewer").await;
        assert_eq!(status, 200, "{html}");
        assert!(html.contains("&quot;bed&quot;:{&quot;x&quot;:180.0,&quot;y&quot;:180.0,&quot;circular&quot;:false,&quot;centeredOrigin&quot;:false}"), "{html}");
        assert!(html.contains(
            r#"var GCODE_WORKER = "../../plugin/gcodeviewer/static/js/viewer/worker.js";"#
        ));
        assert!(html.find("lodash.min.js").unwrap() < html.find("viewer/reader.js").unwrap());
        assert_eq!(get("/files/nope/viewer").await.0, 404);
    }
}
