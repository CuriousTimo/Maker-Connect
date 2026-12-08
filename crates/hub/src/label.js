// What Print sends for a printer: the same requests the printer pages' own editors sent before
// the editor moved to Prepare (#6). A tape (LabelManager) or a Brother QL's roll: the PNG uploaded as
// `label-<first line>.png` (else `label-drawing.png`), then printed with `machine`. A LabelWriter's (or
// the Star's) page: `label-<first line>.png` (else `label-page.png`), then `machine` and `copies`
// (1 to 50). Checked by prepare_page.rs's test against those pages' requests.
function labelPrintRequest(mode, machine, text, copies) {
  const first = text.split("\n")[0].trim().toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "").slice(0, 40);
  const page = mode === "page";
  const name = `label-${first || (page ? "page" : "drawing")}.png`;
  const n = Math.min(50, Math.max(1, parseInt(copies, 10) || 1));
  return { upload: `../api/files?name=${encodeURIComponent(name)}`, print: page ? { machine, copies: String(n) } : { machine } };
}

if (typeof document !== "undefined") (() => {
  // The label editor in Prepare (#6): one editor for every label printer of the space. The label is
  // drawn as SVG at the size of the tape or roll loaded in the chosen printer, rendered at one pixel
  // per dot, shown as the dots that will print, and sent as a PNG (a file, then a job).
  // Three kinds of printer: "tape" (a LabelManager's tape), "brother" (a Brother QL: its endless roll
  // as brother_ql_web draws it, its die-cut labels as a tape's) and "page" (a LabelWriter's or the Star's page of the roll's raster as
  // the printer's port gives it: width across the head, `cupsWidth` × `cupsHeight` dots, nothing
  // rotated or scaled after this).
  const $ = (selector) => document.querySelector(selector);
  const $$ = (selector) => [...document.querySelectorAll(selector)];
  const PRINTERS = JSON.parse($("#printers").textContent);
  if (!PRINTERS.length) return;
  const picker = $("[data-printer]");
  let ID = "", mode = "tape", printer = null;
  // A tape: drawn for 12 mm (64 dots at 180 dpi) while none is said.
  let tape = null, H = 64, DPI = 180;
  // A LabelWriter's roll.
  let roll = null;

  const text = $("[data-text]"), text2 = $("[data-text2]");
  const font = $("[data-font]"), weight = $("[data-weight]");
  // The size: a share of the tape, or (a Brother QL) the font size in dots.
  let size = $("[data-size]");
  const frame = $("[data-frame]"), invert = $("[data-invert]");
  const drawingInput = $("[data-drawing]"), drawingRemove = $("[data-drawing-remove]");
  const tapePreview = $("[data-tape-preview]"), note = $("[data-preview-note]");
  const pagePreview = $("[data-page-preview]"), paper = $("[data-paper]");
  const printButton = $("[data-print]"), printStatus = $("[data-print-status]"), copies = $("[data-copies]");
  const svgSource = $("[data-svg]");
  const codeKind = $("[data-code-kind]"), codeData = $("[data-code-data]"), codeNote = $("[data-code-note]");
  const codeField = $("[data-code-field]");
  const settings = { both: "same", size: 0.75, align: "middle", turn: 0 };

  const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
  const measure = document.createElement("canvas").getContext("2d");
  let drawing = null; // { href, w, h }
  let dots = null; // the label as it will print: { w, h, bits, ... }

  // The codes to draw, as the hub's /api/codes makes them: { size, rows } (QR) or { bars }: what
  // "What it encodes" says, else the label's own text on one line (owner, 2026-11-17: each label of a
  // pair its own code).
  const codes = new Map(); // `${kind}\n${data}` -> { code, error }
  const codeFor = (words) => codeData.value.trim() || words.trim().replace(/\s*\n\s*/g, " ");
  async function fetchCodes(datas) {
    const kind = codeKind.value;
    if (kind === "none") return;
    for (const data of new Set(datas)) {
      const key = `${kind}\n${data}`;
      if (!data || codes.has(key)) continue;
      const entry = { code: null, error: "" };
      try {
        const response = await fetch(`../api/codes?kind=${kind}&data=${encodeURIComponent(data)}`);
        if (response.ok) entry.code = await response.json();
        else entry.error = await response.text();
      } catch (error) {
        entry.error = error.message;
      }
      codes.set(key, entry);
    }
  }
  const codeEntry = (words) => codes.get(`${codeKind.value}\n${codeFor(words)}`);

  // ---- A tape (and a Brother QL's roll) ----

  // Dots kept blank above and below, before and after the content, and between its parts:
  // set for 180 dpi, scaled to the printer's. A die-cut label keeps 1.5 mm free at its
  // edges, as DYMO's own software does (the head cannot reach them reliably).
  const at = (dots) => Math.max(1, Math.round((dots * DPI) / 180));
  function spacing() {
    const edge = tape?.length_dots ? Math.round((1.5 * DPI) / 25.4) : 0;
    return { edge, margin: Math.max(at(3), edge), pad: Math.max(at(8), edge), gap: at(10), inset: frame.checked ? at(4) : 0, leading: at(2) };
  }
  // The code to draw on the tape.
  let code = null, codeError = "";

  // The code on whole dots at x: its SVG, its length with its quiet zones, and a note when
  // it may not scan. A QR code gets as many dots a module as the tape allows; a barcode two
  // dots a module (0.28 mm at 180 dpi) and its full height.
  function tapeCodeSvg(x, top, inner) {
    if (!code) return { svg: "", width: 0, warning: codeError };
    let path = "", width = 0, warning = "";
    if (code.rows) {
      const scale = Math.floor(inner / code.size);
      if (scale < 1) return { svg: "", width: 0, warning: "Too much for this tape: shorten it" };
      if (scale === 1) warning = "One dot a module: it may not scan. Shorten it, or use wider tape";
      const quiet = 2 * scale;
      const y0 = top + Math.floor((inner - code.size * scale) / 2);
      code.rows.forEach((row, r) => {
        for (let c = 0; c < code.size; c++) {
          if (row[c] === "1") path += `M${x + quiet + c * scale},${y0 + r * scale}h${scale}v${scale}h-${scale}z`;
        }
      });
      width = code.size * scale + 2 * quiet;
    } else {
      const module = at(2), quiet = 10 * module;
      const bars = code.bars;
      for (let i = 0; i < bars.length; ) {
        if (bars[i] !== "1") { i++; continue; }
        let run = 0;
        while (bars[i + run] === "1") run++;
        path += `M${x + quiet + i * module},${top}h${run * module}v${inner}h-${run * module}z`;
        i += run;
      }
      width = bars.length * module + 2 * quiet;
    }
    return { svg: `<path d="${path}" fill="#000" shape-rendering="crispEdges"/>`, width, warning };
  }

  // The label as SVG: white is tape, black burns. `H` across, `fixed` along (0: as long as its
  // content).
  function labelSvg(H, fixed) {
    const { edge, margin, pad, gap, inset, leading: LEADING } = spacing();
    const lines = text.value.split("\n").map((l) => l.trim()).filter(Boolean).slice(0, 3);
    const inner = H - 2 * margin - 2 * inset;
    const family = font.value, bold = weight.value;
    // The glyphs' real height, measured at 100 px, so the text fills the tape.
    measure.font = `${bold} 100px ${family}`;
    let ascent = 0, descent = 0;
    for (const line of lines) {
      const m = measure.measureText(line);
      ascent = Math.max(ascent, m.actualBoundingBoxAscent);
      descent = Math.max(descent, m.actualBoundingBoxDescent);
    }
    // A little between lines, so a descender does not touch the line under it.
    let lineH = ((inner * size.value) / 100 - LEADING * Math.max(lines.length - 1, 0)) / Math.max(lines.length, 1);
    let px = ascent + descent > 0 ? (lineH / (ascent + descent)) * 100 : lineH;
    measure.font = `${bold} ${px}px ${family}`;
    let textW = Math.ceil(Math.max(0, ...lines.map((l) => measure.measureText(l).width)));
    const drawH = inner, drawW = drawing ? Math.round((drawing.w / drawing.h) * drawH) : 0;
    let x = pad + inset;
    const parts = [];
    if (drawing) {
      parts.push(`<image href="${esc(drawing.href)}" x="${x}" y="${margin + inset}" width="${drawW}" height="${drawH}" preserveAspectRatio="xMidYMid meet"/>`);
      x += drawW + gap;
    }
    // The code, after the drawing; its quiet zone is the gap to the text.
    const made = tapeCodeSvg(x, margin + inset, inner);
    codeNote.textContent = made.warning;
    if (made.width) {
      parts.push(made.svg);
      x += made.width;
    }
    // On a die-cut label the text gets smaller until it fits.
    let warning = "";
    if (fixed) {
      const room = fixed - pad - inset - x;
      if (room < at(6)) warning = "Too much for this label: leave something out";
      else if (textW > room) {
        const k = room / textW;
        px *= k; lineH *= k; textW = room;
      }
    }
    const blockH = lineH * lines.length + LEADING * Math.max(lines.length - 1, 0);
    const top = margin + inset + (inner - blockH) / 2;
    // On a die-cut label each line is drawn exactly as wide as it was measured: the SVG, drawn as an
    // image, may pick a wider face for the same family than the canvas measured, and run off the label.
    measure.font = `${bold} ${px}px ${family}`;
    lines.forEach((line, i) => {
      const baseline = top + i * (lineH + LEADING) + (lineH - (ascent + descent) * px / 100) / 2 + ascent * px / 100;
      const fit = fixed ? ` textLength="${measure.measureText(line).width.toFixed(2)}" lengthAdjust="spacingAndGlyphs"` : "";
      parts.push(`<text x="${x}" y="${baseline.toFixed(2)}" font-family="${esc(family)}" font-weight="${bold}" font-size="${px.toFixed(2)}"${fit}>${esc(line)}</text>`);
    });
    const natural = Math.max(x + textW + pad + inset, 2 * pad + 1);
    const length = fixed || natural;
    // The content in the middle of a die-cut label.
    const shift = fixed ? Math.max(0, Math.floor((fixed - natural) / 2)) : 0;
    const stroke = at(2), b = edge ? Math.round(edge * 0.6) : stroke * 0.75;
    const border = frame.checked
      ? `<rect x="${b}" y="${b}" width="${length - 2 * b}" height="${H - 2 * b}" rx="${at(5)}" fill="none" stroke="#000" stroke-width="${stroke}"/>`
      : "";
    return {
      length,
      warning,
      svg: `<svg xmlns="http://www.w3.org/2000/svg" width="${length}" height="${H}" viewBox="0 0 ${length} ${H}"><rect width="${length}" height="${H}" fill="#fff"/>${border}<g transform="translate(${shift} 0)">${parts.join("")}</g></svg>`,
    };
  }

  // A Brother QL's endless roll, as brother_ql_web draws it (pklaus/brother_ql_web a55dd93,
  // `create_label_im`, `brother_ql_web.py:107-148`; owner 2026-12-04 "volg brother_ql_web"): the
  // text at a fixed size in dots (`DEFAULT_FONT_SIZE` 70, `config.example.json`), margins in
  // percent of it (top 24, bottom 45, left 35, right 35: `views/labeldesigner.jinja2:88-100`).
  // "Standard": as wide as the roll prints (`dots_printable`), as long as the text, centred.
  // "Rotated": as high as the roll prints, as long as the text, turned 90° counter-clockwise as
  // brother_ql's `rotate=90` would (here, so the agent always sends `rotate=0`).
  const orientation = () => $("[data-orientation]:checked")?.value || "standard";
  function webSvg() {
    const fs = Number(size.value) || 70;
    const m = { top: Math.trunc(fs * 0.24), bottom: Math.trunc(fs * 0.45), left: Math.trunc(fs * 0.35), right: Math.trunc(fs * 0.35) };
    const lines = text.value.split("\n").map((l) => l || " ");
    const family = font.value, bold = weight.value;
    measure.font = `${bold} ${fs}px ${family}`;
    const lineH = Math.ceil(fs * 1.2);
    const textW = Math.ceil(Math.max(0, ...lines.map((l) => measure.measureText(l).width)));
    const textH = lineH * lines.length;
    const align = $("[data-web-align]:checked")?.value || "center";
    const anchor = { left: "start", center: "middle", right: "end" }[align];
    const rows = (x0, y0, w) => lines.map((l, i) => `<text x="${x0 + (align === "left" ? 0 : align === "right" ? w : w / 2)}" y="${y0 + i * lineH + fs}" text-anchor="${anchor}" font-family="${esc(family)}" font-weight="${bold}" font-size="${fs}">${esc(l)}</text>`).join("");
    // The code before the text, as high as the text (ours, not brother_ql_web's; owner
    // 2026-12-04: "ja, qr code terug bij de brother").
    const codeAt = (x, y) => {
      const made = tapeCodeSvg(x, y, textH);
      codeNote.textContent = made.warning;
      return made;
    };
    if (orientation() === "standard") {
      const w = H, h = textH + m.top + m.bottom;
      const codeW = codeAt(0, 0).width;
      const x = Math.max(Math.floor((w - codeW - textW) / 2), 0);
      return { w, h, svg: `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}"><rect width="${w}" height="${h}" fill="#fff"/>${codeAt(x, m.top).svg}${rows(x + codeW, m.top, textW)}</svg>` };
    }
    // Rotated: drawn H high and text-long, then turned to stand across the roll.
    const y = Math.floor((H - textH) / 2) + Math.floor((m.top - m.bottom) / 2);
    const made = codeAt(m.left, y);
    const len = made.width + textW + m.left + m.right;
    const inner = `<rect width="${len}" height="${H}" fill="#fff"/>${made.svg}${rows(m.left + made.width, y, textW)}`;
    return { w: H, h: len, svg: `<svg xmlns="http://www.w3.org/2000/svg" width="${H}" height="${len}"><g transform="translate(0 ${len}) rotate(-90)">${inner}</g></svg>` };
  }

  // The SVG at one pixel per dot, then each dot on or off.
  async function renderTape() {
    await fetchCodes([codeFor(text.value)]);
    const entry = codeKind.value === "none" ? null : codeEntry(text.value);
    code = entry?.code || null;
    codeError = entry?.error || "";
    const web = !!tape?.upright;
    let svg, length, warning = "", rows = H;
    if (web) ({ svg, w: rows, h: length } = webSvg());
    else ({ svg, length, warning } = labelSvg(H, tape?.length_dots || 0));
    svgSource.textContent = svg;
    const image = new Image();
    image.src = "data:image/svg+xml;charset=utf-8," + encodeURIComponent(svg);
    try { await image.decode(); } catch { note.textContent = "The drawing does not render."; return; }
    const canvas = document.createElement("canvas");
    const [cw, ch] = web ? [rows, length] : [length, H];
    canvas.width = cw; canvas.height = ch;
    const ctx = canvas.getContext("2d");
    ctx.drawImage(image, 0, 0, cw, ch);
    const pixels = ctx.getImageData(0, 0, cw, ch).data;
    const bits = new Uint8Array(cw * ch);
    for (let i = 0; i < bits.length; i++) {
      const [r, g, b, a] = pixels.subarray(i * 4, i * 4 + 4);
      const dark = a >= 128 && (r * 3 + g * 6 + b) / 10 < 128;
      bits[i] = dark !== invert.checked ? 1 : 0;
    }
    dots = { w: cw, h: ch, length, bits, warning };
    paintTape();
  }

  // The dots, in the tape's own colours, large enough to see each.
  function paintTape() {
    const { w: pw, h: ph, length, bits } = dots;
    // A Brother QL's endless roll: the picture standing as it comes out, the roll's whole width.
    const up = !!tape?.upright;
    const width = up ? Math.max(pw, Math.round((tape.width_mm * DPI) / 25.4)) : pw;
    const side = Math.floor((width - pw) / 2);
    const [w, h] = [width, ph];
    tapePreview.width = w; tapePreview.height = h;
    const ctx = tapePreview.getContext("2d");
    const out = ctx.createImageData(w, h);
    const rgb = (hex) => {
      if (!hex || hex === "clear") return null;
      const h = hex.replace("#", "");
      const full = h.length === 3 ? [...h].map((c) => c + c).join("") : h;
      return [0, 2, 4].map((i) => parseInt(full.slice(i, i + 2), 16));
    };
    const ink = rgb(tape?.ink) || [0, 0, 0];
    const background = rgb(tape?.background) || [236, 240, 243];
    for (let i = 0; i < w * h; i++) out.data.set([...background, 255], i * 4);
    for (let i = 0; i < bits.length; i++) {
      const at = Math.floor(i / pw) * width + side + (i % pw);
      out.data.set([...(bits[i] ? ink : background), 255], at * 4);
    }
    ctx.putImageData(out, 0, 0);
    const room = tapePreview.parentElement.clientWidth - 2;
    // Whole dots when there is room; a long label at 300 dpi is shown smaller.
    const zoom = room >= w ? Math.min(6, Math.floor(room / w)) : room / w;
    tapePreview.style.width = `${w * zoom}px`;
    tapePreview.style.height = `${h * zoom}px`;
    const mm = ((up ? ph : pw) / DPI) * 25.4;
    // Printed size, as brother_ql_web's (`views/labeldesigner.jinja2:118`, `:173-174`).
    const cm = (d) => ((d / DPI) * 2.54).toFixed(1);
    const printed = `Printed size: ${cm(pw)} cm × ${cm(ph)} cm`;
    note.textContent = !tape
      ? `${mm.toFixed(0)} mm long, drawn for 12 mm tape: say which tape or labels are loaded, on the printer's page, to print`
      : tape.length_dots
        ? `${tape.name} (${H} × ${length} dots, ${DPI} dpi)${dots.warning ? `: ${dots.warning}` : ""}`
        : up
          ? `${printed} on ${tape.name}`
          : `${mm.toFixed(0)} mm long on ${tape.name} (${H} dots across, ${DPI} dpi), plus the tape the printer feeds before and after`;
    printButton.disabled = !tape;
  }

  // A drawing to place before the text: an SVG (or a PNG), at the tape's height.
  drawingInput.addEventListener("change", async () => {
    const file = drawingInput.files[0];
    if (!file) return;
    const href = await new Promise((resolve) => {
      const reader = new FileReader();
      reader.onload = () => resolve(reader.result);
      reader.readAsDataURL(file);
    });
    const image = new Image();
    image.src = href;
    try { await image.decode(); } catch { printStatus.textContent = "That drawing does not open."; return; }
    let w = image.naturalWidth, h = image.naturalHeight;
    // An SVG without a size of its own: its viewBox says its shape.
    if (!w || !h) {
      const box = atob(href.split(",")[1] || "").match(/viewBox="[\d.\-]+[ ,]+[\d.\-]+[ ,]+([\d.]+)[ ,]+([\d.]+)"/);
      [w, h] = box ? [+box[1], +box[2]] : [1, 1];
    }
    drawing = { href, w, h };
    drawingRemove.hidden = false;
    render();
  });
  drawingRemove.addEventListener("click", () => {
    drawing = null;
    drawingInput.value = "";
    drawingRemove.hidden = true;
    render();
  });
  const sizeNote = () => {
    const medium = tape?.length_dots ? "label" : "tape";
    $("[data-size-note]").textContent = size.value == 100 ? `fills the ${medium}` : `${size.value} % of the ${medium}`;
  };
  $("[data-size]").addEventListener("input", sizeNote);

  // ---- A LabelWriter's page ----

  // Shift (owner, 2026-11-17): the content moved along the label in steps of 0.25 mm, kept per
  // printer and roll in this browser (ours, UI only; the page sent keeps its size).
  const STEP_MM = 0.25;
  // Also across the label (owner, 2026-11-17: "nog steeds niet 100% goed op het label").
  const shiftKey = (axis = "") => `lw-shift${axis}-${ID}-${roll?.id}`;
  function shiftSteps(axis = "") {
    try { return parseInt(localStorage.getItem(shiftKey(axis)) || "0", 10) || 0; } catch { return 0; }
  }
  function setShift(axis, value) {
    try { localStorage.setItem(shiftKey(axis), String(value)); } catch {}
  }
  for (const b of $$("[data-shift]")) b.addEventListener("click", () => {
    const step = Number(b.dataset.shift);
    if (step === 0) { setShift("", 0); setShift("x", 0); } else setShift("", shiftSteps() + step);
    render();
  });
  for (const b of $$("[data-shift-x]")) b.addEventListener("click", () => {
    setShift("x", shiftSteps("x") + Number(b.dataset.shiftX));
    render();
  });

  // Pills: one pressed in each group.
  function pills(attr, key, parse = (v) => v) {
    for (const b of $$(`[data-${attr}]`)) b.addEventListener("click", () => {
      settings[key] = parse(b.getAttribute(`data-${attr}`));
      for (const o of $$(`[data-${attr}]`)) o.setAttribute("aria-pressed", o === b);
      render();
    });
  }
  pills("both", "both");
  pills("text-size", "size", Number);
  pills("align", "align");
  pills("turn", "turn", Number);

  // Turn (owner, 2026-11-25: "de dymos printen standaard eigenlijk altijd 90 graden. nu moeten we dat
  // steeds instellen"): it starts where DYMO Connect's catalogue puts the roll's paper
  // (`DefaultOrientation`: Landscape 90°, Portrait 0°), and a turn chosen is kept per printer and roll in
  // this browser, as the shift (ours, UI only).
  const turnKey = () => `lw-turn-${ID}-${roll?.id}`;
  function loadTurn() {
    let kept = null;
    try { kept = localStorage.getItem(turnKey()); } catch {}
    const turn = kept !== null && [0, 90, 180, 270].includes(Number(kept)) ? Number(kept) : roll?.orientation === "Landscape" ? 90 : 0;
    settings.turn = turn;
    for (const o of $$("[data-turn]")) o.setAttribute("aria-pressed", Number(o.dataset.turn) === turn);
  }
  for (const b of $$("[data-turn]")) b.addEventListener("click", () => {
    try { localStorage.setItem(turnKey(), b.dataset.turn); } catch {}
  });

  // The code on whole dots, at the left of a box of cw × ch: its SVG and its width with its
  // quiet zones. A QR code gets as many dots a module as the box allows; a barcode 3 dots a
  // module (0.25 mm at 300 dpi) when it fits, else fewer.
  function pageCodeSvg(entry, cw, ch, pad) {
    const code = entry?.code;
    if (!code) return { svg: "", width: 0, warning: entry?.error || "" };
    const inner = ch - 2 * pad;
    let path = "", width = 0, warning = "";
    if (code.rows) {
      const scale = Math.floor(Math.min(inner, cw * 0.5) / (code.size + 4));
      if (scale < 1) return { svg: "", width: 0, warning: "Too much for this label: shorten it" };
      if (scale === 1) warning = "One dot a module: it may not scan. Shorten it, or use a larger label";
      const quiet = 2 * scale, side = code.size * scale;
      const y0 = pad + Math.floor((inner - side) / 2);
      code.rows.forEach((row, r) => {
        for (let c = 0; c < code.size; c++) {
          if (row[c] === "1") path += `M${pad + quiet + c * scale},${y0 + r * scale}h${scale}v${scale}h-${scale}z`;
        }
      });
      width = side + 2 * quiet;
    } else {
      const bars = code.bars;
      const module = Math.min(3, Math.floor((cw * 0.6 - 2 * pad) / (bars.length + 20)));
      if (module < 1) return { svg: "", width: 0, warning: "Too long for this label: shorten it" };
      if (module === 1) warning = "One dot a module: it may not scan";
      const quiet = 10 * module;
      for (let i = 0; i < bars.length; ) {
        if (bars[i] !== "1") { i++; continue; }
        let run = 0;
        while (bars[i + run] === "1") run++;
        path += `M${pad + quiet + i * module},${pad}h${run * module}v${inner}h-${run * module}z`;
        i += run;
      }
      width = bars.length * module + 2 * quiet;
    }
    return { svg: `<path d="${path}" fill="#000" shape-rendering="crispEdges"/>`, width, warning };
  }

  // One label's content in its own box (cw × ch): the code at the left, the text in the rest.
  function contentSvg(cw, ch, words, entry) {
    const pad = Math.max(2, Math.round(Math.min(cw, ch) * 0.04));
    const c = codeKind.value === "none" ? { svg: "", width: 0, warning: "" } : pageCodeSvg(entry, cw, ch, pad);
    const left = pad + c.width + (c.width ? pad : 0);
    const room = cw - left - pad;
    const lines = words.split("\n").map((l) => l.trim()).filter((l, i, all) => l || all.length === 1);
    let svg = c.svg;
    if (lines.length && room > 4 && lines.some((l) => l)) {
      let size = ((ch - 2 * pad) / lines.length) * 0.82 * settings.size;
      measure.font = `700 ${size}px system-ui, sans-serif`;
      const widest = Math.max(...lines.map((l) => measure.measureText(l).width), 1);
      if (widest > room) size *= room / widest;
      const lead = size * 1.12, block = lead * lines.length;
      const x = settings.align === "middle" ? left + room / 2 : left;
      lines.forEach((l, i) => {
        const y = (ch - block) / 2 + lead * i + size * 0.88;
        svg += `<text x="${x.toFixed(1)}" y="${y.toFixed(1)}" font-family="system-ui, sans-serif" font-weight="700" font-size="${size.toFixed(1)}" text-anchor="${settings.align}" fill="#000">${esc(l)}</text>`;
      });
    }
    return { svg, warning: c.warning };
  }

  // The page as SVG at its raster's size, its content centred on each label DYMO Connect's catalogue
  // puts on the page (HS2b; cells in the raster's dots); then the owner's shift. A label reaching past
  // the page keeps its centre: the content's box is the largest one around that centre on the page.
  function labelCells() {
    const [W, H] = roll.dots;
    return (roll.cells || [[0, 0, W, H]]).map(([x, y, w, h]) => {
      const cx = x + w / 2, cy = y + h / 2;
      const hw = Math.max(0, Math.min(cx, W - cx, w / 2)), hh = Math.max(0, Math.min(cy, H - cy, h / 2));
      return [Math.round(cx - hw), Math.round(cy - hh), Math.round(2 * hw), Math.round(2 * hh)];
    });
  }
  const wordsFor = (i) => (i === 0 || settings.both === "same" ? text.value : text2.value);
  function pageSvg() {
    const [W, H] = roll.dots;
    let body = "", warning = "";
    const dpi = roll.dpi || 300;
    const dx = Math.round((shiftSteps("x") * STEP_MM * dpi) / 25.4);
    const dy = Math.round((shiftSteps() * STEP_MM * dpi) / 25.4);
    labelCells().forEach(([x, y, w, h], i) => {
      if (w < 4 || h < 4) return;
      const t = settings.turn;
      const [cw, ch] = t % 180 === 0 ? [w, h] : [h, w];
      const move = { 0: `translate(${x},${y})`, 90: `translate(${x + w},${y}) rotate(90)`, 180: `translate(${x + w},${y + h}) rotate(180)`, 270: `translate(${x},${y + h}) rotate(270)` }[t];
      const words = wordsFor(i);
      const content = contentSvg(cw, ch, words, codeEntry(words));
      warning ||= content.warning;
      body += `<g transform="${move}">${content.svg}</g>`;
    });
    return { svg: `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}"><rect width="${W}" height="${H}" fill="#fff"/><g transform="translate(${dx},${dy})">${body}</g></svg>`, warning };
  }

  // The page rendered at one pixel per dot, black where it is darker than half.
  async function renderPage() {
    // Several labels on the page (DYMO Connect's catalogue): "same" or "different" (two at most).
    const many = (roll?.cells || []).length;
    const two = many > 1;
    $("[data-two-note]").hidden = !two;
    $("[data-two-legend]").hidden = !two;
    $("[data-two-field]").hidden = many !== 2;
    if (many !== 2) settings.both = "same";
    $("[data-second]").hidden = !(many === 2 && settings.both === "different");
    $("[data-text-label]").textContent = two && settings.both === "different" ? "First label" : "Text";
    $("[data-preview-empty]").hidden = !!roll;
    paper.hidden = !roll;
    $("[data-legend]").hidden = !roll;
    $("[data-out]").hidden = !roll;
    if (!roll) {
      $("[data-roll-line]").textContent = "Say which roll is loaded, on the printer's page";
      printButton.disabled = true;
      dots = null;
      return;
    }
    $("[data-roll-line]").textContent = `${roll.id}${roll.name ? " " + roll.name : ""} · ${roll.paper_name}`;
    $("[data-fact-page]").textContent = `${roll.width_mm} × ${roll.length_mm} mm`;
    $("[data-fact-dots]").textContent = `${roll.dots[0]} × ${roll.dots[1]} dots at ${roll.dpi || 300} dpi`;
    $("[data-fact-from]").textContent = `${roll.from || "DYMO's PPD"} · ${roll.page_size}${many > 1 ? ` · ${many} labels` : ""}`;
    const along = shiftSteps(), across = shiftSteps("x");
    const parts = [];
    if (along) parts.push(`${along < 0 ? "up" : "down"} ${(Math.abs(along) * STEP_MM).toFixed(2)} mm`);
    if (across) parts.push(`${across < 0 ? "left" : "right"} ${(Math.abs(across) * STEP_MM).toFixed(2)} mm`);
    $("[data-shift-note]").textContent = `Centred on each label · ${parts.length ? parts.join(", ") : "not shifted"}`;
    await fetchCodes(labelCells().map((_, i) => codeFor(wordsFor(i))));
    const { svg, warning } = pageSvg();
    codeNote.textContent = warning;
    const [W, H] = roll.dots;
    const image = new Image();
    image.src = "data:image/svg+xml;charset=utf-8," + encodeURIComponent(svg);
    try { await image.decode(); } catch { return; }
    const canvas = document.createElement("canvas");
    canvas.width = W; canvas.height = H;
    const ctx = canvas.getContext("2d");
    ctx.drawImage(image, 0, 0);
    const pixels = ctx.getImageData(0, 0, W, H).data;
    const bits = new Uint8Array(W * H);
    for (let i = 0; i < bits.length; i++) bits[i] = pixels[i * 4] < 128 ? 1 : 0;
    dots = { w: W, h: H, bits };
    paintPage();
    printButton.disabled = false;
  }

  // The preview: the PPD's label (PaperDimension) on scale, the page sent inside it at the
  // imageable area, the raster's first row at the PPD's top edge. The page leaves the printer
  // first row first, seen from the front as drawn here (the owner's print, 2026-11-17).
  function paintPage() {
    if (!dots || !roll) return;
    const [pw, pl] = roll.paper, [l, b, r, t] = roll.imageable;
    const s = Math.min(520 / pw, 420 / pl, 5);
    paper.style.width = `${(pw * s).toFixed(1)}px`;
    paper.style.height = `${(pl * s).toFixed(1)}px`;
    Object.assign(pagePreview.style, { left: `${(l * s).toFixed(1)}px`, top: `${((pl - t) * s).toFixed(1)}px`, width: `${((r - l) * s).toFixed(1)}px`, height: `${((t - b) * s).toFixed(1)}px` });
    pagePreview.width = dots.w; pagePreview.height = dots.h;
    const ctx = pagePreview.getContext("2d");
    const out = ctx.createImageData(dots.w, dots.h);
    for (let i = 0; i < dots.bits.length; i++) {
      const v = dots.bits[i] ? 0 : 255;
      out.data.set([v, v, v, 255], i * 4);
    }
    ctx.putImageData(out, 0, 0);
    // The labels on the page (DYMO Connect's catalogue): their edges, on the preview only, never sent.
    if ((roll.cells || []).length > 1) {
      ctx.fillStyle = getComputedStyle(document.documentElement).getPropertyValue("--warn") || "#b7791f";
      for (const [x, y, w, h] of labelCells()) {
        for (let i = 0; i < w; i += 6) { ctx.fillRect(x + i, y, 3, 1); ctx.fillRect(x + i, y + h - 1, 3, 1); }
        for (let i = 0; i < h; i += 6) { ctx.fillRect(x, y + i, 1, 3); ctx.fillRect(x + w - 1, y + i, 1, 3); }
      }
    }
  }

  // ---- Every printer ----

  const render = () => {
    codeField.hidden = mode === "page" && codeKind.value === "none";
    if (mode !== "page") {
      $("[data-text-label]").textContent = "Text";
      $("[data-second]").hidden = true;
    }
    return mode === "page" ? renderPage() : renderTape();
  };

  // The printer chosen: its tape or roll, and the fields its way of drawing has.
  function choose(id) {
    printer = PRINTERS.find((p) => p.id === id) || PRINTERS[0];
    ID = printer.id;
    mode = printer.mode;
    picker.value = ID;
    dots = null;
    for (const el of $$("[data-for]")) el.hidden = !el.dataset.for.split(" ").includes(mode);
    size = $(mode === "brother" ? "[data-font-size]" : "[data-size]");
    if (mode === "page") {
      roll = printer.media;
      loadTurn();
      $("[data-out-text]").textContent = printer.out;
      $("[data-out-note]").textContent = printer.out_note;
    } else {
      tape = printer.media;
      H = tape ? tape.dots : 64;
      DPI = tape ? tape.dpi : 180;
      sizeNote();
      $("[data-roll-line]").textContent = `Drawn at the ${tape?.length_dots ? "label" : "tape"}'s size; the preview shows the dots that will print`;
    }
    $("[data-printer-state]").textContent = printer.state;
    $("[data-printer-loaded]").textContent = printer.media?.name ? `${printer.media.id} ${printer.media.name}` : printer.media?.id || "Not said yet";
    $("[data-printer-link]").href = `../machines/${encodeURIComponent(ID)}#label`;
    printStatus.textContent = "";
    render();
  }
  picker.addEventListener("change", () => {
    choose(picker.value);
    try { history.replaceState(null, "", `?machine=${encodeURIComponent(ID)}`); } catch {}
  });

  // The dots as a black and white PNG, one pixel per dot.
  function png() {
    const { w, h, bits } = dots;
    const canvas = document.createElement("canvas");
    canvas.width = w; canvas.height = h;
    const ctx = canvas.getContext("2d");
    const out = ctx.createImageData(w, h);
    for (let i = 0; i < bits.length; i++) {
      const v = bits[i] ? 0 : 255;
      out.data.set([v, v, v, 255], i * 4);
    }
    ctx.putImageData(out, 0, 0);
    return new Promise((resolve) => canvas.toBlob(resolve, "image/png"));
  }

  const loaded = () => (mode === "page" ? roll : tape);
  printButton.addEventListener("click", async () => {
    if (!dots || !loaded()) return;
    printButton.disabled = true;
    printStatus.textContent = "Sending…";
    const machine = ID, page = mode === "page";
    try {
      const request = labelPrintRequest(mode, machine, text.value, copies.value);
      const uploaded = await fetch(request.upload, { method: "POST", body: await png() });
      if (!uploaded.ok) throw new Error(await uploaded.text());
      const { id } = await uploaded.json();
      const printed = await fetch(`../files/${id}/print`, {
        method: "POST",
        body: new URLSearchParams(request.print),
        headers: { "x-requested-with": "fetch" },
      });
      if (!printed.ok) throw new Error(await printed.text());
      // 202: the printer is busy, or others wait: into its queue, at this place.
      const queued = printed.status === 202 ? (await printed.json()).queued : null;
      const n = Number(request.print.copies || 1);
      printStatus.textContent = queued
        ? `The printer is busy: in its queue, number ${queued}`
        : page ? (n > 1 ? `Sent to the printer (${n} copies, the rest queued)` : "Sent to the printer") : "Processing print request…";
      // Then how it ended, as brother_ql_web says it (`views/labeldesigner.jinja2:180-190`).
      if (!queued && !page) watchJob(machine, id);
    } catch (error) {
      printStatus.textContent = `Not printed: ${error.message}`;
    } finally {
      printButton.disabled = !loaded();
    }
  });

  // The label's job, until it ends: printed, or not and why.
  async function watchJob(machine, file) {
    for (let i = 0; i < 60; i++) {
      await new Promise((r) => setTimeout(r, 1000));
      let job;
      try {
        const r = await fetch(`../api/v1/jobs?device_id=${encodeURIComponent(machine)}&file=${encodeURIComponent(file)}&limit=1`);
        job = (await r.json()).items?.[0];
      } catch { continue; }
      if (!job?.outcome) continue;
      printStatus.textContent = job.outcome === "finished" ? "Printing was successful." : `Printing was unsuccessful: ${job.reason || job.outcome}`;
      return;
    }
  }

  // Sent here with a printer (its page's "Design a label") and maybe a label to make (from Stock):
  // its text and the QR code's link.
  const wanted = new URLSearchParams(location.search);
  if (wanted.has("label")) {
    text.value = wanted.get("label");
    if (wanted.get("qr")) {
      codeKind.value = "qr";
      codeData.value = wanted.get("qr");
    }
  }
  choose(wanted.get("machine"));
  // The address with the printer alone (a reload starts fresh); never in the way.
  try { history.replaceState(null, "", `?machine=${encodeURIComponent(ID)}`); } catch {}

  let pending = 0;
  const later = () => { clearTimeout(pending); pending = setTimeout(render, 120); };
  for (const input of [text, text2, font, weight, frame, invert, codeKind, codeData, ...$$("[data-size], [data-font-size], [data-orientation], [data-web-align]")]) input.addEventListener("input", later);
  addEventListener("resize", () => dots && mode !== "page" && paintTape());
  // System fonts may load after the page: render again once they have.
  document.fonts?.ready.then(render);

  // The printer chosen, live.
  const stream = new EventSource("../api/machines/stream");
  stream.onmessage = (event) => {
    const machine = JSON.parse(event.data).find((m) => m.id === ID);
    if (!machine) return;
    if (typeof showState === "function") showState(machine);
    $("[data-printer-job]").textContent = machine.job ? `${machine.job.file_name} (${machine.job.state})` : "–";
  };
})();
