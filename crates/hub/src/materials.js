// Materials (#275): after Connect Local's Materials pages (owner 2026-12-05). Every read and change
// goes through the Materials routes under /api/v1/materials; nothing is decided here that they do
// not decide. Views by hash: "" the list, "#board" the board, "#m/<uuid>" a material.
(() => {
  const API = "api/v1/materials/";
  const main = document.querySelector("[data-materials]");
  const toastEl = document.querySelector("[data-toast]");
  const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
  const kg = (g) => (g >= 1000 ? `${+(g / 1000).toFixed(2)} kg` : `${+(+g).toFixed(0)} g`);
  const swatch = (c) => `<span class="swatch" style="background:${/^#[0-9a-f]{6,8}$/i.test(c || "") ? c : "transparent"}"></span>`;
  let toastTimer;
  const toast = (text) => {
    toastEl.textContent = text;
    toastEl.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => (toastEl.hidden = true), 5000);
  };

  // A call; a refusal throws its detail (the routes answer problem JSON, behaviour §9).
  async function call(method, path, body) {
    const r = await fetch(API + path, {
      method,
      headers: body === undefined ? {} : { "content-type": "application/json" },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    const text = await r.text();
    const json = text ? JSON.parse(text) : null;
    if (!r.ok) throw new Error(json?.detail || json?.title || `${r.status}`);
    return json;
  }
  const get = (path) => call("GET", path);

  let locations = [];
  const loadLocations = async () => (locations = (await get("locations")).locations);
  // A location by the name typed: an existing one, or a new one (§4.2 answers the existing one for
  // the same name in another case). "" is no location.
  async function locationId(name) {
    name = name.trim();
    if (!name) return null;
    const known = locations.find((l) => l.name === name);
    if (known) return known.id;
    const made = await call("POST", "locations", { name });
    await loadLocations();
    return made.id;
  }
  const locationField = (value = "") =>
    `<label class="wide">Storage location<input name="location" list="mat-locs" value="${esc(value)}" placeholder="Pick a place or type a new one"></label>
     <datalist id="mat-locs">${locations.map((l) => `<option value="${esc(l.name)}">`).join("")}</datalist>`;

  // A dialog from HTML; resolves with the form when the primary button is pressed and `run` succeeds.
  function dialog(title, inner, okText, run) {
    const d = document.createElement("dialog");
    d.className = "mat-dialog";
    d.innerHTML = `<h2>${esc(title)}</h2><form class="grid" method="dialog">${inner}
      <p class="err wide" data-err role="alert"></p>
      <div class="acts wide"><button type="button" class="btn ghost" data-cancel>Cancel</button><button class="btn primary" value="ok">${esc(okText)}</button></div></form>`;
    document.body.append(d);
    const form = d.querySelector("form");
    d.querySelector("[data-cancel]").onclick = () => d.close();
    d.addEventListener("close", () => d.remove());
    form.onsubmit = async (e) => {
      e.preventDefault();
      try {
        await run(form, d);
        d.close();
      } catch (err) {
        d.querySelector("[data-err]").textContent = err.message;
      }
    };
    d.showModal();
    return d;
  }
  const num = (form, name) => {
    const v = form.elements[name]?.value.trim();
    return v === "" || v === undefined ? undefined : Number(v);
  };
  const spoolFields = (pkg = {}) => `
    <label>Quantity<input name="quantity" inputmode="numeric" value="1"></label>
    <label>Filament, new (g)<input name="net_weight_g" inputmode="decimal" value="${esc(pkg.net_weight_g ?? "")}"></label>
    <label>Empty spool (g)<input name="empty_weight_g" inputmode="decimal" value="${esc(pkg.empty_weight_g ?? "")}"></label>
    <label>Length (mm)<input name="length_mm" inputmode="decimal" value="${esc(pkg.length_mm ?? "")}"></label>
    <label>Weighed now, with spool (g)<input name="weighed_g" inputmode="decimal" placeholder="leave empty if unopened"></label>
    <label>Weight left (g)<input name="remaining_weight_g" inputmode="decimal" placeholder="filament left"></label>
    ${locationField()}
    <label class="wide">Notes<textarea name="notes" rows="2"></textarea></label>`;
  // POST /spools with what was filled in; absent fields are not sent (§5.1).
  async function addSpools(form, material_uuid, packages = []) {
    const body = { material_uuid, quantity: num(form, "quantity") };
    for (const k of ["empty_weight_g", "length_mm", "remaining_weight_g"]) {
      const v = num(form, k);
      if (v !== undefined) body[k] = v;
    }
    // Ours (owner 2026-12-05). The route's `full_weight_g` is the full spool with its spool (Connect
    // Local: what is left fits in full − empty, case 252): the filament plus the empty spool.
    // Weight left, when not filled in: weighed now minus the empty spool, else the new filament
    // (an unopened box).
    const net = num(form, "net_weight_g"), weighed = num(form, "weighed_g"), empty = body.empty_weight_g;
    if (net !== undefined) body.full_weight_g = empty !== undefined ? net + empty : net;
    if (body.remaining_weight_g === undefined) {
      if (weighed !== undefined) {
        if (empty === undefined) throw new Error("Weighed now needs the empty spool's weight.");
        body.remaining_weight_g = Math.max(0, weighed - empty);
      } else if (net !== undefined) body.remaining_weight_g = net;
      else throw new Error("Fill in Weight left, the new filament, or what it weighs now.");
    }
    const pkg = form.elements.package?.value;
    if (pkg) body.package_uuid = pkg;
    const loc = await locationId(form.elements.location.value);
    if (loc) body.location_id = loc;
    if (form.elements.notes.value) body.notes = form.elements.notes.value;
    const out = await call("POST", "spools", body);
    toast(`${out.added} spool${out.added === 1 ? "" : "s"} added`);
  }
  async function addSpoolDialog(uuid, name) {
    const m = await get(`materials/${encodeURIComponent(uuid)}`);
    const packages = m.packages || [];
    const options = packages.map((p) => `<option value="${esc(p.uuid)}">${esc(p.container_name || p.slug)}</option>`).join("");
    const d = dialog(`Add spool · ${name}`, `<label class="wide">Package<select name="package"><option value="">No package</option>${options}</select></label>${spoolFields()}`, "Add spools", async (form) => {
      await addSpools(form, uuid, packages);
      render();
    });
    // A package fills in its weights and length; all stay editable.
    d.querySelector("[name=package]").onchange = (e) => {
      const p = packages.find((x) => x.uuid === e.target.value) || {};
      for (const [field, key] of [["net_weight_g", "net_weight_g"], ["empty_weight_g", "empty_weight_g"], ["length_mm", "length_mm"]]) {
        d.querySelector(`[name=${field}]`).value = p[key] ?? "";
      }
    };
    // Ours (owner 2026-12-05): the only package is chosen at once.
    if (packages.length === 1) {
      d.querySelector("[name=package]").value = packages[0].uuid;
      d.querySelector("[name=package]").onchange({ target: d.querySelector("[name=package]") });
    }
  }

  // Add material: choose a material, then the spool details (Connect Local's two steps).
  function addMaterialDialog() {
    let chosen = null;
    const d = dialog("Add material", `
      <label class="wide">Find material<input type="search" name="find" placeholder="Search the material database (e.g. Prusament PLA)" autocomplete="off"></label>
      <ul class="mat-pick wide" role="listbox" aria-label="Materials" data-pick></ul>
      <p class="wide" data-count></p>
      <div class="wide" data-step2 hidden></div>`, "Add spools", async (form) => {
      if (!chosen) throw new Error("Pick a material from the list.");
      await addSpools(form, chosen.uuid, chosen.packages || []);
      render();
    });
    const pick = d.querySelector("[data-pick]");
    const find = async () => {
      const q = d.querySelector("[name=find]").value;
      const out = await get(`materials?limit=20&q=${encodeURIComponent(q)}`);
      pick.innerHTML = out.rows.map((r) => `<li role="option" tabindex="0" data-uuid="${esc(r.uuid)}">${swatch(r.color_rgba)}<span><b>${esc(r.name)}</b><br><small>${esc([r.brand_name, r.type].filter(Boolean).join(" · "))}</small></span>${r.is_favourite ? "★" : ""}</li>`).join("");
      d.querySelector("[data-count]").textContent = `${out.rows.length} of ${out.total} materials`;
      pick.querySelectorAll("li").forEach((li) => {
        const choose = async () => {
          pick.querySelectorAll("li").forEach((x) => x.setAttribute("aria-selected", x === li));
          const m = await get(`materials/${encodeURIComponent(li.dataset.uuid)}`);
          chosen = m;
          const step2 = d.querySelector("[data-step2]");
          const options = (m.packages || []).map((p) => `<option value="${esc(p.uuid)}">${esc(p.container_name || p.slug)}</option>`).join("");
          step2.innerHTML = `<h3>${swatch(m.color_rgba)} ${esc(m.name)} <small>${esc([m.brand_name, m.type].filter(Boolean).join(" · "))}</small></h3>
            <div class="grid"><label class="wide">Package<select name="package"><option value="">No package</option>${options}</select></label>${spoolFields()}</div>`;
          step2.hidden = false;
          step2.querySelector("[name=package]").onchange = (e) => {
            const p = (m.packages || []).find((x) => x.uuid === e.target.value) || {};
            for (const [field, key] of [["net_weight_g", "net_weight_g"], ["empty_weight_g", "empty_weight_g"], ["length_mm", "length_mm"]]) {
              step2.querySelector(`[name=${field}]`).value = p[key] ?? "";
            }
          };
          if ((m.packages || []).length === 1) {
            const sel = step2.querySelector("[name=package]");
            sel.value = m.packages[0].uuid;
            sel.onchange({ target: sel });
          }
        };
        li.onclick = choose;
        li.onkeydown = (e) => e.key === "Enter" && (e.preventDefault(), choose());
      });
    };
    let t;
    d.querySelector("[name=find]").oninput = () => (clearTimeout(t), (t = setTimeout(find, 250)));
    find();
  }

  // Create custom material: the fields POST /custom-materials reads (§3.1).
  function customDialog() {
    const temps = [["min_print_temp", "Min nozzle temp"], ["max_print_temp", "Max nozzle temp"], ["min_bed_temp", "Min bed temp"], ["max_bed_temp", "Max bed temp"], ["preheat_temp", "Preheat temp"], ["chamber_temp", "Chamber temp"], ["min_chamber_temp", "Min chamber temp"], ["max_chamber_temp", "Max chamber temp"], ["drying_temp", "Drying temp"], ["drying_time_min", "Drying time (min)"], ["density", "Density (g/cm³)"], ["diameter_um", "Diameter (µm)"]];
    dialog("Create custom material", `
      <label>Class<select name="class"><option>FFF</option><option>SLA</option></select></label>
      <label>Manufacturer<input name="brand_name" placeholder="e.g. Local supplier"></label>
      <label>Base material / type<input name="type" placeholder="PLA"></label>
      <label class="wide">Material name *<input name="name" required placeholder="e.g. PLA Galaxy"></label>
      <label>Abbreviation<input name="abbreviation"></label>
      <label>Primary colour<input name="color_rgba" type="color" value="#808080"></label>
      <label>RAL code<input name="ral_code"></label>
      <h3 class="wide">Temperature profile</h3>
      ${temps.map(([k, l]) => `<label>${esc(l)}<input name="${k}" inputmode="decimal"></label>`).join("")}`, "Save", async (form) => {
      const body = { name: form.elements.name.value, class: form.elements.class.value };
      for (const k of ["brand_name", "type", "abbreviation", "color_rgba", "ral_code"]) if (form.elements[k].value) body[k] = form.elements[k].value;
      for (const [k] of temps) {
        const v = num(form, k);
        if (v !== undefined) body[k] = v;
      }
      const m = await call("POST", "custom-materials", body);
      toast(`${m.name} created`);
      location.hash = `#m/${m.uuid}`;
    });
  }

  // The list: Connect Local's filters, kept per person (GET/PUT list-filters, §8).
  let filters = {};
  const FILTER_KEYS = ["q", "class", "type", "brand", "color", "favourites", "in_stock", "custom", "assigned", "order", "desc"];
  const saveFilters = () => call("PUT", "list-filters", { ...filters, labels: labelChips }).catch(() => {});
  const query = (offset) => {
    const p = new URLSearchParams();
    for (const k of FILTER_KEYS) if (filters[k]) p.set(k, filters[k] === true ? "true" : filters[k]);
    if (offset) p.set("offset", offset);
    return p.toString();
  };
  const COLOURS = ["black", "white", "grey", "red", "orange", "yellow", "green", "blue", "purple", "pink", "brown", "natural"];

  const tabs = (current) => `<div class="tabs" role="tablist" aria-label="Materials">
    <a href="#" role="tab" aria-selected="${current === "list"}">Filament and resin</a>
    <a href="#labels" role="tab" aria-selected="${current === "labels"}">Labels</a>
    <a href="#laser" role="tab" aria-selected="${current === "laser"}">Laser sheets</a>
    <a href="#board" role="tab" aria-selected="${current === "board"}">Board</a></div>`;
  const credit = document.querySelector("[data-opt-credit]").innerHTML;
  const head = (stock) => `<div class="mat-head"><div><h2>Materials ${credit}</h2>${stock ? `<p class="subtitle">${kg(stock.stock_g)} in stock · ${stock.stock_spools} spool${stock.stock_spools === 1 ? "" : "s"}</p>` : ""}</div>
    <div class="acts"><button type="button" class="btn ghost" data-custom>+ Custom material</button><button type="button" class="btn primary" data-add>Add material</button></div></div>`;
  const wireHead = () => {
    main.querySelector("[data-custom]").onclick = customDialog;
    main.querySelector("[data-add]").onclick = addMaterialDialog;
  };

  async function renderList() {
    const [first, types, brands] = await Promise.all([get(`materials?${query()}`), get("types"), get("catalogue/brands")]);
    const select = (key, label, options) => `<label>${label}<select data-f="${key}"><option value="">Any</option>${options.map(([v, t]) => `<option value="${esc(v)}"${filters[key] === v ? " selected" : ""}>${esc(t)}</option>`).join("")}</select></label>`;
    const toggle = (key, label) => `<button type="button" class="chip" data-t="${key}" aria-pressed="${!!filters[key]}">${label}</button>`;
    main.innerHTML = `${head(first)}${tabs("list")}<div class="card">
      <div class="mat-filters">
        <input type="search" data-f="q" value="${esc(filters.q || "")}" placeholder="Search materials, brands or types…" aria-label="Search">
        ${select("class", "Printing technology", [["FFF", "FFF"], ["SLA", "SLA"]])}
        ${select("type", "Type", types.types.map((t) => [t, t]))}
        ${select("brand", "Manufacturer", brands.brands.map((b) => [b.slug, b.name]))}
        ${select("color", "Colour", COLOURS.map((c) => [c, c]))}
      </div>
      <div class="chips">${toggle("favourites", "★ Favourites")}${toggle("in_stock", "In stock")}${toggle("custom", "My custom")}${toggle("assigned", "On a printer")}
        <button type="button" class="btn ghost" data-clear>Clear filters</button>
        <label>Sort <select data-f="order">${[["", "Relevance"], ["name", "Name"], ["brand", "Brand"], ["type", "Type"], ["spools", "Spools"], ["weight", "Weight left"]].map(([v, t]) => `<option value="${v}"${(filters.order || "") === v ? " selected" : ""}>${t}</option>`).join("")}</select></label>
        <button type="button" class="chip" data-t="desc" aria-pressed="${!!filters.desc}">Reverse</button></div>
      <div class="table-wrap"><table class="mat-table"><thead><tr><th>Colour</th><th>Name</th><th>Brand</th><th>Type</th><th>Spools</th><th>Weight left</th><th><span class="sr">Actions</span></th></tr></thead><tbody data-rows></tbody></table></div>
      <p data-empty hidden>No materials match. <button type="button" class="btn ghost" data-clear>Clear filters</button></p>
      <p><button type="button" class="btn" data-more hidden>Show more</button></p></div>`;
    wireHead();
    const body = main.querySelector("[data-rows]");
    const more = main.querySelector("[data-more]");
    const add = (page) => {
      body.insertAdjacentHTML("beforeend", page.rows.map((r) => `<tr>
        <td>${swatch(r.color_rgba)}</td><td><a href="#m/${esc(r.uuid)}">${esc(r.name)}</a></td><td>${esc(r.brand_name)}</td><td>${esc(r.type)}</td>
        <td class="num">${r.spools}${r.assigned_spools ? ` <small>(${r.assigned_spools} on a printer)</small>` : ""}</td><td class="num">${kg(r.remaining_g)}</td>
        <td><button type="button" class="btn ghost small" data-add-spool="${esc(r.uuid)}" data-name="${esc(r.name)}" aria-label="Add a spool of ${esc(r.name)}">+</button>
          <button type="button" class="btn ghost small" data-star="${esc(r.uuid)}" aria-pressed="${r.is_favourite}" aria-label="${r.is_favourite ? "Unstar" : "Star"} ${esc(r.name)}">${r.is_favourite ? "★" : "☆"}</button></td></tr>`).join(""));
      more.hidden = page.next === undefined;
      more.onclick = async () => add(await get(`materials?${query(page.next)}`));
    };
    add(first);
    main.querySelector("[data-empty]").hidden = first.rows.length > 0;
    const change = () => (saveFilters(), renderList());
    let t;
    main.querySelectorAll("[data-f]").forEach((el) => {
      const set = () => ((filters[el.dataset.f] = el.value || undefined), change());
      if (el.type === "search") el.oninput = () => (clearTimeout(t), (t = setTimeout(set, 300)));
      else el.onchange = set;
    });
    main.querySelectorAll("[data-t]").forEach((el) => (el.onclick = () => ((filters[el.dataset.t] = el.dataset.t === "in_stock" ? !filters.in_stock : !filters[el.dataset.t] || undefined), change())));
    main.querySelectorAll("[data-clear]").forEach((el) => (el.onclick = () => ((filters = {}), change())));
    body.onclick = async (e) => {
      const star = e.target.closest("[data-star]");
      const plus = e.target.closest("[data-add-spool]");
      try {
        if (star) {
          const on = star.getAttribute("aria-pressed") !== "true";
          await call(on ? "PUT" : "DELETE", `favourites/${encodeURIComponent(star.dataset.star)}`);
          star.setAttribute("aria-pressed", on);
          star.textContent = on ? "★" : "☆";
        }
        if (plus) await addSpoolDialog(plus.dataset.addSpool, plus.dataset.name);
      } catch (err) {
        toast(err.message);
      }
    };
  }

  // A material: its facts, then its spools (Connect Local's material page).
  // A label for a box or spool (ours, owner 2026-12-05: "qr / label … op de doos"): the label
  // editor in Prepare (#6), filled with the text and a QR code leading back here (label.js reads
  // `?machine=`, `?label=` and `?qr=`). With more than one label printer, the person picks one.
  // A material's or a spool's label (#330, `cellprint.js`) on a LabelWriter: 89 × 36 mm on a
  // large label, 25 × 13 mm on a small one. Without a LabelWriter, the label editor as before.
  async function printMaterial(material, spool, text, hash) {
    const printers = await (await fetch("api/cell-printers")).json();
    if (!printers.some((p) => !p.receipt)) return printLabel(text, hash);
    await CellPrint("", printers).open("material", [{ material, spool, url: `${location.origin}${location.pathname}${hash}` }]);
  }

  async function printLabel(text, hash) {
    const printers = (await (await fetch("api/machines")).json()).filter((x) => x.kind === "label");
    if (!printers.length) throw new Error("No label printer yet: add one to print labels");
    const go = (p) => (location.href = `prepare/label?machine=${encodeURIComponent(p.id)}&label=${encodeURIComponent(text)}&qr=${encodeURIComponent(`${location.origin}${location.pathname}${hash}`)}`);
    if (printers.length === 1) return go(printers[0]);
    dialog("Print a label", `<label class="wide">Label printer<select name="printer">${printers.map((p, i) => `<option value="${i}">${esc(p.name)}</option>`).join("")}</select></label>`, "Make label", async (form) => go(printers[form.elements.printer.value]));
  }

  async function renderMaterial(uuid) {
    const [m, list] = await Promise.all([get(`materials/${encodeURIComponent(uuid)}`), get(`materials/${encodeURIComponent(uuid)}/spools`)]);
    const f = m.custom || m.material || {};
    const range = (a, b, unit) => (f[a] != null || f[b] != null ? [f[a], f[b]].filter((x) => x != null).join("–") + unit : null);
    const facts = [
      ["Nozzle", range("min_print_temp", "max_print_temp", " °C")],
      ["Bed", range("min_bed_temp", "max_bed_temp", " °C")],
      ["Chamber", f.chamber_temp != null ? `${f.chamber_temp} °C` : range("min_chamber_temp", "max_chamber_temp", " °C")],
      ["Preheat", f.preheat_temp != null ? `${f.preheat_temp} °C` : null],
      ["Drying", f.drying_temp != null ? `${f.drying_temp} °C${f.drying_time_min != null ? ` for ${f.drying_time_min} min` : ""}` : null],
      ["Density", f.density != null ? `${f.density} g/cm³` : null],
      ["Hardness", f.hardness_shore_d != null ? `${f.hardness_shore_d} Shore D` : null],
    ].filter(([, v]) => v);
    const live = list.spools.filter((s) => !s.archived_at);
    main.innerHTML = `<p class="muted"><a href="#">Materials</a> › ${esc(m.name)}</p>
      <div class="mat-head"><h2>${esc(m.name)}</h2><span class="acts"><button type="button" class="btn ghost" data-label>Label</button><button type="button" class="btn ghost" data-star aria-pressed="${m.is_favourite}" aria-label="${m.is_favourite ? "Unstar" : "Star"}">${m.is_favourite ? "★" : "☆"}</button></span></div>
      <div class="card"><p class="muted">${esc([m.brand_name, m.type, m.class].filter(Boolean).join(" · "))}</p>
        <dl class="mat-facts">${facts.map(([k, v]) => `<div><dt>${k}</dt><dd>${esc(v)}</dd></div>`).join("")}
          <div><dt>Colour</dt><dd>${swatch(m.color_rgba)} <code>${esc(m.color_rgba)}</code></dd></div></dl>
        ${(f.tags || []).length ? `<p>${f.tags.map((t) => `<span class="tag">${esc(t)}</span>`).join(" ")}</p>` : ""}</div>
      <div class="card"><div class="mat-head"><h3>Spools</h3><button type="button" class="btn primary" data-add-spool>Add spool</button></div>
      ${live.length ? `<div class="table-wrap"><table class="mat-table"><thead><tr><th>#</th><th>Spool</th><th>Weight left</th><th>Storage location</th><th>Notes</th><th><span class="sr">Actions</span></th></tr></thead><tbody>
        ${live.map((s) => `<tr><td class="num">${s.id}${s.source === "printer" ? ' <span class="tag">NFC</span>' : ""}</td>
          <td>${esc((m.packages || []).find((p) => p.uuid === s.package_uuid)?.container_name || "—")}</td>
          <td class="num">${kg(s.remaining_weight_g)}${s.full_weight_g ? `<div class="bar" role="img" aria-label="${Math.round((100 * s.remaining_weight_g) / s.full_weight_g)} percent left"><i style="width:${Math.min(100, (100 * s.remaining_weight_g) / s.full_weight_g)}%"></i></div>` : ""}</td>
          <td>${esc(s.location)}${s.slot ? ` · slot ${s.slot}` : ""}</td><td>${esc(s.notes)}</td>
          <td><button type="button" class="btn ghost small" data-slabel="${s.id}">Label</button> <button type="button" class="btn ghost small" data-edit="${s.id}">Edit</button> <button type="button" class="btn ghost small" data-weigh="${s.id}">Weigh</button> <button type="button" class="btn ghost small" data-copy="${s.id}">Copy</button> <button type="button" class="btn ghost small" data-del="${s.id}">Delete</button></td></tr>`).join("")}
      </tbody></table></div>` : `<p class="muted">No spools of this material yet.</p>`}</div>`;
    main.querySelector("[data-star]").onclick = async (e) => {
      try {
        await call(m.is_favourite ? "DELETE" : "PUT", `favourites/${encodeURIComponent(uuid)}`);
        render();
      } catch (err) {
        toast(err.message);
      }
    };
    main.querySelector("[data-add-spool]").onclick = () => addSpoolDialog(uuid, m.name).catch((err) => toast(err.message));
    const temps = facts.filter(([k]) => k === "Nozzle" || k === "Bed").map(([k, v]) => `${k} ${v}`).join(" · ");
    const labelText = [m.name, [m.brand_name, m.type].filter(Boolean).join(" · "), temps].filter(Boolean).join("\n");
    main.querySelector("[data-label]").onclick = () => printMaterial(m, null, labelText, `#m/${uuid}`).catch((err) => toast(err.message));
    main.querySelector(".card:last-child").onclick = async (e) => {
      if (e.target.dataset.slabel) return printMaterial(m, live.find((x) => String(x.id) === e.target.dataset.slabel), `${labelText}\nSpool ${e.target.dataset.slabel}`, `#m/${uuid}`).catch((err) => toast(err.message));
      const id = e.target.dataset.edit || e.target.dataset.weigh || e.target.dataset.copy || e.target.dataset.del;
      if (!id) return;
      const s = live.find((x) => String(x.id) === id);
      try {
        if (e.target.dataset.edit) editSpool(s);
        if (e.target.dataset.weigh) await weighSpool(s);
        if (e.target.dataset.copy) {
          const body = { material_uuid: s.material_uuid, quantity: 1 };
          for (const k of ["package_uuid", "full_weight_g", "empty_weight_g", "length_mm", "remaining_weight_g", "location_id", "notes"]) if (s[k] !== undefined && s[k] !== "") body[k] = s[k];
          await call("POST", "spools", body);
          toast(`Spool ${id} copied`);
          render();
        }
        if (e.target.dataset.del && confirm(`Delete spool ${id}?`)) {
          await call("DELETE", `spools/${id}`);
          toast(`Spool ${id} deleted`);
          render();
        }
      } catch (err) {
        toast(err.message);
      }
    };
  }

  // Weigh (ours, #134): the spool on one of the space's scales; what is left is the scale's steady
  // weight in grams minus the empty spool, asked for here when the spool does not know it.
  async function weighSpool(s) {
    const { scales } = await get("scales");
    if (!scales.length) return toast("This space has no scale");
    const empty = s.empty_weight_g === undefined || s.empty_weight_g === null || s.empty_weight_g === "";
    dialog(`Weigh spool ${s.id}`, `<p class="wide"><small>Put the spool on the scale and wait until it shows a steady weight.</small></p>
      <label class="wide">Scale<select name="machine">${scales.map((c) => `<option value="${esc(c.id)}">${esc(c.name)}${c.line ? ` · ${esc(c.line)}` : c.online ? "" : " · offline"}</option>`).join("")}</select></label>
      ${empty ? `<label class="wide">Empty spool (g)<input name="empty_weight_g" inputmode="decimal" required></label><p class="wide"><small>This spool's empty weight is not known yet; it is kept with the spool.</small></p>` : `<p class="wide"><small>Empty spool: ${esc(s.empty_weight_g)} g</small></p>`}`, "Weigh", async (form) => {
      const body = { machine: form.elements.machine.value };
      if (empty) body.empty_weight_g = num(form, "empty_weight_g");
      const done = await call("POST", `spools/${s.id}/weigh`, body);
      toast(`Spool ${s.id}: ${kg(done.remaining_weight_g)} left`);
      render();
    });
  }

  // Edit spool: the fields PATCH /spools/{id} reads (§5.3); a field left alone is not sent.
  function editSpool(s) {
    dialog(`Edit spool ${s.id}`, `<p class="wide"><small>Change what the shelf holds. A field you leave alone stays as it is.</small></p>
      <label class="wide">Weight left (g)<input name="remaining_weight_g" inputmode="decimal" placeholder="${esc(s.remaining_weight_g)}"></label>
      ${locationField(s.location)}
      ${(() => {
        const l = locations.find((x) => x.id === s.location_id);
        return l?.slots ? `<label>Slot<select name="slot"><option value="">None</option>${Array.from({ length: l.slots }, (_, i) => `<option${s.slot === i + 1 ? " selected" : ""}>${i + 1}</option>`).join("")}</select></label>` : "";
      })()}
      <label class="wide">Notes<textarea name="notes" rows="2">${esc(s.notes)}</textarea></label>
      <label class="wide"><span><input type="checkbox" name="archived"> Archived</span></label>`, "Save", async (form) => {
      const body = {};
      const w = num(form, "remaining_weight_g");
      if (w !== undefined) body.remaining_weight_g = w;
      if (form.elements.location.value.trim() !== s.location) body.location_id = (await locationId(form.elements.location.value)) ?? 0;
      if (form.elements.notes.value !== s.notes) body.notes = form.elements.notes.value;
      if (form.elements.archived.checked) body.archived = true;
      await call("PATCH", `spools/${s.id}`, body);
      const slot = form.elements.slot ? Number(form.elements.slot.value) || null : undefined;
      if (slot !== undefined && body.location_id === undefined && slot !== (s.slot || null)) await call("PUT", `spools/${s.id}/slot`, { slot });
      toast(`Spool ${s.id} saved`);
      render();
    });
  }

  // The board (ours, owner 2026-12-05): a column per location; dropping a spool on a column is
  // PATCH /spools/{id} {location_id} (0: no location, §5.3); on a dry box slot also PUT /spools/{id}/slot.
  async function renderBoard() {
    const spools = [];
    for (let offset = 0; offset !== undefined; ) {
      const page = await get(`spools?limit=100&offset=${offset}`);
      spools.push(...page.spools);
      offset = page.next;
    }
    const first = await get("materials?limit=1");
    // #284 step 3: a column per printer tool (GET /printers/tools, then each printer's own tools for its
    // name and what it allows); a spool on a tool shows there, not in its location.
    const devices = [...new Set((await get("printers/tools")).tools.map((t) => t.device_id))];
    const printers = await Promise.all(devices.map((d) => get(`printers/${encodeURIComponent(d)}/tools`)));
    const tools = printers.flatMap((p) => p.tools.map((t) => ({ ...t, device: p.id, printer: p.name })));
    const onTool = (s) => tools.find((t) => t.assignment?.spool_id === s.id);
    const live = spools.filter((s) => !s.archived_at);
    const columns = [...locations.map((l) => ({ id: l.id, name: l.name, slots: l.slots || 0, model: l.model })), { id: 0, name: "No location", slots: 0 }];
    // A place a spool can go: a location, or a slot of a dry box ("id:slot").
    const places = columns.flatMap((c) => [{ v: `${c.id}`, name: c.name }, ...Array.from({ length: c.slots }, (_, i) => ({ v: `${c.id}:${i + 1}`, name: `${c.name} · slot ${i + 1}` }))]);
    places.unshift(...tools.map((t) => ({ v: `tool:${t.device}:${t.id}`, name: `${t.printer} · tool ${t.id}` })));
    const at = (s) => (onTool(s) ? `tool:${onTool(s).device}:${onTool(s).id}` : `${s.location_id || 0}${s.slot ? `:${s.slot}` : ""}`);
    const card = (s) => `<div class="card-spool" draggable="true" tabindex="0" data-spool="${s.id}">${swatch(s.color_rgba)} <b>#${s.id}</b> ${esc(s.material_name)}<br><small>${kg(s.remaining_weight_g)}</small>
      <label class="sr">Move spool ${s.id} to<select data-move="${s.id}">${places.map((p) => `<option value="${p.v}"${at(s) === p.v ? " selected" : ""}>${esc(p.name)}</option>`).join("")}</select></label></div>`;
    main.innerHTML = `${head(first)}${tabs("board")}
      <div class="mat-head"><p class="muted">Drag a spool to a printer, a location or a dry box slot.</p><button type="button" class="btn" data-new-loc>New location</button></div>
      <div class="board">${tools.map((t) => `<section class="col" data-tool="${esc(t.device)}" data-tool-id="${esc(t.id)}" aria-label="${esc(t.printer)} tool ${esc(t.id)}">
        <h3><span>${esc(t.printer)}${tools.filter((x) => x.device === t.device).length > 1 ? ` · tool ${esc(t.id)}` : ""}</span>${t.assignment && !t.unassign ? `<button type="button" class="btn ghost small" data-untool="${esc(t.device)}" data-tool-id="${esc(t.id)}">Remove</button>` : ""}</h3>
        <p class="muted"><small>${t.reported?.abbreviation ? `Reports ${esc(t.reported.abbreviation)}` : "Reports nothing"}${t.assign ? ` · ${esc(t.assign)}` : ""}</small></p>
        ${live.filter((s) => onTool(s) === t).map(card).join("") || (t.assignment ? `<p>${swatch(t.assignment.color_rgba)} ${esc(t.assignment.material_name || t.assignment.abbreviation || t.assignment.type)}</p>` : '<p class="muted"><small>Empty</small></p>')}</section>`).join("")}${columns.map((c) => `<section class="col" data-col="${c.id}" aria-label="${esc(c.name)}">
        <h3><span>${esc(c.name)}</span>${c.slots ? `<span class="tag">${c.slots} slot${c.slots === 1 ? "" : "s"}</span>` : ""}${c.id ? `<button type="button" class="btn ghost small" data-rename="${c.id}">Edit</button><button type="button" class="btn ghost small" data-delete="${c.id}">Delete</button>` : ""}</h3>
        ${c.model ? `<p class="muted"><small>${esc(c.model)}</small></p>` : ""}
        ${Array.from({ length: c.slots }, (_, i) => `<div class="slot" data-col="${c.id}" data-slot="${i + 1}" aria-label="${esc(c.name)} slot ${i + 1}"><b>${i + 1}</b>${live.filter((s) => !onTool(s) && s.location_id === c.id && s.slot === i + 1).map(card).join("") || '<small class="muted">empty</small>'}</div>`).join("")}
        ${live.filter((s) => !onTool(s) && (s.location_id || 0) === c.id && !s.slot).map(card).join("") || (c.slots ? "" : '<p class="muted"><small>Empty</small></p>')}</section>`).join("")}</div>`;
    wireHead();
    const move = async (id, to) => {
      if (String(to).startsWith("tool:")) {
        const [, device, toolId] = to.match(/^tool:(.*):([^:]*)$/);
        try {
          await call("PUT", `printers/${encodeURIComponent(device)}/tools/${encodeURIComponent(toolId)}`, { spool_id: Number(id) });
        } catch (err) {
          toast(err.message);
        }
        return render();
      }
      const [loc, slot] = String(to).split(":").map(Number);
      const s = live.find((x) => String(x.id) === String(id));
      try {
        // Off a printer first: a spool on a tool shows there whatever its location.
        const was = onTool(s);
        if (was) await call("DELETE", `printers/${encodeURIComponent(was.device)}/tools/${encodeURIComponent(was.id)}`);
        if ((s.location_id || 0) !== loc) await call("PATCH", `spools/${id}`, { location_id: loc });
        if ((s.slot || null) !== (slot || null)) await call("PUT", `spools/${id}/slot`, { slot: slot || null });
      } catch (err) {
        toast(err.message);
      }
      render();
    };
    main.querySelectorAll("[data-spool]").forEach((el) => (el.ondragstart = (e) => e.dataTransfer.setData("text/plain", el.dataset.spool)));
    main.querySelectorAll("[data-move]").forEach((el) => (el.onchange = () => move(el.dataset.move, el.value)));
    const tool = (path) => `printers/${encodeURIComponent(path.dataset.tool || path.dataset.untool)}/tools/${encodeURIComponent(path.dataset.toolId)}`;
    main.querySelectorAll("[data-tool]").forEach((col) => {
      col.ondragover = (e) => (e.preventDefault(), col.classList.add("over"));
      col.ondragleave = () => col.classList.remove("over");
      col.ondrop = async (e) => {
        e.preventDefault();
        try {
          await call("PUT", tool(col), { spool_id: Number(e.dataTransfer.getData("text/plain")) });
        } catch (err) {
          toast(err.message);
        }
        render();
      };
    });
    main.querySelectorAll("[data-untool]").forEach((b) => (b.onclick = async () => {
      try {
        await call("DELETE", tool(b));
      } catch (err) {
        toast(err.message);
      }
      render();
    }));
    main.querySelectorAll("[data-col]").forEach((col) => {
      col.ondragover = (e) => (e.preventDefault(), e.stopPropagation(), col.classList.add("over"));
      col.ondragleave = () => col.classList.remove("over");
      col.ondrop = (e) => (e.preventDefault(), e.stopPropagation(), move(e.dataTransfer.getData("text/plain"), col.dataset.slot ? `${col.dataset.col}:${col.dataset.slot}` : col.dataset.col));
    });
    // A location's dry box (ours): a model from filaments/dryboxes.json fills in its slots; both stay editable.
    const { dryboxes } = await get("dryboxes");
    const label = (b) => `${b.brand} ${b.model}`;
    const boxFields = (l = {}) => `<label class="wide">Dry box<select name="model"><option value="">Not a dry box</option>${dryboxes.map((b) => `<option value="${esc(label(b))}" data-slots="${b.slots}"${l.model === label(b) ? " selected" : ""}>${esc(label(b))} (${b.slots} slot${b.slots === 1 ? "" : "s"})</option>`).join("")}<option value="other"${l.slots && !l.model ? " selected" : ""}>Other dry box</option></select></label>
      <label>Slots<input name="slots" inputmode="numeric" value="${l.slots || ""}"></label>`;
    const wireBox = (d) => (d.querySelector("[name=model]").onchange = (e) => {
      const o = e.target.selectedOptions[0];
      d.querySelector("[name=slots]").value = o.dataset.slots || (e.target.value ? d.querySelector("[name=slots]").value : "");
    });
    const saveBox = async (id, form) => {
      const model = form.elements.model.value;
      const slots = num(form, "slots");
      await call("PUT", `locations/${id}/drybox`, model || slots ? { slots: slots ?? null, model: model && model !== "other" ? model : null } : { slots: null, model: null });
    };
    main.querySelector("[data-new-loc]").onclick = () =>
      wireBox(dialog("New location", `<label class="wide">Name<input name="name" required></label>${boxFields()}`, "Add", async (form) => {
        const l = await call("POST", "locations", { name: form.elements.name.value });
        if (form.elements.model.value || num(form, "slots")) await saveBox(l.id, form);
        render();
      }));
    main.querySelectorAll("[data-rename]").forEach((b) => (b.onclick = () => {
      const l = locations.find((x) => String(x.id) === b.dataset.rename);
      wireBox(dialog(`Edit ${l.name}`, `<label class="wide">Name<input name="name" required value="${esc(l.name)}"></label>${boxFields(l)}`, "Save", async (form) => {
        if (form.elements.name.value !== l.name) await call("PATCH", `locations/${l.id}`, { name: form.elements.name.value });
        await saveBox(l.id, form);
        render();
      }));
    }));
    main.querySelectorAll("[data-delete]").forEach((b) => (b.onclick = async () => {
      const l = locations.find((x) => String(x.id) === b.dataset.delete);
      if (!confirm(`Delete ${l.name}? Its spools stay, without a location.`)) return;
      try {
        await call("DELETE", `locations/${l.id}`);
      } catch (err) {
        toast(err.message);
      }
      render();
    }));
  }

  // Labels (ours): the tapes and rolls the label printers' profiles know (GET label-media) and the ones
  // the space has (label-rolls, with the caller's favourites and what each label printer has loaded).
  // Ours (owner 2026-12-05): the chips as on the filament tab, In stock on by default.
  // Kept with the list's filters under `labels` (owner 2026-12-05, "onthoud de label chips ook").
  let labelChips = { in_stock: true, favourites: false, assigned: false };
  async function renderLabels() {
    const [{ media }, { rolls, favourites, loaded }] = await Promise.all([get("label-media"), get("label-rolls"), loadLocations()]);
    const brands = [...new Set(media.map((m) => m.brand))];
    const size = (m) => (m.length_mm ? `${m.width_mm} × ${m.length_mm} mm` : `${m.width_mm} mm`);
    const same = (m) => (x) => x.brand === m.brand && x.media_id === m.id;
    const starred = (m) => favourites.some(same(m));
    const on = (m) => loaded.filter(same(m)).map((x) => x.machine);
    const mine = (m) => rolls.filter((r) => r.brand === m.brand && r.media_id === m.id);
    const where = (rs) => [...new Set(rs.map((r) => locations.find((l) => l.id === r.location_id)?.name).filter(Boolean))].join(", ");
    main.innerHTML = `${head()}${tabs("labels")}<div class="card">
      <div class="mat-filters"><input type="search" data-lq placeholder="Search tapes and rolls…" aria-label="Search tapes and rolls">
        <label>Maker<select data-lb><option value="">Any</option>${brands.map((b) => `<option>${esc(b)}</option>`).join("")}</select></label></div>
      <div class="chips">${[["favourites", "★ Favourites"], ["in_stock", "In stock"], ["assigned", "On a printer"]].map(([k, t]) => `<button type="button" class="chip" data-lchip="${k}" aria-pressed="${labelChips[k]}">${t}</button>`).join("")}</div>
      <div class="table-wrap"><table class="mat-table"><thead><tr><th>Number</th><th>Name</th><th>Maker</th><th>Size</th><th>Printers</th><th>Stock</th><th>Location</th><th>On</th><th></th></tr></thead><tbody data-lrows></tbody></table></div>
      <p class="muted" data-lcount></p></div>`;
    wireHead();
    const rows = main.querySelector("[data-lrows]");
    const show = () => {
      const words = main.querySelector("[data-lq]").value.toLowerCase().split(/\s+/).filter(Boolean);
      const brand = main.querySelector("[data-lb]").value;
      const hit = media.filter((m) => (!brand || m.brand === brand) && (!labelChips.in_stock || mine(m).length) && (!labelChips.favourites || starred(m)) && (!labelChips.assigned || on(m).length) && words.every((w) => `${m.id} ${(m.also || []).join(" ")} ${m.name} ${size(m)}`.toLowerCase().includes(w)));
      rows.innerHTML = hit
        .map((m, i) => {
          const rs = mine(m);
          return `<tr><td class="num"><b>${esc(m.id)}</b></td><td>${esc(m.name)}</td><td>${esc(m.brand)}</td><td class="num">${esc(size(m))}</td><td>${esc(m.printers.join(", "))}</td>
            <td class="num">${rs.length}</td><td>${esc(where(rs))}</td><td>${esc(on(m).join(", "))}</td>
            <td><button type="button" class="btn small ghost" data-lstar="${i}" aria-pressed="${starred(m)}" aria-label="Star ${esc(m.id)}">${starred(m) ? "★" : "☆"}</button> <button type="button" class="btn small ghost" data-ladd="${i}" aria-label="Add rolls of ${esc(m.id)}">+</button>${rs.length ? ` <button type="button" class="btn small ghost" data-ldel="${i}" aria-label="Remove one roll of ${esc(m.id)}">−</button>` : ""}</td></tr>`;
        })
        .join("");
      main.querySelector("[data-lcount]").textContent = `${hit.length} of ${media.length} tapes and rolls`;
      rows.querySelectorAll("[data-ladd]").forEach((b) => (b.onclick = () => {
        const m = hit[b.dataset.ladd];
        dialog(`Add rolls · ${m.id} ${m.name}`, `<label>Quantity<input name="quantity" inputmode="numeric" value="1"></label>${locationField()}
          <label class="wide">Notes<textarea name="notes" rows="2"></textarea></label>`, "Add rolls", async (form) => {
          const location_id = await locationId(form.elements.location.value);
          await call("POST", "label-rolls", { brand: m.brand, media_id: m.id, quantity: num(form, "quantity"), location_id, notes: form.elements.notes.value });
          toast(`${m.id} added`);
          renderLabels();
        });
      }));
      rows.querySelectorAll("[data-lstar]").forEach((b) => (b.onclick = async () => {
        const m = hit[b.dataset.lstar];
        try {
          await call(starred(m) ? "DELETE" : "PUT", "label-favourites", { brand: m.brand, media_id: m.id });
          renderLabels();
        } catch (err) {
          toast(err.message);
        }
      }));
      rows.querySelectorAll("[data-ldel]").forEach((b) => (b.onclick = async () => {
        const m = hit[b.dataset.ldel];
        try {
          await call("DELETE", `label-rolls/${mine(m).at(-1).id}`);
          toast(`One roll of ${m.id} removed`);
          renderLabels();
        } catch (err) {
          toast(err.message);
        }
      }));
    };
    main.querySelector("[data-lq]").oninput = show;
    main.querySelector("[data-lb]").onchange = show;
    main.querySelectorAll("[data-lchip]").forEach((b) => (b.onclick = () => {
      labelChips[b.dataset.lchip] = !labelChips[b.dataset.lchip];
      b.setAttribute("aria-pressed", labelChips[b.dataset.lchip]);
      saveFilters();
      show();
    }));
    show();
  }

  // Laser sheets (ours, owner 2026-12-08, item 8 of docs/notes/hub-extras.md): sheets and, per laser
  // model, the settings that work on them. Shown only: nothing goes to a laser.
  async function renderLaser() {
    const { sheets, lasers } = await get("laser-sheets");
    const fmt = (x) => esc(String(x));
    const rows = sheets
      .map((s, i) => {
        const set = s.settings
          .map((t) => `<tr><td>${esc(t.model)}</td><td>${esc(t.operation)}</td><td class="num">${fmt(t.power_pct)} %</td><td class="num">${fmt(t.speed_mm_min)} mm/min</td><td class="num">${fmt(t.passes)}</td><td>${esc(t.notes)}</td>
            <td><button type="button" class="btn small ghost" data-xset="${t.id}" aria-label="Remove this setting">−</button></td></tr>`)
          .join("");
        return `<div class="card"><div class="mat-head"><div><h3>${esc(s.name)} · ${fmt(s.thickness_mm)} mm</h3>${s.notes ? `<p class="subtitle">${esc(s.notes)}</p>` : ""}</div>
          <div class="acts"><button type="button" class="btn small ghost" data-addset="${i}"${lasers.length ? "" : " disabled"}>+ Setting</button><button type="button" class="btn small ghost" data-xsheet="${i}">Remove sheet</button></div></div>
          ${set ? `<div class="table-wrap"><table class="mat-table"><thead><tr><th>Laser</th><th>Operation</th><th>Power</th><th>Speed</th><th>Passes</th><th>Note</th><th></th></tr></thead><tbody>${set}</tbody></table></div>` : `<p class="muted">No settings yet.</p>`}</div>`;
      })
      .join("");
    main.innerHTML = `${head()}${tabs("laser")}<div class="card"><div class="acts"><button type="button" class="btn primary" data-addsheet>+ Laser sheet</button></div>
      <p class="muted">Settings are shown here and on a laser's Control tab; nothing is sent to the laser.</p></div>${rows || `<p class="muted">No laser sheets yet.</p>`}`;
    wireHead();
    const act = async (fn, text) => {
      try {
        await fn();
        toast(text);
        renderLaser();
      } catch (err) {
        toast(err.message);
      }
    };
    main.querySelector("[data-addsheet]").onclick = () =>
      dialog("Add laser sheet", `<label class="wide">Name<input name="name" required placeholder="Plywood, birch"></label><label>Thickness (mm)<input name="thickness_mm" inputmode="decimal" required></label>
        <label class="wide">Notes<textarea name="notes" rows="2"></textarea></label>`, "Add sheet", async (form) => {
        await call("POST", "laser-sheets", { name: form.elements.name.value, thickness_mm: num(form, "thickness_mm"), notes: form.elements.notes.value });
        toast("Sheet added");
        renderLaser();
      });
    main.querySelectorAll("[data-addset]").forEach((b) => (b.onclick = () => {
      const s = sheets[b.dataset.addset];
      dialog(`Add setting · ${s.name}`, `<label class="wide">Laser<select name="profile">${lasers.map((l) => `<option value="${esc(l.profile)}">${esc(l.name)}</option>`).join("")}</select></label>
        <label>Operation<select name="operation"><option>cut</option><option>engrave</option><option>score</option></select></label>
        <label>Power (%)<input name="power_pct" inputmode="decimal" required></label><label>Speed (mm/min)<input name="speed_mm_min" inputmode="decimal" required></label>
        <label>Passes<input name="passes" inputmode="numeric" value="1" required></label><label class="wide">Notes<textarea name="notes" rows="2"></textarea></label>`, "Add setting", async (form) => {
        await call("POST", `laser-sheets/${s.id}/settings`, { profile: form.elements.profile.value, operation: form.elements.operation.value, power_pct: num(form, "power_pct"), speed_mm_min: num(form, "speed_mm_min"), passes: num(form, "passes"), notes: form.elements.notes.value });
        toast("Setting added");
        renderLaser();
      });
    }));
    main.querySelectorAll("[data-xsheet]").forEach((b) => (b.onclick = () => {
      const s = sheets[b.dataset.xsheet];
      if (confirm(`Remove ${s.name} and its settings?`)) act(() => call("DELETE", `laser-sheets/${s.id}`), "Sheet removed");
    }));
    main.querySelectorAll("[data-xset]").forEach((b) => (b.onclick = () => act(() => call("DELETE", `laser-settings/${b.dataset.xset}`), "Setting removed")));
  }

  async function render() {
    try {
      await loadLocations();
      const h = location.hash;
      if (h.startsWith("#m/")) await renderMaterial(decodeURIComponent(h.slice(3)));
      else if (h === "#board") await renderBoard();
      else if (h === "#labels") await renderLabels();
      else if (h === "#laser") await renderLaser();
      else await renderList();
    } catch (err) {
      main.innerHTML = `<h2>Materials</h2><p class="lede">Materials could not be loaded: ${esc(err.message)}</p>`;
    }
  }
  window.addEventListener("hashchange", render);
  get("list-filters")
    // Ours (owner 2026-12-05, "standaard filter in stock"): In stock is on unless it was turned off
    // (saved as false); after Clear it is on again at the next load.
    .then((f) => {
      filters = Object.fromEntries(Object.entries(f.filters || {}).filter(([k]) => FILTER_KEYS.includes(k)));
      const l = f.filters?.labels;
      if (l && typeof l === "object") labelChips = { ...labelChips, ...l };
    })
    .catch(() => {})
    .then(() => (filters.in_stock ??= true))
    .finally(render);
})();
