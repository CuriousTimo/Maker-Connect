// zoyi_gui's protocol decoder panel (`ui/decoderpanel.cpp`, `cfb0c0d`, MIT) on the page, function by
// function: the held record (part 16 step 8's `REC` block) decoded here with the decoders beside this
// file. Qt widgets become HTML ones; the table shows its rows as zoyi_gui's DecodeModel (`:40-186`).
// DECODER.panel(root, sendDepth) builds it in `root`; .record(rec) takes a held record
// ({ seq, ch: [{ v: Float32Array, xinc, xorig } | null, …] }) or null while running; .depth(mdep, on1, on2)
// follows ACQ:MDEP? and the channels that are on.
const DECODER = (() => {
  // kProtoNames, kDefaults (`:190-224`): lines, then per line name, source (0 CH1, 1 CH2, 2 CH1 - CH2),
  // auto threshold, threshold, invert.
  const NAMES = ["UART", "RS-232", "RS-485", "I2C", "SPI", "CAN", "LIN", "DMX512", "Modbus RTU", "1-Wire", "MDIO", "WS2812", "IR"];
  const P = { Uart: 0, Rs232: 1, Rs485: 2, I2c: 3, Spi: 4, Can: 5, Lin: 6, Dmx: 7, Modbus: 8, OneWire: 9, Mdio: 10, Ws2812: 11, Ir: 12 };
  const L = (name, source, autoThr, thr, invert) => ({ name, source, autoThr, thr, invert });
  const DEFAULTS = [
    [L("RX", 0, true, 1.65, false)],
    [L("RX", 0, false, 0.0, true)],
    [L("A-B", 2, false, 0.0, false)],
    [L("SCL", 0, true, 1.65, false), L("SDA", 1, true, 1.65, false)],
    [L("CLK", 0, true, 1.65, false), L("DATA", 1, true, 1.65, false)],
    [L("RXD", 0, true, 1.65, false)],
    [L("LIN", 0, true, 6.0, false)],
    [L("A-B", 2, false, 0.0, false)],
    [L("A-B", 2, false, 0.0, false)],
    [L("DQ", 0, true, 1.65, false)],
    [L("MDC", 0, true, 1.65, false), L("MDIO", 1, true, 1.65, false)],
    [L("DIN", 0, true, 2.5, false)],
    [L("OUT", 0, true, 1.65, false)],
  ];
  // pointsText (`:226-229`).
  const pointsText = (n) => n >= 1024 && n % 1024 === 0 ? `${n / 1024}K` : String(n);
  // DecodeModel::duration (`:146-156`).
  function duration(s) {
    const a = Math.abs(s);
    if (a >= 1) return s.toFixed(3) + " s";
    if (a >= 1e-3) return (s * 1e3).toFixed(3) + " ms";
    if (a >= 1e-6) return (s * 1e6).toFixed(2) + " us";
    return (s * 1e9).toFixed(0) + " ns";
  }
  const esc = (t) => String(t).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
  const opts = (list, sel) => list.map((t, i) => `<option value="${i}"${i === sel ? " selected" : ""}>${esc(t)}</option>`).join("");
  const rates = (id, list, def) => `<input list="${id}" value="${def}" inputmode="decimal"><datalist id="${id}">${list.map((r) => `<option value="${r}">`).join("")}</datalist>`;
  const row = (label, inner, title = "") => `<label class="dec-f"${title ? ` title="${esc(title)}"` : ""}><span>${esc(label)}</span>${inner}</label>`;
  const PARITY = ["None", "Even", "Odd", "Mark", "Space"], STOPS = ["1", "1.5", "2"];

  // buildPages (`:434-624`): one page per protocol; UART, RS-232 and RS-485 share one.
  const PAGES = `
<div data-page="uart">
${row("Baud", rates("dec-baud", [1200, 2400, 4800, 9600, 19200, 38400, 57600, 115200, 230400, 250000, 460800, 921600, 1000000], 115200).replace("<input", '<input data-o="baud"'))}
${row("Data bits", '<input data-o="dataBits" type="number" min="5" max="9" value="8">')}
${row("Parity", `<select data-o="parity">${opts(PARITY, 0)}</select>`)}
${row("Stop bits", `<select data-o="stop">${opts(STOPS, 0)}</select>`)}
${row("Bit order", `<select data-o="order">${opts(["LSB first", "MSB first"], 0)}</select>`)}
</div>
<p data-page="i2c" class="hint">START, address with R/W, data with ACK/NACK, STOP. Clocks before the first START are skipped.</p>
<div data-page="spi">
${row("Mode", `<select data-o="spiMode">${opts(["0 (CPOL 0, CPHA 0)", "1 (CPOL 0, CPHA 1)", "2 (CPOL 1, CPHA 0)", "3 (CPOL 1, CPHA 1)"], 0)}</select>`)}
${row("Bits a word", '<input data-o="spiBits" type="number" min="4" max="32" value="8">')}
${row("Bit order", `<select data-o="spiOrder">${opts(["MSB first", "LSB first"], 0)}</select>`)}
${row("Word gap (us, 0 = Auto)", '<input data-o="spiGap" type="number" min="0" max="100000" step="0.001" value="0">', "No chip select channel: a clock pause this long starts a new word. Auto (0): 1.5 periods of the clock")}
</div>
<div data-page="can">
${row("Bit rate", rates("dec-canr", [10000, 20000, 50000, 83333, 100000, 125000, 250000, 500000, 800000, 1000000], 500000).replace("<input", '<input data-o="canRate"'))}
${row("Sample point (%)", '<input data-o="canSp" type="number" min="50" max="95" step="0.1" value="87.5">', "Enter the bus's real sample point: far off, CAN FD data phases misread")}
${row("FD data rate", rates("dec-cand", [1000000, 2000000, 4000000, 5000000, 8000000], 2000000).replace("<input", '<input data-o="canDataRate"'), "CAN FD data phase, used after a BRS bit")}
${row("FD sample point (%)", '<input data-o="canDataSp" type="number" min="50" max="95" step="0.1" value="75">', "Enter the bus's real sample point: far off, CAN FD data phases misread")}
</div>
<div data-page="lin">
${row("Baud", rates("dec-lin", [2400, 9600, 10417, 19200, 20000], 19200).replace("<input", '<input data-o="linBaud"'), "Each frame is read at the rate measured from its own sync byte")}
${row("Checksum", `<select data-o="linChecksum">${opts(["Auto", "Classic (LIN 1.x)", "Enhanced (LIN 2.x)"], 0)}</select>`)}
</div>
<div data-page="dmx"><label class="dec-c"><input type="checkbox" data-o="dmxTiming" checked> Flag a break under 88 us or a mark after break under 8 us</label></div>
<div data-page="modbus">
${row("Baud", rates("dec-mb", [1200, 2400, 4800, 9600, 19200, 38400, 57600, 115200], 19200).replace("<input", '<input data-o="mbBaud"'))}
${row("Parity", `<select data-o="mbParity">${opts(PARITY, 1)}</select>`)}
${row("Stop bits", `<select data-o="mbStop">${opts(STOPS, 0)}</select>`, "No parity: the specification asks for 2 stop bits")}
${row("Clock tolerance (%)", '<input data-o="mbTol" type="number" min="0" step="0.5" value="2">', "Sender clock error allowed when timing the t1.5 and t3.5 silences (the specification lets a receiver accept 2 %)")}
</div>
<p data-page="onewire" class="hint">Reset, presence, ROM command and data bytes per transaction, ROM CRC checked. Needs 133 kS/s or more.</p>
<div data-page="mdio">${row("Latch window (samples)", '<input data-o="mdioWindow" type="number" min="0" max="1000" value="0">', "MDIO edges this close to an MDC rising edge mark the bit Ambiguous")}</div>
<div data-page="ws2812">
${row("Timing", `<select data-o="wsTiming">${opts(["WS2812 / WS2812B (reset 50 us)", "WS2812B-V5 (reset 280 us)"], 0)}</select>`)}
<p class="hint">One event per LED (G R B as sent), numbered from each reset. Needs 12.5 MS/s or more.</p>
</div>
<p data-page="ir" class="hint">NEC (with repeats) and RC-5, told apart by their timing. Probe a receiver module's output (idle high); invert an idle-low line.</p>`;
  const PAGE_OF = ["uart", "uart", "uart", "i2c", "spi", "can", "lin", "dmx", "modbus", "onewire", "mdio", "ws2812", "ir"];

  function panel(root, sendDepth) {
    const lineRow = (i) => `<div class="dec-line" data-line="${i}"><span data-name></span>
<select data-src><option value="0">CH1</option><option value="1">CH2</option><option value="2">CH1 - CH2</option></select>
<label class="dec-c" title="Threshold half way between the record's low and high levels"><input type="checkbox" data-auto> Auto</label>
<input data-thr type="number" min="-400" max="400" step="0.1" aria-label="Threshold (V)"><span class="muted">V</span>
<label class="dec-c" title="Idle-low line: swap the logic levels"><input type="checkbox" data-inv> Invert</label></div>`;
    root.innerHTML = `<div class="dec">
<div class="dec-side">
${row("Protocol", `<select data-proto>${opts(NAMES, 0)}</select>`)}
${lineRow(0)}${lineRow(1)}
<div data-pages>${PAGES}</div>
<div class="dec-cap">
<label class="dec-f" title="Record points per channel (ACQ:MDEP). Deeper records hold more events. One channel: 64K to 512K; two channels: 32K to 256K each"><span>Record</span><select data-depth>${[32768, 65536, 131072, 262144, 524288].map((n) => `<option value="${n}">${pointsText(n)}</option>`).join("")}</select></label>
<label class="dec-c" title="Decode every full record the meter holds after Stop or Single"><input type="checkbox" data-autodec checked> Decode each capture</label>
<button type="button" class="ghost" data-go>Decode</button>
</div>
</div>
<div class="dec-main">
<p data-status role="status">Stop or Single the scope to decode its whole record.</p>
<p data-notes class="dec-notes" hidden></p>
<div class="dec-find"><input type="search" data-search placeholder="Search type, data, flags" aria-label="Search type, data, flags">
<label class="dec-c" title="Only the events the status line counts as errors"><input type="checkbox" data-errors> Errors only</label>
<button type="button" class="ghost" data-csv disabled>Export CSV…</button></div>
<div class="dec-table"><table><thead><tr><th>#</th><th data-tunit>Time (ms)</th><th>Length</th><th>Type</th><th>Data</th><th>Flags</th></tr></thead><tbody data-rows></tbody></table><p class="hint" data-more hidden></p></div>
</div></div>`;
    const $ = (s) => root.querySelector(s), $$ = (s) => [...root.querySelectorAll(s)];
    const proto = $("[data-proto]"), lines = $$("[data-line]"), auto = $("[data-autodec]"), depth = $("[data-depth]");
    const o = (k) => root.querySelector(`[data-o="${k}"]`);
    let rec = null, result = null, channels = 2, depthWant = 0, depthTimer = 0, optionTimer = 0, searchTimer = 0, mdep = 0, on = [true, true];
    let rows = null, scale = 1e3, unit = "ms";

    const setStatus = (t) => { $("[data-status]").textContent = t; };
    // clearResult (`:709-720`).
    function clearResult() {
      result = null; rows = null; $("[data-rows]").textContent = ""; $("[data-more]").hidden = true;
      $("[data-csv]").disabled = true; $("[data-notes]").hidden = true;
    }
    // protocolChanged (`:626-664`).
    function protocolChanged() {
      const p = +proto.value, d = DEFAULTS[p];
      for (const page of $$("[data-page]")) page.hidden = page.dataset.page !== PAGE_OF[p];
      lines.forEach((r, i) => {
        r.hidden = i >= d.length;
        if (r.hidden) return;
        const l = d[i];
        r.querySelector("[data-name]").textContent = l.name;
        r.querySelector("[data-src]").value = String(channels < 2 ? 0 : l.source); // one input: CH1
        r.querySelector("[data-auto]").checked = l.autoThr;
        const t = r.querySelector("[data-thr]"); t.value = l.thr; t.disabled = l.autoThr;
        r.querySelector("[data-inv]").checked = l.invert;
      });
      if (p === P.Rs485 || p === P.Rs232) o("parity").value = "0"; // the usual formats on those buses
      if (rec) decodeNow(); else clearResult();
      clearTimeout(optionTimer);
    }
    // optionsChanged (`:666-677`).
    function optionsChanged() {
      if (!rec) return;
      if (auto.checked) decodeNow();
      else if (result) { clearResult(); setStatus("Options changed: press Decode."); }
    }
    // setChannels (`:679-696`): the ZT702S has one input.
    function setChannels(n) {
      if (n === channels) return;
      channels = n;
      const two = n > 1, why = "The ZT702S has one input";
      [...proto.options].forEach((op, p) => { op.disabled = !two && DEFAULTS[p].length > 1; op.title = op.disabled ? why : ""; });
      for (const r of lines) for (const v of ["1", "2"]) { const op = r.querySelector(`[data-src] option[value="${v}"]`); op.disabled = !two; op.title = two ? "" : why; }
      if (!two && DEFAULTS[+proto.value].length > 1) proto.value = String(P.Uart);
      protocolChanged();
    }
    // sameCapture (`:722-732`).
    const sameCapture = (a, b) => a.ch.every((x, c) => {
      const y = b.ch[c];
      if (!x !== !y) return false;
      return !x || (x.xinc === y.xinc && x.xorig === y.xorig && x.v.length === y.v.length && x.v.every((s, i) => s === y.v[i]));
    });
    // setRecord (`:734-769`): null is the record while running.
    function setRecord(r) {
      if (!r) {
        if (rec) { rec = null; clearResult(); setStatus("Stop or Single the scope to decode its whole record."); }
        return;
      }
      const same = rec && sameCapture(rec, r);
      rec = r;
      if (same) return;
      const why = usable();
      if (why) { clearResult(); setStatus(why); return; }
      if (auto.checked) decodeNow();
      else { clearResult(); setStatus("New record held: press Decode."); }
    }
    // updateDepth (`:785-807`): 64K..512K points shared by the channels that are on.
    function updateDepth() {
      const both = (on[0] ? 1 : 0) + (on[1] ? 1 : 0);
      const min = both >= 2 ? 32768 : 65536, max = both >= 2 ? 262144 : 524288;
      for (const op of depth.options) op.disabled = +op.value < min || +op.value > max;
      if (depthWant) {
        if (mdep !== depthWant) return; // the read-back of the depth just picked is still due
        depthWant = 0; clearTimeout(depthTimer);
      }
      if ([...depth.options].some((op) => +op.value === mdep)) depth.value = String(mdep);
    }
    // usableRecord (`:809-827`): our REC block is always one point per sample (POIN 0, RAW).
    function usable() {
      if (!rec) return "Stop or Single the scope to decode its whole record.";
      if (!rec.ch[0] && !rec.ch[1]) return "The held record has no channel data.";
      return "";
    }
    // sourceVolts (`:829-852`), with no channel swap on the page: CH1 and CH2 are the inputs.
    function sourceVolts(source) {
      const has = (c) => rec.ch[c] && rec.ch[c].v.length;
      if (source === 0 || source === 1) {
        if (!has(source)) return [null, `CH${source + 1} is not in the held record: switch it on and capture again.`];
        return [rec.ch[source].v, ""];
      }
      if (!has(0) || !has(1)) return [null, "CH1 - CH2 needs both channels in the held record."];
      const a = rec.ch[0].v, b = rec.ch[1].v;
      return [DEC.difference(a, b, Math.min(a.length, b.length)), ""];
    }
    // rateOf (`:854-862`).
    function rateOf(el, what) {
      const v = Number(el.value.trim());
      return Number.isFinite(v) && v > 0 && el.value.trim() !== "" ? [v, ""] : [0, `${what} "${el.value}" is not a number above 0.`];
    }
    const stopBits = (el) => [1, 1.5, 2][+el.value];
    // decodeNow (`:864-1031`).
    function decodeNow() {
      clearTimeout(optionTimer);
      const fail = (why) => { clearResult(); setStatus(why); };
      let why = usable();
      if (why) return fail(why);
      const p = +proto.value, d = DEFAULTS[p], ln = [], thrText = [];
      let samples = 0;
      for (let i = 0; i < d.length; ++i) {
        const r = lines[i], [v, w] = sourceVolts(+r.querySelector("[data-src]").value);
        if (!v) return fail(w);
        const [lo, hi] = DEC.levels(v, v.length), swing = Math.fround(hi - lo), thrEl = r.querySelector("[data-thr]");
        let thr = Math.fround(+thrEl.value);
        if (r.querySelector("[data-auto]").checked) { thr = Math.fround((lo + hi) / 2); thrEl.value = +thr.toFixed(3); } // shown, not an edit
        // Hysteresis: a tenth of the swing, at least 20 mV.
        const hyst = Math.max(0.02, Math.fround(0.1 * Math.abs(swing)));
        ln[i] = DEC.digitize(v, v.length, thr, hyst, r.querySelector("[data-inv]").checked);
        samples = i === 0 ? ln[i].samples : Math.min(samples, ln[i].samples);
        const name = r.querySelector("[data-name]").textContent;
        thrText.push(`${name} ${thr.toFixed(3)} V`);
        if (Math.abs(swing) < 0.1) thrText.push(`(${name}: under 0.1 V of swing)`);
      }
      const ch0 = rec.ch[0] ? 0 : 1, dt = rec.ch[ch0].xinc, r = new DEC.Result();
      let rate;
      switch (p) {
        case P.Uart: case P.Rs232: case P.Rs485:
          [rate, why] = rateOf(o("baud"), "Baud"); if (why) return fail(why);
          UART.decode(ln[0], dt, { baud: rate, dataBits: +o("dataBits").value, parity: +o("parity").value, stopBits: stopBits(o("stop")), msbFirst: o("order").value === "1" }, r);
          r.protocol = NAMES[p];
          break;
        case P.I2c: I2C.decode(ln[0], ln[1], dt, r); break;
        case P.Spi: SPI.decode(ln[0], ln[1], dt, { mode: +o("spiMode").value, bits: +o("spiBits").value, msbFirst: o("spiOrder").value === "0", gap: +o("spiGap").value * 1e-6 }, r); break;
        case P.Can: {
          let data;
          [rate, why] = rateOf(o("canRate"), "Bit rate"); if (why) return fail(why);
          [data, why] = rateOf(o("canDataRate"), "FD data rate"); if (why) return fail(why);
          CAN.decode(ln[0], dt, { bitrate: rate, dataBitrate: data, samplePoint: DEC.lround(+o("canSp").value * 10), dataSamplePoint: DEC.lround(+o("canDataSp").value * 10) }, r);
          break;
        }
        case P.Lin:
          [rate, why] = rateOf(o("linBaud"), "Baud"); if (why) return fail(why);
          LIN.decode(ln[0], dt, { baud: rate, checksum: [LIN.Checksum.Auto, LIN.Checksum.Classic, LIN.Checksum.Enhanced][+o("linChecksum").value] }, r);
          break;
        case P.Dmx: DMX.decode(ln[0], dt, { checkTiming: o("dmxTiming").checked }, r); break;
        case P.Modbus:
          [rate, why] = rateOf(o("mbBaud"), "Baud"); if (why) return fail(why);
          MODBUS.decode(ln[0], dt, { baud: rate, parity: +o("mbParity").value, stopBits: stopBits(o("mbStop")), clockTolerance: +o("mbTol").value / 100 }, r);
          break;
        case P.OneWire: ONEWIRE.decode(ln[0], dt, r); break;
        case P.Mdio: MDIO.decode(ln[0], ln[1], dt, { window: +o("mdioWindow").value }, r); break;
        case P.Ws2812: WS2812.decode(ln[0], dt, { timing: o("wsTiming").value === "1" ? WS2812.Timing.Ws2812bV5 : WS2812.Timing.Ws2812b }, r); break;
        case P.Ir: IR.decode(ln[0], dt, r); break;
        default: return;
      }
      r.t0 = rec.ch[ch0].xorig;
      result = r;
      setModel();
      $("[data-csv]").disabled = !r.events.length;
      const errors = r.events.filter((e) => e.flags & DEC.ErrorFlags).length, sr = dt > 0 ? 1 / dt : 0;
      const g4 = (v) => String(+v.toPrecision(4));
      setStatus(`${r.protocol}: ${r.events.length} events, ${errors} with errors | ${pointsText(samples)} points at ${sr >= 1e6 ? g4(sr / 1e6) + " MS/s" : g4(sr / 1e3) + " kS/s"} | ${thrText.join(", ")}`);
      const notes = r.notes.filter((n) => n).map((n) => n[0].toUpperCase() + n.slice(1)); // decoders write fragments
      $("[data-notes]").textContent = notes.join("\n"); $("[data-notes]").hidden = !notes.length;
    }
    // DecodeModel::setResult / rebuild / data (`:45-65`, `:160-181`, `:117-144`). The page draws the
    // first 2000 rows of what the filter keeps; the CSV holds them all (ours: a table, not a view).
    const MAX_ROWS = 2000;
    function setModel() {
      const r = result;
      scale = 1e3; unit = "ms";
      if (r && r.events.length) {
        const span = Math.abs(r.timeOf(r.events[r.events.length - 1].end)) + Math.abs(r.timeOf(r.events[0].start));
        if (span < 2e-3) { scale = 1e6; unit = "us"; } else if (span >= 2) { scale = 1; unit = "s"; }
      }
      $("[data-tunit]").textContent = `Time (${unit})`;
      applyFilter();
    }
    function applyFilter() {
      clearTimeout(searchTimer);
      const body = $("[data-rows]"); body.textContent = "";
      const r = result; if (!r) return;
      const text = $("[data-search]").value.trim().toLowerCase(), errorsOnly = $("[data-errors]").checked;
      rows = [];
      for (let i = 0; i < r.events.length; ++i) {
        const e = r.events[i];
        if (errorsOnly && !(e.flags & DEC.ErrorFlags)) continue;
        if (text) { const t = r.textOf(e); if (!`${t.type} ${t.data} ${DEC.flagText(e.flags)}`.toLowerCase().includes(text)) continue; }
        rows.push(i);
      }
      const frag = document.createDocumentFragment();
      for (const i of rows.slice(0, MAX_ROWS)) {
        const e = r.events[i], t = r.textOf(e), tr = document.createElement("tr");
        if (e.flags & DEC.ErrorFlags) tr.className = "dec-err";
        else if (e.flags & (DEC.Partial | DEC.Ambiguous | DEC.Note | DEC.NotChecked)) tr.className = "dec-warn";
        for (const c of [i + 1, (r.timeOf(e.start) * scale).toFixed(scale === 1 ? 6 : 3), duration((e.end - e.start) * r.dt), t.type, t.data, DEC.flagText(e.flags)]) {
          const td = document.createElement("td"); td.textContent = c; tr.append(td);
        }
        frag.append(tr);
      }
      body.append(frag);
      const more = $("[data-more]"); more.hidden = rows.length <= MAX_ROWS;
      more.textContent = `${rows.length - MAX_ROWS} more rows: search, or export the CSV for all of them.`;
    }
    // exportCsv (`:1064-1094`): the browser saves the file.
    function exportCsv() {
      const r = result; if (!r) return;
      const q = (s) => `"${String(s).replace(/"/g, '""')}"`, g = (v, n) => String(+v.toPrecision(n));
      let out = `# ${r.protocol}, ${r.events.length} events, ${g(1 / r.dt, 6)} samples/s\nindex,start_s,end_s,type,data,flags,value,aux,check,check_calc,payload\n`;
      r.events.forEach((e, i) => {
        const t = r.textOf(e);
        out += `${i + 1},${g(r.timeOf(e.start), 12)},${g(r.timeOf(e.end), 12)},${q(t.type)},${q(t.data)},${q(DEC.flagText(e.flags))},${e.value},${e.aux},${e.check},${e.checkCalc},${DEC.hexBytes(r.payload(e), e.count, e.count)}\n`;
      });
      const a = document.createElement("a");
      a.href = URL.createObjectURL(new Blob([out], { type: "text/csv" })); a.download = "decode.csv"; a.click();
      setTimeout(() => URL.revokeObjectURL(a.href), 1000);
      setStatus(`Exported ${r.events.length} events to decode.csv`);
    }

    proto.addEventListener("change", protocolChanged);
    $("[data-go]").addEventListener("click", decodeNow);
    $("[data-csv]").addEventListener("click", exportCsv);
    // An edited option decodes the held record again after 250 ms; the search filters after 150 ms.
    root.addEventListener("input", (e) => {
      if (e.target.matches("[data-search]")) { clearTimeout(searchTimer); searchTimer = setTimeout(applyFilter, 150); return; }
      if (e.target.matches("[data-proto], [data-depth], [data-autodec], [data-errors]")) return;
      if (e.target.matches("[data-auto]")) e.target.closest("[data-line]").querySelector("[data-thr]").disabled = e.target.checked;
      clearTimeout(optionTimer); optionTimer = setTimeout(optionsChanged, 250);
    });
    $("[data-errors]").addEventListener("change", applyFilter);
    auto.addEventListener("change", () => { if (auto.checked && rec && !result) decodeNow(); });
    depth.addEventListener("change", () => {
      // Shown until the meter's ACQ:MDEP? agrees or the wait runs out (3 s): then the meter's depth.
      depthWant = +depth.value;
      clearTimeout(depthTimer); depthTimer = setTimeout(() => { depthWant = 0; updateDepth(); }, 3000);
      sendDepth(depthWant);
    });
    protocolChanged();
    return {
      record: setRecord,
      channels: setChannels,
      depth(m, on1, on2) { mdep = m; on = [on1, on2]; updateDepth(); },
    };
  }
  return { panel };
})();
