(() => {
  // A label printer's page (LabelManager, LabelWriter, Brother QL, the Star): its tabs, the tape or
  // roll loaded, and its state, live. The label itself is made in Prepare (#6, label.js).
  const ID = document.querySelector("main").dataset.id;
  const TABS = ["overview", "label", "settings"];
  function show() {
    const id = TABS.includes(location.hash.slice(1)) ? location.hash.slice(1) : "overview";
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

  // The space's saved label designs (#6 step 5): one picked opens in the editor, ready to print.
  const designs = document.querySelector("[data-designs]");
  if (designs) fetch("../api/v1/label-designs").then((r) => (r.ok ? r.json() : { designs: [] })).then(({ designs: list }) => {
    for (const d of list) designs.add(new Option(`${d.name} (${d.media || "–"})`, d.id));
    designs.hidden = !list.length;
  }).catch(() => {});
  designs?.addEventListener("change", () => {
    if (designs.value) location.href = `../prepare/label?machine=${encodeURIComponent(ID)}&design=${encodeURIComponent(designs.value)}`;
  });

  // Another tape or roll chosen (saved in the background): the one pressed is it.
  for (const form of document.querySelectorAll(".tape-form, .lw-rolls")) form.addEventListener("saved", (event) => {
    for (const b of form.querySelectorAll("button[name=media]")) b.setAttribute("aria-pressed", b === event.detail.submitter);
  });
  // The roll list, filtered as one types.
  const search = document.querySelector("[data-roll-search]"), count = document.querySelector("[data-roll-count]");
  search?.addEventListener("input", () => {
    const q = search.value.trim().toLowerCase();
    const rolls = [...document.querySelectorAll(".lw-rolls .roll")];
    let shown = 0;
    for (const r of rolls) {
      const on = !q || r.dataset.search.includes(q);
      r.hidden = !on;
      shown += on;
    }
    count.textContent = `${shown} of ${rolls.length} ${count.dataset.of}`;
  });

  // The printer, live.
  const setLive = (key, value) => {
    for (const el of document.querySelectorAll(`[data-live="${key}"]`)) el.textContent = value;
  };
  const stream = new EventSource("../api/machines/stream");
  stream.onmessage = (event) => {
    const machines = JSON.parse(event.data);
    const machine = machines.find((m) => m.id === ID);
    if (!machine) return;
    const t = machine.online ? machine.telemetry : null;
    if (typeof showState === "function") showState(machine);
    setLive("cassette", t?.cassette == null ? "–" : t.cassette ? "Loaded" : "Empty");
    // A network Brother QL's roll as it names it (#309), as label_page.rs; a LabelWriter's
    // roll: it says only when the labels have run out.
    if (t && t.cassette != null) {
      const roll = t.cassette === false ? "Empty" : t.media_name || "Loaded";
      setLive("roll", t.problem ? `${roll} (${t.problem})` : roll);
    } else {
      setLive("roll", !t ? "–" : (t.problem || "").startsWith("no labels") ? "Empty" : "Loaded");
    }
    setLive("job", machine.job ? `${machine.job.file_name} (${machine.job.state})` : "–");
    setLive("problem", t?.problem || "");
    // The battery, as the machine says its charge (as machine_page::battery_tile).
    const pct = t?.battery_percent ?? null;
    setLive("battery_pct", pct == null ? "–" : String(pct));
    setLive("battery_note", pct == null ? "not reported" : "asked every 15 s");
    const battery = document.querySelector("[data-battery]");
    if (battery) {
      battery.dataset.level = pct == null ? "none" : pct < 15 ? "low" : pct < 30 ? "mid" : "ok";
      battery.querySelector("[data-battery-fill]").setAttribute("width", ((pct || 0) * 19 / 100).toFixed(1));
    }
  };
})();
