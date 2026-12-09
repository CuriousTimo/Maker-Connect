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

// Labels from a list (#6 step 4): fields as glabels-qt's (203c72a, docs/SUBSTITUTION-FIELD-SPEC.md;
// UX only, no code taken): `${NAME}` the row's field, `${NAME:=default}` the default when the field
// is empty or missing; `${#}` the counter (ours, one). Without a row the text stays as typed.
function labelFields(s, fields, n) {
  if (!fields) return s;
  return s.replace(/\$\{([^}:]+)(?::=([^}]*))?\}/g, (_, name, dflt = "") => (name === "#" ? String(n) : fields[name] ?? "") || dflt);
}
// A CSV or TSV (or colon or semicolon) list, as glabels' merge reads one (`backends/merge/Factory.cpp:51-92`):
// fields named by the first line, or by their column (1, 2, …). Quotes as in CSV; blank lines skipped.
function labelRecords(src, sep, header) {
  const lines = [];
  let line = [], cell = "", quoted = false;
  for (let i = 0; i < src.length; i++) {
    const c = src[i];
    if (quoted) {
      if (c !== '"') cell += c;
      else if (src[i + 1] === '"') { cell += '"'; i++; } else quoted = false;
    } else if (c === '"' && cell === "") quoted = true;
    else if (c === sep) { line.push(cell); cell = ""; }
    else if (c === "\n" || c === "\r") {
      if (c === "\r" && src[i + 1] === "\n") i++;
      line.push(cell); lines.push(line); line = []; cell = "";
    } else cell += c;
  }
  if (cell || line.length) { line.push(cell); lines.push(line); }
  const rows = lines.filter((l) => l.some((c) => c.trim()));
  const width = Math.max(0, ...rows.map((l) => l.length));
  const keys = Array.from({ length: width }, (_, i) => (header && rows[0]?.[i]?.trim()) || String(i + 1));
  return { keys, rows: (header ? rows.slice(1) : rows).map((l) => Object.fromEntries(keys.map((k, i) => [k, l[i] ?? ""]))) };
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

  // The row the preview and Print draw now (step 4): { fields, n }, else null.
  let record = null;
  const fill = (s) => labelFields(s, record?.fields, record?.n);
  const words = () => fill(text.value);
  const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
  const measure = document.createElement("canvas").getContext("2d");

  // The fonts the hub serves (#308), so a label is drawn the same in every browser: loaded before
  // the first render (measured on the canvas) and put inside each SVG drawn as an image (an SVG
  // image sees no fonts of the page). A font that does not load stops Print.
  const FONTS = [["Noto Sans", "noto-sans"], ["Noto Serif", "noto-serif"], ["Noto Sans Mono", "noto-sans-mono"], ["Archivo Narrow", "archivo-narrow"]];
  const SANS = "'Noto Sans', sans-serif";
  const fontCss = {}, fontsMissing = [];
  const fontsLoaded = Promise.all(FONTS.map(async ([family, file]) => {
    try {
      const response = await fetch(`fonts/${file}.woff2`);
      if (!response.ok) throw new Error(response.status);
      const blob = await response.blob();
      document.fonts.add(await new FontFace(family, await blob.arrayBuffer(), { weight: "100 900" }).load());
      const href = await new Promise((resolve) => {
        const reader = new FileReader();
        reader.onload = () => resolve(reader.result.replace(/^data:[^;,]*/, "data:font/woff2"));
        reader.readAsDataURL(blob);
      });
      fontCss[family] = `@font-face{font-family:"${family}";font-weight:100 900;src:url(${href})}`;
    } catch {
      fontsMissing.push(family);
    }
  }));
  // Icons on the buttons (#308), inline SVG as the hub's other icons (`web/shell.rs`); each button
  // keeps its words or its aria-label.
  const ICONS = {
    text: "M4 5V3h12v2M10 3v14M7 17h6",
    qr: "M3 3h5v5H3zM12 3h5v5h-5zM3 12h5v5H3zM12 12h2v2h-2zM15 15h2v2h-2z",
    image: "M3 4h14v12H3zM3 14l4-4 3 3 3-3 4 4M12 7.5h.01",
    line: "M4 16L16 4",
    box: "M4 5h12v10H4z",
    ellipse: "M10 5c4 0 7 2.2 7 5s-3 5-7 5-7-2.2-7-5 3-5 7-5z",
    "al-left": "M3 2v16M6 6h10M6 14h6", "al-centre": "M10 2v16M4 6h12M6 14h8", "al-right": "M17 2v16M4 6h10M8 14h6",
    "al-top": "M2 3h16M6 6v10M14 6v6", "al-middle": "M2 10h16M6 4v12M14 6v8", "al-bottom": "M2 17h16M6 4v10M14 8v6",
    "al-label": "M3 3h14v14H3zM7 7h6v6H7z",
    front: "M3 3h9v9H3zM8 8h9v9H8z", back: "M8 8h9v9H8zM3 3h9v9H3z",
    delete: "M4 6h12M8 6V3h4v3M6 6l1 11h6l1-11",
    undo: "M7 4L3 8l4 4M3 8h9a5 5 0 010 10H8", redo: "M13 4l4 4-4 4M17 8H8a5 5 0 000 10h4",
    layout: "M3 3h14v14H3zM3 8h14M8 8v9",
    print: "M5 8V3h10v5M5 14H3V8h14v6h-2M5 12h10v5H5z",
    bold: "M6 4h5a3 3 0 010 6H6zM6 10h6a3.5 3.5 0 010 7H6z", italic: "M9 3h6M5 17h6M12 3L8 17", underline: "M6 3v6a4 4 0 008 0V3M4 17h12",
    "tx-left": "M3 4h14M3 8h9M3 12h14M3 16h9", "tx-centre": "M3 4h14M5.5 8h9M3 12h14M5.5 16h9", "tx-right": "M3 4h14M8 8h9M3 12h14M8 16h9",
    "tx-top": "M3 3h14M6 7h8M6 10h8", "tx-middle": "M6 8.5h8M6 11.5h8M3 3h14M3 17h14", "tx-bottom": "M3 17h14M6 10h8M6 13h8",
  };
  for (const b of $$("[data-icon]")) b.insertAdjacentHTML("afterbegin", `<svg class="ico" viewBox="0 0 20 20" aria-hidden="true"><path d="${ICONS[b.dataset.icon]}" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>`);
  const withFonts = (svg) => {
    const css = FONTS.filter(([family]) => fontCss[family] && svg.includes(family)).map(([family]) => fontCss[family]).join("");
    return css ? svg.replace(/^<svg[^>]*>/, (open) => `${open}<style>${css}</style>`) : svg;
  };
  let drawing = null; // { href, w, h }
  let dots = null; // the label as it will print: { w, h, bits, ... }

  // The codes to draw, as the hub's /api/codes makes them: { size, rows } (QR) or { bars }: what
  // "What it encodes" says, else the label's own text on one line (owner, 2026-11-17: each label of a
  // pair its own code).
  const codes = new Map(); // `${kind}\n${data}` -> { code, error }
  const codeFor = (words) => fill(codeData.value).trim() || words.trim().replace(/\s*\n\s*/g, " ");
  // [kind, data]: the label's code for each label's words, and each code added as an object.
  const codePairs = (words) => [...words.map((w) => [codeKind.value, codeFor(w)]), ...objects.filter((o) => o.type === "code" && !o.main).map((o) => [o.kind, fill(o.data)])];
  async function fetchCodes(pairs) {
    for (const [kind, data] of pairs) {
      const key = `${kind}\n${data}`;
      if (kind === "none" || !data || codes.has(key)) continue;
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
  const codeOf = (o, words) => (!o.main ? codes.get(`${o.kind}\n${fill(o.data)}`) : codeKind.value === "none" ? null : codeEntry(words));

  // ---- Objects (#6 step 2; editing as glabels-qt's LabelEditor, UX only) ----

  // An object: { id, type: text | code | image | line | box | ellipse, x, y, w, h } in the label's
  // dots (a line runs from x,y to x+w,y+h), plus per type: text { text, px, lineH, lead, half, base,
  // anchor, fit }, code { kind, data }, image { href }, shapes { sw }. `main`: the label's own text,
  // code and drawing, filled from the fields above.
  // Until one of those is moved (`free`), the printer's own layout draws them, as step 1 did
  // (`shown`), and `objects` holds only the ones added; once moved, `objects` holds them all.
  let free = false, objects = [], shown = [], past = [], future = [], made = 0;
  // Where the objects are drawn: `M` from the objects' dots to the preview canvas's, the label's
  // `W` × `H`, its dpi, and the axis a continuous tape grows along.
  let view = null;
  const selected = new Set();
  const all = () => (free ? objects : [...shown, ...objects]);

  // The lines of a text as each way of drawing has always taken them.
  const linesOf = (words) =>
    mode === "page" ? words.split("\n").map((l) => l.trim()).filter((l, i, every) => l || every.length === 1)
      : tape?.upright ? words.split("\n").map((l) => l || " ")
        : words.split("\n").map((l) => l.trim()).filter(Boolean).slice(0, 3);
  const face = () => (mode === "page" ? [SANS, "700"] : [font.value, weight.value]);
  function extent(list) {
    const e = { l: Infinity, t: Infinity, r: -Infinity, b: -Infinity };
    for (const o of list) {
      e.l = Math.min(e.l, o.x, o.x + o.w); e.r = Math.max(e.r, o.x, o.x + o.w);
      e.t = Math.min(e.t, o.y, o.y + o.h); e.b = Math.max(e.b, o.y, o.y + o.h);
    }
    return e;
  }
  // A text's box follows its words at its size; its anchor (start, middle, end) stays.
  function fitText(o) {
    const lines = linesOf(o.main ? words() : o.text);
    const [family, bold] = face();
    measure.font = `${bold} ${o.px}px ${family}`;
    const w = Math.max(1, Math.ceil(Math.max(0, ...lines.map((l) => measure.measureText(l).width))));
    o.x += o.anchor === "middle" ? (o.w - w) / 2 : o.anchor === "end" ? o.w - w : 0;
    o.w = w;
    o.h = Math.max(1, lines.length * o.lineH + Math.max(lines.length - 1, 0) * o.lead);
  }
  const fitBoxes = () => objects.forEach((o) => o.type === "text" && o.main && fitText(o));

  // A code on whole dots in its box: a QR code as many dots a module as the box allows with two
  // modules' quiet zone each side, in the middle of its height; a barcode as many dots a module as
  // its width allows with ten modules' quiet zone, its full height.
  function codeSvg(code, o) {
    if (!code) return { svg: "", warning: "" };
    let path = "";
    if (code.rows) {
      const scale = Math.floor(Math.min(o.h / code.size, o.w / (code.size + 4)));
      if (scale < 1) return { svg: "", warning: "A code too small to draw: make it larger" };
      const quiet = 2 * scale;
      const y0 = o.y + Math.floor((o.h - code.size * scale) / 2);
      code.rows.forEach((row, r) => {
        for (let c = 0; c < code.size; c++) {
          if (row[c] === "1") path += `M${o.x + quiet + c * scale},${y0 + r * scale}h${scale}v${scale}h-${scale}z`;
        }
      });
    } else {
      const bars = code.bars, module = Math.floor(o.w / (bars.length + 20)), quiet = 10 * module;
      if (module < 1) return { svg: "", warning: "A barcode too narrow to draw: make it wider" };
      for (let i = 0; i < bars.length; ) {
        if (bars[i] !== "1") { i++; continue; }
        let run = 0;
        while (bars[i + run] === "1") run++;
        path += `M${o.x + quiet + i * module},${o.y}h${run * module}v${o.h}h-${run * module}z`;
        i += run;
      }
    }
    return { svg: `<path d="${path}" fill="#000" shape-rendering="crispEdges"/>`, warning: "" };
  }
  // A text added (#6 step 3, as glabels-qt's text object, UX only): its words in its box at its
  // size in points; wrapped at the box's width by word, anywhere or not at all; aligned in the box
  // across and up and down; its lines `spacing` line heights apart; auto-shrink: 5 % smaller at a
  // time until it fits its box.
  const dpiNow = () => (mode === "page" ? roll?.dpi || 300 : DPI);
  const fontOf = (o, px) => `${o.italic ? "italic " : ""}${o.bold ? 700 : 400} ${px}px ${o.family}`;
  function wrapLines(words, how, width) {
    const out = [];
    for (const para of words.split("\n")) {
      if (how === "none") { out.push(para); continue; }
      let line = "";
      for (const part of how === "anywhere" ? [...para] : para.split(/(?<=\s)/)) {
        if (line && measure.measureText((line + part).trimEnd()).width > width) { out.push(line.trimEnd()); line = part.trimStart(); }
        else line += part;
      }
      out.push(line.trimEnd());
    }
    return out;
  }
  function textLayout(o) {
    let px = (o.pt * dpiNow()) / 72;
    for (;;) {
      measure.font = fontOf(o, px);
      const lines = wrapLines(fill(o.text), o.wrap, o.w);
      const m = measure.measureText("Hg"), asc = m.fontBoundingBoxAscent, high = asc + m.fontBoundingBoxDescent;
      const step = high * o.spacing, block = step * (lines.length - 1) + high;
      const wide = Math.max(0, ...lines.map((l) => measure.measureText(l).width));
      if (!o.shrink || px <= 1 || (block <= o.h && wide <= o.w)) return { px, lines, asc, step, block };
      px = Math.max(1, px * 0.95);
    }
  }
  function addedTextSvg(o) {
    const { px, lines, asc, step, block } = textLayout(o);
    const top = o.valign === "middle" ? o.y + (o.h - block) / 2 : o.valign === "bottom" ? o.y + o.h - block : o.y;
    const x = o.align === "middle" ? o.x + o.w / 2 : o.align === "end" ? o.x + o.w : o.x;
    const style = `font-family="${esc(o.family)}" font-weight="${o.bold ? 700 : 400}" font-size="${px.toFixed(2)}"${o.italic ? ` font-style="italic"` : ""}${o.underline ? ` text-decoration="underline"` : ""}${o.align === "start" ? "" : ` text-anchor="${o.align}"`}`;
    return lines.map((l, i) => `<text x="${x}" y="${(top + asc + i * step).toFixed(2)}" ${style}>${esc(l)}</text>`).join("");
  }
  function textSvg(o, words) {
    if (!o.main) return addedTextSvg(o);
    const [family, bold] = face();
    measure.font = `${bold} ${o.px}px ${family}`;
    const x = o.anchor === "middle" ? o.x + o.w / 2 : o.anchor === "end" ? o.x + o.w : o.x;
    const anchor = o.anchor === "start" ? "" : ` text-anchor="${o.anchor}"`;
    return linesOf(words).map((line, i) => {
      const y = o.y + i * (o.lineH + o.lead) + o.half + o.base;
      const fit = o.fit ? ` textLength="${measure.measureText(line).width.toFixed(2)}" lengthAdjust="spacingAndGlyphs"` : "";
      return `<text x="${x}" y="${y.toFixed(2)}" font-family="${esc(family)}" font-weight="${bold}" font-size="${o.px.toFixed(2)}"${anchor}${fit}>${esc(line)}</text>`;
    }).join("");
  }
  // Outlines only, black: the printers print one colour.
  function shapeSvg(o) {
    const s = `fill="none" stroke="#000" stroke-width="${o.sw}"`, h = o.sw / 2;
    if (o.type === "line") return `<line x1="${o.x}" y1="${o.y}" x2="${o.x + o.w}" y2="${o.y + o.h}" stroke="#000" stroke-width="${o.sw}" stroke-linecap="square"/>`;
    if (o.type === "box") return `<rect x="${o.x + h}" y="${o.y + h}" width="${Math.max(0, o.w - o.sw)}" height="${Math.max(0, o.h - o.sw)}" ${s}/>`;
    return `<ellipse cx="${o.x + o.w / 2}" cy="${o.y + o.h / 2}" rx="${Math.max(0, o.w / 2 - h)}" ry="${Math.max(0, o.h / 2 - h)}" ${s}/>`;
  }
  // The objects as SVG, bottom first; `words`: the label's own text (each label of a page its own).
  function draw(list, words) {
    let svg = "", warning = "";
    for (const o of list) {
      if (o.type === "text") svg += textSvg(o, o.main ? words : o.text);
      else if (o.type === "code") {
        const entry = codeOf(o, words), made = codeSvg(entry?.code, o);
        svg += made.svg;
        warning ||= made.warning || entry?.error || "";
      } else if (o.type === "image") svg += `<image href="${esc(o.href)}" x="${o.x}" y="${o.y}" width="${o.w}" height="${o.h}" preserveAspectRatio="xMidYMid meet"/>`;
      else svg += shapeSvg(o);
    }
    return { svg, warning };
  }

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
    if (free) {
      // Arranged: as long as its content (the rightmost object's edge), or the die-cut label.
      fitBoxes();
      const length = fixed || Math.max(Math.ceil(extent(objects).r) + pad + inset, 2 * pad + 1);
      const made = draw(objects, words());
      codeNote.textContent = made.warning;
      view = { inner: new DOMMatrix(), W: length, H, dpi: DPI, along: fixed ? "" : "x", shift: 0 };
      return { length, warning: "", svg: tapeSvg(length, H, edge, made.svg) };
    }
    const lines = words().split("\n").map((l) => l.trim()).filter(Boolean).slice(0, 3);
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
    shown = [];
    if (drawing) {
      parts.push(`<image href="${esc(drawing.href)}" x="${x}" y="${margin + inset}" width="${drawW}" height="${drawH}" preserveAspectRatio="xMidYMid meet"/>`);
      shown.push({ id: "image", main: true, type: "image", href: drawing.href, x, y: margin + inset, w: drawW, h: drawH });
      x += drawW + gap;
    }
    // The code, after the drawing; its quiet zone is the gap to the text.
    const made = tapeCodeSvg(x, margin + inset, inner);
    codeNote.textContent = made.warning;
    if (made.width) {
      parts.push(made.svg);
      shown.push({ id: "code", main: true, type: "code", x, y: margin + inset, w: made.width, h: inner });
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
    // Each line drawn at its baseline: half the room its line leaves, then the ascent.
    if (lines.length) shown.push({ id: "text", main: true, type: "text", x, y: top, w: textW, h: blockH, px, lineH, lead: LEADING, half: (lineH - (ascent + descent) * px / 100) / 2, base: ascent * px / 100, anchor: "start", fit: !!fixed });
    const natural = Math.max(x + textW + pad + inset, 2 * pad + 1);
    const length = fixed || natural;
    // The content in the middle of a die-cut label.
    const shift = fixed ? Math.max(0, Math.floor((fixed - natural) / 2)) : 0;
    view = { inner: new DOMMatrix().translate(shift, 0), W: length, H, dpi: DPI, along: fixed ? "" : "x", shift };
    return { length, warning, svg: tapeSvg(length, H, edge, `<g transform="translate(${shift} 0)">${parts.join("")}</g>`) };
  }
  function tapeSvg(length, H, edge, body) {
    const stroke = at(2), b = edge ? Math.round(edge * 0.6) : stroke * 0.75;
    const border = frame.checked
      ? `<rect x="${b}" y="${b}" width="${length - 2 * b}" height="${H - 2 * b}" rx="${at(5)}" fill="none" stroke="#000" stroke-width="${stroke}"/>`
      : "";
    return `<svg xmlns="http://www.w3.org/2000/svg" width="${length}" height="${H}" viewBox="0 0 ${length} ${H}"><rect width="${length}" height="${H}" fill="#fff"/>${border}${body}</svg>`;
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
    const lines = words().split("\n").map((l) => l || " ");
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
    // Each line at y0 + i × lineH + fs, aligned in the text's width.
    const boxes = (x, y, codeW) => [
      ...(codeW ? [{ id: "code", main: true, type: "code", x, y, w: codeW, h: textH }] : []),
      { id: "text", main: true, type: "text", x: x + codeW, y, w: textW, h: textH, px: fs, lineH, lead: 0, half: 0, base: fs, anchor },
    ];
    const standard = orientation() === "standard";
    if (free) {
      // Arranged: as long as its content, its last object's edge along the roll.
      fitBoxes();
      const made = draw(objects, words());
      codeNote.textContent = made.warning;
      const e = extent(objects);
      if (standard) {
        const h = Math.max(Math.ceil(e.b) + m.bottom, 1);
        view = { inner: new DOMMatrix(), W: H, H: h, dpi: DPI, along: "y" };
        return { w: H, h, svg: `<svg xmlns="http://www.w3.org/2000/svg" width="${H}" height="${h}"><rect width="${H}" height="${h}" fill="#fff"/>${made.svg}</svg>` };
      }
      const len = Math.max(Math.ceil(e.r) + m.right, 1);
      view = { inner: new DOMMatrix().translate(0, len).rotate(-90), W: len, H, dpi: DPI, along: "x" };
      return { w: H, h: len, svg: `<svg xmlns="http://www.w3.org/2000/svg" width="${H}" height="${len}"><g transform="translate(0 ${len}) rotate(-90)"><rect width="${len}" height="${H}" fill="#fff"/>${made.svg}</g></svg>` };
    }
    if (standard) {
      const w = H, h = textH + m.top + m.bottom;
      const codeW = codeAt(0, 0).width;
      const x = Math.max(Math.floor((w - codeW - textW) / 2), 0);
      shown = boxes(x, m.top, codeW);
      view = { inner: new DOMMatrix(), W: w, H: h, dpi: DPI, along: "y" };
      return { w, h, svg: `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}"><rect width="${w}" height="${h}" fill="#fff"/>${codeAt(x, m.top).svg}${rows(x + codeW, m.top, textW)}</svg>` };
    }
    // Rotated: drawn H high and text-long, then turned to stand across the roll.
    const y = Math.floor((H - textH) / 2) + Math.floor((m.top - m.bottom) / 2);
    const made = codeAt(m.left, y);
    const len = made.width + textW + m.left + m.right;
    shown = boxes(m.left, y, made.width);
    view = { inner: new DOMMatrix().translate(0, len).rotate(-90), W: len, H, dpi: DPI, along: "x" };
    const inner = `<rect width="${len}" height="${H}" fill="#fff"/>${made.svg}${rows(m.left + made.width, y, textW)}`;
    return { w: H, h: len, svg: `<svg xmlns="http://www.w3.org/2000/svg" width="${H}" height="${len}"><g transform="translate(0 ${len}) rotate(-90)">${inner}</g></svg>` };
  }

  // The SVG at one pixel per dot, then each dot on or off.
  async function renderTape() {
    await fetchCodes(codePairs([words()]));
    const entry = codeKind.value === "none" ? null : codeEntry(words());
    code = entry?.code || null;
    codeError = entry?.error || "";
    const web = !!tape?.upright;
    let svg, length, warning = "", rows = H;
    if (web) ({ svg, w: rows, h: length } = webSvg());
    else ({ svg, length, warning } = labelSvg(H, tape?.length_dots || 0));
    svgSource.textContent = svg;
    const image = new Image();
    image.src = "data:image/svg+xml;charset=utf-8," + encodeURIComponent(withFonts(svg));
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
    if (view) Object.assign(view, { canvas: tapePreview, M: new DOMMatrix().translate(side, 0).multiply(view.inner) });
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
    drawOverlay();
  }

  // A drawing to place before the text: an SVG (or a PNG), at the tape's height.
  async function readImage(file) {
    const href = await new Promise((resolve) => {
      const reader = new FileReader();
      reader.onload = () => resolve(reader.result);
      reader.readAsDataURL(file);
    });
    const image = new Image();
    image.src = href;
    try { await image.decode(); } catch { printStatus.textContent = "That drawing does not open."; return null; }
    let w = image.naturalWidth, h = image.naturalHeight;
    // An SVG without a size of its own: its viewBox says its shape.
    if (!w || !h) {
      const box = atob(href.split(",")[1] || "").match(/viewBox="[\d.\-]+[ ,]+[\d.\-]+[ ,]+([\d.]+)[ ,]+([\d.]+)"/);
      [w, h] = box ? [+box[1], +box[2]] : [1, 1];
    }
    return { href, w, h };
  }
  drawingInput.addEventListener("change", async () => {
    const file = drawingInput.files[0];
    const image = file && (await readImage(file));
    if (!image) return;
    relayout();
    drawing = image;
    drawingRemove.hidden = false;
    render();
  });
  drawingRemove.addEventListener("click", () => {
    relayout();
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
      if (key !== "both") relayout();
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
    const list = c.width ? [{ id: "code", main: true, type: "code", x: pad, y: pad, w: c.width, h: ch - 2 * pad }] : [];
    if (lines.length && room > 4 && lines.some((l) => l)) {
      let size = ((ch - 2 * pad) / lines.length) * 0.82 * settings.size;
      measure.font = `700 ${size}px ${SANS}`;
      const widest = Math.max(...lines.map((l) => measure.measureText(l).width), 1);
      if (widest > room) size *= room / widest;
      const lead = size * 1.12, block = lead * lines.length;
      const x = settings.align === "middle" ? left + room / 2 : left;
      lines.forEach((l, i) => {
        const y = (ch - block) / 2 + lead * i + size * 0.88;
        svg += `<text x="${x.toFixed(1)}" y="${y.toFixed(1)}" font-family="${esc(SANS)}" font-weight="700" font-size="${size.toFixed(1)}" text-anchor="${settings.align}" fill="#000">${esc(l)}</text>`;
      });
      list.push({ id: "text", main: true, type: "text", x: left, y: (ch - block) / 2, w: room, h: block, px: size, lineH: lead, lead: 0, half: 0, base: size * 0.88, anchor: settings.align });
    }
    return { svg, warning: c.warning, list };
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
  const wordsFor = (i) => fill(i === 0 || settings.both === "same" ? text.value : text2.value);
  function pageSvg() {
    const [W, H] = roll.dots;
    let body = "", warning = "";
    const dpi = roll.dpi || 300;
    const dx = Math.round((shiftSteps("x") * STEP_MM * dpi) / 25.4);
    const dy = Math.round((shiftSteps() * STEP_MM * dpi) / 25.4);
    view = null;
    if (free) fitBoxes();
    labelCells().forEach(([x, y, w, h], i) => {
      if (w < 4 || h < 4) return;
      const t = settings.turn;
      const [cw, ch] = t % 180 === 0 ? [w, h] : [h, w];
      const move = { 0: `translate(${x},${y})`, 90: `translate(${x + w},${y}) rotate(90)`, 180: `translate(${x + w},${y + h}) rotate(180)`, 270: `translate(${x},${y + h}) rotate(270)` }[t];
      const words = wordsFor(i);
      // Arranged: every label of the page the same objects, each with its own words.
      const content = free ? draw(objects, words) : contentSvg(cw, ch, words, codeEntry(words));
      warning ||= content.warning;
      // The objects are edited on the first label.
      if (!view) {
        if (!free) shown = content.list;
        const [tx, ty] = { 0: [x, y], 90: [x + w, y], 180: [x + w, y + h], 270: [x, y + h] }[t];
        view = { inner: new DOMMatrix().translate(dx, dy).translate(tx, ty).rotate(t), W: cw, H: ch, dpi, along: "" };
      }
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
      view = null;
      drawOverlay();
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
    await fetchCodes(codePairs(labelCells().map((_, i) => wordsFor(i))));
    const { svg, warning } = pageSvg();
    codeNote.textContent = warning;
    const [W, H] = roll.dots;
    const image = new Image();
    image.src = "data:image/svg+xml;charset=utf-8," + encodeURIComponent(withFonts(svg));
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
    if (view) Object.assign(view, { canvas: pagePreview, M: view.inner });
    drawOverlay();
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

  // ---- Editing the objects ----

  const overlay = $("[data-overlay]"), announce = $("[data-announce]"), props = $("[data-props]");
  let fresh = false;
  const snapshot = () => ({ free, objects: structuredClone(objects) });
  function push() {
    past.push(snapshot());
    if (past.length > 100) past.shift();
    future = [];
  }
  // The printer's layout's parts become objects of their own (a die-cut label's centring kept).
  function adopt() {
    const parts = structuredClone(shown);
    for (const o of parts) o.x += view?.shift || 0;
    objects = [...parts, ...objects];
    free = true;
  }
  // The first change to the printer's layout makes them objects.
  function edit() {
    push();
    if (!free) adopt();
  }
  // Something the printer's layout is made of changed: its parts laid out again by it (on the
  // next render), the objects added kept.
  function relayout() {
    if (!free) return;
    push();
    objects = objects.filter((o) => !o.main);
    free = false;
    fresh = true;
  }
  function restore(state) {
    ({ free, objects } = state);
    fresh = false;
    render();
    changed();
  }
  const undo = () => past.length && (future.push(snapshot()), restore(past.pop()));
  const redo = () => future.length && (past.push(snapshot()), restore(future.pop()));
  const byId = (id) => all().find((o) => o.id === id);
  const picked = () => [...selected].map(byId).filter(Boolean);

  // A new object, in the middle across the label; along a continuous tape after what is there.
  function newObject(type, extra = {}) {
    const { W, H: Hh, dpi, along } = view;
    const small = Math.min(W, Hh), sw = Math.max(1, Math.round((0.35 * dpi) / 25.4));
    const o = { id: `o${++made}`, type, x: 0, y: 0, w: Math.round(small * 0.5), h: Math.round(small * 0.5), sw, ...extra };
    if (type === "line") o.h = 0;
    if (type === "text") {
      // Its box as large as its word at a size a third of the label's height, in whole points.
      Object.assign(o, { text: "Text", family: font.value, pt: Math.max(4, Math.round((small * 0.3 * 72) / dpi)), bold: weight.value === "700", italic: false, underline: false, align: "start", valign: "top", wrap: "word", spacing: 1, shrink: false });
      measure.font = fontOf(o, (o.pt * dpi) / 72);
      const m = measure.measureText(o.text);
      o.w = Math.ceil(m.width) + 1;
      o.h = Math.ceil(m.fontBoundingBoxAscent + m.fontBoundingBoxDescent);
    }
    if (type === "code") Object.assign(o, { kind: "qr", data: text.value.trim().replace(/\s*\n\s*/g, " ") || "Maker Connect", w: Math.round(small * 0.8), h: Math.round(small * 0.8) });
    if (type === "image") { o.h = Math.round(small * 0.8); o.w = Math.max(1, Math.round((extra.w / extra.h) * o.h)); }
    const e = extent(all());
    const gap = Math.round((2 * dpi) / 25.4);
    o.x = along === "x" && all().length ? Math.round(e.r + gap) : Math.round((W - o.w) / 2);
    o.y = along === "y" && all().length ? Math.round(e.b + gap) : Math.round((Hh - o.h) / 2);
    return o;
  }
  function add(o) {
    edit();
    objects.push(o);
    selected.clear();
    selected.add(o.id);
    render();
    changed();
  }
  for (const b of $$("[data-add]")) b.addEventListener("click", () => {
    if (!view) return;
    if (b.dataset.add === "image") return $("[data-add-image]").click();
    add(newObject(b.dataset.add));
  });
  $("[data-add-image]").addEventListener("change", async (event) => {
    const file = event.target.files[0];
    event.target.value = "";
    const image = file && view && (await readImage(file));
    if (image) add(newObject("image", image));
  });

  // Align (glabels: to the first selected's edge; one object alone: to the label), centre on the
  // label, to front and back, delete.
  function arrange(how) {
    const list = picked();
    if (!list.length) return;
    edit();
    const now = list.map((o) => byId(o.id));
    const e = now.length > 1 ? extent([now[0]]) : { l: 0, t: 0, r: view.W, b: view.H };
    const g = extent(now);
    for (const o of now) {
      const b = extent([o]);
      if (how === "left") o.x += e.l - b.l;
      if (how === "right") o.x += e.r - b.r;
      if (how === "centre") o.x += Math.round((e.l + e.r - b.l - b.r) / 2);
      if (how === "top") o.y += e.t - b.t;
      if (how === "bottom") o.y += e.b - b.b;
      if (how === "middle") o.y += Math.round((e.t + e.b - b.t - b.b) / 2);
      if (how === "label") { o.x += Math.round((view.W - g.l - g.r) / 2); o.y += Math.round((view.H - g.t - g.b) / 2); }
    }
    if (how === "front" || how === "back") {
      const rest = objects.filter((o) => !selected.has(o.id));
      objects = how === "front" ? [...rest, ...now] : [...now, ...rest];
    }
    if (how === "delete") { objects = objects.filter((o) => !selected.has(o.id)); selected.clear(); }
    render();
    changed();
  }
  for (const b of $$("[data-arrange]")) b.addEventListener("click", () => arrange(b.dataset.arrange));
  $("[data-undo]").addEventListener("click", undo);
  $("[data-redo]").addEventListener("click", redo);
  $("[data-layout]").addEventListener("click", () => {
    if (!free) return;
    push();
    free = false; objects = []; fresh = false;
    selected.clear();
    render();
    changed();
  });

  // The selection said aloud, the buttons it needs enabled, and the fields of an object added.
  const describe = (o) =>
    `${{ text: "Text", code: o.main ? "Code" : { qr: "QR code", code128: "Barcode (Code 128)", ean13: "Barcode (EAN-13)" }[o.kind], image: "Image", line: "Line", box: "Box", ellipse: "Ellipse" }[o.type]}${o.type === "text" ? ` "${(o.main ? text.value : o.text).split("\n")[0]}"` : ""}`;
  function changed() {
    const list = picked();
    announce.textContent = !list.length ? "Nothing selected"
      : list.length > 1 ? `${list.length} objects selected`
        : `${describe(list[0])} selected, ${Math.round(Math.abs(list[0].w))} × ${Math.round(Math.abs(list[0].h))} dots at ${Math.round(list[0].x)}, ${Math.round(list[0].y)}`;
    for (const b of $$("[data-arrange]")) b.disabled = !list.length;
    $("[data-undo]").disabled = !past.length;
    $("[data-redo]").disabled = !future.length;
    $("[data-layout]").disabled = !free;
    const one = list.length === 1 && !list[0].main ? list[0] : null;
    props.hidden = !one;
    for (const el of $$("[data-prop]")) el.hidden = !one || !el.dataset.prop.split(" ").includes(one.type);
    if (!one) return;
    if (one.type === "text") {
      $("[data-obj-text]").value = one.text;
      for (const el of $$("[data-obj-set]")) el.type === "checkbox" ? (el.checked = one[el.dataset.objSet]) : (el.value = one[el.dataset.objSet]);
      for (const b of $$("[data-obj-toggle]")) b.setAttribute("aria-pressed", !!one[b.dataset.objToggle]);
      for (const b of $$("[data-obj-pick]")) b.setAttribute("aria-pressed", one[b.dataset.objPick] === b.value);
    }
    if (one.type === "code") { $("[data-obj-kind]").value = one.kind; $("[data-obj-data]").value = one.data; }
    if (one.sw) $("[data-obj-sw]").value = one.sw;
  }
  // A text's style: each change one step to undo.
  const setText = (key, value) => {
    const o = picked()[0];
    if (!o || o.main || o.type !== "text") return;
    edit();
    byId(o.id)[key] = value;
    changed();
    later();
  };
  const clamp = (v, lo, hi, d) => (Number.isFinite(v) ? Math.min(hi, Math.max(lo, v)) : d);
  for (const el of $$("[data-obj-set]")) el.addEventListener("change", () => {
    const key = el.dataset.objSet;
    setText(key, el.type === "checkbox" ? el.checked : key === "pt" ? clamp(parseFloat(el.value), 1, 400, 12) : key === "spacing" ? clamp(parseFloat(el.value), 0.5, 4, 1) : el.value);
  });
  for (const b of $$("[data-obj-toggle]")) b.addEventListener("click", () => setText(b.dataset.objToggle, b.getAttribute("aria-pressed") !== "true"));
  for (const b of $$("[data-obj-pick]")) b.addEventListener("click", () => setText(b.dataset.objPick, b.value));
  // A field's typing is one step to undo.
  let typing = null;
  for (const [sel, key, parse] of [["[data-obj-text]", "text", String], ["[data-obj-kind]", "kind", String], ["[data-obj-data]", "data", String], ["[data-obj-sw]", "sw", (v) => Math.min(50, Math.max(1, parseInt(v, 10) || 1))]]) {
    const field = $(sel);
    field.addEventListener("focus", () => (typing = null));
    field.addEventListener("input", () => {
      const o = picked()[0];
      if (!o || o.main) return;
      if (typing !== field) { edit(); typing = field; }
      byId(o.id)[key] = parse(field.value);
      later();
    });
  }

  // The objects' boxes over the preview: each one a button to select, the selection with handles.
  const HANDLES = ["nw", "n", "ne", "e", "se", "s", "sw", "w"];
  function drawOverlay() {
    const c = view?.canvas;
    overlay.hidden = !c || !dots;
    if (overlay.hidden) return;
    if (overlay.parentElement !== c.parentElement) c.parentElement.append(overlay);
    Object.assign(overlay.style, { left: `${c.offsetLeft}px`, top: `${c.offsetTop}px`, width: `${c.offsetWidth}px`, height: `${c.offsetHeight}px` });
    overlay.setAttribute("viewBox", `0 0 ${c.width} ${c.height}`);
    const r = 5 / ((c.offsetWidth || c.width) / c.width) / Math.hypot(view.M.a, view.M.b);
    const focused = document.activeElement?.closest?.("[data-overlay] [data-id]")?.dataset.id;
    let svg = `<g transform="${view.M.toString()}">`;
    for (const o of all()) {
      const b = extent([o]), on = selected.has(o.id);
      const thin = (n) => Math.max(n, r);
      svg += `<rect data-id="${esc(o.id)}" class="obj${on ? " on" : ""}" tabindex="0" role="button" aria-pressed="${on}" aria-label="${esc(describe(o))}" x="${(b.l + b.r) / 2 - thin(b.r - b.l) / 2}" y="${(b.t + b.b) / 2 - thin(b.b - b.t) / 2}" width="${thin(b.r - b.l)}" height="${thin(b.b - b.t)}" vector-effect="non-scaling-stroke"/>`;
    }
    const list = picked();
    if (list.length === 1) {
      const b = extent(list);
      const spots = { n: [(b.l + b.r) / 2, b.t], s: [(b.l + b.r) / 2, b.b], e: [b.r, (b.t + b.b) / 2], w: [b.l, (b.t + b.b) / 2], nw: [b.l, b.t], ne: [b.r, b.t], se: [b.r, b.b], sw: [b.l, b.b] };
      for (const h of list[0].type === "line" ? ["nw", "se"] : HANDLES) {
        // A line's two ends, where it starts and where it ends.
        const [x, y] = list[0].type === "line" ? (h === "nw" ? [list[0].x, list[0].y] : [list[0].x + list[0].w, list[0].y + list[0].h]) : spots[h];
        svg += `<rect data-handle="${h}" class="handle" x="${x - r}" y="${y - r}" width="${2 * r}" height="${2 * r}" vector-effect="non-scaling-stroke"/>`;
      }
    }
    overlay.innerHTML = svg + "</g>";
    if (focused) overlay.querySelector(`[data-id="${CSS.escape(focused)}"]`)?.focus({ preventScroll: true });
  }
  const point = (event) => new DOMPoint(event.clientX, event.clientY).matrixTransform(overlay.firstElementChild.getScreenCTM().inverse());
  let gesture = null, raf = 0;
  const redraw = () => { drawOverlay(); cancelAnimationFrame(raf); raf = requestAnimationFrame(render); };
  overlay.addEventListener("pointerdown", (event) => {
    const handle = event.target.closest("[data-handle]")?.dataset.handle;
    const id = event.target.closest("[data-id]")?.dataset.id;
    if (!handle) {
      if (!id) selected.clear();
      else if (event.shiftKey) selected.has(id) ? selected.delete(id) : selected.add(id);
      else if (!selected.has(id)) { selected.clear(); selected.add(id); }
      drawOverlay();
      changed();
      if (!id || !selected.has(id)) return;
    }
    overlay.setPointerCapture(event.pointerId);
    gesture = { handle, from: point(event), start: [], moved: false };
    event.preventDefault();
    if (id) overlay.querySelector(`[data-id="${CSS.escape(id)}"]`)?.focus({ preventScroll: true });
  });
  overlay.addEventListener("pointermove", (event) => {
    if (!gesture) return;
    const p = point(event), dx = Math.round(p.x - gesture.from.x), dy = Math.round(p.y - gesture.from.y);
    if (!gesture.moved && !dx && !dy) return;
    if (!gesture.moved) { edit(); gesture.moved = true; gesture.start = structuredClone(picked()); }
    for (const s of gesture.start) {
      const o = byId(s.id);
      if (gesture.handle) resize(o, s, gesture.handle, dx, dy);
      else { o.x = s.x + dx; o.y = s.y + dy; }
    }
    redraw();
  });
  const end = () => { if (gesture?.moved) changed(); gesture = null; };
  overlay.addEventListener("pointerup", end);
  overlay.addEventListener("pointercancel", end);

  // Resized by a handle: its edges follow; a text's size follows its height (or its width, at the sides).
  function resize(o, s, h, dx, dy) {
    if (o.type === "line") {
      if (h === "nw") Object.assign(o, { x: s.x + dx, y: s.y + dy, w: s.w - dx, h: s.h - dy });
      else Object.assign(o, { w: s.w + dx, h: s.h + dy });
      return;
    }
    let { x, y, w, h: hh } = s;
    if (h.includes("w")) { x += Math.min(dx, w - 1); w -= Math.min(dx, w - 1); }
    if (h.includes("e")) w = Math.max(1, w + dx);
    if (h.includes("n")) { y += Math.min(dy, hh - 1); hh -= Math.min(dy, hh - 1); }
    if (h.includes("s")) hh = Math.max(1, hh + dy);
    // The label's own text scales with its box; a text added keeps its size in its box (glabels).
    if (o.type === "text" && o.main) {
      const k = h === "e" || h === "w" ? w / s.w : hh / s.h;
      for (const key of ["px", "lineH", "lead", "half", "base"]) o[key] = s[key] * k;
      o.w = s.w * k; o.h = s.h * k;
      o.x = h.includes("w") ? s.x + s.w - o.w : s.x;
      o.y = h.includes("n") ? s.y + s.h - o.h : s.y;
      return;
    }
    Object.assign(o, { x, y, w, h: hh });
  }

  // Keys (glabels' LabelEditor): the arrows move the selection a dot, with Shift a millimetre;
  // Delete removes it; Escape lets go; Ctrl/Cmd-Z undoes, with Shift redoes.
  overlay.addEventListener("focusin", (event) => {
    const id = event.target.dataset?.id;
    if (!id || selected.has(id) || gesture) return;
    selected.clear();
    selected.add(id);
    drawOverlay();
    changed();
  });
  overlay.addEventListener("keydown", (event) => {
    const move = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[event.key];
    if (move && selected.size) {
      event.preventDefault();
      // The arrows move as the preview shows it, also on a turned label.
      const step = event.shiftKey ? Math.max(1, Math.round(view.dpi / 25.4)) : 1;
      const back = view.M.inverse();
      const d = back.transformPoint(new DOMPoint(move[0], move[1], 0, 0));
      edit();
      for (const o of picked()) { o.x += Math.round(d.x) * step; o.y += Math.round(d.y) * step; }
      redraw();
      changed();
    } else if ((event.key === "Delete" || event.key === "Backspace") && selected.size) {
      event.preventDefault();
      arrange("delete");
    } else if (event.key === "Escape") {
      selected.clear();
      drawOverlay();
      changed();
    }
  });
  document.addEventListener("keydown", (event) => {
    if (!(event.ctrlKey || event.metaKey) || event.key.toLowerCase() !== "z") return;
    if (event.target.closest?.("input, textarea, select")) return;
    event.preventDefault();
    event.shiftKey ? redo() : undo();
  });

  // ---- Every printer ----

  const render = async () => {
    // Never drawn in a fallback font: the served fonts first.
    await fontsLoaded;
    codeField.hidden = mode === "page" && codeKind.value === "none";
    if (mode !== "page") {
      $("[data-text-label]").textContent = "Text";
      $("[data-second]").hidden = true;
    }
    await (mode === "page" ? renderPage() : renderTape());
    // Laid out again with objects added: those on the new layout.
    if (fresh) {
      fresh = false;
      if (objects.length && view) { adopt(); await render(); }
    }
  };

  // The printer chosen: its tape or roll, and the fields its way of drawing has.
  function choose(id) {
    printer = PRINTERS.find((p) => p.id === id) || PRINTERS[0];
    ID = printer.id;
    mode = printer.mode;
    picker.value = ID;
    dots = null;
    // Another printer, another label: its own layout again.
    free = false; objects = []; shown = []; view = null; past = []; future = [];
    selected.clear();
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
    changed();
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
  const fontsNote = () => fontsMissing.length && `Not printed: the font ${fontsMissing.join(", ")} did not load; reload the page`;
  // The label drawn now, as one file and one job: the requests `labelPrintRequest` says.
  async function send(machine) {
    const request = labelPrintRequest(mode, machine, words(), copies.value);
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
    return { id, queued, n: Number(request.print.copies || 1) };
  }
  printButton.addEventListener("click", async () => {
    if (!dots || !loaded()) return;
    if (fontsNote()) { printStatus.textContent = fontsNote(); return; }
    printButton.disabled = true;
    printStatus.textContent = "Sending…";
    const machine = ID, page = mode === "page";
    try {
      const { id, queued, n } = await send(machine);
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

  // ---- Labels from a list (#6 step 4) ----

  // A list: the hub's spools, materials (those in stock) or locations, or a CSV; one label per row
  // ticked, each drawn and sent as the one label above is, one after the other.
  const mergeSource = $("[data-merge-source]"), mergeNote = $("[data-merge-note]");
  const mergeTable = $("[data-merge-table]"), mergeField = $("[data-merge-field]");
  const mergeAt = $("[data-merge-at]"), mergeStatus = $("[data-merge-status]"), mergePrint = $("[data-merge-print]");
  const csvText = $("[data-csv-text]"), csvSep = $("[data-csv-sep]"), csvHeader = $("[data-csv-header]");
  const counterStart = $("[data-counter-start]"), counterStep = $("[data-counter-step]");
  let list = { keys: [], rows: [] }, ticked = [], current = 0, printing = false;
  // A value as one field: text as it is, anything else as JSON (null: empty).
  const flat = (row) => Object.fromEntries(Object.entries(row).map(([k, v]) => [k, v == null ? "" : typeof v === "object" ? JSON.stringify(v) : String(v)]));
  // Every page of a list (`next`: the offset of the next page, as the hub's lists say it).
  async function pages(url, key) {
    const out = [];
    for (let offset = 0; offset !== undefined; ) {
      const r = await fetch(`${url}${url.includes("?") ? "&" : "?"}limit=100&offset=${offset}`);
      if (!r.ok) throw new Error(await r.text());
      const body = await r.json();
      out.push(...body[key]);
      offset = body.next;
    }
    return out;
  }
  const SOURCES = {
    spools: () => pages("../api/v1/materials/spools", "spools"),
    materials: () => pages("../api/v1/materials/materials?in_stock=1", "rows"),
    locations: async () => {
      const r = await fetch("../api/v1/materials/locations");
      if (!r.ok) throw new Error(await r.text());
      return (await r.json()).locations;
    },
  };
  const chosen = () => list.rows.filter((_, i) => ticked[i]);
  const counter = (i) => (parseFloat(counterStart.value) || 0) + i * (parseFloat(counterStep.value) || 0);
  // The row the preview shows: the `current`-th ticked one.
  function showRow() {
    const rows = chosen();
    current = Math.max(0, Math.min(current, rows.length - 1));
    record = rows.length ? { fields: rows[current], n: counter(current) } : null;
    mergeAt.textContent = rows.length ? `Label ${current + 1} of ${rows.length}` : list.rows.length ? "No row ticked" : "";
    $("[data-merge-prev]").disabled = current <= 0;
    $("[data-merge-next]").disabled = current >= rows.length - 1;
    mergePrint.disabled = printing || !rows.length;
    mergePrint.lastChild.textContent = `Print ${rows.length} label${rows.length === 1 ? "" : "s"}`;
    later();
  }
  function showList() {
    ticked = list.rows.map(() => true);
    current = 0;
    mergeField.innerHTML = ["#", ...list.keys].map((k) => `<option value="${esc(k)}">${k === "#" ? "# (the counter)" : esc(k)}</option>`).join("");
    const head = `<tr><th scope="col"><input type="checkbox" data-merge-all checked aria-label="All rows"></th>${list.keys.map((k) => `<th scope="col">${esc(k)}</th>`).join("")}</tr>`;
    const body = list.rows.map((row, i) => `<tr><td><input type="checkbox" data-merge-row="${i}" checked aria-label="Row ${i + 1}"></td>${list.keys.map((k) => `<td>${esc(row[k] ?? "")}</td>`).join("")}</tr>`).join("");
    mergeTable.innerHTML = list.rows.length ? `<table><thead>${head}</thead><tbody>${body}</tbody></table>` : "";
    showRow();
  }
  async function loadList() {
    const source = mergeSource.value;
    for (const el of $$("[data-merge-for]")) el.hidden = el.dataset.mergeFor !== source;
    $("[data-merge-rows]").hidden = source === "none";
    mergeNote.textContent = "";
    list = { keys: [], rows: [] };
    if (source === "csv") list = labelRecords(csvText.value, csvSep.value === "tab" ? "\t" : csvSep.value, csvHeader.checked);
    else if (SOURCES[source]) {
      mergeNote.textContent = "Loading…";
      try {
        const rows = (await SOURCES[source]()).map(flat);
        list = { keys: [...new Set(rows.flatMap(Object.keys))], rows };
        mergeNote.textContent = rows.length ? "" : "The list is empty";
      } catch (error) {
        mergeNote.textContent = `Not loaded: ${error.message}`;
      }
    }
    showList();
  }
  mergeSource.addEventListener("change", loadList);
  for (const el of [csvText, csvSep, csvHeader]) el.addEventListener("change", loadList);
  $("[data-csv-file]").addEventListener("change", async (event) => {
    const file = event.target.files[0];
    if (!file) return;
    csvText.value = await file.text();
    if (/\.tsv$/i.test(file.name)) csvSep.value = "tab";
    loadList();
  });
  mergeTable.addEventListener("change", (event) => {
    const el = event.target;
    if (el.matches("[data-merge-all]")) {
      ticked = ticked.map(() => el.checked);
      for (const box of $$("[data-merge-row]")) box.checked = el.checked;
    } else if (el.dataset.mergeRow) {
      ticked[Number(el.dataset.mergeRow)] = el.checked;
      const every = $("[data-merge-all]");
      every.checked = ticked.every(Boolean);
      every.indeterminate = !every.checked && ticked.some(Boolean);
    }
    showRow();
  });
  for (const el of [counterStart, counterStep]) el.addEventListener("input", showRow);
  $("[data-merge-prev]").addEventListener("click", () => { current--; showRow(); });
  $("[data-merge-next]").addEventListener("click", () => { current++; showRow(); });
  // A field put in where the cursor last was: the label's text, its code, or an object's.
  let target = text;
  for (const el of $$("[data-text], [data-text2], [data-code-data], [data-obj-text], [data-obj-data]")) el.addEventListener("focus", () => (target = el));
  $("[data-merge-insert]").addEventListener("click", () => {
    if (!mergeField.value) return;
    target.setRangeText(`\${${mergeField.value}}`, target.selectionStart, target.selectionEnd, "end");
    target.dispatchEvent(new Event("input", { bubbles: true }));
    target.focus();
  });
  // Each ticked row drawn and sent in turn, as Print sends one; the first that fails stops the rest.
  mergePrint.addEventListener("click", async () => {
    const rows = chosen();
    if (!rows.length || !loaded()) return;
    if (fontsNote()) { mergeStatus.textContent = fontsNote(); return; }
    printing = true;
    mergePrint.disabled = printButton.disabled = true;
    const machine = ID;
    let i = 0;
    try {
      for (; i < rows.length; i++) {
        mergeStatus.textContent = `Sending ${i + 1} of ${rows.length}…`;
        current = i;
        record = { fields: rows[i], n: counter(i) };
        mergeAt.textContent = `Label ${i + 1} of ${rows.length}`;
        clearTimeout(pending);
        dots = null;
        await render();
        if (!dots) throw new Error("the label does not render");
        await send(machine);
      }
      mergeStatus.textContent = `Sent ${rows.length} label${rows.length === 1 ? "" : "s"} to the printer`;
    } catch (error) {
      mergeStatus.textContent = `Stopped at label ${i + 1} (row ${list.rows.indexOf(rows[i]) + 1}), ${i} sent: ${error.message}`;
    } finally {
      printing = false;
      printButton.disabled = !loaded();
      showRow();
    }
  });

  // ---- Saved designs (#6 step 5; ours, UI only) ----

  // A design is the editor as it stands: its fields, pills, drawing and objects, and the list's
  // settings (not its rows), kept for the whole space; `media` the tape or roll it was made for.
  const FIELDS = "[data-text], [data-text2], [data-font], [data-weight], [data-size], [data-font-size], [data-frame], [data-invert], [data-orientation], [data-web-align], [data-code-kind], [data-code-data], [data-copies], [data-merge-source], [data-csv-text], [data-csv-sep], [data-csv-header], [data-counter-start], [data-counter-step]";
  const keyOf = (el) => el.getAttributeNames().find((a) => a.startsWith("data-"));
  const mediaName = () => (printer.media ? [printer.media.id, printer.media.name].filter(Boolean).join(" ") : "");
  const designList = $("[data-design-list]"), designStatus = $("[data-design-status]");
  let designId = null, designName = "";
  function designState() {
    const form = {};
    for (const el of $$(FIELDS)) {
      const k = keyOf(el);
      if (el.type === "radio") { if (el.checked) form[k] = el.value; } else form[k] = el.type === "checkbox" ? el.checked : el.value;
    }
    return { mode, form, settings: { ...settings }, drawing, free, objects: structuredClone(objects), made };
  }
  function applyDesign(d, media) {
    choose(ID);
    for (const el of $$(FIELDS)) {
      const v = d.form?.[keyOf(el)];
      if (v === undefined) continue;
      if (el.type === "radio") el.checked = el.value === v;
      else if (el.type === "checkbox") el.checked = !!v;
      else el.value = String(v);
    }
    Object.assign(settings, d.settings);
    for (const [attr, key] of [["both", "both"], ["text-size", "size"], ["align", "align"], ["turn", "turn"]])
      for (const b of $$(`[data-${attr}]`)) b.setAttribute("aria-pressed", String(settings[key]) === b.getAttribute(`data-${attr}`));
    drawing = d.drawing || null;
    drawingRemove.hidden = !drawing;
    ({ free, objects } = { free: !!d.free, objects: Array.isArray(d.objects) ? d.objects : [] });
    made = Math.max(made, Number(d.made) || 0);
    if (mode !== "page") sizeNote();
    loadList();
    render();
    changed();
    const here = mediaName();
    designStatus.textContent = d.mode !== mode || media !== here
      ? `Made for ${media || "another printer"}, this printer has ${here || "nothing said loaded"}: the objects are kept as they were`
      : "";
  }
  const call = async (method, url, body) => {
    const r = await fetch(`../api/v1/label-designs${url}`, { method, headers: body ? { "content-type": "application/json" } : {}, body: body && JSON.stringify(body) });
    if (!r.ok) throw new Error(await r.text() || r.statusText);
    return r.status === 204 ? null : r.json();
  };
  async function listDesigns() {
    try {
      const { designs } = await call("GET", "");
      designList.innerHTML = `<option value="">–</option>${designs.map((d) => `<option value="${d.id}">${esc(d.name)} · ${esc(d.media || "–")} · ${esc(d.updated_at.slice(0, 16).replace("T", " "))}</option>`).join("")}`;
      if (designId) designList.value = designId;
    } catch (error) {
      designStatus.textContent = `Designs not loaded: ${error.message}`;
    }
  }
  async function openDesign(id) {
    try {
      const d = await call("GET", `/${encodeURIComponent(id)}`);
      designId = d.id; designName = d.name;
      applyDesign(d.design || {}, d.media);
      designList.value = d.id;
      if (!designStatus.textContent) designStatus.textContent = `Opened "${d.name}"`;
    } catch (error) {
      designStatus.textContent = `Not opened: ${error.message}`;
    }
  }
  async function saveDesign(asNew) {
    const was = designId ? designName : "";
    const name = asNew || !designId ? prompt("The design's name", was)?.trim() : was;
    if (!name) return;
    const body = { name, media: mediaName(), design: designState() };
    try {
      if (asNew || !designId) designId = (await call("POST", "", body)).id;
      else await call("PUT", `/${designId}`, body);
      designName = name;
      designStatus.textContent = `Saved "${name}"`;
      await listDesigns();
    } catch (error) {
      designStatus.textContent = `Not saved: ${error.message}`;
    }
  }
  $("[data-design-open]").addEventListener("click", () => designList.value && openDesign(designList.value));
  $("[data-design-save]").addEventListener("click", () => saveDesign(false));
  $("[data-design-save-as]").addEventListener("click", () => saveDesign(true));
  $("[data-design-delete]").addEventListener("click", async () => {
    const id = designList.value;
    if (!id || !confirm(`Delete "${designList.selectedOptions[0].textContent.split(" · ")[0]}" for the whole space?`)) return;
    try {
      await call("DELETE", `/${encodeURIComponent(id)}`);
      if (designId == id) designId = null;
      designStatus.textContent = "Deleted";
      await listDesigns();
    } catch (error) {
      designStatus.textContent = `Not deleted: ${error.message}`;
    }
  });

  // Sent here with a printer (its page's "Design a label") and maybe a label to make (from Stock):
  // its text and the QR code's link; or a saved design (the printer page's pick).
  const wanted = new URLSearchParams(location.search);
  if (wanted.has("label")) {
    text.value = wanted.get("label");
    if (wanted.get("qr")) {
      codeKind.value = "qr";
      codeData.value = wanted.get("qr");
    }
  }
  choose(wanted.get("machine"));
  listDesigns();
  if (wanted.get("design")) openDesign(wanted.get("design"));
  // The address with the printer alone (a reload starts fresh); never in the way.
  try { history.replaceState(null, "", `?machine=${encodeURIComponent(ID)}`); } catch {}

  let pending = 0;
  const later = () => { clearTimeout(pending); pending = setTimeout(render, 120); };
  // What the printer's layout is made of lays it out again (undone with Undo); the words, font and
  // style keep the objects where they are.
  for (const input of [codeKind, ...$$("[data-size], [data-font-size], [data-orientation], [data-web-align]")]) input.addEventListener("change", () => { relayout(); render(); });
  for (const input of [text, text2, font, weight, frame, invert, codeKind, codeData, ...$$("[data-size], [data-font-size], [data-orientation], [data-web-align]")]) input.addEventListener("input", later);
  addEventListener("resize", () => dots && mode !== "page" && paintTape());

  // The printer chosen, live.
  const stream = new EventSource("../api/machines/stream");
  stream.onmessage = (event) => {
    const machine = JSON.parse(event.data).find((m) => m.id === ID);
    if (!machine) return;
    if (typeof showState === "function") showState(machine);
    $("[data-printer-job]").textContent = machine.job ? `${machine.job.file_name} (${machine.job.state})` : "–";
  };
})();
