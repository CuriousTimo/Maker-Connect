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
    <label>Full weight (g)<input name="full_weight_g" inputmode="decimal" value="${esc(pkg.net_weight_g ?? "")}"></label>
    <label>Empty spool weight (g)<input name="empty_weight_g" inputmode="decimal" value="${esc(pkg.empty_weight_g ?? "")}"></label>
    <label>Length (mm)<input name="length_mm" inputmode="decimal" value="${esc(pkg.length_mm ?? "")}"></label>
    <label>Weight left (g)<input name="remaining_weight_g" inputmode="decimal"></label>
    ${locationField()}
    <label class="wide">Notes<textarea name="notes" rows="2"></textarea></label>`;
  // POST /spools with what was filled in; absent fields are not sent (§5.1).
  async function addSpools(form, material_uuid) {
    const body = { material_uuid, quantity: num(form, "quantity") };
    for (const k of ["full_weight_g", "empty_weight_g", "length_mm", "remaining_weight_g"]) {
      const v = num(form, k);
      if (v !== undefined) body[k] = v;
    }
    // As Connect Local (observed 2026-12-05): no Weight left → full − empty is sent; neither → no adding.
    if (body.remaining_weight_g === undefined) {
      if (body.full_weight_g === undefined || body.empty_weight_g === undefined) throw new Error("Fill in Weight left, or Full weight and Empty spool weight.");
      body.remaining_weight_g = body.full_weight_g - body.empty_weight_g;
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
      await addSpools(form, uuid);
      render();
    });
    // A package fills in its weights and length; all stay editable.
    d.querySelector("[name=package]").onchange = (e) => {
      const p = packages.find((x) => x.uuid === e.target.value) || {};
      for (const [field, key] of [["full_weight_g", "net_weight_g"], ["empty_weight_g", "empty_weight_g"], ["length_mm", "length_mm"]]) {
        d.querySelector(`[name=${field}]`).value = p[key] ?? "";
      }
    };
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
      await addSpools(form, chosen.uuid);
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
            for (const [field, key] of [["full_weight_g", "net_weight_g"], ["empty_weight_g", "empty_weight_g"], ["length_mm", "length_mm"]]) {
              step2.querySelector(`[name=${field}]`).value = p[key] ?? "";
            }
          };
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
  const saveFilters = () => call("PUT", "list-filters", { filters }).catch(() => {});
  const query = (offset) => {
    const p = new URLSearchParams();
    for (const k of FILTER_KEYS) if (filters[k]) p.set(k, filters[k] === true ? "true" : filters[k]);
    if (offset) p.set("offset", offset);
    return p.toString();
  };
  const COLOURS = ["black", "white", "grey", "red", "orange", "yellow", "green", "blue", "purple", "pink", "brown", "natural"];

  const tabs = (current) => `<div class="tabs" role="tablist" aria-label="Materials">
    <a href="#" role="tab" aria-selected="${current === "list"}">Filament and resin</a>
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
    main.querySelectorAll("[data-t]").forEach((el) => (el.onclick = () => ((filters[el.dataset.t] = !filters[el.dataset.t] || undefined), change())));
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
      <div class="mat-head"><h2>${esc(m.name)}</h2><button type="button" class="btn ghost" data-star aria-pressed="${m.is_favourite}" aria-label="${m.is_favourite ? "Unstar" : "Star"}">${m.is_favourite ? "★" : "☆"}</button></div>
      <div class="card"><p class="muted">${esc([m.brand_name, m.type, m.class].filter(Boolean).join(" · "))}</p>
        <dl class="mat-facts">${facts.map(([k, v]) => `<div><dt>${k}</dt><dd>${esc(v)}</dd></div>`).join("")}
          <div><dt>Colour</dt><dd>${swatch(m.color_rgba)} <code>${esc(m.color_rgba)}</code></dd></div></dl>
        ${(f.tags || []).length ? `<p>${f.tags.map((t) => `<span class="tag">${esc(t)}</span>`).join(" ")}</p>` : ""}</div>
      <div class="card"><div class="mat-head"><h3>Spools</h3><button type="button" class="btn primary" data-add-spool>Add spool</button></div>
      ${live.length ? `<div class="table-wrap"><table class="mat-table"><thead><tr><th>#</th><th>Spool</th><th>Weight left</th><th>Storage location</th><th>Notes</th><th><span class="sr">Actions</span></th></tr></thead><tbody>
        ${live.map((s) => `<tr><td class="num">${s.id}${s.source === "printer" ? ' <span class="tag">NFC</span>' : ""}</td>
          <td>${esc((m.packages || []).find((p) => p.uuid === s.package_uuid)?.container_name || "—")}</td>
          <td class="num">${kg(s.remaining_weight_g)}${s.full_weight_g ? `<div class="bar" role="img" aria-label="${Math.round((100 * s.remaining_weight_g) / s.full_weight_g)} percent left"><i style="width:${Math.min(100, (100 * s.remaining_weight_g) / s.full_weight_g)}%"></i></div>` : ""}</td>
          <td>${esc(s.location)}</td><td>${esc(s.notes)}</td>
          <td><button type="button" class="btn ghost small" data-edit="${s.id}">Edit</button> <button type="button" class="btn ghost small" data-copy="${s.id}">Copy</button> <button type="button" class="btn ghost small" data-del="${s.id}">Delete</button></td></tr>`).join("")}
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
    main.querySelector(".card:last-child").onclick = async (e) => {
      const id = e.target.dataset.edit || e.target.dataset.copy || e.target.dataset.del;
      if (!id) return;
      const s = live.find((x) => String(x.id) === id);
      try {
        if (e.target.dataset.edit) editSpool(s);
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

  // Edit spool: the fields PATCH /spools/{id} reads (§5.3); a field left alone is not sent.
  function editSpool(s) {
    dialog(`Edit spool ${s.id}`, `<p class="wide"><small>Change what the shelf holds. A field you leave alone stays as it is.</small></p>
      <label class="wide">Weight left (g)<input name="remaining_weight_g" inputmode="decimal" placeholder="${esc(s.remaining_weight_g)}"></label>
      ${locationField(s.location)}
      <label class="wide">Notes<textarea name="notes" rows="2">${esc(s.notes)}</textarea></label>
      <label class="wide"><span><input type="checkbox" name="archived"> Archived</span></label>`, "Save", async (form) => {
      const body = {};
      const w = num(form, "remaining_weight_g");
      if (w !== undefined) body.remaining_weight_g = w;
      if (form.elements.location.value.trim() !== s.location) body.location_id = (await locationId(form.elements.location.value)) ?? 0;
      if (form.elements.notes.value !== s.notes) body.notes = form.elements.notes.value;
      if (form.elements.archived.checked) body.archived = true;
      await call("PATCH", `spools/${s.id}`, body);
      toast(`Spool ${s.id} saved`);
      render();
    });
  }

  // The board (ours, owner 2026-12-05): a column per location; dropping a spool on a column is
  // PATCH /spools/{id} {location_id} (0: no location, §5.3). Locations only for now: no printer
  // tools (#284), no dry box slots.
  async function renderBoard() {
    const spools = [];
    for (let offset = 0; offset !== undefined; ) {
      const page = await get(`spools?limit=100&offset=${offset}`);
      spools.push(...page.spools);
      offset = page.next;
    }
    const first = await get("materials?limit=1");
    const live = spools.filter((s) => !s.archived_at);
    const columns = [...locations.map((l) => ({ id: l.id, name: l.name })), { id: 0, name: "No location" }];
    const card = (s) => `<div class="card-spool" draggable="true" tabindex="0" data-spool="${s.id}">${swatch(s.color_rgba)} <b>#${s.id}</b> ${esc(s.material_name)}<br><small>${kg(s.remaining_weight_g)}</small>
      <label class="sr">Move spool ${s.id} to<select data-move="${s.id}">${columns.map((c) => `<option value="${c.id}"${(s.location_id || 0) === c.id ? " selected" : ""}>${esc(c.name)}</option>`).join("")}</select></label></div>`;
    main.innerHTML = `${head(first)}${tabs("board")}
      <div class="mat-head"><p class="muted">Drag a spool to a location.</p><button type="button" class="btn" data-new-loc>New location</button></div>
      <div class="board">${columns.map((c) => `<section class="col" data-col="${c.id}" aria-label="${esc(c.name)}">
        <h3><span>${esc(c.name)}</span>${c.id ? `<button type="button" class="btn ghost small" data-rename="${c.id}">Rename</button><button type="button" class="btn ghost small" data-delete="${c.id}">Delete</button>` : ""}</h3>
        ${live.filter((s) => (s.location_id || 0) === c.id).map(card).join("") || '<p class="muted"><small>Empty</small></p>'}</section>`).join("")}</div>`;
    wireHead();
    const move = async (id, to) => {
      try {
        await call("PATCH", `spools/${id}`, { location_id: Number(to) });
      } catch (err) {
        toast(err.message);
      }
      render();
    };
    main.querySelectorAll("[data-spool]").forEach((el) => (el.ondragstart = (e) => e.dataTransfer.setData("text/plain", el.dataset.spool)));
    main.querySelectorAll("[data-move]").forEach((el) => (el.onchange = () => move(el.dataset.move, el.value)));
    main.querySelectorAll("[data-col]").forEach((col) => {
      col.ondragover = (e) => (e.preventDefault(), col.classList.add("over"));
      col.ondragleave = () => col.classList.remove("over");
      col.ondrop = (e) => (e.preventDefault(), move(e.dataTransfer.getData("text/plain"), col.dataset.col));
    });
    main.querySelector("[data-new-loc]").onclick = () =>
      dialog("New location", `<label class="wide">Name<input name="name" required></label>`, "Add", async (form) => {
        await call("POST", "locations", { name: form.elements.name.value });
        render();
      });
    main.querySelectorAll("[data-rename]").forEach((b) => (b.onclick = () => {
      const l = locations.find((x) => String(x.id) === b.dataset.rename);
      dialog(`Rename ${l.name}`, `<label class="wide">Name<input name="name" required value="${esc(l.name)}"></label>`, "Save", async (form) => {
        await call("PATCH", `locations/${l.id}`, { name: form.elements.name.value });
        render();
      });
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

  async function render() {
    try {
      await loadLocations();
      const h = location.hash;
      if (h.startsWith("#m/")) await renderMaterial(decodeURIComponent(h.slice(3)));
      else if (h === "#board") await renderBoard();
      else await renderList();
    } catch (err) {
      main.innerHTML = `<h2>Materials</h2><p class="lede">Materials could not be loaded: ${esc(err.message)}</p>`;
    }
  }
  window.addEventListener("hashchange", render);
  get("list-filters")
    .then((f) => (filters = Object.fromEntries(Object.entries(f.filters || {}).filter(([k]) => FILTER_KEYS.includes(k)))))
    .catch(() => {})
    .finally(render);
})();
