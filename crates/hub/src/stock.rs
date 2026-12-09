//! Materials (#275): the page after Connect Local's Materials pages (owner 2026-12-05, "de prusa
//! manier van werken"; mockups `docs/design/ui/mockups/materials.html`, `material.html`). Its
//! script fills it from the Materials routes (`crate::materials`, `/api/v1/materials`) and changes
//! only through them. Now: the filament and resin tab, a material with its spools, and the board
//! of locations (owner 2026-12-05: "ja, begin met de filament-tab en het bord"). Not yet: printer
//! tools (#284), dry box slots, tapes, label rolls, laser materials. Also the transaction helper
//! other modules share.

use crate::{STYLE, Store, failed, header};
use axum::{
    Router,
    extract::State,
    response::{Html, IntoResponse, Response},
    routing::get,
};

const MATERIALS_STYLE: &str = include_str!("materials.css");
const MATERIALS_SCRIPT: &str = include_str!("materials.js");
const OPENPRINTTAG_LOGO: &str = include_str!("openprinttag-logo.svg");
use crate::pages::measurement_page::CELLPRINT;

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
{STYLE}{MATERIALS_STYLE}</style>
</head>
<body>
{header}
<main id="main" tabindex="-1" class="wide" data-materials>
  <p class="lede" data-loading>Loading materials…</p>
</main>
<template data-opt-credit><a class="opt-credit" href="https://openprinttag.org/" rel="noopener">Works with {OPENPRINTTAG_LOGO}</a></template>
<div class="toast" data-toast role="status" aria-live="polite" hidden></div>
<script>
{CELLPRINT}
{MATERIALS_SCRIPT}</script>
</body>
</html>
"##,
        header = header(&space, "", "stock"),
    ))
    .into_response()
}
