// A cell's sticker and receipt (ours, UI only; the design: owner, 2026-12-09): drawn in the browser
// on the printer's own dots, shown first, then sent as the label editor sends a page
// (`label.js` `send`): the PNG to `api/files`, then `files/{id}/print` with the printer.
//
// - Sticker: a label printer's roll with labels on its page (`roll.cells`, DYMO Connect's, e.g.
//   w72h72.2: two 13 × 25 mm labels side by side), one measurement a label, read along its length.
// - Receipt: the Star (`receipt`), one measurement a page of the paper chosen on its page.
// - Material (#330, design: owner 2026-12-09): a material or a spool from its OpenPrintTag data;
//   89 × 36 mm on a large label (the 450's Large Address), 25 × 13 mm on a small one (the 320's
//   w72h72.2, two a page).
//
// The design is in design units of 1/8 mm; each is drawn at the printer's dpi, black or white.
const CellPrint = (root, printers) => {
  const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
  if (!document.getElementById("cellprint-style")) {
    const style = document.createElement("style");
    style.id = "cellprint-style";
    style.textContent = `dialog.cellprint { max-width: min(720px, 94vw); }
dialog.cellprint .cp-pages { display: flex; flex-wrap: wrap; gap: 12px; max-height: 60vh; overflow: auto; padding: 8px; background: var(--bg-sunken, #e9e6df); }
dialog.cellprint .cp-page { display: block; background: #fff; image-rendering: pixelated; max-width: 100%; height: auto; box-shadow: 0 0 0 1px var(--line, #ccc); }
dialog.cellprint .acts { display: flex; justify-content: flex-end; gap: 8px; margin-top: 12px; }`;
    document.head.append(style);
  }
  const SANS = "'Noto Sans', sans-serif", NARROW = "'Archivo Narrow', sans-serif", MONO = "'Noto Sans Mono', monospace";

  // The hub's own fonts (#308), as the label editor loads them.
  let fontsReady;
  const fonts = () => (fontsReady ||= Promise.all([["Noto Sans", "noto-sans.woff2"], ["Archivo Narrow", "archivo-narrow.woff2"], ["Noto Sans Mono", "noto-sans-mono.woff2"]].map(async ([family, file]) => {
    const r = await fetch(`${root}prepare/fonts/${file}`);
    if (!r.ok) throw new Error(`The font ${family} did not load`);
    document.fonts.add(await new FontFace(family, await r.arrayBuffer(), { weight: "100 900" }).load());
  })));

  // The logo in black and white: the house black, its MC white, the words black (thermal paper has
  // no house colour). `logo.svg` the mark, `logo-large.svg` the mark and the words.
  const logos = {};
  // `black`: every part black (the OpenPrintTag mark, its orange too).
  // A file, or an <svg> on the page (the OpenPrintTag mark in Materials' credit).
  async function logo(file, black = false) {
    if (logos[file]) return logos[file];
    const svg = typeof file === "string" ? new DOMParser().parseFromString(await (await fetch(`${root}${file}`)).text(), "image/svg+xml").documentElement : file;
    const [x, y, w, h] = svg.getAttribute("viewBox").split(/\s+/).map(Number);
    const paths = [...svg.querySelectorAll("path")].map((p, i) => ({ d: new Path2D(p.getAttribute("d")), white: !black && i === 1 }));
    return (logos[file] = { x, y, w, h, paths });
  }
  function drawLogo(ctx, l, x, y, height) {
    const k = height / l.h;
    ctx.save();
    ctx.translate(x, y);
    ctx.scale(k, k);
    ctx.translate(-l.x, -l.y);
    for (const p of l.paths) { ctx.fillStyle = p.white ? "#fff" : "#000"; ctx.fill(p.d); }
    ctx.restore();
  }

  // The report's address as a QR code, from the hub (`/api/codes`), drawn on whole dots.
  async function qr(id) { return qrOf(new URL(`${root}measurements/${id}`, location.href).href); }
  async function qrOf(url) {
    const r = await fetch(`${root}api/codes?kind=qr&data=${encodeURIComponent(url)}`);
    if (!r.ok) throw new Error(await r.text());
    return r.json();
  }
  function drawQr(ctx, code, x, y, side) {
    const m = Math.max(1, Math.floor(side / code.size));
    const x0 = Math.round(x + (side - m * code.size) / 2), y0 = Math.round(y + (side - m * code.size) / 2);
    ctx.fillStyle = "#000";
    code.rows.forEach((row, r) => { for (let c = 0; c < code.size; c++) if (row[c] === "1") ctx.fillRect(x0 + c * m, y0 + r * m, m, m); });
  }

  const pad2 = (n) => String(n).padStart(2, "0");
  const day = (t) => { const d = new Date(t * 1000); return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}`; };
  const when = (t) => { const d = new Date(t * 1000); return `${day(t)} ${pad2(d.getHours())}:${pad2(d.getMinutes())}`; };
  const hhmm = (t) => { const d = new Date(t * 1000); return `${pad2(d.getHours())}:${pad2(d.getMinutes())}`; };
  const dur = (s) => { const m = Math.round(s / 60); return m < 60 ? `${m} min` : `${(m / 60) | 0} h ${m % 60} min`; };
  const num = (v, d = 0) => Number(v).toFixed(d);

  function font(ctx, weight, size, family, spacing = 0) {
    ctx.font = `${weight} ${size}px ${family}`;
    if ("letterSpacing" in ctx) ctx.letterSpacing = `${spacing}px`;
  }
  const text = (ctx, s, x, y, align = "left") => { ctx.textAlign = align; ctx.fillText(s, x, y); };

  // Black or white only: what the printer prints.
  function toBlackAndWhite(canvas) {
    const ctx = canvas.getContext("2d");
    const img = ctx.getImageData(0, 0, canvas.width, canvas.height);
    const d = img.data;
    for (let i = 0; i < d.length; i += 4) {
      const v = d[i + 3] < 128 || d[i] * 0.3 + d[i + 1] * 0.59 + d[i + 2] * 0.11 > 150 ? 255 : 0;
      d[i] = d[i + 1] = d[i + 2] = v; d[i + 3] = 255;
    }
    ctx.putImageData(img, 0, 0);
  }
  function blank(w, h) {
    const canvas = document.createElement("canvas");
    canvas.width = w; canvas.height = h;
    const ctx = canvas.getContext("2d");
    ctx.fillStyle = "#fff"; ctx.fillRect(0, 0, w, h);
    ctx.textBaseline = "alphabetic";
    return { canvas, ctx };
  }

  // The part of a label's cell the page prints (DYMO Connect's labels run past the PPD's imageable
  // area, e.g. w72h72.2's 150 × 300 dots against a page of 271 × 254), as [x, y, w, h] dots.
  function printed(cell, page) {
    const [x0, y0] = [Math.max(0, Math.round(cell[0])), Math.max(0, Math.round(cell[1]))];
    const [x1, y1] = [Math.min(page[0], Math.round(cell[0] + cell[2])), Math.min(page[1], Math.round(cell[1] + cell[3]))];
    return [x0, y0, x1 - x0, y1 - y0];
  }
  // A design of dw × dh units in its cell, turned to read along the label's long side and centred:
  // `draw(k)` draws the QR code on whole dots, then the rest after `ctx.scale(k, k)`.
  function place(ctx, cell, page, dw, dh, draw) {
    const [cx, cy, cw, ch] = printed(cell, page);
    const turned = ch > cw, L = turned ? ch : cw, S = turned ? cw : ch;
    const k = Math.min(L / dw, S / dh);
    ctx.save();
    ctx.translate(cx, cy);
    if (turned) { ctx.translate(0, ch); ctx.rotate(-Math.PI / 2); }
    ctx.translate(Math.round((L - dw * k) / 2), Math.round((S - dh * k) / 2));
    draw(k);
    ctx.restore();
  }
  // Text at `size`, smaller until it fits `width`.
  function fit(ctx, s, width, weight, size, family, spacing = 0) {
    for (; size > 6; size--) { font(ctx, weight, size, family, spacing); if (ctx.measureText(s).width <= width) break; }
  }

  // One sticker in its cell of the page: 203 × 99 design units (25 × 13 mm).
  async function sticker(ctx, cell, page, m, code, mark) {
    place(ctx, cell, page, 203, 99, (k) => {
    drawQr(ctx, code, 6 * k, 6 * k, 87 * k);
    ctx.scale(k, k);
    ctx.fillStyle = "#000";
    const x = 101;
    drawLogo(ctx, mark, x, 10, 17.5);
    font(ctx, 700, 24, MONO, -1.5);
    text(ctx, m.cell || `#${m.id}`, x + 23.5, 27.5);
    ctx.fillRect(x, 32, 94, 2);
    font(ctx, 800, 22, NARROW);
    const mah = m.discharged ? num(m.discharged[0]) : "–";
    text(ctx, mah, x, 56);
    const w = ctx.measureText(mah).width;
    font(ctx, 700, 12, SANS);
    text(ctx, " mAh", x + w, 56);
    font(ctx, 700, 12, SANS);
    text(ctx, m.esr_mohm != null ? `${num(m.esr_mohm)} mΩ` : "ESR –", x, 72);
    font(ctx, 600, 11, NARROW);
    text(ctx, day(m.started), x, 86);
    });
  }

  // A material's facts as its labels print them (#330), from its OpenPrintTag data.
  function materialFacts(it) {
    const m = it.material, f = m.custom || m.material || {};
    const range = (a, b) => [f[a], f[b]].filter((v) => v != null).join("–");
    const type = (m.type || f.type || "").toUpperCase();
    const name = (m.name || "").toUpperCase();
    const rgb = /^#?([0-9a-f]{6})/i.exec(m.color_rgba || "");
    const s = it.spool;
    const pkg = s && (m.packages || []).find((p) => p.uuid === s.package_uuid);
    const g = s && (pkg?.net_weight_g ?? s.remaining_weight_g);
    return {
      type, name,
      short: type && name.startsWith(type + " ") ? name.slice(type.length + 1) : name,
      brand: (m.brand_name || "").toUpperCase(),
      colour: [rgb ? `#${rgb[1].toUpperCase()}` : "", f.density != null ? `${f.density} g/cm³` : ""].filter(Boolean).join(" · "),
      nozzle: range("min_print_temp", "max_print_temp"),
      bed: range("min_bed_temp", "max_bed_temp"),
      spool: s ? `#${s.id}` : "",
      weight: g != null ? `${Math.round(g)} g` : "",
    };
  }

  // 89 × 36 mm: 712 × 288 design units (the design's mockup, 8 px a mm).
  function materialLarge(ctx, cell, page, it, code, marks) {
    const t = materialFacts(it);
    place(ctx, cell, page, 712, 288, (k) => {
      drawQr(ctx, code, (16 + 24) * k, (288 - 16 - 176) * k, 176 * k);
      ctx.scale(k, k);
      ctx.fillStyle = "#000";
      ctx.fillRect(16, 16, 224, 78);
      ctx.fillStyle = "#fff";
      fit(ctx, t.type || "—", 208, 700, 60, NARROW);
      text(ctx, t.type || "—", 16 + 112, 16 + 8 + 47, "center");
      ctx.fillStyle = "#000";
      const x = 258, w = 712 - 20 - x;
      drawLogo(ctx, marks.opt, x + w - 73, 16, 22);
      fit(ctx, t.brand, w - 85, 700, 17, SANS, 2);
      text(ctx, t.brand, x, 16 + 15);
      fit(ctx, t.name, w, 700, 50, NARROW);
      text(ctx, t.name, x, 16 + 21 + 4 + 40);
      font(ctx, 400, 16, MONO);
      text(ctx, t.colour, x, 16 + 21 + 4 + 51 + 2 + 15);
      const gy = 160;
      ctx.fillRect(x, gy, w, 3);
      ctx.fillRect(x, gy + 3 + 8 + 13 + 2 + 34 + 8, w, 3);
      [["NOZZLE", t.nozzle], ["BED", t.bed]].forEach(([label, v], i) => {
        const cx = x + i * (w + 12) / 2;
        font(ctx, 700, 13, SANS, 1.5); text(ctx, label, cx, gy + 3 + 8 + 10);
        fit(ctx, v ? `${v} °C` : "–", (w - 12) / 2, 700, 34, NARROW); text(ctx, v ? `${v} °C` : "–", cx, gy + 3 + 8 + 13 + 2 + 26);
      });
      font(ctx, 600, 17, SANS);
      text(ctx, [t.spool && `Spool ${t.spool}`, t.weight].filter(Boolean).join(" · "), x, 288 - 16 - 4);
      drawLogo(ctx, marks.mc, 712 - 20 - 22, 288 - 16 - 22, 22);
    });
  }

  // 25 × 13 mm: 203 × 99 design units (the design's mockup).
  function materialSmall(ctx, cell, page, it, code, marks) {
    const t = materialFacts(it);
    place(ctx, cell, page, 203, 99, (k) => {
      drawQr(ctx, code, 6 * k, 6 * k, 87 * k);
      ctx.scale(k, k);
      const x = 101, w = 203 - 8 - x;
      let y = 11;
      ctx.fillStyle = "#000";
      ctx.fillRect(x, y, w, 24);
      ctx.fillStyle = "#fff";
      font(ctx, 700, 14, NARROW);
      const sw = t.spool ? ctx.measureText(t.spool).width : 0;
      text(ctx, t.spool, x + w - 5, y + 18, "right");
      fit(ctx, t.type || "—", w - 10 - sw - 4, 700, 21, NARROW);
      text(ctx, t.type || "—", x + 5, y + 18);
      ctx.fillStyle = "#000";
      y += 24 + 3;
      fit(ctx, t.short, w, 700, 17, NARROW); text(ctx, t.short, x, y + 13);
      y += 17 + 3;
      const temps = [t.nozzle && `${t.nozzle}°`, t.bed && `${t.bed}°`].filter(Boolean).join(" · ");
      fit(ctx, temps, w, 700, 13, NARROW); text(ctx, temps, x, y + 10);
      y += 14 + 3;
      font(ctx, 600, 11, SANS); text(ctx, t.weight, x, y + 10);
      drawLogo(ctx, marks.mc, x + w - 13, y, 13);
    });
  }

  // The receipt: 576 design units wide (72 mm), as long as it needs; drawn at the paper's dots.
  async function receipt(m, code, big, W, k) {
    const rows = [
      ["Charge", m.charged != null ? `${num(m.charged)} mAh` : "–"],
      ["ESR (DC)", m.esr_mohm != null ? `${num(m.esr_mohm)} mΩ` : "–"],
      ["Start voltage", m.start_v != null ? `${num(m.start_v, 2)} V` : "–"],
      ["Stored voltage", m.stored_v != null ? `${num(m.stored_v, 2)} V` : "not reached"],
      ["Cycles", m.cycles != null ? String(m.cycles) : "–"],
      ["Temp. discharging", m.temp_discharging ? `${m.temp_discharging[0]} / ${m.temp_discharging[1]} °C` : "–"],
      ["Temp. charging", m.temp_charging ? `${m.temp_charging[0]} / ${m.temp_charging[1]} °C` : "–"],
      ["Duration", dur(m.duration)],
    ];
    // A phase shorter than 30 s is left out (a moment's Resting), except the last.
    const phases = m.phases.filter((p, i) => p.seconds >= 30 || i === m.phases.length - 1);
    const G = 160;
    const H = 24 + 45 + 14 + 4 + 112 + 4 + 14 + rows.length * 25.5 + 14 + 2 + 12 + G + 22 + 14 + phases.length * 22 + 14 + 4 + 14 + 112 + 28;
    const { canvas, ctx } = blank(Math.round(W), Math.ceil(H * k));
    // 1 mm kept free at each side of the 72 mm the Star prints.
    const M = 8;
    ctx.scale(k, k);
    ctx.translate(M, 0);
    const w = W / k - 2 * M;
    ctx.fillStyle = "#000";
    let y = 24;
    drawLogo(ctx, big, (w - big.w * (45 / big.h)) / 2, y, 45);
    y += 45 + 14;
    ctx.fillRect(0, y, w, 4); y += 4 + 12;
    font(ctx, 700, 13, SANS, 3); text(ctx, "CELL", 0, y + 13); text(ctx, "DISCHARGE CAPACITY", w, y + 13, "right");
    font(ctx, 700, 64, MONO, -3); text(ctx, m.cell || `#${m.id}`, 0, y + 72);
    font(ctx, 800, 72, NARROW);
    const mahLeft = m.discharged ? num(m.discharged[0]) : "–";
    font(ctx, 800, 34, NARROW); const unitW = ctx.measureText(" mAh").width; text(ctx, " mAh", w, y + 76, "right");
    font(ctx, 800, 72, NARROW); text(ctx, mahLeft, w - unitW, y + 76, "right");
    font(ctx, 600, 15, SANS);
    text(ctx, m.ended ? "Test done" : "Test running", 0, y + 96);
    if (m.discharged) text(ctx, `at ${Math.abs(m.discharged[1])} mA`, w, y + 96, "right");
    y += 112;
    ctx.fillRect(0, y, w, 4); y += 4 + 14;
    font(ctx, 400, 17, MONO);
    for (const [a, b] of rows) {
      text(ctx, a, 0, y + 18);
      font(ctx, 700, 17, MONO); text(ctx, b, w, y + 18, "right"); font(ctx, 400, 17, MONO);
      y += 25.5;
    }
    y += 14;
    for (let x = 0; x < w; x += 10) ctx.fillRect(x, y, 6, 2);
    y += 2 + 12;
    // The graph: the 5-minute means of the voltage, discharging hatched, charging dotted.
    const v = m.volts;
    if (v.length > 1) {
      const t0 = m.phases.length ? m.phases[0].t : v[0][0], t1 = Math.max(v[v.length - 1][0] + 300, t0 + 1);
      const lo = Math.min(...v.map((p) => p[1])), hi = Math.max(...v.map((p) => p[1])), span = hi - lo || 1;
      const X = (t) => Math.max(0, Math.min(w, ((t - t0) / (t1 - t0)) * w)), Y = (val) => y + 8 + ((hi - val) / span) * (G - 16);
      ctx.save();
      ctx.beginPath(); ctx.rect(0, y, w, G); ctx.clip();
      for (const p of m.phases) {
        if (!p.kind) continue;
        const a = X(p.t), b = X(p.t + p.seconds);
        if (p.kind === "dis") for (let q = a - G; q < b; q += 8) { ctx.beginPath(); ctx.moveTo(Math.max(a, q), y + G - (Math.max(a, q) - q)); ctx.lineTo(Math.min(b, q + G), y + G - (Math.min(b, q + G) - q)); ctx.lineWidth = 1.5; ctx.stroke(); }
        else for (let gx = a + 3; gx < b; gx += 8) for (let gy = y + 3; gy < y + G; gy += 8) ctx.fillRect(gx, gy, 1.5, 1.5);
      }
      ctx.restore();
      ctx.beginPath();
      v.forEach(([t, val], i) => (i ? ctx.lineTo(X(t), Y(val)) : ctx.moveTo(X(t), Y(val))));
      ctx.lineWidth = 3.5; ctx.lineJoin = "round"; ctx.strokeStyle = "#000"; ctx.stroke();
      font(ctx, 700, 13, MONO);
      for (const [label, yy] of [[`${num(hi, 2)} V`, y + 20], [`${num(lo, 2)} V`, y + G - 8]]) {
        const lw = ctx.measureText(label).width;
        ctx.fillStyle = "#fff"; ctx.fillRect(2, yy - 13, lw + 6, 17); ctx.fillStyle = "#000";
        text(ctx, label, 5, yy);
      }
      ctx.fillRect(0, y + G, w, 2);
      font(ctx, 700, 13, SANS);
      // A label under each charging or discharging run long enough to hold it.
      for (const p of m.phases) {
        if (!p.kind) continue;
        const a = X(p.t), b = X(p.t + p.seconds), label = p.kind === "dis" ? "DISCHARGE" : "CHARGE";
        if (b - a >= ctx.measureText(label).width + 4) text(ctx, label, (a + b) / 2, y + G + 16, "center");
      }
    }
    y += G + 22 + 14;
    font(ctx, 400, 15, MONO);
    for (const p of phases) {
      text(ctx, p.state, 0, y + 16);
      text(ctx, `${hhmm(p.t)}${p.seconds >= 30 && p !== phases[phases.length - 1] ? ` · ${dur(p.seconds)}` : ""}`, w, y + 16, "right");
      y += 22;
    }
    y += 14;
    ctx.fillRect(0, y, w, 4); y += 4 + 14;
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    drawQr(ctx, code, Math.round(M * k), Math.round(y * k), Math.floor(112 * k));
    ctx.scale(k, k);
    ctx.translate(M, 0);
    ctx.fillStyle = "#000";
    font(ctx, 800, 18, SANS); text(ctx, "Scan for the full report", 128, y + 40);
    font(ctx, 500, 15, SANS);
    text(ctx, `Measurement ${m.id} · ${m.machine}, slot ${m.slot}`, 128, y + 62);
    text(ctx, `Started ${when(m.started)}${m.ended ? ` · taken out ${when(m.ended)}` : ""}`, 128, y + 83);
    return canvas;
  }

  async function data(kind, ids) {
    if (kind === "material") return Promise.all(ids.map(async (it) => ({ it, code: await qrOf(it.url) })));
    return Promise.all(ids.map(async (id) => {
      const r = await fetch(`${root}api/measurements/${id}/print`);
      if (!r.ok) throw new Error(await r.text());
      const m = await r.json();
      return { m, code: await qr(id) };
    }));
  }

  // The pages for one printer: stickers fill each page's labels in turn; a receipt a page each.
  async function pages(kind, items, printer) {
    const roll = printer.roll;
    if (!roll) throw new Error(`Say which ${kind === "receipt" ? "paper" : "roll"} is loaded, on ${printer.name}'s page`);
    const [W, H] = roll.dots;
    if (kind === "receipt") {
      const big = await logo("logo-large.svg");
      const k = roll.dpi / 25.4 / 8;
      const out = [];
      for (const { m, code } of items) {
        const drawn = await receipt(m, code, big, W, k);
        // The shortest of the Star's pages it fits: its driver feeds only to the last black line,
        // so the page's length is no paper (`profiles::star_page_of`).
        const fits = (printer.pages || [[W, H]]).find(([pw, ph]) => pw === W && ph >= drawn.height);
        if (!fits) throw new Error(`The receipt is ${Math.ceil((drawn.height / roll.dpi) * 25.4)} mm long, longer than ${printer.name}'s longest page`);
        const { canvas, ctx } = blank(W, fits[1]);
        ctx.drawImage(drawn, 0, 0);
        toBlackAndWhite(canvas);
        out.push({ canvas, name: `receipt-${m.cell || m.id}.png` });
      }
      return out;
    }
    const cells = roll.cells?.length ? roll.cells : [[0, 0, W, H]];
    const mark = await logo("logo.svg");
    const out = [];
    if (kind === "material") {
      // The large design on a label 50 mm or longer, else the small one.
      const [, , cw, ch] = printed(cells[0], [W, H]);
      const draw = (Math.max(cw, ch) / roll.dpi) * 25.4 >= 50 ? materialLarge : materialSmall;
      const opt = document.querySelector("[data-opt-credit]")?.content.querySelector("svg");
      if (!opt) throw new Error("The OpenPrintTag mark is not on this page");
      const marks = { mc: mark, opt: await logo(opt, true) };
      for (let i = 0; i < items.length; i += cells.length) {
        const { canvas, ctx } = blank(W, H);
        const group = items.slice(i, i + cells.length);
        group.forEach((g, j) => draw(ctx, cells[j], [W, H], g.it, g.code, marks));
        toBlackAndWhite(canvas);
        out.push({ canvas, name: `material-${group.map((g) => g.it.spool ? g.it.spool.id : g.it.material.uuid.slice(0, 8)).join("-")}.png` });
      }
      return out;
    }
    for (let i = 0; i < items.length; i += cells.length) {
      const { canvas, ctx } = blank(W, H);
      const group = items.slice(i, i + cells.length);
      for (let j = 0; j < group.length; j++) await sticker(ctx, cells[j], [W, H], group[j].m, group[j].code, mark);
      toBlackAndWhite(canvas);
      out.push({ canvas, name: `sticker-${group.map((g) => g.m.cell || g.m.id).join("-")}.png` });
    }
    return out;
  }

  // The label editor's two requests (`label.js` `send`, `labelPrintRequest`) for one page.
  async function send(printer, page) {
    const blob = await new Promise((resolve) => page.canvas.toBlob(resolve, "image/png"));
    const uploaded = await fetch(`${root}api/files?name=${encodeURIComponent(page.name)}`, { method: "POST", body: blob });
    if (!uploaded.ok) throw new Error(await uploaded.text());
    const { id } = await uploaded.json();
    const printed = await fetch(`${root}files/${id}/print`, { method: "POST", body: new URLSearchParams({ machine: printer.id, copies: "1" }), headers: { "x-requested-with": "fetch" } });
    if (!printed.ok) throw new Error(await printed.text());
  }

  // Shown before anything is sent: the printer (a choice when there are more), each page as it
  // will print, and Print.
  async function open(kind, ids) {
    const list = printers.filter((p) => (kind === "receipt" ? p.receipt : !p.receipt));
    if (!list.length) throw new Error(kind === "receipt" ? "No receipt printer (the Star) in this space yet" : "No LabelWriter in this space yet");
    const dialog = document.createElement("dialog");
    dialog.className = "cellprint";
    const title = kind === "receipt" ? (ids.length > 1 ? `${ids.length} receipts` : "Receipt") : kind === "material" ? (ids.length > 1 ? `${ids.length} labels` : "Label") : ids.length > 1 ? `${ids.length} stickers` : "Sticker";
    dialog.setAttribute("aria-label", `Print: ${title}`);
    dialog.innerHTML = `<h3>${title}</h3>
      <label class="wide" ${list.length > 1 ? "" : "hidden"}>Printer <select data-cp-printer>${list.map((p, i) => `<option value="${i}">${esc(p.name)}</option>`).join("")}</select></label>
      <p class="hint" data-cp-roll></p>
      <div class="cp-pages" data-cp-pages><p class="muted">Drawing…</p></div>
      <p class="status" role="status" data-cp-status></p>
      <div class="acts"><button type="button" class="btn ghost" value="close">Close</button><button type="button" class="btn primary" data-cp-print disabled>Print</button></div>`;
    document.body.append(dialog);
    dialog.addEventListener("close", () => dialog.remove());
    dialog.querySelector('[value="close"]').onclick = () => dialog.close();
    dialog.showModal();
    const $ = (s) => dialog.querySelector(s);
    const status = $("[data-cp-status]");
    let drawn = [], printer = list[0], items;
    async function draw() {
      $("[data-cp-print]").disabled = true;
      $("[data-cp-roll]").textContent = !printer.roll ? "" : kind === "receipt" ? `${printer.name}: 72 mm wide, as long as the receipt` : `${printer.name}: ${printer.roll.id}${printer.roll.name ? " " + printer.roll.name : ""} · ${printer.roll.paper_name}`;
      try {
        await fonts();
        items ||= await data(kind, ids);
        drawn = await pages(kind, items, printer);
        const box = $("[data-cp-pages]");
        // A page of one label that runs along the roll (the 450's 89 × 36) shown turned a quarter, to
        // read as it is designed; the page sent stays as the printer takes it.
        const cells = printer.roll.cells || [];
        const turned = kind === "material" && cells.length === 1 && (([, , w, h]) => h > w)(printed(cells[0], printer.roll.dots));
        box.replaceChildren(...drawn.map((p) => {
          let view = p.canvas;
          if (turned) {
            view = document.createElement("canvas");
            view.width = p.canvas.height; view.height = p.canvas.width;
            const v = view.getContext("2d");
            v.translate(view.width, 0); v.rotate(Math.PI / 2); v.drawImage(p.canvas, 0, 0);
          }
          view.className = "cp-page";
          return view;
        }));
        status.textContent = `${drawn.length} page${drawn.length === 1 ? "" : "s"}, as they will print`;
        status.className = "status";
        $("[data-cp-print]").disabled = false;
      } catch (error) {
        $("[data-cp-pages]").replaceChildren();
        status.textContent = error.message; status.className = "status bad";
      }
    }
    $("[data-cp-printer]").onchange = (e) => { printer = list[e.target.value]; draw(); };
    $("[data-cp-print]").onclick = async () => {
      $("[data-cp-print]").disabled = true;
      let sent = 0;
      try {
        for (const page of drawn) { status.textContent = `Sending ${sent + 1} of ${drawn.length}…`; await send(printer, page); sent++; }
        status.textContent = `Sent ${sent} page${sent === 1 ? "" : "s"} to ${printer.name}`; status.className = "status ok";
      } catch (error) {
        status.textContent = `Stopped after ${sent} of ${drawn.length}: ${error.message}`; status.className = "status bad";
        $("[data-cp-print]").disabled = false;
      }
    };
    draw();
  }

  return { open };
};
