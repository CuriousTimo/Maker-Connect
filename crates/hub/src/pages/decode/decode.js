// zoyi_gui's protocol decoders on the page (`core/decode*.cpp`, `cfb0c0d`, MIT, Copyright (c) 2026 The
// zoyi_gui contributors), file by file. This file is `core/decode.cpp`: the common part.
// Times are sample indices; numbers that are int64 in C++ are JS numbers (exact up to 2^53).
const DEC = (() => {
  const f32 = Math.fround;
  // Flag (decode.h:59-75).
  const ParityError = 1, FramingError = 2, Nack = 4, Partial = 8, Ambiguous = 16, Glitch = 32, CheckError = 64,
    StuffError = 128, TimingError = 256, NoResponse = 512, Note = 1024, NotChecked = 2048, EndNack = 4096;
  const ErrorFlags = ParityError | FramingError | Nack | Glitch | CheckError | StuffError | TimingError | NoResponse;

  // Line (decode.h:31-38, decode.cpp:9-22).
  class Line {
    constructor() { this.initial = true; this.edges = []; this.samples = 0; }
    levelAt(i) {
      let lo = 0, hi = this.edges.length; // upper_bound: first edge with at > i
      while (lo < hi) { const m = (lo + hi) >> 1; if (i < this.edges[m].at) hi = m; else lo = m + 1; }
      return lo === 0 ? this.initial : this.edges[lo - 1].high;
    }
    edgeAtOrAfter(i) {
      let lo = 0, hi = this.edges.length; // lower_bound: first edge with at >= i
      while (lo < hi) { const m = (lo + hi) >> 1; if (this.edges[m].at < i) lo = m + 1; else hi = m; }
      return lo;
    }
  }

  // digitize (:24-51). volts: a Float32Array (or array of floats).
  function digitize(volts, count, threshold, hysteresis, invert = false) {
    const line = new Line();
    line.samples = count;
    if (count === 0) return line;
    threshold = f32(threshold); hysteresis = f32(hysteresis);
    const half = hysteresis > 0 ? f32(hysteresis * 0.5) : 0;
    const hi = f32(threshold + half), lo = f32(threshold - half);
    let level = volts[0] >= threshold;
    line.initial = level !== invert;
    for (let i = 1; i < count; ++i) {
      const v = volts[i];
      let next = level;
      if (half > 0) { if (v >= hi) next = true; else if (v <= lo) next = false; }
      else next = v >= threshold;
      if (next !== level) { level = next; line.edges.push({ at: i, high: level !== invert }); }
    }
    return line;
  }

  // levels (:53-124); returns [lo, hi].
  function levels(volts, count) {
    let mn = 0, mx = 0, finite = 0;
    for (let i = 0; i < count; ++i) {
      const v = volts[i];
      if (!Number.isFinite(v)) continue;
      if (finite === 0 || v < mn) mn = v;
      if (finite === 0 || v > mx) mx = v;
      ++finite;
    }
    if (finite === 0) return [0, 0];
    if (!(mx > mn)) return [mn, mn];
    const kBins = 1024;
    const binOf = (v, a, b) => { if (!(v >= a && v <= b)) return -1; const k = Math.trunc((v - a) / (b - a) * kBins); return k >= kBins ? kBins - 1 : k; };
    const hist = new Float64Array(kBins);
    for (let i = 0; i < count; ++i) { const k = binOf(volts[i], mn, mx); if (k >= 0) ++hist[k]; }
    const trim = Math.floor(finite / 100000);
    let first = 0, last = kBins - 1;
    for (let seen = 0; first < last && (seen += hist[first]) <= trim;) ++first;
    for (let seen = 0; last > first && (seen += hist[last]) <= trim;) --last;
    const width = (mx - mn) / kBins, a = mn + first * width, b = mn + (last + 1) * width;
    hist.fill(0);
    const sum = new Float64Array(kBins);
    for (let i = 0; i < count; ++i) { const k = binOf(volts[i], a, b); if (k >= 0) { ++hist[k]; sum[k] += volts[i]; } }
    const median = (from, to, fallback) => {
      let total = 0;
      for (let k = from; k < to; ++k) total += hist[k];
      if (total === 0) return fallback;
      let seen = 0;
      for (let k = from; k < to; ++k) { seen += hist[k]; if (seen * 2 >= total) return f32(sum[k] / hist[k]); }
      return fallback;
    };
    return [median(0, kBins / 2, f32(a)), median(kBins / 2, kBins, f32(b))];
  }

  // difference (:126-132).
  function difference(a, b, count) { const d = new Float32Array(count); for (let i = 0; i < count; ++i) d[i] = a[i] - b[i]; return d; }

  // Event (decode.h:77-89).
  const event = (o) => Object.assign({ start: 0, end: 0, kind: 0, bits: 8, flags: 0, value: 0, aux: 0, check: 0, checkCalc: 0, data: 0, count: 0 }, o);

  // Result (decode.h:100-113, decode.cpp:134-146).
  class Result {
    constructor() { this.protocol = ""; this.t0 = 0; this.dt = 0; this.events = []; this.bytes = []; this.notes = []; this.text = null; }
    timeOf(sample) { return this.t0 + sample * this.dt; }
    payload(e) { return e.count ? this.bytes.slice(e.data, e.data + e.count) : null; }
    setPayload(e, p, n = p.length) { e.data = this.bytes.length; e.count = n; for (let i = 0; i < n; ++i) this.bytes.push(p[i] & 255); }
    textOf(e) { return this.text ? this.text(this, e) : { type: "Event", data: hex(e.value, e.bits), label: hex(e.value, e.bits) }; }
  }

  // flagText (:148-171).
  function flagText(flags) {
    const names = [[ParityError, "parity"], [FramingError, "framing"], [Nack, "NACK"], [Partial, "partial"], [Ambiguous, "ambiguous"], [Glitch, "glitch"], [CheckError, "check"], [StuffError, "stuff"], [TimingError, "timing"], [NoResponse, "no-response"], [Note, "note"], [NotChecked, "not-checked"]];
    return names.filter(([f]) => flags & f).map(([, t]) => t).join(" ");
  }
  // hex (:173-179): "0x%0*X".
  function hex(value, bits) { const digits = Math.max(1, Math.trunc((bits + 3) / 4)); return "0x" + (value >>> 0).toString(16).toUpperCase().padStart(digits, "0"); }
  // hexBytes (:181-192).
  function hexBytes(p, n = p ? p.length : 0, max = 64) {
    let s = "";
    for (let i = 0; i < n && i < max; ++i) s += (i ? " " : "") + (p[i] & 255).toString(16).toUpperCase().padStart(2, "0");
    if (n > max) s += " ...";
    return s;
  }
  // asciiOf (:194-199).
  function asciiOf(value) { return value >= 0x20 && value < 0x7F ? "'" + String.fromCharCode(value) + "'" : ""; }
  // checkRate (:201-210).
  function checkRate(samplesPerBit, wanted, minimum, out) {
    if (samplesPerBit >= wanted) return true;
    out.notes.push(`${samplesPerBit.toFixed(1)} samples per bit: use a faster timebase (${wanted.toFixed(0)} or more needed)`);
    return samplesPerBit >= minimum;
  }
  // C's lround / std::round: half away from zero.
  const lround = (v) => Math.sign(v) * Math.round(Math.abs(v));

  return { ParityError, FramingError, Nack, Partial, Ambiguous, Glitch, CheckError, StuffError, TimingError, NoResponse, Note, NotChecked, EndNack, ErrorFlags,
    Line, digitize, levels, difference, event, Result, flagText, hex, hexBytes, asciiOf, checkRate, lround, f32 };
})();
