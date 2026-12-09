//! A DYMO LabelWriter's page (HS2, `docs/archive/briefs/hs2-lw450-label-page.md`): its own page, apart from
//! the LabelManager's (`label_page.rs`), as the design the owner reviewed (2026-11-17,
//! <https://claude.ai/artifact/8BJZKGpNjQzwJsJ6GPNSWU>). Ours, UI only.
//!
//! The label is a page of exactly the loaded roll's raster as the printer's port gives it
//! (`maker_connect_engine::ports::geometry::lw450`: `cupsWidth` × `cupsHeight` dots, the
//! imageable area at 300 dpi, width across the head), made in Prepare (`/prepare/label`, #6,
//! `label.js`) from `roll_json`; this page keeps the roll loaded and the printer's state.

use crate::machine_page;
use crate::profiles::{self, Profile};
use crate::store::Machine;
use crate::{STYLE, escape};

const MACHINE_STYLE: &str = include_str!("../machine.css");
const LABELWRITER_STYLE: &str = include_str!("../labelwriter.css");
const LABELWRITER_SCRIPT: &str = include_str!("../labelprinter.js");

/// The roll loaded, as the script needs it: the page's raster and the PPD's paper and imageable
/// area (points), all from the port's geometry.
pub(crate) fn roll_json(profile: Option<&Profile>, machine: &Machine) -> String {
    let Some(media) = machine.media.as_deref() else {
        return "null".to_owned();
    };
    let Some(roll) = profiles::labelwriter_roll(profile, media) else {
        return "null".to_owned();
    };
    let page = &roll.page;
    serde_json::json!({
        "id": roll.roll.sku,
        "name": roll.roll.name,
        "paper_name": roll.roll.paper,
        "page_size": page.name,
        "width_mm": page.width_mm,
        "length_mm": page.length_mm,
        "dots": page.dots,
        "paper": page.paper_dimension,
        "imageable": page.imageable_area,
        // DYMO Connect's labels on the page, in the raster's dots (HS2b)
        "cells": roll.cells,
        // its paper's `DefaultOrientation` in DYMO Connect's catalogue: where the turn starts
        "orientation": roll.roll.orientation,
        // the PPD's resolution (#311: the Star's 203 dpi) and whose PPD it is
        "dpi": profile.and_then(|p| p.dpi).unwrap_or(300.0),
        "from": format!("{}'s PPD", profile.map_or("DYMO", |p| p.brand.as_str())),
    })
    .to_string()
    // Safe inside a <script> element.
    .replace('<', "\\u003c")
}

/// The number on the box where it is not DYMO's catalogue SKU: S0722530 is sold as 11353 (owner's
/// order, 2026-11-21; DYMO's page for S0722530 in its `SkuLinks`: "12 mm x 24 mm").
const BOX_NUMBERS: &[(&str, &str)] = &[("S0722530", "11353")];

/// The rolls the printer takes, each a button of the media form; the search box filters them.
fn roll_list(profile: Option<&Profile>, chosen: Option<&str>) -> String {
    let Some(profile) = profile else {
        return r#"<p class="empty">Choose the printer's profile under Settings.</p>"#.to_owned();
    };
    let mut out = String::new();
    for media in &profile.media {
        let Some(roll) = profiles::labelwriter_roll(Some(profile), &media.id) else {
            continue;
        };
        let [pw, pl] = roll.page.paper_dimension;
        // The page as the preview shows it (width across the head), longer side 40 px, with its labels.
        let k = 40.0 / pw.max(pl);
        let (sw, sh) = ((pw * k).round().max(6.0), (pl * k).round().max(6.0));
        let n = roll.cells.len();
        let box_number = BOX_NUMBERS
            .iter()
            .find(|(sku, _)| *sku == roll.roll.sku)
            .map(|(_, number)| *number);
        out += &format!(
            r#"<button name="media" value="{id}" class="roll" aria-pressed="{pressed}" data-search="{search}"><span class="roll-shape"><span style="width: {sw}px; height: {sh}px">{split}</span></span><span class="roll-text"><b>{id}</b>{box_number} {name}<small>{w} × {l} mm{up} · {paper}</small></span></button>"#,
            id = escape(&media.id),
            pressed = chosen == Some(media.id.as_str()),
            search = escape(
                &format!(
                    "{} {} {} {} {}",
                    roll.roll.sku,
                    box_number.unwrap_or(""),
                    roll.roll.name.unwrap_or(""),
                    roll.roll.paper,
                    roll.roll.search
                )
                .to_lowercase()
            ),
            box_number = box_number.map_or(String::new(), |b| format!(" ({b})")),
            name = escape(roll.roll.name.unwrap_or("")),
            w = roll.page.width_mm,
            l = roll.page.length_mm,
            up = if n > 1 {
                format!(", {n} labels")
            } else {
                String::new()
            },
            paper = escape(roll.roll.paper),
            split = if n > 1 {
                r#"<i class="roll-split"></i>"#
            } else {
                ""
            },
        );
    }
    out
}

/// Which way the page leaves the printer, and the note under the preview (the editor in Prepare
/// shows them): #311, the Star's not checked yet.
pub(crate) fn out_texts(profile: Option<&Profile>) -> (&'static str, &'static str) {
    if profile.is_some_and(|p| p.firmware.as_deref() == Some("star-tsp143")) {
        (
            "Which edge leaves the printer first: not checked on the printer yet",
            "The page is drawn as the PPD's page: its first row is the raster's first row (printed on the printer, 2026-12-06).",
        )
    } else {
        (
            "Out of the printer this way: the top edge first, seen from the front",
            "Shown as the label comes out of the printer, seen from the front: the page's first row leaves first, its width runs across the head (seen on the printer, 2026-11-17).",
        )
    }
}

pub fn render(space: &str, machine: &Machine, move_to: &[(String, String)]) -> String {
    let profile = machine.profile.as_deref().and_then(profiles::find);
    let telemetry = machine.telemetry.as_ref().filter(|_| machine.online);
    let (state, state_class) = machine_page::shown_state(machine);
    let kind = profile.map_or(machine.kind.label(), |p| p.model.as_str());
    let link = machine_page::link_label(machine);
    let id = escape(&machine.id);
    let count = profile.map_or(0, |p| p.media.len());
    // #311: the Star TSP143's paper is its PPD's 72 mm pages, not DYMO Connect's catalogue.
    let star = profile.is_some_and(|p| p.firmware.as_deref() == Some("star-tsp143"));
    let (hint, find, of) = if star {
        (
            "The paper is one roll; the page is cut at the length chosen. Click the length to print.",
            "Length in mm, e.g. 60",
            "page lengths in Star's PPD (72 mm wide) for this printer",
        )
    } else {
        (
            "The printer says only when the labels have run out, not which roll is in: the number is on the roll's box. Click the one loaded.",
            "Number on the box or size, e.g. S0722530 or 13x25",
            "rolls in DYMO Connect's catalogue for this printer",
        )
    };
    format!(
        r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{name} · Maker Connect</title>
<link rel="icon" href="../logo.svg" type="image/svg+xml">
<style>
{STYLE}{MACHINE_STYLE}{LABELWRITER_STYLE}</style>
</head>
<body>
{header}
<main id="main" tabindex="-1" class="wide" data-id="{id}">
  <div class="title">
    <h2>{name}</h2>
    <span class="state {state_class}" data-live="state">{state}</span>
  </div>
  <p class="subtitle">{kind} · {link}</p>
  <nav class="tabs" role="tablist">
    <a href="#overview" role="tab">Overview</a>
    <a href="#label" role="tab">Label</a>
    <a href="#settings" role="tab">Settings</a>
  </nav>
  <section class="tab" id="overview" role="tabpanel">
{overview}
  </section>
  <section class="tab" id="label" role="tabpanel" hidden>
    <div class="lw-grid">
      <div class="card">
        <div class="card-head"><div><h3>Label</h3><p class="card-sub">Made in Prepare, at the roll's page</p></div></div>
        <p class="hint">The label is designed in Prepare for the roll loaded here, and printed from there.</p>
        <div class="lw-print"><a class="btn primary" href="../prepare/label?machine={id}">Design a label</a><select data-designs aria-label="Open a saved design" hidden><option value="">Open a saved design…</option></select></div>
      </div>
      <div class="stack">
        <div class="card">
          <div class="card-head"><div><h3>Printer</h3><p class="card-sub">Live</p></div></div>
          <dl>
            <dt>State</dt><dd data-live="state">{state}</dd>
            <dt>Roll</dt><dd data-live="roll">{held}</dd>
            <dt>Job</dt><dd data-live="job">{job}</dd>
          </dl>
        </div>
        <div class="card">
          <div class="card-head"><div><h3>Roll loaded</h3><p class="card-sub">The page is made for it</p></div></div>
          <p class="hint">{hint}</p>
          <label class="lw-find"><span>Find a roll</span><input type="search" data-roll-search placeholder="{find}" autocomplete="off"></label>
          <p class="hint" data-roll-count data-of="{of}">{count} {of}</p>
          <form method="post" action="{id}/media" class="lw-rolls" data-async data-done="Labels changed" data-roll-form>{rolls}</form>
        </div>
      </div>
    </div>
  </section>
  <section class="tab" id="settings" role="tabpanel" hidden>
{settings}
  </section>
</main>
<script>
{LABELWRITER_SCRIPT}</script>
</body>
</html>
"##,
        name = escape(&machine.name),
        header = crate::header(space, "../", "machines"),
        state = escape(&state),
        kind = escape(kind),
        // A LabelWriter says only when its labels have run out.
        held = match telemetry {
            None => "–",
            Some(t)
                if t.problem
                    .as_deref()
                    .is_some_and(|p| p.starts_with("no labels")) =>
                "Empty",
            Some(_) => "Loaded",
        },
        job = machine
            .job
            .as_ref()
            .map_or("–".to_owned(), |j| escape(&j.file_name)),
        rolls = roll_list(profile, machine.media.as_deref()),
        settings = machine_page::settings(machine, move_to, false),
        overview = machine_page::overview(machine, profile, ""),
    )
}

#[cfg(test)]
mod tests {
    /// The roll is found by the number on its box (11353) as well as by DYMO's SKU.
    #[test]
    fn a_roll_is_found_by_its_box_number() {
        let list = super::roll_list(crate::profiles::find("dymo/labelwriter-450"), None);
        let button = list
            .split("<button")
            .find(|b| b.contains(r#"value="S0722530""#))
            .unwrap();
        assert!(button.contains("<b>S0722530</b> (11353)"), "{button}");
        let search = button.split("data-search=\"").nth(1).unwrap();
        assert!(search.starts_with("s0722530 11353 "), "{search}");
    }

    /// #311: the Star's page lengths are tsp143.ppd's X72MM choices, at 203 dpi.
    #[test]
    fn the_star_takes_its_ppds_72_mm_pages() {
        let profile = crate::profiles::find("star/tsp143");
        let list = super::roll_list(profile, Some("X72MMY60MM"));
        assert_eq!(list.matches("<button").count(), 19);
        assert!(list.contains(r#"value="X72MMY60MM" class="roll" aria-pressed="true""#));
        let roll = crate::profiles::labelwriter_roll(profile, "X72MMY60MM").unwrap();
        assert_eq!(roll.page.dots, [575, 479]);
        assert_eq!(profile.unwrap().dpi, Some(203.0));
        assert!(
            profile
                .unwrap()
                .image()
                .unwrap()
                .contains("Star TSP143IIILAN")
        );
    }
}
