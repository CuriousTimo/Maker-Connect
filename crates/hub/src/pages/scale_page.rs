//! A scale's page (`dymo.m-scale`, `docs/design/prusa-sdk-extension.md` part 8): its weight, live,
//! and nothing else (owner, 2026-12-02: "het is een weegschaal die gewicht weergeeft. meer niet").
//! The Machine tab as every machine's (owner, 2026-12-02: "machine tab had moeten blijven").

use crate::machine_page;
use crate::store::Machine;
use crate::{STYLE, escape};

const MACHINE_STYLE: &str = include_str!("../machine.css");

pub fn render(space: &str, machine: &Machine, move_to: &[(String, String)]) -> String {
    let (state, state_class) = machine_page::shown_state(machine);
    let weight = machine
        .telemetry
        .as_ref()
        .filter(|_| machine.online)
        .and_then(|t| t.scale.as_ref())
        .map_or("–".to_owned(), machine_page::scale_line);
    format!(
        r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{name} · Maker Connect</title>
<link rel="icon" href="../logo.svg" type="image/svg+xml">
<style>
{STYLE}{MACHINE_STYLE}
.weight {{ font-size: clamp(2.5rem, 10vw, 5rem); font-weight: 700; font-variant-numeric: tabular-nums; text-align: center; margin: 32px 0; }}
</style>
</head>
<body>
{header}
<main id="main" tabindex="-1" class="wide" data-id="{id}">
  <p class="crumbs"><a href="../machines">Machines</a> › {name}</p>
  <div class="title">
    <h2>{name}</h2>
    <span class="state {state_class}" data-live="state">{state}</span>
  </div>
  <p class="subtitle">{model} · {link}</p>
  <nav class="tabs" role="tablist">
    <a href="#now" role="tab">Now</a>
    <a href="#settings" role="tab">Machine</a>
  </nav>
  <section class="tab" id="now" role="tabpanel">
    <div class="card"><p class="weight" data-live="scale" aria-live="polite">{weight}</p></div>
  </section>
  <section class="tab" id="settings" role="tabpanel" hidden>
{settings}
  </section>
</main>
<script>
{SCRIPT}</script>
</body>
</html>
"##,
        name = escape(&machine.name),
        header = crate::header(space, "../", "machines"),
        id = escape(&machine.id),
        state = escape(&state),
        state_class = escape(&state_class),
        weight = escape(&weight),
        model = escape(
            machine
                .profile
                .as_deref()
                .and_then(crate::profiles::find)
                .map_or("Scale".to_owned(), |p| format!("{} {}", p.brand, p.model))
                .as_str()
        ),
        link = escape(machine_page::link_label(machine)),
        settings = machine_page::settings(machine, move_to, false),
    )
}

/// The tabs as the power supply's page; the weight from the machines' stream, as `scale_line`.
const SCRIPT: &str = r##"(() => {
  const ID = document.querySelector("main").dataset.id;
  const TABS = ["now", "settings"];
  function show() {
    const id = TABS.includes(location.hash.slice(1)) ? location.hash.slice(1) : "now";
    for (const tab of document.querySelectorAll(".tab")) tab.hidden = tab.id !== id;
    for (const a of document.querySelectorAll(".tabs a")) a.setAttribute("aria-selected", a.hash === "#" + id);
  }
  for (const a of document.querySelectorAll(".tabs a")) a.addEventListener("click", (event) => {
    event.preventDefault();
    history.replaceState(null, "", a.hash);
    show();
  });
  addEventListener("hashchange", show);
  show();
  const out = document.querySelector('[data-live="scale"]');
  const stream = new EventSource("../api/machines/stream");
  stream.onmessage = (event) => {
    const machine = JSON.parse(event.data).find((m) => m.id === ID);
    if (!machine) return;
    if (typeof showState === "function") showState(machine);
    const s = machine.online && machine.telemetry ? machine.telemetry.scale : null;
    out.textContent = s ? [s.status_text, `${s.weight} ${s.unit_name}`].filter(Boolean).join(" · ") : "–";
  };
})();
"##;

#[cfg(test)]
mod tests {
    use super::*;

    /// The weight and the Machine tab; none of a printer's sections (owner, 2026-12-02).
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    async fn a_scale_shows_its_weight_only(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let (space, id, token) = store
            .register_test_machine("Postal", maker_connect_protocol::MachineKind::Scale)
            .await;
        let telemetry = maker_connect_protocol::Telemetry {
            scale: Some(maker_connect_protocol::ScaleReading {
                status: 4,
                status_text: String::new(),
                unit: 2,
                unit_name: "g".into(),
                exponent: 0,
                raw: 1324,
                weight: 1324.0,
            }),
            ..Default::default()
        };
        store.report(&token, &telemetry).await.unwrap();
        let machine = store.machine(space, &id).await.unwrap().unwrap();
        let page = render("Space", &machine, &[]);
        assert!(page.contains(">1324 g</p>"), "{page}");
        for absent in ["Controls", "Queue on", "Terminal", "USB stick"] {
            // The page's own part: the header's menu has "Queue and farm".
            let main = page
                .split("<main")
                .nth(1)
                .unwrap()
                .split("</main>")
                .next()
                .unwrap();
            assert!(!main.contains(absent), "{absent}");
        }
    }
}
