//! A bench power supply's page (`riden.rd6006`, `docs/design/prusa-sdk-extension.md` part 11), as
//! the owner's mockup (`docs/design/ui/mockups/power-supply.html`): the live voltage, current and
//! power, a graph of V and A, and the three settings part 11 carries (voltage, current limit,
//! output). Ours, UI only: the values are the agent's telemetry as it sends them; the graph keeps
//! the samples this page has seen (no history at the hub yet), windows as riden-dongle's.

use crate::machine_page;
use crate::store::Machine;
use crate::{STYLE, escape};
use maker_connect_protocol::PsuReading;

const MACHINE_STYLE: &str = include_str!("../machine.css");

/// Part 11's `protection` register as sent: `0x0010`, 0 none, 1 OVP, 2 OCP, 3 OTP.
fn protection(p: &PsuReading) -> &'static str {
    match p.protection {
        0 => "none",
        1 => "OVP",
        2 => "OCP",
        3 => "OTP",
        _ => "unknown",
    }
}

/// `0x0011` as sent: 0 CV, 1 CC.
fn mode(p: &PsuReading) -> &'static str {
    match p.output_mode {
        0 => "CV",
        1 => "CC",
        _ => "unknown",
    }
}

pub fn render(
    space: &str,
    machine: &Machine,
    may_operate: bool,
    move_to: &[(String, String)],
) -> String {
    let (state, state_class) = machine_page::shown_state(machine);
    let psu = machine
        .telemetry
        .as_ref()
        .filter(|_| machine.online)
        .and_then(|t| t.psu.as_ref());
    let num = |f: fn(&PsuReading) -> f64, places: usize| {
        psu.map_or("–".to_owned(), |p| format!("{:.*}", places, f(p)))
    };
    let opt = |f: fn(&PsuReading) -> Option<f64>, places: usize| {
        psu.and_then(f)
            .map_or("–".to_owned(), |v| format!("{v:.places$}"))
    };
    let id = escape(&machine.id);
    let controls = if may_operate {
        format!(
            r#"<form method="post" action="{id}/command" data-async data-done="Voltage sent" class="psu-field"><input type="hidden" name="action" value="psu-voltage"><label for="psu-v">Voltage (V)</label><div class="psu-in"><input id="psu-v" type="number" name="value" inputmode="decimal" min="0" max="60" step="0.01" value="{vs}" required><button>Set</button></div></form>
<form method="post" action="{id}/command" data-async data-done="Current limit sent" class="psu-field"><input type="hidden" name="action" value="psu-current"><label for="psu-a">Current limit (A)</label><div class="psu-in"><input id="psu-a" type="number" name="value" inputmode="decimal" min="0" max="6" step="0.001" value="{cs}" required><button>Set</button></div></form>
<form method="post" action="{id}/command" data-async data-done="OVP sent" class="psu-field"><input type="hidden" name="action" value="psu-ovp"><label for="psu-ovp">Over-voltage protection, OVP (V)</label><div class="psu-in"><input id="psu-ovp" type="number" name="value" inputmode="decimal" min="0" max="60" step="0.01" value="{ovp}" required><button>Set</button></div></form>
<form method="post" action="{id}/command" data-async data-done="OCP sent" class="psu-field"><input type="hidden" name="action" value="psu-ocp"><label for="psu-ocp">Over-current protection, OCP (A)</label><div class="psu-in"><input id="psu-ocp" type="number" name="value" inputmode="decimal" min="0" max="6" step="0.001" value="{ocp}" required><button>Set</button></div></form>
<div class="psu-row">
<form method="post" action="{id}/command" data-async data-done="Output on sent" data-confirm="Switch the output on? It puts the set voltage, limited to the set current, on whatever is connected." data-confirm-ok="Output on" data-confirm-danger data-psu-on><input type="hidden" name="action" value="psu-on"><button>Output on</button></form>
<form method="post" action="{id}/command" data-async data-done="Output off sent"><input type="hidden" name="action" value="psu-off"><button class="ghost">Output off</button></form>
</div>
<p class="hint">0–60 V, 0–6 A. OVP and OCP are the supply's M0 preset; a preset chosen on the supply itself is not shown here. The supply's own buttons still work.</p>"#,
            vs = num(|p| p.voltage_set, 2).replace('–', ""),
            cs = num(|p| p.current_set, 3).replace('–', ""),
            ovp = opt(|p| p.over_voltage_protection, 2).replace('–', ""),
            ocp = opt(|p| p.over_current_protection, 3).replace('–', ""),
        )
    } else {
        r#"<p class="hint">Setting this supply takes 'operate' on it.</p>"#.to_owned()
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
{STYLE}{MACHINE_STYLE}
.psu {{ display: grid; gap: 16px; grid-template-columns: minmax(0, 1fr) 340px; align-items: start; }}
.psu > .card {{ margin: 0; }}
@media (max-width: 899px) {{ .psu {{ grid-template-columns: minmax(0, 1fr); }} }}
.psu-big {{ display: grid; grid-template-columns: repeat(3, 1fr); gap: 8px; margin-bottom: 8px; }}
.psu-big b {{ display: block; font-size: 1.35rem; font-variant-numeric: tabular-nums; line-height: 1.2; white-space: nowrap; }}
.psu-big > div > span {{ font-size: .8rem; color: var(--muted); }}
.psu dl {{ display: grid; grid-template-columns: auto 1fr; gap: 6px 16px; margin: 12px 0; }}
.psu dt {{ color: var(--muted); }}
.psu dd {{ margin: 0; font-variant-numeric: tabular-nums; }}
.psu hr {{ border: 0; border-top: 1px solid var(--line); margin: 16px 0; }}
.psu-field {{ display: grid; gap: 4px; margin: 8px 0; }}
.psu-field label {{ color: var(--muted); font-size: 13px; font-weight: 600; }}
.psu-in {{ display: flex; gap: 8px; align-items: stretch; }}
.psu-in button {{ min-width: 64px; }}
.psu-in input {{ flex: 1; min-width: 0; }}
.psu-row form {{ flex: 1; }}
.psu-row form button {{ width: 100%; height: 100%; }}
.psu [data-psu-on] button {{ background: transparent; color: var(--ink); border: 1px solid var(--line); }}
.psu[data-on] [data-psu-on] button {{ background: var(--st-wait); border-color: var(--st-wait); color: #fff; }}
.psu-row {{ display: flex; gap: 8px; margin: 12px 0 8px; }}
.psu-win {{ display: flex; gap: 4px; }}
.psu-win button[aria-pressed="true"] {{ font-weight: 700; }}
.psu svg {{ width: 100%; height: auto; display: block; touch-action: none; }}
.psu .swatch {{ display: inline-block; width: 10px; height: 10px; border-radius: 2px; vertical-align: middle; }}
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
  <p class="subtitle">Riden RD6006 · {link}</p>
  <nav class="tabs" role="tablist">
    <a href="#now" role="tab">Now</a>
    <a href="#settings" role="tab">Machine</a>
  </nav>
  <section class="tab" id="now" role="tabpanel">
  <div class="psu"{on}>
    <div class="card">
      <div class="card-head"><div><h3>Voltage and current</h3><p class="card-sub" data-psu-at>The samples since this page opened, one a second</p></div>
        <div class="psu-win" role="group" aria-label="Window"><button type="button" class="ghost" data-win="0" aria-pressed="true">All</button><button type="button" class="ghost" data-win="3600" aria-pressed="false">1h</button><button type="button" class="ghost" data-win="300" aria-pressed="false">5m</button><button type="button" class="ghost" data-win="30" aria-pressed="false">30s</button></div></div>
      <svg data-psu-graph viewBox="0 0 640 260" role="img" aria-label="Voltage and current"></svg>
      <p class="hint"><span class="swatch" style="background: var(--accent, #2f6fde)"></span> V (left) &nbsp;<span class="swatch" style="background: #d98b00"></span> A (right) · move over the graph for the values at a moment</p>
    </div>
    <div class="card">
      <div class="psu-big">
        <div><span>Voltage</span><b><span data-live="voltage_out">{vo}</span> V</b></div>
        <div><span>Current</span><b><span data-live="current_out">{co}</span> A</b></div>
        <div><span>Power</span><b><span data-live="power_out">{po}</span> W</b></div>
      </div>
      <dl>
        <dt>Output</dt><dd data-live="output">{output}</dd>
        <dt>Mode</dt><dd data-live="mode">{mode}</dd>
        <dt>Protection</dt><dd data-live="protection">{prot}</dd>
        <dt>Set</dt><dd><span data-live="voltage_set">{vs}</span> V · <span data-live="current_set">{cs}</span> A</dd>
        <dt>OVP · OCP</dt><dd><span data-live="ovp">{ovp}</span> V · <span data-live="ocp">{ocp}</span> A</dd>
        <dt>Input</dt><dd><span data-live="voltage_in">{vi}</span> V</dd>
      </dl>
      <hr>
      {controls}
    </div>
  </div>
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
        state = escape(&state),
        state_class = escape(&state_class),
        link = escape(machine_page::link_label(machine)),
        vo = num(|p| p.voltage_out, 2),
        co = num(|p| p.current_out, 3),
        po = num(|p| p.power_out, 2),
        vs = num(|p| p.voltage_set, 2),
        cs = num(|p| p.current_set, 3),
        vi = num(|p| p.voltage_in, 2),
        ovp = opt(|p| p.over_voltage_protection, 2),
        ocp = opt(|p| p.over_current_protection, 3),
        output = psu.map_or("–", |p| if p.output_on { "on" } else { "off" }),
        on = if psu.is_some_and(|p| p.output_on) {
            " data-on"
        } else {
            ""
        },
        mode = psu.map_or("–", mode),
        prot = psu.map_or("–", protection),
        settings = machine_page::settings(machine, move_to, false),
    )
}

/// The page's script: the live values from the machines' stream, and the graph of what it saw.
const SCRIPT: &str = r##"(() => {
  const ID = document.querySelector("main").dataset.id;
  // Tabs as label.js's.
  const TABS = ["now", "settings"];
  function show() {
    const id = TABS.includes(location.hash.slice(1)) ? location.hash.slice(1) : "now";
    for (const tab of document.querySelectorAll(".tab")) tab.hidden = tab.id !== id;
    for (const a of document.querySelectorAll(".tabs a")) a.setAttribute("aria-selected", a.hash === "#" + id);
    scrollTo(0, 0);
  }
  for (const a of document.querySelectorAll(".tabs a")) a.addEventListener("click", (event) => {
    event.preventDefault();
    history.replaceState(null, "", a.hash);
    show();
  });
  addEventListener("hashchange", show);
  show();
  const svg = document.querySelector("[data-psu-graph]"), at = document.querySelector("[data-psu-at]");
  const W = 640, H = 260, L = 48, R = 56, T = 10, B = 24;
  const samples = []; // {t: ms, v, i}
  let win = 0, last = 0;
  const set = (key, value) => { for (const el of document.querySelectorAll(`[data-live="${key}"]`)) el.textContent = value; };
  const PROT = ["none", "OVP", "OCP", "OTP"], MODE = ["CV", "CC"];
  // Four steps of whole display units (0.01 V, 0.001 A), so no two labels read the same.
  function nice(lo, hi, unit) { const step = Math.max(unit, Math.ceil((hi - lo) * 1.2 / 4 / unit) * unit); const a = Math.max(0, Math.round(((lo + hi) / 2 - 2 * step) / unit) * unit); return [a, a + 4 * step]; }
  function draw() {
    const now = Date.now();
    const s = win ? samples.filter((p) => now - p.t <= win * 1000) : samples;
    if (s.length < 2) { svg.innerHTML = `<text x="${W / 2}" y="${H / 2}" text-anchor="middle" font-size="13" fill="currentColor" opacity=".6">Waiting for samples…</text>`; return; }
    // A window spans its whole time up to now, also before the page has seen that much.
    const t0 = win ? now - win * 1000 : s[0].t, t1 = win ? now : s[s.length - 1].t || t0 + 1;
    const [v0, v1] = nice(Math.min(...s.map((p) => p.v)), Math.max(...s.map((p) => p.v)), 0.01);
    const [i0, i1] = nice(Math.min(...s.map((p) => p.i)), Math.max(...s.map((p) => p.i)), 0.001);
    const x = (t) => L + (W - L - R) * (t - t0) / Math.max(1, t1 - t0);
    const yv = (v) => T + (H - T - B) * (1 - (v - v0) / (v1 - v0));
    const yi = (i) => T + (H - T - B) * (1 - (i - i0) / (i1 - i0));
    let g = "";
    for (let q = 0; q <= 4; q++) {
      const y = T + (H - T - B) * q / 4;
      g += `<line x1="${L}" x2="${W - R}" y1="${y}" y2="${y}" stroke="currentColor" opacity=".15"/>`;
      g += `<text x="${L - 6}" y="${y + 4}" text-anchor="end" font-size="11" fill="currentColor">${(v1 - (v1 - v0) * q / 4).toFixed(2)}</text>`;
      g += `<text x="${W - R + 6}" y="${y + 4}" font-size="11" fill="currentColor" opacity=".7">${(i1 - (i1 - i0) * q / 4).toFixed(3)}</text>`;
    }
    const fmt = (sec) => (sec >= 120 ? Math.round(sec / 60) + " min" : Math.round(sec) + " s");
    for (let q = 0; q <= 6; q++) {
      const vx = L + (W - L - R) * q / 6;
      g += `<line x1="${vx}" x2="${vx}" y1="${T}" y2="${H - B}" stroke="currentColor" opacity=".15"/>`;
      if (q > 0 && q < 6) g += `<text x="${vx}" y="${H - 6}" text-anchor="middle" font-size="11" fill="currentColor" opacity=".7">${fmt((now - (t0 + (t1 - t0) * q / 6)) / 1000)}</text>`;
    }
    const ago = Math.round((now - t0) / 1000);
    g += `<text x="${L}" y="${H - 6}" font-size="11" fill="currentColor" opacity=".7">${ago >= 120 ? Math.round(ago / 60) + " min" : ago + " s"} ago</text><text x="${W - R}" y="${H - 6}" text-anchor="end" font-size="11" fill="currentColor" opacity=".7">now</text>`;
    g += `<polyline fill="none" stroke="var(--accent, #2f6fde)" stroke-width="2" points="${s.map((p) => `${x(p.t).toFixed(1)},${yv(p.v).toFixed(1)}`).join(" ")}"/>`;
    g += `<polyline fill="none" stroke="#d98b00" stroke-width="2" points="${s.map((p) => `${x(p.t).toFixed(1)},${yi(p.i).toFixed(1)}`).join(" ")}"/>`;
    g += `<line data-cur y1="${T}" y2="${H - B}" stroke="currentColor" stroke-dasharray="3 3" visibility="hidden"/>`;
    svg.innerHTML = g;
    svg.onpointermove = (e) => {
      const r = svg.getBoundingClientRect(), px = (e.clientX - r.left) * W / r.width;
      const want = t0 + (px - L) / (W - L - R) * (t1 - t0);
      const p = s.reduce((a, b) => (Math.abs(b.t - want) < Math.abs(a.t - want) ? b : a));
      const c = svg.querySelector("[data-cur]"); c.setAttribute("x1", x(p.t)); c.setAttribute("x2", x(p.t)); c.setAttribute("visibility", "visible");
      at.textContent = `${p.v.toFixed(2)} V · ${p.i.toFixed(3)} A · ${(p.v * p.i).toFixed(2)} W · ${Math.round((now - p.t) / 1000)} s ago`;
    };
  }
  setInterval(() => { if (win) draw(); }, 1000);
  for (const b of document.querySelectorAll("[data-win]")) b.addEventListener("click", () => {
    for (const o of document.querySelectorAll("[data-win]")) o.setAttribute("aria-pressed", o === b);
    win = +b.dataset.win; draw();
  });
  const stream = new EventSource("../api/machines/stream");
  stream.onmessage = (event) => {
    const machine = JSON.parse(event.data).find((m) => m.id === ID);
    if (!machine) return;
    if (typeof showState === "function") showState(machine);
    const p = machine.online && machine.telemetry ? machine.telemetry.psu : null;
    if (!p) { for (const k of ["voltage_out", "current_out", "power_out", "output", "mode", "protection", "voltage_set", "current_set", "voltage_in", "ovp", "ocp"]) set(k, "–"); document.querySelector(".psu").removeAttribute("data-on"); return; }
    set("voltage_out", p.voltage_out.toFixed(2)); set("current_out", p.current_out.toFixed(3)); set("power_out", p.power_out.toFixed(2));
    set("voltage_set", p.voltage_set.toFixed(2)); set("current_set", p.current_set.toFixed(3)); set("voltage_in", p.voltage_in.toFixed(2));
    set("ovp", p.over_voltage_protection == null ? "–" : p.over_voltage_protection.toFixed(2)); set("ocp", p.over_current_protection == null ? "–" : p.over_current_protection.toFixed(3));
    document.querySelector(".psu").toggleAttribute("data-on", p.output_on);
    set("output", p.output_on ? "on" : "off"); set("mode", MODE[p.output_mode] ?? "unknown"); set("protection", PROT[p.protection] ?? "unknown");
    // One sample a second at most: the agent's pace (part 11, question 3).
    const t = Date.now();
    if (t - last >= 900) { samples.push({ t, v: p.voltage_out, i: p.current_out }); last = t; if (samples.length > 7200) samples.shift(); draw(); }
  };
  draw();
})();
"##;

#[cfg(test)]
mod tests {
    use super::*;

    fn psu(protection: u16, output_mode: u16) -> PsuReading {
        PsuReading {
            voltage_set: 5.0,
            current_set: 3.0,
            voltage_out: 4.99,
            current_out: 0.412,
            power_out: 2.05,
            voltage_in: 24.1,
            output_on: true,
            output_mode,
            protection,
            over_voltage_protection: Some(6.2),
            over_current_protection: Some(3.1),
        }
    }

    /// The registers as part 11 names their values; any other value is "unknown", not a guess.
    #[test]
    fn protection_and_mode_as_part_11_names_them() {
        let names: Vec<_> = (0..5).map(|n| protection(&psu(n, 0))).collect();
        assert_eq!(names, ["none", "OVP", "OCP", "OTP", "unknown"]);
        let modes: Vec<_> = (0..3).map(|n| mode(&psu(0, n))).collect();
        assert_eq!(modes, ["CV", "CC", "unknown"]);
    }
}
