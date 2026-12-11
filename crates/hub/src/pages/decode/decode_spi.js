// zoyi_gui `core/decode_spi.h`, `core/decode_spi.cpp` (`cfb0c0d`, MIT): SPI on two channels, the clock and
// one data line (MOSI or MISO); a word boundary is a pause in the clock longer than `gap`.
const SPI = (() => {
  const { Partial, Ambiguous, event, hex, lround } = DEC;
  const Kind = { Word: 0 };
  const MAX = Number.MAX_SAFE_INTEGER;
  // SpiOptions (decode_spi.h:7-13).
  const options = (o) => Object.assign({ mode: 0, bits: 8, msbFirst: true, gap: 0 }, o);
  const g3 = (v) => String(Number(v.toPrecision(3)));

  // clockPeriod (:20-37).
  function clockPeriod(clk, samples) {
    const d = [];
    let last = -1;
    for (const c of clk.edges) {
      if (c.at >= samples) break;
      if (!c.high) continue;
      if (last >= 0) d.push(c.at - last);
      last = c.at;
    }
    if (d.length < 2) return 0;
    return d.sort((a, b) => a - b)[d.length >> 1];
  }

  // decodeSpi (:40-137).
  function decode(clk, data, dt, o, out) {
    o = options(o);
    out.protocol = "SPI"; out.dt = dt; out.text = text;
    const samples = Math.min(clk.samples, data.samples);
    if (samples <= 0 || !(dt > 0)) return;
    const mode = o.mode & 3, cpol = !!(mode >> 1), cpha = !!(mode & 1), readOnRise = cpol === cpha;
    const bits = Math.min(32, Math.max(4, o.bits));
    const period = clockPeriod(clk, samples);
    let gap = MAX;
    if (o.gap > 0) {
      gap = Math.max(1, lround(Math.min(o.gap / dt, 1e15)));
      if (period > 0 && gap < period)
        out.notes.push(`the word gap (${g3(o.gap * 1e6)} us) is shorter than the clock period (${g3(period * dt * 1e6)} us): words may be split at every bit; raise it or use Auto`);
    } else if (period > 0) gap = period + Math.trunc(period / 2);
    if (clk.edges.length && clk.initial !== cpol)
      out.notes.push(`the clock idles ${clk.initial ? "high" : "low"} but mode ${mode} expects ${cpol ? "high" : "low"}: check the SPI mode`);
    let got = 0, value = 0, wordStart = -1, lastEdge = -1, flags = 0, finished = -1;
    const emit = (end, extra) => {
      out.events.push(event({ kind: Kind.Word, start: wordStart, end, value, bits: got, flags: flags | extra }));
      got = 0; value = 0; flags = 0; wordStart = -1;
    };
    const dataEdgeAt = new Set(data.edges.map((e) => e.at));
    for (const c of clk.edges) {
      if (c.at >= samples) break;
      if (lastEdge >= 0 && c.at - lastEdge > gap) {
        if (got > 0) emit(lastEdge + 1, Partial);
        wordStart = -1; finished = -1;
      }
      if (finished >= 0) { out.events[finished].end = c.at; finished = -1; }
      if (wordStart < 0) { wordStart = c.at; if (lastEdge < 0 && c.at <= gap) flags |= Ambiguous; }
      lastEdge = c.at;
      if (c.high !== readOnRise) continue;
      const b = data.levelAt(c.at) ? 1 : 0;
      if (dataEdgeAt.has(c.at)) flags |= Ambiguous;
      // uint32_t: `value << 1` drops bit 31 at 32 bits; `1 << 31` is the top bit.
      value = o.msbFirst ? ((value << 1) | b) >>> 0 : (value | (b << got)) >>> 0;
      ++got;
      if (got === bits) { emit(c.at + 1, 0); finished = out.events.length - 1; }
    }
    if (got > 0) emit(samples, Partial);
  }

  // spiText (:139-144).
  function text(r, e) { return { type: "Word", data: hex(e.value, e.bits), label: (e.value >>> 0).toString(16).toUpperCase().padStart(Math.trunc((e.bits + 3) / 4), "0") }; }

  return { Kind, options, decode, text };
})();
