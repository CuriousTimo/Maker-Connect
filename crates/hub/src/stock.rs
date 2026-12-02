//! Materials: being rebuilt on OpenPrintTag (#275, `docs/design/materials.md`). Spoolman's stock
//! tables left with step 0; what stays here is the transaction helper other modules share, and the
//! page's place in the menu. The tape and label types stay in the machine profiles (`profiles/`),
//! the filaments in `filaments/`, the dry boxes in `filaments/dryboxes.json`.

use crate::{STYLE, Store, failed, header};
use axum::{
    Router,
    extract::State,
    response::{Html, IntoResponse, Response},
    routing::get,
};

/// One change in a space in its own transaction: `in_space!(store, space, |w| w.queues(&ids))`.
macro_rules! in_space {
    ($store:expr, $space:expr, |$w:ident| $body:expr) => {
        async {
            let mut $w = $store.work($space).await?;
            let out = $body.await?;
            $w.commit($store).await?;
            Ok::<_, sqlx::Error>(out)
        }
    };
}
pub(crate) use in_space;

pub fn routes() -> Router<Store> {
    Router::new().route("/stock", get(page))
}

async fn page(access: crate::access::Access, State(store): State<Store>) -> Response {
    let space = match store.space_name(access.space).await {
        Ok(name) => name,
        Err(error) => return failed(error),
    };
    Html(format!(
        r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Materials · Maker Connect</title>
<link rel="icon" href="logo.svg" type="image/svg+xml">
<style>
{STYLE}</style>
</head>
<body>
{header}
<main id="main" tabindex="-1">
  <h1>Materials</h1>
  <p class="lede">Materials is being rebuilt on the OpenPrintTag database. Spools and locations come back with it.</p>
</main>
</body>
</html>
"##,
        header = header(&space, "", "stock"),
    ))
    .into_response()
}
