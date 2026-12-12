  // The files page: upload by dropping or choosing, the files as cards, print on a machine.
  const esc = (t) => String(t).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
  const list = document.querySelector("[data-files]");
  // A machine to print on, and with two or more that take it (not a laser: it loads one job):
  // "Several printers…", each then given the file as by its own Print (owner, 2026-12-08, item 2).
  const SEVERAL = "*several";
  const usable = (f) => f.machines.filter((t) => t.ok || t.queue);
  function machineOptions(f) {
    const one = f.machines.map((t) =>
      `<option value="${esc(t.id)}"${t.ok || t.queue ? "" : " disabled"}>${esc(t.name)}${t.note ? ` — ${esc(t.note)}` : ""}</option>`).join("");
    const several = (f.meta || {}).kind !== "laser" && usable(f).length > 1 ? `<option value="${SEVERAL}">Several printers…</option>` : "";
    return one + several;
  }
  const uploads = document.querySelector("[data-uploads]");

  function duration(s) {
    if (s == null) return null;
    if (s < 60) return `${s} s`;
    const h = Math.floor(s / 3600), m = Math.round((s % 3600) / 60);
    return h ? `${h} h ${m} min` : `${m} min`;
  }
  function bytes(n) {
    if (n < 1e6) return `${(n / 1e3).toFixed(0)} kB`;
    if (n < 1e9) return `${(n / 1e6).toFixed(1)} MB`;
    return `${(n / 1e9).toFixed(1)} GB`;
  }
  function ago(t) {
    const s = Date.now() / 1000 - t;
    if (s < 60) return "just now";
    if (s < 3600) return `${Math.floor(s / 60)} min ago`;
    if (s < 86400) return `${Math.floor(s / 3600)} h ago`;
    return new Date(t * 1000).toLocaleDateString();
  }
  const fact = (value, label = "") => (value == null ? "" : `<span><b>${esc(value)}</b>${label}</span>`);

  const KINDS = { fdm: "3D printer", laser: "Laser", label: "Label", other: "Unknown" };
  const kindOf = (f) => (f.meta && f.meta.kind && KINDS[f.meta.kind] ? f.meta.kind : "other");
  let machines = []; // the space's machines, from the live list: id, name, kind
  const machineName = (id) => machines.find((m) => m.id === id)?.name || "a removed machine";
  // A job's state in the words of the file's kind: a laser burns, the others print (HS7b: a
  // loaded laser job is not started).
  const stateWord = (f, state) => {
    const laser = f.meta?.kind === "laser";
    return ({ finished: laser ? "Burned" : "Printed", stopped: "Stopped", failed: "Failed", printing: laser ? "Burning" : "Printing", paused: "Paused", queued: "Queued", stopping: "Stopping", loaded: "Loaded, not started," })[state] || state;
  };
  const notYet = (f) => (f.meta?.kind === "laser" ? "Not burned yet" : "Not printed yet");

  function card(f) {
    const m = f.meta || {};
    const picture = m.thumbnail
      ? `<img src="files/${encodeURIComponent(f.id)}/thumbnail.png" alt="">`
      : "No picture in the file";
    const filament = m.filament_g != null ? `${m.filament_g.toFixed(1)} g` : m.filament_m != null ? `${m.filament_m.toFixed(2)} m` : null;
    const options = machineOptions(f);
    const ready = f.machines.some((t) => t.ok || t.queue);
    const label = m.label_dots ? `${Math.round((m.label_dots[0] / 180) * 25.4)} mm label` : null;
    const last = f.printed[0];
    const printed = last
      ? `<div class="printed">${esc(stateWord(f, last.state))} on <b>${esc(machineName(last.machine_id))}</b> ${ago(last.at)}${f.printed.length > 1 ? ` · ${f.printed.length}${f.printed.length === 5 ? "+" : ""} times` : ""}</div>`
      : `<div class="printed">${notYet(f)}</div>`;
    return `<article class="file${selected.has(f.id) ? " picked" : ""}" data-id="${esc(f.id)}">
      <input type="checkbox" class="pick" aria-label="Select ${esc(f.name)}"${selected.has(f.id) ? " checked" : ""}>
      <span class="kind">${KINDS[kindOf(f)]}</span>
      <div class="picture">${picture}</div>
      <div class="body">
        <h3 title="${esc(f.name)}">${esc(f.name)}</h3>
        <div class="facts">${fact(duration(m.estimated_s))}${fact(filament, m.filament_type ? ` ${esc(m.filament_type)}` : "")}${fact(m.layer_height_mm != null ? `${m.layer_height_mm} mm` : null, " layers")}${fact(m.printer_model, "")}${fact(label)}</div>
        <div class="when">${ago(f.uploaded_at)} · ${bytes(f.size)}${m.slicer ? ` · ${esc(m.slicer)}` : ""}</div>
        ${printed}
        <form data-print>
          <select name="machine" aria-label="${m.kind === "laser" ? "Laser to load it on" : "Machine to print on"}"${f.machines.length ? "" : " disabled"}>
            <option value="">${f.machines.length ? (ready ? (m.kind === "laser" ? "Load on…" : "Print on…") : "No machine for it") : "No machines yet"}</option>${options}
          </select>${m.kind === "laser" ? "" : `<input type="number" name="copies" class="copies" min="1" max="50" value="1" aria-label="Copies" title="Copies: the first now, the rest in its queue"${ready ? "" : " disabled"}>`}
          ${m.kind === "laser" ? `<button type="button" class="ghost" data-frame${ready ? "" : " disabled"} title="Run the outline with the laser off">Frame</button>` : ""}
          <button${ready ? "" : " disabled"}>${m.kind === "laser" ? "Load" : "Print"}</button>
        </form>
        <p class="note" data-note role="status"></p>
        <div class="more"><a href="files/${encodeURIComponent(f.id)}/download">Download</a><button type="button" data-remove>Remove</button></div>
      </div>
    </article>`;
  }

  // A file as a row of the list: the same facts and actions as its card.
  function row(f) {
    const m = f.meta || {};
    const picture = m.thumbnail ? `<img src="files/${encodeURIComponent(f.id)}/thumbnail.png" alt="">` : "<span></span>";
    const filament = m.filament_g != null ? `${m.filament_g.toFixed(1)} g` : m.filament_m != null ? `${m.filament_m.toFixed(2)} m` : "";
    const options = machineOptions(f);
    const ready = f.machines.some((t) => t.ok || t.queue);
    const label = m.label_dots ? `${Math.round((m.label_dots[0] / 180) * 25.4)} mm` : "";
    const last = f.printed[0];
    const cell = (v) => (v == null || v === "" ? '<span class="muted">–</span>' : esc(v));
    return `<tr class="file-row${selected.has(f.id) ? " picked" : ""}" data-id="${esc(f.id)}">
      <td><input type="checkbox" class="pick" aria-label="Select ${esc(f.name)}"${selected.has(f.id) ? " checked" : ""}></td>
      <td class="name-cell"><div class="name-wrap"><span class="thumb-cell">${picture}</span><span class="name-text"><b title="${esc(f.name)}">${esc(f.name)}</b><small>${KINDS[kindOf(f)]}${m.slicer ? ` · ${esc(m.slicer)}` : ""}</small></span></div></td>
      <td>${cell(m.printer_model)}</td>
      <td class="num">${cell(duration(m.estimated_s) || label)}</td>
      <td class="num">${cell(m.filament_type ? `${m.filament_type} ${filament}`.trim() : filament)}${m.layer_height_mm != null ? `<small class="muted sub">${m.layer_height_mm} mm layers</small>` : ""}</td>
      <td class="num up">${ago(f.uploaded_at)}<small class="muted sub">${bytes(f.size)}</small></td>
      <td class="num clip" title="${last ? esc(`${stateWord(f, last.state)} on ${machineName(last.machine_id)}, ${ago(last.at)}`) : ""}">${last ? `${last.state === "loaded" ? "Loaded on " : ""}${esc(machineName(last.machine_id))}<small class="muted"> · ${ago(last.at)}</small>` : '<span class="muted">not yet</span>'}</td>
      <td class="row-actions"><a href="files/${encodeURIComponent(f.id)}/download" title="Download" aria-label="Download"><svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 1.5v8.5M4.5 6.5 8 10l3.5-3.5M2.5 13.5h11" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg></a><button type="button" data-remove title="Remove" aria-label="Remove"><svg viewBox="0 0 16 16" aria-hidden="true"><path d="M2.5 4h11M6 4V2.5h4V4M4 4l.7 9.5h6.6L12 4M6.6 6.5v5M9.4 6.5v5" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/></svg></button></td>
      <td><form data-print>
        <select name="machine" aria-label="${m.kind === "laser" ? "Laser to load it on" : "Machine to print on"}"${f.machines.length ? "" : " disabled"}>
          <option value="">${f.machines.length ? (ready ? (m.kind === "laser" ? "Load on…" : "Print on…") : "No machine for it") : "No machines"}</option>${options}
        </select>${m.kind === "laser" ? "" : `<input type="number" name="copies" class="copies" min="1" max="50" value="1" aria-label="Copies" title="Copies: the first now, the rest in its queue"${ready ? "" : " disabled"}>`}
        ${m.kind === "laser" ? `<button type="button" class="ghost icon" data-frame${ready ? "" : " disabled"} title="Frame: run the outline with the laser off (on a laser with nothing loaded; a loaded job is framed on its machine page)" aria-label="Frame"><svg viewBox="0 0 16 16" aria-hidden="true"><rect x="2.5" y="2.5" width="11" height="11" rx="1" fill="none" stroke="currentColor" stroke-width="1.5" stroke-dasharray="2.5 2"/></svg></button>` : ""}
        <button class="icon"${ready ? "" : " disabled"} title="${m.kind === "laser" ? "Load" : "Print"}" aria-label="${m.kind === "laser" ? "Load" : "Print"}"><svg viewBox="0 0 16 16" aria-hidden="true"><path d="M5 3.2v9.6L12.8 8z" fill="currentColor"/></svg></button>
      </form><span class="note" data-note role="status"></span></td>
    </tr>`;
  }

  // What is shown: the filters and the sort, kept per browser.
  const search = document.querySelector("[data-search]");
  const sliced = document.querySelector("[data-sliced]");
  const material = document.querySelector("[data-material]");
  const layer = document.querySelector("[data-layer]");
  const kinds = document.querySelector("[data-kinds]");
  const machineFilter = document.querySelector("[data-machine]");
  const sort = document.querySelector("[data-sort]");
  const saved = (() => { try { return JSON.parse(localStorage.getItem("files-view")) || {}; } catch { return {}; } })();
  let kind = saved.kind || "";
  // The list is the default; cards when chosen.
  let view = saved.view === "cards" ? "cards" : "list";
  sort.value = saved.sort || "new";
  // Not `save`: the shell has a global `save` (shell.js), and a `const` of the same name stops this script.
  const saveView = () => {
    try {
      localStorage.setItem("files-view", JSON.stringify({
        kind, view, sort: sort.value, machine: machineFilter.value,
        sliced: sliced.value, material: material.value, layer: layer.value,
      }));
    } catch {}
  };
  // A filter on what the files say: its values, the choice kept; hidden when there is none.
  function fillFilter(select, all, values) {
    const chosen = select.value || saved[select.dataset.key] || "";
    const unique = [...new Set(values.filter((v) => v != null && v !== ""))].sort((a, b) => String(a).localeCompare(String(b), undefined, { numeric: true }));
    select.hidden = !unique.length;
    select.innerHTML = `<option value="">${all}</option>` + unique.map((v) => `<option value="${esc(v)}">${esc(v)}</option>`).join("");
    select.value = unique.map(String).includes(chosen) ? chosen : "";
  }
  sliced.dataset.key = "sliced"; material.dataset.key = "material"; layer.dataset.key = "layer";
  let files = [];
  const selected = new Set();

  // A file is for a machine when it was printed on it, or is made for its kind.
  function forMachine(f, id) {
    if (f.printed.some((p) => p.machine_id === id)) return true;
    const machine = machines.find((m) => m.id === id);
    return machine && kindOf(f) === machine.kind;
  }
  function shownFiles() {
    const words = search.value.trim().toLowerCase();
    const machine = machineFilter.value;
    const lastAt = (f) => f.printed[0]?.at ?? -1;
    const order = {
      new: (a, b) => b.uploaded_at - a.uploaded_at,
      old: (a, b) => a.uploaded_at - b.uploaded_at,
      printed: (a, b) => lastAt(b) - lastAt(a) || b.uploaded_at - a.uploaded_at,
      name: (a, b) => a.name.localeCompare(b.name, undefined, { numeric: true }),
      size: (a, b) => b.size - a.size,
    }[sort.value];
    return files
      .filter((f) => !kind || kindOf(f) === kind)
      .filter((f) => !machine || forMachine(f, machine))
      .filter((f) => !sliced.value || f.meta?.printer_model === sliced.value)
      .filter((f) => !material.value || f.meta?.filament_type === material.value)
      .filter((f) => !layer.value || String(f.meta?.layer_height_mm) === layer.value)
      .filter((f) => !words || f.name.toLowerCase().includes(words))
      .sort(order);
  }

  function render() {
    // The type buttons, with how many files each.
    const counts = {};
    for (const f of files) counts[kindOf(f)] = (counts[kindOf(f)] || 0) + 1;
    if (kind && !counts[kind]) kind = "";
    kinds.innerHTML = [["", "All", files.length], ...Object.keys(KINDS).filter((k) => counts[k]).map((k) => [k, KINDS[k], counts[k]])]
      .map(([k, name, n]) => `<button type="button" data-kind="${k}" aria-pressed="${k === kind}">${name}<small>${n}</small></button>`).join("");
    // The machines to filter on, keeping the choice.
    const chosen = machineFilter.value || saved.machine || "";
    machineFilter.innerHTML = `<option value="">All machines</option>` +
      machines.map((m) => `<option value="${esc(m.id)}">${esc(m.name)}</option>`).join("");
    machineFilter.value = machines.some((m) => m.id === chosen) ? chosen : "";
    // What the files say about themselves, to filter on.
    fillFilter(sliced, "Sliced for any", files.map((f) => f.meta?.printer_model));
    fillFilter(material, "Any material", files.map((f) => f.meta?.filament_type));
    fillFilter(layer, "Any layer height", files.map((f) => f.meta?.layer_height_mm));
    for (const b of document.querySelectorAll("[data-view]")) b.setAttribute("aria-pressed", b.dataset.view === view);
    // The files.
    for (const id of [...selected]) if (!files.some((f) => f.id === id)) selected.delete(id);
    const shown = shownFiles();
    // By device type: 3D printers, lasers, the rest; the chosen order within each.
    const GROUPS = { fdm: "3D printers", laser: "Lasers", other: "Other files" };
    const groups = Object.keys(GROUPS).map((k) => [k, shown.filter((f) => kindOf(f) === k)]).filter(([, fs]) => fs.length);
    const headed = groups.length > 1;
    // A table per group, all with the same columns; the column names on the first only.
    const table = (fs, first) => `<div class="table-wrap"><table class="file-table"><colgroup><col class="c-pick"><col><col class="c-sliced"><col class="c-time"><col class="c-material"><col class="c-uploaded up"><col class="c-printed"><col class="c-icons"><col class="c-print"></colgroup>${first ? '<thead><tr><th></th><th>File</th><th>Sliced for</th><th>Time</th><th>Material</th><th class="up">Uploaded</th><th>Last run</th><th></th><th></th></tr></thead>' : ""}<tbody>${fs.map(row).join("")}</tbody></table></div>`;
    const tables = groups.map(([k, fs], i) => (headed ? `<h3 class="files-group">${GROUPS[k]} <small>${fs.length}</small></h3>` : "") + table(fs, i === 0)).join("");
    const cards = groups.map(([k, fs]) => (headed ? `<h3 class="files-group">${GROUPS[k]} <small>${fs.length}</small></h3>` : "") + fs.map(card).join("")).join("");
    list.classList.toggle("list", view === "list" && shown.length > 0);
    list.innerHTML = !files.length
      ? '<p class="empty">No files yet. Drop G-code here, or upload it with the button; or start with the example files (3DBenchy).</p>'
      : !shown.length
        ? '<p class="empty">No files match.</p>'
        : view === "list"
          ? tables
          : cards;
    showSelection();
  }

  function showSelection() {
    const n = selected.size;
    document.querySelector("[data-count]").textContent =
      `${shownFiles().length} of ${files.length} files` + (n ? ` · ${n} selected` : "");
    document.querySelector("[data-select-none]").hidden = !n;
    const remove = document.querySelector("[data-remove-selected]");
    remove.hidden = !n;
    remove.textContent = `Remove ${n} selected`;
  }

  let fetched = "";
  // The example files from the binary (crate::samples): those not here yet.
  document.querySelector("[data-examples]")?.addEventListener("click", async (e) => {
    const button = e.currentTarget;
    button.disabled = true;
    try {
      const r = await fetch("api/files/examples", { method: "POST", headers: { "x-requested-with": "fetch" } });
      if (!r.ok) throw new Error(await r.text());
      const { added } = await r.json();
      toast(added ? `${added} example file${added === 1 ? "" : "s"} added` : "The example files are here already");
      await refresh();
    } catch (error) {
      toast(`Not added: ${error.message}`, "bad");
    } finally {
      button.disabled = false;
    }
  });

  async function refresh() {
    try {
      const fresh = await (await fetch("api/files")).json();
      const key = JSON.stringify(fresh);
      if (key === fetched) return;
      // Keep a choice someone is making.
      if (document.activeElement?.closest("[data-print]")) return;
      fetched = key;
      files = fresh;
      render();
      showStorage();
      // Sent here for one file (from the palette, or from an app such as LaserFoundry with
      // the machine it was made for): open it, that machine chosen. Nothing starts by itself.
      const wanted = location.hash.match(/^#file=([^&]+)(?:&machine=(.+))?$/);
      if (wanted && !dialog.open) {
        history.replaceState(null, "", location.pathname);
        openFile(decodeURIComponent(wanted[1]), wanted[2] && decodeURIComponent(wanted[2]));
      }
    } catch (error) { /* tried again shortly */ }
  }
  
  // What the files take, and what the disk has left.
  async function showStorage() {
    try {
      const s = await (await fetch("api/storage")).json();
      const box = document.querySelector("[data-storage]");
      box.hidden = false;
      const disk = s.disk_bytes || 0, free = s.free_bytes;
      const usedOnDisk = disk && free != null ? disk - free : 0;
      document.querySelector("[data-storage-fill]").style.width = disk ? `${Math.min(100, (usedOnDisk / disk) * 100).toFixed(1)}%` : "0";
      document.querySelector("[data-storage-text]").textContent =
        `${bytes(s.used_bytes)} in files` + (free != null ? ` · ${bytes(free)} free` : "");
    } catch { /* shown on the next refresh */ }
  }

  // A file in full, in a dialog: opened by clicking its card or row (not one of its
  // controls); arrows go to the next and previous file shown, Escape closes.
  const dialog = document.querySelector("[data-file-dialog]");
  const dialogBody = document.querySelector("[data-fd-body]");
  let openId = null;
  function openFile(id, machine) {
    const f = files.find((x) => x.id === id);
    if (!f) return;
    openId = id;
    const m = f.meta || {};
    document.querySelector("[data-fd-name]").textContent = f.name;
    document.querySelector("[data-fd-kind]").textContent = KINDS[kindOf(f)];
    const row = (label, value) => (value == null || value === "" ? "" : `<dt>${label}</dt><dd>${esc(value)}</dd>`);
    const mm = (v) => `${Number(v.toFixed(1))} mm`;
    const facts = [
      row("Sliced for", m.printer_model),
      row("Slicer", m.slicer),
      row("Time", duration(m.estimated_s)),
      row("Filament", [m.filament_type, m.filament_g != null ? `${m.filament_g.toFixed(1)} g` : null, m.filament_m != null ? `${m.filament_m.toFixed(2)} m` : null].filter(Boolean).join(" · ")),
      row("Layer height", m.layer_height_mm != null ? `${m.layer_height_mm} mm` : null),
      row("Height", m.height_mm != null ? mm(m.height_mm) : null),
      row("Nozzle", m.nozzle_mm != null ? `${m.nozzle_mm} mm` : null),
      row("Work area", m.bounds_mm ? `${mm(m.bounds_mm[2] - m.bounds_mm[0])} × ${mm(m.bounds_mm[3] - m.bounds_mm[1])}, from X${m.bounds_mm[0].toFixed(0)} Y${m.bounds_mm[1].toFixed(0)}` : null),
      row("Highest power", m.max_power != null ? `S${m.max_power}` : null),
      row("Label", m.label_dots ? `${mm((m.label_dots[0] / 180) * 25.4)} long, ${m.label_dots[1]} dots high` : null),
      row("Uploaded", `${ago(f.uploaded_at)} · ${bytes(f.size)}`),
    ].join("");
    const history = f.printed.length
      ? f.printed.map((p) => `<li>${esc(stateWord(f, p.state))} on <b>${esc(machineName(p.machine_id))}</b> <span class="muted">${ago(p.at)}</span></li>`).join("")
      : `<li class="muted">${notYet(f)}</li>`;
    const options = machineOptions(f);
    const ready = f.machines.some((t) => t.ok || t.queue);
    const label = kindOf(f) === "label";
    const picture = m.thumbnail
      ? `<img src="files/${encodeURIComponent(f.id)}/thumbnail.png" alt=""${label ? ' class="label"' : ""}>`
      : "No picture in the file";
    dialogBody.dataset.id = f.id;
    dialogBody.innerHTML = `
      <div class="fd-picture${label ? " label" : ""}">${picture}</div>
      <div class="fd-side">
        <dl class="fd-facts">${facts}</dl>
        <div><h4>Runs</h4><ul class="fd-history">${history}</ul></div>
        <div class="fd-actions">
          <h4>Print</h4>
          <form data-print>
            <select name="machine" aria-label="${m.kind === "laser" ? "Laser to load it on" : "Machine to print on"}"${f.machines.length ? "" : " disabled"}>
              <option value="">${f.machines.length ? (ready ? (m.kind === "laser" ? "Load on…" : "Print on…") : "No machine for it") : "No machines yet"}</option>${options}
            </select>${m.kind === "laser" ? "" : `<input type="number" name="copies" class="copies" min="1" max="50" value="1" aria-label="Copies" title="Copies: the first now, the rest in its queue"${ready ? "" : " disabled"}>`}
            ${m.kind === "laser" ? `<button type="button" class="ghost" data-frame${ready ? "" : " disabled"} title="Run the outline with the laser off">Frame</button>` : ""}
            <button${ready ? "" : " disabled"}>${m.kind === "laser" ? "Load" : "Print"}</button>
          </form>
          <p class="note" data-note role="status"></p>
          <div class="more"><a href="files/${encodeURIComponent(f.id)}/download">Download</a>${viewable(f) ? '<button type="button" data-view>Layers</button>' : ""}<button type="button" data-remove>Remove</button></div>
        </div>
      </div>`;
    // The machine it was sent for, when it is free for it.
    const pick = dialogBody.querySelector("[data-print] select[name=machine]");
    if (machine && pick && f.machines.some((t) => t.id === machine && t.ok)) pick.value = machine;
    if (!dialog.open) dialog.showModal();
  }
  function step(by) {
    const shown = shownFiles();
    const at = shown.findIndex((f) => f.id === openId);
    if (at < 0 || !shown.length) return;
    openFile(shown[(at + by + shown.length) % shown.length].id);
  }
  list.addEventListener("click", (event) => {
    if (event.target.closest("a, button, input, select, label, form")) return;
    const item = event.target.closest("[data-id]");
    if (item) openFile(item.dataset.id);
  });
  document.querySelector("[data-fd-close]").addEventListener("click", () => dialog.close());
  document.querySelector("[data-fd-prev]").addEventListener("click", () => step(-1));
  document.querySelector("[data-fd-next]").addEventListener("click", () => step(1));
  dialog.addEventListener("click", (event) => { if (event.target === dialog) dialog.close(); });
  dialog.addEventListener("close", () => { openId = null; });
  dialog.addEventListener("keydown", (event) => {
    if (event.target.closest("select, input")) return;
    if (event.key === "ArrowLeft") step(-1);
    if (event.key === "ArrowRight") step(1);
  });

  search.addEventListener("input", render);
  for (const select of [sliced, material, layer]) select.addEventListener("change", () => { saveView(); render(); });
  for (const b of document.querySelectorAll("[data-view]")) b.addEventListener("click", () => {
    view = b.dataset.view;
    saveView();
    render();
  });
  sort.addEventListener("change", () => { saveView(); render(); });
  machineFilter.addEventListener("change", () => { saveView(); render(); });
  kinds.addEventListener("click", (event) => {
    const button = event.target.closest("[data-kind]");
    if (!button) return;
    kind = button.dataset.kind;
    saveView();
    render();
  });
  // "Several printers…": a checkbox per machine that takes the file, under its Print.
  for (const root of [list, dialogBody]) root.addEventListener("change", (event) => {
    if (!event.target.matches("[data-print] select[name=machine]")) return;
    const form = event.target.form;
    form.querySelector("[data-several]")?.remove();
    if (event.target.value !== SEVERAL) return;
    const f = files.find((x) => x.id === form.closest("[data-id]").dataset.id);
    if (!f) return;
    form.insertAdjacentHTML("beforeend", `<fieldset class="several" data-several><legend>Print on</legend>${usable(f).map((t) =>
      `<label><input type="checkbox" name="several" value="${esc(t.id)}"> ${esc(t.name)}${t.note ? ` <small>${esc(t.note)}</small>` : ""}</label>`).join("")}</fieldset>`);
  });
  list.addEventListener("change", (event) => {
    if (!event.target.matches(".pick")) return;
    const file = event.target.closest("[data-id]");
    if (event.target.checked) selected.add(file.dataset.id); else selected.delete(file.dataset.id);
    file.classList.toggle("picked", event.target.checked);
    showSelection();
  });
  document.querySelector("[data-select-shown]").addEventListener("click", () => {
    for (const f of shownFiles()) selected.add(f.id);
    render();
  });
  document.querySelector("[data-select-old]").addEventListener("click", () => {
    const month = Date.now() / 1000 - 30 * 86400;
    for (const f of shownFiles()) {
      if (f.uploaded_at < month && !(f.printed[0]?.at > month)) selected.add(f.id);
    }
    render();
  });
  document.querySelector("[data-select-none]").addEventListener("click", () => { selected.clear(); render(); });
  document.querySelector("[data-remove-selected]").addEventListener("click", async () => {
    const ids = [...selected];
    if (!ids.length || !(await ask(`Remove ${ids.length} files? This cannot be undone.`, { ok: "Remove", danger: true }))) return;
    const response = await fetch("api/files/remove", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ ids }),
    });
    const result = response.ok ? await response.json() : { removed: 0, kept: ids };
    selected.clear();
    for (const id of result.kept) selected.add(id);
    if (result.kept.length) alert(`${result.removed} removed; ${result.kept.length} kept: a machine runs or waits for them.`);
    fetched = "";
    refresh();
  });

  // On the list and in the dialog alike.
  for (const root of [list, dialogBody]) root.addEventListener("submit", async (event) => {
    event.preventDefault();
    const form = event.target, file = form.closest("[data-id]"), note = file.querySelector("[data-note]");
    const machine = form.machine.value;
    if (!machine) { note.textContent = "Choose a machine first."; return; }
    const copies = Math.max(1, Math.min(50, Number(form.copies?.value) || 1));
    if (machine === SEVERAL) {
      // Each machine on its own, as its own Print would (owner's choice): what each did is told,
      // nothing is undone when another refuses.
      const chosen = [...form.querySelectorAll("[data-several] input:checked")];
      if (!chosen.length) { note.textContent = "Choose the printers first."; return; }
      const told = [];
      for (const box of chosen) {
        const name = box.parentElement.firstChild.nextSibling?.textContent.trim() || box.value;
        const r = await fetch(`files/${encodeURIComponent(file.dataset.id)}/print`, {
          method: "POST",
          body: new URLSearchParams({ machine: box.value, ...(form.copies ? { copies } : {}) }),
          headers: { "x-requested-with": "fetch" },
        });
        if (r.status === 202) {
          const { queued, copies: n, awaiting } = await r.json();
          if (awaiting) told.push(`${name}: waits for approval in its queue`);
          else told.push(`${name}: ${n > 1 ? `${n} copies in its queue` : `in its queue, ${queued === 1 ? "next" : `number ${queued}`}`}`);
        } else if (r.status === 200) {
          const { copies: n } = await r.json();
          told.push(`${name}: printing; ${n - 1} more in its queue`);
        } else if (r.ok) told.push(`${name}: printing`);
        // A laser with a job loaded asks before replacing it (HS7b): that is for its own Print.
        else if (r.status === 409 && r.headers.get("content-type")?.includes("json")) told.push(`${name}: not loaded: it has a job loaded; use its own Load`);
        else told.push(`${name}: not started: ${await r.text()}`);
      }
      note.innerHTML = told.map(esc).join("<br>");
      toast(told.join(" · "));
      return;
    }
    const send = (replace) => fetch(`files/${encodeURIComponent(file.dataset.id)}/print`, {
      method: "POST",
      body: new URLSearchParams({ machine, ...(form.copies ? { copies } : {}), ...(replace ? { replace: "true" } : {}) }),
      headers: { "x-requested-with": "fetch" },
    });
    let response = await send(false);
    const name = form.machine.selectedOptions[0]?.textContent.split(" — ")[0] || "the machine";
    // A laser with a job loaded: replaced only after the person confirms (HS7b).
    if (response.status === 409 && response.headers.get("content-type")?.includes("json")) {
      const { confirm } = await response.json();
      if (!(await ask(confirm, { ok: "Replace" }))) return;
      response = await send(true);
    }
    // A laser: loaded, not started; framed and started at the laser (HS7b).
    if (response.status === 200 && response.headers.get("content-type")?.includes("json")) {
      const data = await response.clone().json();
      if (data.loaded) {
        toast(`Loaded on ${name}: frame it and press Start burn at the laser`);
        location.href = `machines/${encodeURIComponent(machine)}#control`;
        return;
      }
    }
    if (response.status === 202) {
      // Into its queue: it starts by itself when the machine is free.
      const { queued, copies: n, awaiting } = await response.json();
      if (awaiting) toast(`In the queue of ${name}: it waits for a host or admin to approve it`);
      else toast(n > 1 ? `${n} copies in the queue of ${name}` : `In the queue of ${name}: ${queued === 1 ? "next" : `number ${queued}`}`);
      refresh();
    } else if (response.status === 200) {
      // The first prints now, the others wait in its queue.
      const { copies: n } = await response.json();
      toast(`Printing on ${name}; ${n - 1} more in its queue`);
      location.href = `machines/${encodeURIComponent(machine)}#queue`;
    } else if (response.ok) location.href = `machines/${encodeURIComponent(machine)}#control`;
    else note.textContent = `Not started: ${await response.text()}`;
  });
  // OctoPrint's G-code viewer (#113): a 3D printer's G-code, layer by layer, in place of the picture.
  const viewable = (f) => kindOf(f) === "fdm" && /\.(gcode|gco|g|bgcode)$/i.test(f.name);
  dialogBody.addEventListener("click", (event) => {
    if (!event.target.closest("[data-view]")) return;
    const box = dialogBody.querySelector(".fd-picture");
    box.classList.add("viewer");
    box.innerHTML = `<iframe src="files/${encodeURIComponent(dialogBody.dataset.id)}/viewer" title="Layers of the file"></iframe>`;
  });
  // Frame: the outline of the job with the laser off, on the chosen machine.
  // On the list and in the dialog alike.
  for (const root of [list, dialogBody]) root.addEventListener("click", async (event) => {
    const button = event.target.closest("[data-frame]");
    if (!button) return;
    const file = button.closest("[data-id]"), note = file.querySelector("[data-note]");
    const machine = file.querySelector("select").value;
    if (!machine) { note.textContent = "Choose a machine first."; return; }
    const response = await fetch(`files/${encodeURIComponent(file.dataset.id)}/frame`, {
      method: "POST",
      body: new URLSearchParams({ machine }),
    });
    note.textContent = response.ok ? "Framing: the head runs the outline, laser off." : `Not framed: ${await response.text()}`;
  });
  // On the list and in the dialog alike.
  for (const root of [list, dialogBody]) root.addEventListener("click", async (event) => {
    const button = event.target.closest("[data-remove]");
    if (!button) return;
    const file = button.closest("[data-id]");
    const name = files.find((f) => f.id === file.dataset.id)?.name || "this file";
    if (!(await ask(`Remove ${name}?`, { ok: "Remove", danger: true }))) return;
    const response = await fetch(`files/${encodeURIComponent(file.dataset.id)}/remove`, { method: "POST" });
    if (!response.ok) alert(await response.text());
    if (dialog.open) dialog.close();
    fetched = "";
    refresh();
  });

  // Upload with progress (fetch has none for what it sends).
  function upload(file) {
    const row = document.createElement("div");
    row.className = "upload";
    row.innerHTML = `<span>${esc(file.name)}</span><span>0 %</span><div class="bar"><i></i></div>`;
    uploads.append(row);
    const xhr = new XMLHttpRequest();
    xhr.open("POST", `api/files?name=${encodeURIComponent(file.name)}`);
    xhr.upload.onprogress = (e) => {
      if (!e.lengthComputable) return;
      const pct = Math.round((e.loaded / e.total) * 100);
      row.querySelector("i").style.width = `${pct}%`;
      row.lastElementChild.previousElementSibling.textContent = `${pct} %`;
    };
    xhr.onload = () => {
      if (xhr.status < 300) {
        row.remove();
        fetched = "";
        refresh();
      } else {
        row.classList.add("failed");
        row.children[1].textContent = xhr.responseText || "not kept";
      }
    };
    xhr.onerror = () => { row.classList.add("failed"); row.children[1].textContent = "not sent"; };
    xhr.send(file);
  }
  document.querySelector("[data-pick]").addEventListener("change", (event) => {
    for (const file of event.target.files) upload(file);
    event.target.value = "";
  });
  const drop = document.querySelector("[data-drop]");
  let depth = 0;
  addEventListener("dragenter", (e) => { if (e.dataTransfer?.types.includes("Files")) { depth++; drop.hidden = false; } });
  addEventListener("dragleave", () => { depth = Math.max(0, depth - 1); if (!depth) drop.hidden = true; });
  addEventListener("dragover", (e) => e.preventDefault());
  addEventListener("drop", (e) => {
    e.preventDefault();
    depth = 0;
    drop.hidden = true;
    for (const file of e.dataTransfer.files) upload(file);
  });

  // The header's counts, and whether a machine is free, follow the live machine list.
  const stream = new EventSource("api/machines/stream");
  let last = 0;
  stream.onmessage = (event) => {
    const all = JSON.parse(event.data);
    const before = JSON.stringify(machines);
    machines = all.map((m) => ({ id: m.id, name: m.name, kind: m.kind }));
    if (before !== JSON.stringify(machines) && files.length) render();
    if (Date.now() - last > 5000) { last = Date.now(); refresh(); }
  };
  // The machines first, so the files show where they were printed by name.
  fetch("api/machines")
    .then((r) => r.json())
    .then((all) => { machines = all.map((m) => ({ id: m.id, name: m.name, kind: m.kind })); })
    .catch(() => {})
    .finally(refresh);
