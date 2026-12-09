//! A label printer's page: the printer's state and the tape or roll loaded. The label itself is
//! made in Prepare (`/prepare/label`, #6: "Never two editors"), at that tape's size; this page links
//! there. Its script (`labelprinter.js`) keeps the tabs and the live state.

use crate::machine_page;
use crate::profiles::{self, Profile};
use crate::store::Machine;
use crate::{STYLE, escape};

const MACHINE_STYLE: &str = include_str!("../machine.css");
const LABEL_STYLE: &str = include_str!("../label.css");
const LABEL_SCRIPT: &str = include_str!("../labelprinter.js");

/// The tape loaded, as the script needs it: width, dots across, ink and tape colours.
pub(crate) fn tape_json(profile: Option<&Profile>, machine: &Machine) -> String {
    let media = profile.and_then(|p| profiles::media(p, machine.media.as_deref()?));
    let Some(media) = media else {
        return "null".to_owned();
    };
    let (dots, length_dots) = profile.map_or((0, None), |p| profiles::media_dots(p, media));
    serde_json::json!({
        "id": media.id,
        "name": media.name,
        "width_mm": media.width_mm,
        "dots": dots,
        // A die-cut label: its fixed length, and the edge kept free (DYMO: 1.5 mm).
        "length_mm": media.length_mm,
        "length_dots": length_dots,
        "dpi": profile.and_then(|p| p.dpi).unwrap_or(180.0),
        // A Brother QL's endless roll: shown standing, the roll's whole width, as it comes out.
        "upright": profile.is_some_and(|p| p.firmware.as_deref() == Some("brother-ql"))
            && length_dots.is_none(),
        "ink": media.ink.as_deref().unwrap_or("#000"),
        "background": media.background.as_deref().unwrap_or("#fff"),
    })
    .to_string()
    // Safe inside a <script> element.
    .replace('<', "\\u003c")
}

/// The tapes of the profile, by width, each drawn as it looks (its ink on its tape, as
/// thermal-label's media list shows them): a click says it is the one loaded.
fn media_swatches(profile: Option<&Profile>, chosen: Option<&str>) -> String {
    let Some(profile) = profile else {
        return String::new();
    };
    // Die-cut labels: one group, each label drawn to its own proportions (its length along).
    if profile.media.iter().any(|m| m.length_mm.is_some()) {
        let mut out = r#"<h4>Labels</h4><div class="swatches">"#.to_owned();
        for media in &profile.media {
            let (w, l) = (media.width_mm, media.length_mm.unwrap_or(media.width_mm));
            // Scaled so the longest (190 mm) stays inside the swatch.
            let (height, length) = (8 + w * 7 / 10, (12 + l * 45 / 100).min(96));
            out += &format!(
                r#"<button name="media" value="{id}" class="swatch" aria-pressed="{pressed}" title="{name} ({id})"><span class="tape die-cut" style="--tape: #fff; --ink: #000; --h: {height}px; --w: {length}px">Abc</span><span class="swatch-name">{short}</span><small>{id} · {w} × {l} mm</small></button>"#,
                id = escape(&media.id),
                name = escape(&media.name),
                pressed = chosen == Some(media.id.as_str()),
                // "Large Address 36 × 89 mm" as "Large Address": the size is under it.
                short = escape(
                    media
                        .name
                        .rsplit_once(" mm")
                        .and_then(|(rest, _)| rest.rsplit_once(" × "))
                        .and_then(|(rest, _)| rest.rsplit_once(' '))
                        .map_or(media.name.as_str(), |(rest, _)| rest)
                ),
            );
        }
        return out + "</div>";
    }
    let mut widths: Vec<u32> = profile.media.iter().map(|m| m.width_mm).collect();
    widths.sort_unstable();
    widths.dedup();
    let mut out = String::new();
    for width in widths {
        out += &format!(r#"<h4>{width} mm</h4><div class="swatches">"#);
        for media in profile.media.iter().filter(|m| m.width_mm == width) {
            let tape = media.background.as_deref().unwrap_or("#fff");
            let clear = tape == "clear";
            out += &format!(
                r#"<button name="media" value="{id}" class="swatch" aria-pressed="{pressed}" title="{name} ({id})"><span class="tape{clear}" style="--tape: {tape_colour}; --ink: {ink}; --h: {height}px">Abc</span><span class="swatch-name">{short}</span><small>{id}</small></button>"#,
                id = escape(&media.id),
                name = escape(&media.name),
                pressed = chosen == Some(media.id.as_str()),
                clear = if clear { " clear" } else { "" },
                tape_colour = if clear { "transparent" } else { tape },
                ink = media.ink.as_deref().unwrap_or("#000"),
                // As wide as the tape is, relative to 12 mm.
                height = 14 + width * 14 / 12,
                // "12mm Black on White" as "Black on White": the width is the heading.
                short = escape(
                    media
                        .name
                        .split_once(' ')
                        .filter(|(w, _)| w.ends_with("mm"))
                        .map_or(media.name.as_str(), |(_, rest)| rest)
                ),
            );
        }
        out += "</div>";
    }
    out
}

pub fn render(space: &str, machine: &Machine, move_to: &[(String, String)]) -> String {
    let profile = machine.profile.as_deref().and_then(profiles::find);
    let telemetry = machine.telemetry.as_ref().filter(|_| machine.online);
    let (state, state_class) = machine_page::shown_state(machine);
    let kind = profile.map_or(machine.kind.label(), |p| p.model.as_str());
    let link = machine_page::link_label(machine);
    let id = escape(&machine.id);
    // A LabelWriter takes a roll of die-cut labels; a LabelManager a cassette of tape.
    let die_cut = profile.is_some_and(|p| p.firmware.as_deref() == Some("dymo-lw"));
    let brother = profile.is_some_and(|p| p.firmware.as_deref() == Some("brother-ql"));
    let (loaded_title, holder, holder_live) = if die_cut || brother {
        ("Labels loaded", "Roll", "roll")
    } else {
        ("Tape loaded", "Cassette", "cassette")
    };
    let tape_form = if profile.is_some_and(|p| !p.media.is_empty()) {
        let (hint, done) = if brother {
            (
                "Over the network the printer names its roll, and the one that fits is chosen. Otherwise the number is on the roll's box: click the one loaded.",
                "Roll changed",
            )
        } else if die_cut {
            (
                "The printer tells whether labels are in, not which: the number is on the roll's box. Click the one loaded.",
                "Labels changed",
            )
        } else {
            (
                "The printer tells whether a cassette is in, not which: the article number is on the cassette. Click the one loaded.",
                "Tape changed",
            )
        };
        format!(
            r#"<p class="hint">{hint}</p>
<form method="post" action="{id}/media" class="tape-form" data-async data-done="{done}" data-tape-form>{}</form>"#,
            media_swatches(profile, machine.media.as_deref())
        )
    } else {
        r#"<p class="empty">Choose the printer's profile under Settings.</p>"#.to_owned()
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
{STYLE}{MACHINE_STYLE}{LABEL_STYLE}</style>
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
{no_profile}    <div class="grid-label"{no_profile_hidden}>
      <div class="card">
        <div class="card-head"><div><h3>Label</h3><p class="card-sub">Made in Prepare, at the {medium}'s size</p></div></div>
        <p class="hint">The label is designed in Prepare for the {medium} loaded here, and printed from there.</p>
        <div class="print-row"><a class="btn primary" href="../prepare/label?machine={id}">Design a label</a><select data-designs aria-label="Open a saved design" hidden><option value="">Open a saved design…</option></select></div>
      </div>
      <div class="stack">
        <div class="card">
          <div class="card-head"><div><h3>Printer</h3><p class="card-sub">Live</p></div></div>
          <dl>
            <dt>State</dt><dd data-live="state">{state}</dd>
            <dt{hide_holder}>{holder}</dt><dd data-live="{holder_live}"{hide_holder}>{held}</dd>
            <dt>Job</dt><dd data-live="job">{job}</dd>
          </dl>
        </div>
        <div class="card">
          <div class="card-head"><div><h3>{loaded_title}</h3><p class="card-sub">The label is made for it</p></div></div>
          {tape_form}
        </div>
      </div>
    </div>
  </section>
  <section class="tab" id="settings" role="tabpanel" hidden>
{settings}
  </section>
</main>
<script>
{LABEL_SCRIPT}</script>
</body>
</html>
"##,
        name = escape(&machine.name),
        medium = if die_cut { "label" } else { "tape" },
        header = crate::header(space, "../", "machines"),
        state = escape(&state),
        kind = escape(kind),
        // A Brother QL: shown only when it answers over SNMP (#309, a network one); over USB
        // brother_ql asks no status while idle (owner 2026-12-04: "dan moeten we het helemaal
        // weg laten").
        hide_holder = if brother && telemetry.and_then(|t| t.cassette).is_none() {
            " hidden"
        } else {
            ""
        },
        // A Brother QL: the roll as it names it, else whether one is in, and its conditions.
        held = match (die_cut, telemetry) {
            (_, Some(t)) if brother => {
                let roll = match (t.cassette, &t.media_name) {
                    (Some(false), _) => "Empty".to_owned(),
                    (_, Some(name)) => escape(name),
                    (Some(true), None) => "Loaded".to_owned(),
                    (None, None) => "–".to_owned(),
                };
                match &t.problem {
                    Some(p) => format!("{roll} ({})", escape(p)),
                    None => roll,
                }
            }
            (_, None) => "–".to_owned(),
            (true, Some(t))
                if t.problem
                    .as_deref()
                    .is_some_and(|p| p.starts_with("no labels")) =>
                "Empty".to_owned(),
            (true, Some(_)) => "Loaded".to_owned(),
            (false, Some(t)) => match t.cassette {
                Some(true) => "Loaded",
                Some(false) => "Empty",
                None => "–",
            }
            .to_owned(),
        },
        job = machine
            .job
            .as_ref()
            .map_or("–".to_owned(), |j| escape(&j.file_name)),
        settings = machine_page::settings(machine, move_to, false),
        overview = machine_page::overview(machine, profile, ""),
        no_profile = if profile.is_none() {
            machine_page::no_profile_notice()
        } else {
            String::new()
        },
        // Without a profile the hub does not know what kind of label printer this is: only the notice.
        no_profile_hidden = if profile.is_none() { " hidden" } else { "" },
    )
}
