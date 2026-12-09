//! Prepare: the tools that turn an idea into a job file for a machine (the architect's design,
//! 2026-11-17). Today the laser design tool (HS13); slicing and labels later. What a tool makes goes
//! to Files and from there to a machine; nothing here moves or starts a machine. Who sees what is
//! derived from the space's machines and the permissions set in Space, nothing of its own.

use crate::laser_design::{Availability, availability};
use crate::{STYLE, Store, failed, header};
use axum::{
    extract::State,
    response::{Html, IntoResponse, Response},
};

const PREPARE_STYLE: &str = "
  .tools { display: grid; grid-template-columns: repeat(auto-fill, minmax(280px, 1fr)); gap: 16px; }
  .tool { background: var(--surface); border: 1px solid var(--line); border-radius: 0; padding: 18px 20px; }
  .tool h3 { margin: 0 0 6px; }
  .tool p { margin: 0 0 12px; color: var(--muted); }
  .tool .tool-note { font-size: 13px; margin: 10px 0 0; }
  .tool a.button { display: inline-block; font-weight: 600; padding: 8px 14px; border-radius: 0; background: var(--accent); color: var(--on-accent); text-decoration: none; }
";

pub async fn page(access: crate::access::Access, State(store): State<Store>) -> Response {
    let space = match store.space_name(access.space).await {
        Ok(name) => name,
        Err(error) => return failed(error),
    };
    let grants = match store.grants_of(&access).await {
        Ok(grants) => grants,
        Err(error) => return failed(error),
    };
    let machines = match store.machines(access.space).await {
        Ok(machines) => machines,
        Err(error) => return failed(error),
    };
    let laser = availability(&store.lock().unwrap(), &machines, &access, &grants);
    // Ours (UI only): the card's line for each state.
    let action = match laser {
        Availability::Open => {
            r#"<a class="button" href="laser-design/">Open laser design</a><p class="tool-note"><i>Send to</i> a laser loads it there; you frame and start it on the laser's page.</p>"#.to_owned()
        }
        Availability::NotBuilt => r#"<p class="tool-note">Not in this hub's build.</p>"#.to_owned(),
        Availability::Guest => r#"<p class="tool-note">A guest may look, not send: ask an admin for a member role.</p>"#.to_owned(),
        Availability::NoLaser => r#"<p class="tool-note">There is no laser in this space.</p>"#.to_owned(),
        Availability::NotPermitted => {
            r#"<p class="tool-note">You may not use a laser here yet: permission is given in Space.</p>"#.to_owned()
        }
    };
    Html(format!(
        r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Prepare · Maker Connect</title>
<link rel="icon" href="logo.svg" type="image/svg+xml">
<style>
{STYLE}{PREPARE_STYLE}</style>
</head>
<body>
{header}
<main id="main" tabindex="-1" class="wide">
  <div class="page-head">
    <div><h2>Prepare</h2><p class="subtitle">Make the work for a machine. What you make goes to Files, and from there to a machine.</p></div>
  </div>
  <div class="tools">
    <section class="card tool">
      <h3>Laser design</h3>
      <p>Lay out artwork, set each layer's cut, preview it: LaserFoundry in the browser. Needs a laser you may use.</p>
      {action}
    </section>
    <section class="card tool">
      <h3>Label</h3>
      <p>Make a label at the size of the tape or roll loaded in one of the space's label printers, and print it.</p>
      <a class="button" href="prepare/label">Open the label editor</a>
    </section>
  </div>
</main>
</body>
</html>"##,
        header = header(&space, "", "prepare"),
    ))
    .into_response()
}

/// The label editor's fonts (#308), served so a label looks the same in every browser: the Latin
/// subset of each, variable in weight (100-900), as Fontsource 5.3.1 packs them
/// (`@fontsource-variable/<name>`, `files/<name>-latin-wght-normal.woff2`); SIL OFL 1.1, the
/// licence beside each (`fonts/<name>-OFL.txt`). Ours, UI only.
/// ponytail: no italic faces (the browser slants the upright one) and no Latin Extended; add those
/// files when a label needs them.
const FONTS: [(&str, &[u8]); 4] = [
    (
        "noto-sans.woff2",
        include_bytes!("../fonts/noto-sans.woff2"),
    ),
    (
        "noto-serif.woff2",
        include_bytes!("../fonts/noto-serif.woff2"),
    ),
    (
        "noto-sans-mono.woff2",
        include_bytes!("../fonts/noto-sans-mono.woff2"),
    ),
    (
        "archivo-narrow.woff2",
        include_bytes!("../fonts/archivo-narrow.woff2"),
    ),
];

pub async fn font(axum::extract::Path(file): axum::extract::Path<String>) -> Response {
    match FONTS.iter().find(|(name, _)| *name == file) {
        Some((_, bytes)) => (
            [
                ("content-type", "font/woff2"),
                ("cache-control", "public, max-age=86400"),
            ],
            *bytes,
        )
            .into_response(),
        None => axum::http::StatusCode::NOT_FOUND.into_response(),
    }
}

/// The font choices, the label's own text and each text added alike: the served fonts (#308) in
/// the four places of the old system fonts.
const FONT_OPTIONS: &str = r#"<option value="'Noto Sans', sans-serif">Sans</option><option value="'Noto Serif', serif">Serif</option><option value="'Noto Sans Mono', monospace">Mono</option><option value="'Archivo Narrow', sans-serif">Narrow</option>"#;

const MACHINE_STYLE: &str = include_str!("../machine.css");
const LABEL_STYLE: &str = include_str!("../label.css");
const LABELWRITER_STYLE: &str = include_str!("../labelwriter.css");
const LABEL_SCRIPT: &str = include_str!("../label.js");

/// A label printer as the editor needs it: how its label is drawn ("tape": a LabelManager's tape,
/// "brother": a Brother QL, "page": a LabelWriter's or the Star's page of its roll's raster), and
/// the tape or roll loaded as its own page gave it (`tape_json`, `roll_json`).
fn printer_json(machine: &crate::store::Machine) -> Option<serde_json::Value> {
    let profile = crate::profiles::find(machine.profile.as_deref()?);
    let page = crate::profiles::ppd_page_printer(profile);
    let mode = if page {
        "page"
    } else if profile.is_some_and(|p| p.firmware.as_deref() == Some("brother-ql")) {
        "brother"
    } else {
        "tape"
    };
    let media = if page {
        crate::pages::labelwriter_page::roll_json(profile, machine)
    } else {
        crate::label_page::tape_json(profile, machine)
    };
    let (out, out_note) = crate::pages::labelwriter_page::out_texts(profile);
    Some(serde_json::json!({
        "id": machine.id,
        "name": machine.name,
        "mode": mode,
        "media": serde_json::from_str::<serde_json::Value>(&media).ok()?,
        "state": crate::machine_page::shown_state(machine).0,
        "out": out,
        "out_note": out_note,
    }))
}

/// The label editor (#6: "Never two editors"): one for every label printer of the space, preset by
/// `?machine=<id>` (read by its script). What it prints goes through the same requests the
/// printer pages' editors made (`label.js`, `labelPrintRequest`). Ours, UI only.
pub async fn label(access: crate::access::Access, State(store): State<Store>) -> Response {
    let space = match store.space_name(access.space).await {
        Ok(name) => name,
        Err(error) => return failed(error),
    };
    let machines = match store.machines(access.space).await {
        Ok(machines) => machines,
        Err(error) => return failed(error),
    };
    let printers: Vec<_> = machines
        .iter()
        .filter(|m| m.kind == maker_connect_protocol::MachineKind::Label)
        .filter_map(printer_json)
        .collect();
    let options: String = printers
        .iter()
        .map(|p| {
            format!(
                r#"<option value="{}">{}</option>"#,
                crate::escape(p["id"].as_str().unwrap_or("")),
                crate::escape(p["name"].as_str().unwrap_or(""))
            )
        })
        .collect();
    let body = if printers.is_empty() {
        r#"<div class="empty"><p>There is no label printer with a profile in this space yet: add one under Machines, and choose its profile.</p></div>"#.to_owned()
    } else {
        format!(
            r##"<div class="grid-label">
    <div class="card">
      <div class="card-head"><div><h3>Label</h3><p class="card-sub" data-roll-line></p></div></div>
      <div data-for="page" hidden>
        <div class="lw-preview">
          <p class="lw-out" data-out hidden><svg width="14" height="18" viewBox="0 0 14 18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M7 17V2M1 8l6-6 6 6"></path></svg><span data-out-text></span></p>
          <p class="lw-empty" data-preview-empty>Say which roll is loaded, on the printer's page: the page is drawn at its size.</p>
          <div class="lw-paper" data-paper hidden><canvas data-page-preview aria-label="The page as it will print"></canvas></div>
          <div class="lw-legend" data-legend hidden><span><i class="k-paper"></i>Label (PPD PaperDimension)</span><span><i class="k-area"></i>Printable area (ImageableArea), the page sent</span><span data-two-legend hidden><i class="k-split"></i>The labels on the page (DYMO Connect)</span></div>
        </div>
        <dl class="lw-facts">
          <div><dt>Page</dt><dd data-fact-page>–</dd></div>
          <div><dt>Printable</dt><dd data-fact-dots>–</dd></div>
          <div><dt>From</dt><dd data-fact-from>–</dd></div>
        </dl>
        <p class="lw-note" data-two-note hidden>DYMO's driver prints this roll as one page; DYMO Connect's catalogue says which labels are on it. Where they lie on the page is not yet verified on the printer.</p>
        <p class="lw-note" data-out-note></p>
      </div>
      <div class="label-editor">
        <label class="field wide-field"><span data-text-label>Text</span><textarea data-text rows="2" maxlength="200" placeholder="Maker Connect">Maker Connect</textarea><small>A new line for a second line</small></label>
        <label class="field wide-field" data-second hidden><span>Second label</span><textarea data-text2 rows="2" maxlength="200"></textarea></label>
        <div data-for="page" hidden><div class="field" data-two-field hidden><span>The two labels</span><div class="pills"><button type="button" class="pill" data-both="same" aria-pressed="true">Same</button><button type="button" class="pill" data-both="different" aria-pressed="false">Different</button></div></div></div>
        <label class="field" data-for="tape brother"><span>Font</span><select data-font>{FONT_OPTIONS}</select></label>
        <label class="field" data-for="tape brother"><span>Weight</span><select data-weight><option value="700">Bold</option><option value="400">Regular</option></select></label>
        <label class="field" data-for="tape"><span>Size</span><input type="range" data-size min="40" max="100" value="100"><small data-size-note>fills the tape</small></label>
        <label class="field" data-for="brother" hidden><span>Font size</span><input type="number" data-font-size min="1" value="70"><small>dots</small></label>
        <div class="field" data-for="brother" hidden><span>Orientation</span><div class="checks">
          <label><input type="radio" name="orientation" data-orientation value="standard" checked> Standard</label>
          <label><input type="radio" name="orientation" data-orientation value="rotated"> Rotated</label>
        </div></div>
        <div class="field" data-for="brother" hidden><span>Alignment</span><div class="checks">
          <label><input type="radio" name="web-align" data-web-align value="left"> Left</label>
          <label><input type="radio" name="web-align" data-web-align value="center" checked> Center</label>
          <label><input type="radio" name="web-align" data-web-align value="right"> Right</label>
        </div></div>
        <div class="field" data-for="tape brother"><span>Style</span><div class="checks">
          <label><input type="checkbox" data-frame> Frame</label>
          <label><input type="checkbox" data-invert> Inverted</label>
        </div></div>
        <div class="field" data-for="page" hidden><span>Text size</span><div class="pills"><button type="button" class="pill" data-text-size="0.5" aria-pressed="false">S</button><button type="button" class="pill" data-text-size="0.75" aria-pressed="true">M</button><button type="button" class="pill" data-text-size="1" aria-pressed="false">L</button></div></div>
        <div class="field" data-for="page" hidden><span>Align</span><div class="pills"><button type="button" class="pill" data-align="start" aria-pressed="false">Left</button><button type="button" class="pill" data-align="middle" aria-pressed="true">Centre</button></div></div>
        <div class="field" data-for="page" hidden><span>Turn</span><div class="pills"><button type="button" class="pill" data-turn="0" aria-pressed="true">0°</button><button type="button" class="pill" data-turn="90" aria-pressed="false">90°</button><button type="button" class="pill" data-turn="180" aria-pressed="false">180°</button><button type="button" class="pill" data-turn="270" aria-pressed="false">270°</button></div></div>
        <div class="field" data-for="page" hidden><span>Shift</span><div class="pills"><button type="button" class="pill" data-shift="-1" aria-label="Shift up 0.25 mm">↑</button><button type="button" class="pill" data-shift="1" aria-label="Shift down 0.25 mm">↓</button><button type="button" class="pill" data-shift-x="-1" aria-label="Shift left 0.25 mm">←</button><button type="button" class="pill" data-shift-x="1" aria-label="Shift right 0.25 mm">→</button><button type="button" class="pill" data-shift="0">Reset</button></div><small data-shift-note>Centred on each label</small></div>
        <label class="field"><span>Code</span><select data-code-kind>
          <option value="none">None</option>
          <option value="qr">QR code</option>
          <option value="code128">Barcode (Code 128)</option>
          <option value="ean13">Barcode (EAN-13)</option>
        </select></label>
        <label class="field code-data" data-code-field><span>What it encodes</span><input data-code-data maxlength="400" placeholder="The text, when empty" autocomplete="off"><small data-code-note></small></label>
        <div class="field wide-field" data-for="tape brother"><span>Drawing</span>
          <div class="drawing-row"><input type="file" accept=".svg,image/svg+xml,image/png" data-drawing aria-label="Add an SVG drawing"><span class="fw"><button type="button" class="btn ghost" data-drawing-remove hidden>Remove</button></span></div>
          <small>An SVG (or PNG), placed before the text at the tape's height</small></div>
      </div>
      <div class="objects" role="toolbar" aria-label="Objects on the label">
        <div class="pills"><span class="objects-head">Add</span><button type="button" class="pill" data-add="text" data-icon="text">Text</button><button type="button" class="pill" data-add="code" data-icon="qr">Code</button><button type="button" class="pill" data-add="image" data-icon="image">Image</button><button type="button" class="pill" data-add="line" data-icon="line">Line</button><button type="button" class="pill" data-add="box" data-icon="box">Box</button><button type="button" class="pill" data-add="ellipse" data-icon="ellipse">Ellipse</button><input type="file" accept=".svg,image/svg+xml,image/png" data-add-image hidden aria-label="Add an image"></div>
        <div class="pills"><span class="objects-head">Arrange</span><button type="button" class="pill" data-arrange="left" aria-label="Align left" title="Align left" data-icon="al-left"></button><button type="button" class="pill" data-arrange="centre" aria-label="Align centre" title="Align centre" data-icon="al-centre"></button><button type="button" class="pill" data-arrange="right" aria-label="Align right" title="Align right" data-icon="al-right"></button><button type="button" class="pill" data-arrange="top" aria-label="Align top" title="Align top" data-icon="al-top"></button><button type="button" class="pill" data-arrange="middle" aria-label="Align middle" title="Align middle" data-icon="al-middle"></button><button type="button" class="pill" data-arrange="bottom" aria-label="Align bottom" title="Align bottom" data-icon="al-bottom"></button><button type="button" class="pill" data-arrange="label" data-icon="al-label">Centre on label</button><button type="button" class="pill" data-arrange="front" data-icon="front">To front</button><button type="button" class="pill" data-arrange="back" data-icon="back">To back</button><button type="button" class="pill" data-arrange="delete" data-icon="delete">Delete</button></div>
        <div class="pills"><button type="button" class="pill" data-undo data-icon="undo" aria-keyshortcuts="Control+Z Meta+Z">Undo</button><button type="button" class="pill" data-redo data-icon="redo" aria-keyshortcuts="Control+Shift+Z Meta+Shift+Z">Redo</button><button type="button" class="pill" data-layout data-icon="layout">Printer's layout</button></div>
        <div class="objects-props" data-props hidden>
          <label class="field wide-field" data-prop="text"><span>Its text</span><textarea data-obj-text rows="2" maxlength="200"></textarea></label>
          <label class="field" data-prop="text"><span>Font</span><select data-obj-set="family">{FONT_OPTIONS}</select></label>
          <label class="field" data-prop="text"><span>Size</span><input type="number" data-obj-set="pt" min="1" max="400" step="0.5"><small>points</small></label>
          <div class="field" data-prop="text"><span>Style</span><div class="pills"><button type="button" class="pill" data-obj-toggle="bold" aria-label="Bold" title="Bold" data-icon="bold"></button><button type="button" class="pill" data-obj-toggle="italic" aria-label="Italic" title="Italic" data-icon="italic"></button><button type="button" class="pill" data-obj-toggle="underline" aria-label="Underline" title="Underline" data-icon="underline"></button></div></div>
          <div class="field" data-prop="text"><span>Across</span><div class="pills"><button type="button" class="pill" data-obj-pick="align" value="start" aria-label="Text left" title="Text left" data-icon="tx-left"></button><button type="button" class="pill" data-obj-pick="align" value="middle" aria-label="Text centred" title="Text centred" data-icon="tx-centre"></button><button type="button" class="pill" data-obj-pick="align" value="end" aria-label="Text right" title="Text right" data-icon="tx-right"></button></div></div>
          <div class="field" data-prop="text"><span>Up and down</span><div class="pills"><button type="button" class="pill" data-obj-pick="valign" value="top" aria-label="Text at the top" title="Text at the top" data-icon="tx-top"></button><button type="button" class="pill" data-obj-pick="valign" value="middle" aria-label="Text in the middle" title="Text in the middle" data-icon="tx-middle"></button><button type="button" class="pill" data-obj-pick="valign" value="bottom" aria-label="Text at the bottom" title="Text at the bottom" data-icon="tx-bottom"></button></div></div>
          <label class="field" data-prop="text"><span>Wrap</span><select data-obj-set="wrap"><option value="word">At a word</option><option value="anywhere">Anywhere</option><option value="none">Not</option></select></label>
          <label class="field" data-prop="text"><span>Line spacing</span><input type="number" data-obj-set="spacing" min="0.5" max="4" step="0.1"><small>lines</small></label>
          <div class="field" data-prop="text"><span>Fit</span><div class="checks"><label><input type="checkbox" data-obj-set="shrink"> Auto-shrink</label></div></div>
          <label class="field" data-prop="code"><span>Code</span><select data-obj-kind><option value="qr">QR code</option><option value="code128">Barcode (Code 128)</option><option value="ean13">Barcode (EAN-13)</option></select></label>
          <label class="field" data-prop="code"><span>What it encodes</span><input data-obj-data maxlength="400" autocomplete="off"></label>
          <label class="field" data-prop="line box ellipse"><span>Line width</span><input type="number" data-obj-sw min="1" max="50"><small>dots</small></label>
        </div>
        <p class="hint">Click an object in the preview to select it, Shift-click for more; drag it or its handles. Arrow keys move it a dot, with Shift a millimetre; Delete removes it.</p>
        <p class="visually-hidden" data-announce aria-live="polite"></p>
      </div>
      <svg class="overlay" data-overlay hidden preserveAspectRatio="none" aria-label="The objects on the label"></svg>
      <div data-for="tape brother">
        <h4>Preview</h4>
        <div class="preview-wrap"><canvas data-tape-preview aria-label="The label as it will print"></canvas></div>
        <p class="preview-note" data-preview-note></p>
      </div>
      <div class="lw-print"><label data-for="page" hidden><span>Copies</span><input type="number" data-copies min="1" max="50" value="1"></label><span class="fw"><button class="btn primary" type="button" data-print data-icon="print">Print</button></span><span data-print-status role="status"></span></div>
      <details class="svg-source" data-for="tape brother"><summary>The label's SVG</summary><pre data-svg></pre></details>
    </div>
    <div class="stack">
      <div class="card">
        <div class="card-head"><div><h3>Printer</h3><p class="card-sub">The label is made for its tape or roll</p></div></div>
        <label class="field"><span>Label printer</span><select data-printer>{options}</select></label>
        <dl>
          <dt>State</dt><dd data-live="state" data-printer-state>–</dd>
          <dt>Loaded</dt><dd data-printer-loaded>–</dd>
          <dt>Job</dt><dd data-printer-job>–</dd>
        </dl>
        <p class="hint"><a data-printer-link href="../machines">The printer's page</a>: change the tape or roll loaded there.</p>
      </div>
      <div class="card merge">
        <div class="card-head"><div><h3>Labels from a list</h3><p class="card-sub">One label per row: <code>${{name}}</code> in a text or code is the row's field, <code>${{name:=default}}</code> when it is empty, <code>${{#}}</code> the counter</p></div></div>
        <label class="field"><span>List</span><select data-merge-source>
          <option value="none">None: one label</option>
          <option value="spools">Spools</option>
          <option value="materials">Materials in stock</option>
          <option value="locations">Locations</option>
          <option value="csv">CSV or TSV</option>
        </select><small data-merge-note role="status"></small></label>
        <div data-merge-for="csv" hidden>
          <label class="field"><span>The list</span><textarea data-csv-text rows="4" placeholder="name,code&#10;PLA Black,1001"></textarea></label>
          <div class="merge-row">
            <label class="field"><span>Between fields</span><select data-csv-sep><option value=",">Comma</option><option value="tab">Tab</option><option value=";">Semicolon</option><option value=":">Colon</option></select></label>
            <div class="checks"><label><input type="checkbox" data-csv-header checked> First line names the fields</label></div>
          </div>
          <label class="field"><span>Or a file</span><input type="file" accept=".csv,.tsv,.txt,text/csv,text/tab-separated-values,text/plain" data-csv-file></label>
        </div>
        <div data-merge-rows hidden>
          <div class="merge-row">
            <label class="field"><span>Field</span><select data-merge-field></select></label>
            <span class="fw"><button type="button" class="btn ghost" data-merge-insert>Insert at the cursor</button></span>
          </div>
          <div class="merge-row">
            <label class="field"><span>Counter starts at</span><input type="number" data-counter-start value="1"></label>
            <label class="field"><span>Counter step</span><input type="number" data-counter-step value="1"></label>
          </div>
          <div class="merge-table" data-merge-table></div>
          <div class="merge-row"><button type="button" class="btn ghost" data-merge-prev aria-label="Previous label">←</button><span data-merge-at aria-live="polite"></span><button type="button" class="btn ghost" data-merge-next aria-label="Next label">→</button></div>
          <div class="merge-row"><span class="fw"><button class="btn primary" type="button" data-merge-print data-icon="print">Print 0 labels</button></span><span data-merge-status role="status"></span></div>
        </div>
      </div>
    </div>
  </div>"##
        )
    };
    let printers = serde_json::Value::from(printers)
        .to_string()
        // Safe inside a <script> element.
        .replace('<', "\\u003c");
    Html(format!(
        r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Label · Maker Connect</title>
<link rel="icon" href="../logo.svg" type="image/svg+xml">
<style>
{STYLE}{MACHINE_STYLE}{LABEL_STYLE}{LABELWRITER_STYLE}</style>
</head>
<body>
{header}
<main id="main" tabindex="-1" class="wide">
  <div class="page-head">
    <div><h2>Label</h2><p class="subtitle"><a href="../prepare">Prepare</a> · drawn at the size of the tape or roll loaded in the printer chosen</p></div>
  </div>
  {body}
</main>
<script type="application/json" id="printers">{printers}</script>
<script>
{LABEL_SCRIPT}</script>
</body>
</html>"##,
        header = header(&space, "../", "prepare"),
    ))
    .into_response()
}

#[cfg(test)]
mod tests {
    /// #6: Print in the one editor sends, for each kind of printer, what that printer's own page
    /// sent before: the old pages' lines (`label.js:311-319`, `labelwriter.js:324-333` at 6d4c315)
    /// run here verbatim beside `labelPrintRequest`, on the same inputs. Needs `node`; skipped
    /// without it (ponytail: a JS engine in the tests would run it everywhere).
    #[test]
    fn print_sends_what_the_printer_pages_sent() {
        const CHECK: &str = r#"
const old = {
  tape(ID, text) {
    const first = text.split("\n")[0].trim().toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "").slice(0, 40);
    const name = `label-${first || "drawing"}.png`;
    return { upload: `../api/files?name=${encodeURIComponent(name)}`, print: new URLSearchParams({ machine: ID }).toString() };
  },
  page(ID, text, copies) {
    const first = text.split("\n")[0].trim().toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "").slice(0, 40);
    const name = `label-${first || "page"}.png`;
    const n = Math.min(50, Math.max(1, parseInt(copies, 10) || 1));
    return { upload: `../api/files?name=${encodeURIComponent(name)}`, print: new URLSearchParams({ machine: ID, copies: String(n) }).toString() };
  },
};
const texts = ["Maker Connect", "", "  PLA Black \n 1 kg", "Ünïcödé & <x>", "a".repeat(80), "---", "\nsecond"];
const copies = ["1", "3", "0", "-2", "99", "", "abc", "2.7"];
let n = 0;
for (const text of texts) for (const c of copies) for (const id of ["m1", "a b&c"]) {
  for (const [mode, kind] of [["tape", "tape"], ["brother", "tape"], ["page", "page"]]) {
    const got = labelPrintRequest(mode, id, text, c);
    const want = old[kind](id, text, c);
    const same = got.upload === want.upload && new URLSearchParams(got.print).toString() === want.print;
    if (!same) { console.log(JSON.stringify({ mode, text, c, got, want })); process.exit(1); }
    n++;
  }
}
console.log(n);
"#;
        let script = format!("{}\n{CHECK}", include_str!("../label.js"));
        let Ok(out) = std::process::Command::new("node")
            .args(["-e", &script])
            .output()
        else {
            eprintln!("not checked: no node");
            return;
        };
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "{said}{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(said.trim(), "336", "every case compared");
    }

    /// #6 step 4: fields filled per row, and a CSV read with and without its header line.
    #[test]
    fn merge_fills_fields_per_row() {
        const CHECK: &str = r#"
const assert = require("assert");
const row = { name: "PLA Black", id: "7", empty: "" };
assert.equal(labelFields("${name} #${id} ${empty:=none} ${gone:=?} ${#}", row, 3), "PLA Black #7 none ? 3");
assert.equal(labelFields("${name}", null, 1), "${name}");
const csv = labelRecords('name,code\r\n"Black, matte",1\n\n"say ""hi""",2\n', ",", true);
assert.deepEqual(csv.keys, ["name", "code"]);
assert.deepEqual(csv.rows, [{ name: "Black, matte", code: "1" }, { name: 'say "hi"', code: "2" }]);
const tsv = labelRecords("a\tb\nc", "\t", false);
assert.deepEqual(tsv.rows, [{ 1: "a", 2: "b" }, { 1: "c", 2: "" }]);
console.log("ok");
"#;
        let script = format!("{}\n{CHECK}", include_str!("../label.js"));
        let Ok(out) = std::process::Command::new("node")
            .args(["-e", &script])
            .output()
        else {
            eprintln!("not checked: no node");
            return;
        };
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
