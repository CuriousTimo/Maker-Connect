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
];
const JS: &str = "text/javascript";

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
}
