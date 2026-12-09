//! A cell tester's page (`megacell.charger`, `docs/design/prusa-sdk-extension.md` part 12), as the
//! owner's mockup (`docs/design/ui/mockups/cell-charger.html`): the counts as megacnc's pills, the
//! slot table as megacnc's (`device-slots.html`), the chosen slot's values and a graph of V, mA and
//! °C. Ours, UI only: the values as the agent sends them (ESR Ω shown in mΩ, runtime `AcL` in seconds as measured on MCCReg V1.0.2 (2026-11-29; `API_README.md:88` says hours), shown as hh:mm:ss; otherwise as
//! sent); the graph keeps the samples this page has seen. A capacity test started and stopped per slot (part 12's `SLOT_ACTION`, #295). Its measurements as kept by the hub (#296).

use crate::machine_page;
use crate::pages::measurement_page::CELLPRINT;
use crate::store::Machine;
use crate::{STYLE, escape};

const MACHINE_STYLE: &str = include_str!("../machine.css");

pub fn render(space: &str, machine: &Machine, move_to: &[(String, String)]) -> String {
    let (state, state_class) = machine_page::shown_state(machine);
    let cells = machine
        .telemetry
        .as_ref()
        .filter(|_| machine.online)
        .and_then(|t| t.cells.as_ref());
    // The first paint; the stream renders the same rows again each frame.
    // Inside `<script>` nothing is decoded: `<` as JSON's `\u003c`, so no `</script>` can end it.
    let json = cells
        .map_or("null".to_owned(), |c| {
            serde_json::to_string(c).unwrap_or_default()
        })
        .replace('<', "\\u003c");
    let firmware = machine
        .telemetry
        .as_ref()
        .and_then(|t| t.firmware.clone())
        .unwrap_or_default();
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
.mcc {{ display: grid; gap: 16px; grid-template-columns: minmax(0, 1fr) 320px; align-items: start; }}
.mcc > .card {{ margin: 0; }}
@media (max-width: 999px) {{ .mcc {{ grid-template-columns: minmax(0, 1fr); }} }}
.pills {{ display: flex; flex-wrap: wrap; gap: 8px; margin: 0 0 16px; }}
.pills span {{ border: 1px solid var(--line); border-radius: 999px; padding: 2px 10px; font-size: 13px; }}
.pills b {{ font-variant-numeric: tabular-nums; }}
.slots-wrap {{ max-height: 62vh; overflow: auto; }}
.slots {{ width: 100%; border-collapse: collapse; font-size: 13px; font-variant-numeric: tabular-nums; }}
.slots th, .slots td {{ padding: 4px 6px; text-align: right; white-space: nowrap; border-bottom: 1px solid var(--line); }}
.slots th:nth-child(-n+2), .slots td:nth-child(-n+2) {{ text-align: left; }}
.slots th {{ position: sticky; top: 0; background: var(--card, var(--bg)); color: var(--muted); font-weight: 600; }}
.slots tbody tr {{ cursor: pointer; }}
.slots tbody tr[aria-selected="true"] {{ background: color-mix(in srgb, var(--accent, #2f6fde) 14%, transparent); }}
.slots tr[data-empty] td {{ color: var(--muted); }}
.card .actions {{ display: flex; gap: var(--s-2); flex-wrap: wrap; margin-top: var(--s-3); }}
.mcc-big {{ display: grid; grid-template-columns: repeat(3, 1fr); gap: 8px; }}
.mcc-big b {{ display: block; font-size: 1.35rem; font-variant-numeric: tabular-nums; line-height: 1.2; white-space: nowrap; }}
.mcc-big > div > span {{ font-size: .8rem; color: var(--muted); }}
.mcc dl {{ display: grid; grid-template-columns: auto 1fr; gap: 6px 16px; margin: 12px 0 0; }}
.mcc dt {{ color: var(--muted); }}
.mcc dd {{ margin: 0; font-variant-numeric: tabular-nums; }}
.mcc svg {{ width: 100%; height: auto; display: block; margin-top: 8px; }}
.mcc .g {{ margin: 12px 0 0; }}
.mcc .g figcaption {{ font-size: .8rem; color: var(--muted); }}
.mcc .g figcaption span {{ float: right; font-variant-numeric: tabular-nums; }}
.mhead {{ display: flex; flex-wrap: wrap; gap: 8px; align-items: center; justify-content: space-between; }}
.mhead h3 {{ margin: 0; }}
.mprint {{ display: flex; gap: 8px; flex-wrap: wrap; }}
.mlist label.pick {{ display: inline-flex; align-items: center; margin-right: 6px; }}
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
  <p class="subtitle">MegaCell Charger · <span data-fw>{firmware}</span> · {link}</p>
  <nav class="tabs" role="tablist">
    <a href="#now" role="tab">Now</a>
    <a href="#settings" role="tab">Machine</a>
  </nav>
  <section class="tab" id="now" role="tabpanel">
  <div class="pills" data-pills></div>
  <div class="mcc">
    <div class="card">
      <div class="slots-wrap">
      <table class="slots" aria-label="Slots">
        <thead><tr><th>#</th><th>State</th><th>V</th><th>mA</th><th>Cap mAh</th><th>Chg mAh</th><th>ESR mΩ</th><th>°C</th><th>Runtime</th><th>Cycles</th></tr></thead>
        <tbody data-rows></tbody>
      </table>
      </div>
      <p class="hint">Every 5 s, as the charger sends it.</p>
    </div>
    <div class="card">
      <h3 data-d-h>Slot 1</h3>
      <div class="mcc-big"><div><span>Voltage</span><b data-d-v>–</b></div><div><span>Current</span><b data-d-i>–</b></div><div><span>Temp</span><b data-d-t>–</b></div></div>
      <figure class="g"><figcaption>Voltage <span data-g-r="v"></span></figcaption><svg data-g="v" viewBox="0 0 320 90" role="img" aria-label="Voltage of the chosen slot"></svg></figure>
      <figure class="g"><figcaption>Current <span data-g-r="i"></span></figcaption><svg data-g="i" viewBox="0 0 320 90" role="img" aria-label="Current of the chosen slot"></svg></figure>
      <figure class="g"><figcaption>Temperature <span data-g-r="c"></span></figcaption><svg data-g="c" viewBox="0 0 320 90" role="img" aria-label="Temperature of the chosen slot"></svg></figure>
      <p class="hint">The slot's running measurement, as the hub keeps it; otherwise the samples since this page opened.</p>
      <dl data-d-kv></dl>
      <div class="actions">
        <form method="post" action="{id}/command" data-async data-done="Capacity test sent" data-confirm="Start a capacity test (mCap: charge, ESR, discharge) on this slot, with the profile set on the charger?" data-confirm-ok="Start test" data-slot-form><input type="hidden" name="action" value="cells-mcap"><input type="hidden" name="slot" value="1" data-slot><button>Start capacity test</button></form>
        <form method="post" action="{id}/command" data-async data-done="Stop sent" data-slot-form><input type="hidden" name="action" value="cells-stop"><input type="hidden" name="slot" value="1" data-slot><button class="ghost">Stop test</button></form>
      </div>
    </div>
  </div>
  <div class="card">
    <div class="mhead"><h3>Measurements</h3><span class="mprint"><button type="button" class="ghost" data-print-kind="sticker" disabled>Print stickers</button><button type="button" class="ghost" data-print-kind="receipt" disabled>Print receipts</button></span></div>
    <ul class="mlist" data-measurements><li class="muted">Loading…</li></ul>
    <p class="hint">Kept from when a slot starts until its cell is taken out; each as a report and a Battery Data Format file.</p>
  </div>
  </section>
  <section class="tab" id="settings" role="tabpanel" hidden>
{settings}
  </section>
</main>
<script type="application/json" id="cells">{json}</script>
<script>
{CELLPRINT}
</script>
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
        firmware = escape(&firmware),
        link = escape(machine_page::link_label(machine)),
        settings = machine_page::settings(machine, move_to, false),
    )
}

/// The page's script: the slots from the machines' stream, and the chosen slot's graph.
const SCRIPT: &str = r##"(() => {
  const ID = document.querySelector("main").dataset.id;
  const TABS = ["now", "settings"];
  function show() {
    const id = TABS.includes(location.hash.slice(1)) ? location.hash.slice(1) : "now";
    for (const tab of document.querySelectorAll(".tab")) tab.hidden = tab.id !== id;
    for (const a of document.querySelectorAll(".tabs a")) a.setAttribute("aria-selected", a.hash === "#" + id);
  }
  for (const a of document.querySelectorAll(".tabs a")) a.addEventListener("click", (event) => {
    event.preventDefault(); history.replaceState(null, "", a.hash); show();
  });
  addEventListener("hashchange", show);
  show();
  const $ = (s) => document.querySelector(s);
  const esc = (t) => String(t).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
  const rows = $("[data-rows]");
  let cells = JSON.parse($("#cells").textContent), chosen = 0;
  const seen = {}; // slot -> [{t, v, i, c}]
  let last = 0;
  // megacnc's pills (device-slots.html): counts by the charger's state name.
  const PILLS = [["Not Inserted", "Not Inserted"], ["Regular", "Regular Cell"], ["Low V", "LVC Cell"], ["Charging", "Started Charging"], ["Discharging", "Started Discharging"], ["Stored", "Stored"], ["Bad", "Bad Cell"]];
  const empty = (c) => c.StS === "Not Inserted";
  const n = (v, p) => (typeof v === "number" ? v.toFixed(p) : "–");
  // AcL: seconds (measured, journal megacell:0017), as hh:mm:ss.
  const hms = (v) => (typeof v === "number" ? [v / 3600 | 0, (v / 60 | 0) % 60, v % 60 | 0].map((x) => String(x).padStart(2, "0")).join(":") : "–");
  const or = (c, v) => (empty(c) ? "–" : v);
  function paint() {
    if (!cells) { rows.innerHTML = `<tr><td colspan="10">No reading from the charger.</td></tr>`; $("[data-pills]").innerHTML = ""; detail(); return; }
    $("[data-pills]").innerHTML = PILLS.map(([l, s]) => `<span><b>${cells.filter((c) => c.StS === s).length}</b>&nbsp;${l}</span>`).join("");
    rows.innerHTML = cells.map((c, k) => `<tr data-k="${k}" aria-selected="${k === chosen}"${empty(c) ? " data-empty" : ""}><td>${k + 1}</td><td>${esc(c.StS)}</td>` +
      `<td>${or(c, n(c.VlT, 2))}</td><td>${or(c, c.AmP)}</td><td>${or(c, n(c.CaP, 0))}</td><td>${or(c, n(c.CCa, 0))}</td><td>${or(c, n(c.esr * 1000, 0))}</td><td>${n(c.TmP, 1)}</td><td>${or(c, hms(c.AcL))}</td><td>${or(c, `${c.CoC}/${c.DiC}`)}</td></tr>`).join("");
    detail();
  }
  function detail() {
    const c = cells && cells[chosen];
    $("[data-d-h]").textContent = c ? `Slot ${chosen + 1} · ${c.StS}` : `Slot ${chosen + 1}`;
    for (const input of document.querySelectorAll("[data-slot]")) input.value = chosen + 1;
    $("[data-d-v]").textContent = c && !empty(c) ? `${n(c.VlT, 2)} V` : "–";
    $("[data-d-i]").textContent = c && !empty(c) ? `${c.AmP} mA` : "–";
    $("[data-d-t]").textContent = c ? `${n(c.TmP, 1)} °C` : "–";
    $("[data-d-kv]").innerHTML = c ? `<dt>Discharge cap</dt><dd>${n(c.CaP, 0)} mAh</dd><dt>Charge cap</dt><dd>${n(c.CCa, 0)} mAh</dd><dt>ESR</dt><dd>${n(c.esr * 1000, 0)} mΩ</dd><dt>Runtime</dt><dd>${hms(c.AcL)}</dd><dt>Cycles</dt><dd>${c.CoC} of ${c.DiC}</dd><dt>Max · store · min V</dt><dd>${n(c.MaV, 2)} · ${n(c.StV, 2)} · ${n(c.MiV, 2)}</dd>` : "";
    draw();
  }
  // One graph per value, each on its own scale: V, mA, °C.
  const G = [["v", "var(--accent, #2f6fde)", 2, " V"], ["i", "#d98b00", 0, " mA"], ["c", "var(--muted)", 1, " °C"]];
  function draw() {
    const s = seen[chosen] || [];
    const W = 320, H = 90, P = 6;
    for (const [k, color, p, unit] of G) {
      const svg = $(`[data-g="${k}"]`), range = $(`[data-g-r="${k}"]`);
      if (s.length < 2) { svg.innerHTML = `<text x="${W / 2}" y="${H / 2}" text-anchor="middle" font-size="12" fill="currentColor" opacity=".6">Waiting for samples…</text>`; range.textContent = ""; continue; }
      const t0 = s[0].t, t1 = s[s.length - 1].t;
      const x = (t) => P + (W - 2 * P) * (t - t0) / Math.max(1, t1 - t0);
      const vs = s.map((q) => q[k]), lo = Math.min(...vs), hi = Math.max(...vs), span = hi - lo || 1;
      const y = (v) => P + (H - 2 * P) * (1 - (v - lo) / span);
      let g = "";
      for (let q = 0; q <= 2; q++) { const yy = P + (H - 2 * P) * q / 2; g += `<line x1="${P}" x2="${W - P}" y1="${yy}" y2="${yy}" stroke="currentColor" opacity=".15"/>`; }
      svg.innerHTML = g + `<polyline fill="none" stroke="${color}" stroke-width="2" points="${s.map((q) => `${x(q.t).toFixed(1)},${y(q[k]).toFixed(1)}`).join(" ")}"/>`;
      range.textContent = `${n(lo, p)} – ${n(hi, p)}${unit}`;
    }
  }
  rows.addEventListener("click", (e) => { const tr = e.target.closest("tr[data-k]"); if (tr) { chosen = +tr.dataset.k; paint(); } });
  // The measurements the hub keeps (#296), newest first.
  const when = (t) => new Date(t * 1000).toLocaleString([], { dateStyle: "short", timeStyle: "short" });
  // A slot's running measurement, kept by the hub: its graph starts from there, not from when this page opened.
  const loaded = {};
  async function running(list) {
    for (const m of list) {
      if (m.ended || loaded[m.slot - 1] === m.id) continue;
      let d;
      try { d = await (await fetch(`../api/measurements/${m.id}/readings`)).json(); } catch { continue; }
      const k = m.slot - 1, from = d.t.length ? d.t[d.t.length - 1] * 1000 : 0;
      seen[k] = d.t.map((t, j) => ({ t: t * 1000, v: d.v[j], i: d.a[j] * 1000, c: d.c[j] })).concat((seen[k] || []).filter((q) => q.t > from));
      loaded[k] = m.id;
    }
    for (const k of Object.keys(loaded)) if (!list.some((m) => !m.ended && m.slot - 1 === +k)) { delete loaded[k]; seen[k] = []; }
    draw();
  }
  async function measurements() {
    let list;
    try { list = await (await fetch(`../api/machines/${encodeURIComponent(ID)}/measurements`)).json(); } catch { return; }
    running(list);
    for (const id of [...picked]) if (!list.some((m) => m.id === id)) picked.delete(id);
    $("[data-measurements]").innerHTML = list.length ? list.map((m) => `<li><label class="pick"><input type="checkbox" data-pick="${m.id}"${picked.has(m.id) ? " checked" : ""} aria-label="Measurement ${m.id}"></label><a href="../measurements/${m.id}">Slot ${m.slot} · ${m.cell ? "cell " + esc(m.cell) + " · " : ""}${esc(when(m.started))}</a> ${m.ended ? "" : '<span class="muted">running</span>'} · <a href="../measurements/${m.id}/bdf" download>.bdf.csv</a></li>`).join("") : '<li class="muted">None yet.</li>';
  }
  // Stickers and receipts of the ticked measurements (cellprint.js): two stickers a page on a
  // 2-up roll, in the order of the list.
  const picked = new Set();
  const printButtons = [...document.querySelectorAll("[data-print-kind]")];
  const showPicked = () => { for (const b of printButtons) b.disabled = !picked.size; };
  $("[data-measurements]").addEventListener("change", (e) => {
    const id = Number(e.target.dataset.pick);
    if (!id) return;
    if (e.target.checked) picked.add(id); else picked.delete(id);
    showPicked();
  });
  for (const b of printButtons) b.addEventListener("click", async () => {
    try {
      const printers = await (await fetch("../api/cell-printers")).json();
      const order = [...document.querySelectorAll("[data-pick]")].map((el) => Number(el.dataset.pick)).filter((id) => picked.has(id));
      await CellPrint("../", printers).open(b.dataset.printKind, order);
    } catch (error) { alert(error.message); }
  });
  measurements(); setInterval(measurements, 60000);
  const stream = new EventSource("../api/machines/stream");
  stream.onmessage = (event) => {
    const machine = JSON.parse(event.data).find((m) => m.id === ID);
    if (!machine) return;
    if (typeof showState === "function") showState(machine);
    cells = machine.online && machine.telemetry ? machine.telemetry.cells || null : null;
    if (machine.telemetry && machine.telemetry.firmware) $("[data-fw]").textContent = machine.telemetry.firmware;
    // A sample per charger reading at most (every 5 s, megacnc's pace).
    const t = Date.now();
    if (cells && t - last >= 4500) {
      last = t;
      cells.forEach((c, k) => { (seen[k] ||= []).push({ t, v: c.VlT, i: c.AmP, c: c.TmP }); if (seen[k].length > 20000) seen[k].shift(); });
    }
    paint();
  };
  paint();
})();
"##;
