// zoyi_gui's measurement engine (`core/measure.cpp`, `cfb0c0d`, MIT), function by function: the meter's
// Screen-basis readouts over a window's signed codes. Volts = (code - zero) * factor.
const MEAS = (() => {
  const Freq = 0, Vpp = 1, Rms = 2, Period = 3, Mean = 4, Min = 5, Max = 6, AcRms = 7, Duty = 8, Pulses = 9, Amp = 12, Top = 13, Bot = 14, Count = 15;
  const kColumns = 300;
  // `nth_element` then [count / 2]: the same element as a full sort.
  const nth = (values, count) => values.slice(0, count).sort((a, b) => a - b)[count >> 1];
  const f32 = Math.fround;

  // BandEstimate (:20-69).
  class BandEstimate {
    constructor() { this.lows = [0, 0, 0]; this.highs = [0, 0, 0]; this.units = 0; this.kept = 0; this.low = 0; this.high = 0; }
    add(low, high) {
      if (!this.units++) { this.low = low; this.high = high; }
      this.low = Math.min(this.low, low); this.high = Math.max(this.high, high);
      this.keep(this.lows, low, (a, b) => a < b);
      this.keep(this.highs, high, (a, b) => a > b);
      if (this.kept < 3) ++this.kept;
    }
    band() {
      const b = { low: 0, high: 0, valid: false };
      if (!this.units) return b;
      b.valid = true;
      if (this.kept <= 2) { b.low = this.low; b.high = this.high; return b; }
      b.low = this.lows[2]; b.high = this.highs[2];
      if (b.high - b.low < 4 && this.high - this.low >= 4) { b.low = this.low; b.high = this.high; }
      return b;
    }
    keep(values, value, before) {
      let at = this.kept < 3 ? this.kept : this.kept - 1;
      if (at === this.kept - 1 && !before(value, values[at])) return;
      for (; at && before(value, values[at - 1]); --at) values[at] = values[at - 1];
      values[at] = value;
    }
  }

  // StateLevels (:72-138).
  class StateLevels {
    constructor() { this.counts = new Uint16Array(256); }
    add(code) { const i = (code + 128) & 255; if (this.counts[i] !== 65535) ++this.counts[i]; }
    thresholds(band) {
      const low = band.low, high = band.high, span = high - low, twice = low + high;
      if (!band.valid || span < 4) return band;
      const w = Math.max(1, Math.trunc(span / 16));
      let centre = 0;
      for (let c = low; c <= high; ++c) if (Math.abs(2 * c - twice) <= 2 * w) centre += this.counts[c + 128];
      const lowTop = Math.trunc((twice + 1 + 256) / 2) - 128 - 1, highBottom = Math.trunc((twice + 256) / 2) - 128 + 1;
      const a = this.plateau(low, lowTop, w, centre, true), b = this.plateau(highBottom, high, w, centre, false);
      const levels = { ...band };
      if (a.found) levels.low = Math.max(low, a.level - a.margin);
      if (b.found) levels.high = Math.min(high, b.level + b.margin);
      return levels.high - levels.low < 4 ? band : levels;
    }
    plateau(from, to, w, centre, upward) {
      const count = (c) => this.counts[c + 128];
      let side = 0;
      for (let c = from; c <= to; ++c) side += count(c);
      let best = 0, bestAt = 0;
      for (let k = 0; k <= to - from; ++k) {
        const m = upward ? from + k : to - k;
        let n = 0;
        for (let c = Math.max(from, m - w); c <= Math.min(to, m + w); ++c) n += count(c);
        if (n > best) { best = n; bestAt = m; }
      }
      if (best < 8 || 3 * best < side || best < 2 * centre) return { level: 0, margin: 0, found: false };
      let sum = 0, squares = 0;
      for (let c = Math.max(from, bestAt - w); c <= Math.min(to, bestAt + w); ++c) { sum += c * count(c); squares += c * c * count(c); }
      const mean = sum / best, variance = squares / best - mean * mean;
      // std::lround: half away from zero.
      const lround = (v) => Math.sign(v) * Math.round(Math.abs(v));
      return { level: lround(mean), margin: lround(4 * Math.sqrt(Math.max(0, variance))), found: true };
    }
  }

  // EdgeScanner (:149-363).
  class Consensus {
    constructor(o) { this.candidate = 0; this.sum = 0; this.highSum = 0; this.highPeriods = 0; this.agreeing = 0; if (o) Object.assign(this, o); }
    count(period, high) {
      if (Math.abs(period - this.candidate) > 0.2 * this.candidate) return;
      ++this.agreeing; this.sum += period;
      if (high >= 0) { this.highSum += high; this.highPeriods += period; }
    }
  }
  class EdgeScanner {
    constructor() {
      this.middle = 0; this.first = 0; this.last = 0; this.falling = 0; this.highSamples = 0; this.periodSamples = 0;
      this.periods = new Float32Array(32); this.logged = 0; this.sampler = 0x2545F491;
      this.consensus_ = new Consensus(); this.prefix = new Float64Array(8); this.prefixHigh = new Float64Array(8); this.prefixed = 0;
      this.rearmFloor = 0; this.upperCeil = 0; this.middleFloor = 0; this.middleCeil = 0;
      this.edges = 0; this.index = 0; this.previous = 0;
      this.active = false; this.started = false; this.armed = false; this.fallingArmed = false; this.haveFalling = false;
    }
    begin(minimum, maximum) {
      if (maximum - minimum < 4) return;
      this.middle = (maximum + minimum) * 0.5;
      const rearm = minimum + (maximum - minimum) * 0.3, upper = minimum + (maximum - minimum) * 0.7;
      this.rearmFloor = Math.floor(rearm); this.upperCeil = Math.ceil(upper);
      this.middleFloor = Math.floor(this.middle); this.middleCeil = Math.ceil(this.middle);
      this.active = true;
    }
    feed(value) {
      if (!this.active) return;
      if (!this.started) {
        this.started = true; this.armed = value <= this.rearmFloor; this.fallingArmed = value >= this.upperCeil;
        this.previous = value; this.index = 1; return;
      }
      if (value <= this.rearmFloor) this.armed = true;
      if (value >= this.upperCeil) this.fallingArmed = true;
      if (this.fallingArmed && this.previous >= this.middleCeil && value < this.middleCeil) {
        this.fallingArmed = false;
        this.count(false, this.index - 1 + (this.previous - this.middle) / (this.previous - value));
      }
      if (this.armed && this.previous <= this.middleFloor && value > this.middleFloor) {
        this.armed = false;
        this.count(true, this.index - 1 + (this.middle - this.previous) / (value - this.previous));
      }
      this.previous = value; ++this.index;
    }
    retryCandidate() {
      const periods = this.edges ? this.edges - 1 : 0;
      if (!this.active || !periods || 4 * this.settled().agreeing >= 3 * periods) return 0;
      const d = this.dominant();
      return d ? d.period : 0;
    }
    confirm(candidate) {
      const keep = [this.rearmFloor, this.upperCeil, this.middleFloor, this.middleCeil, this.middle];
      Object.assign(this, new EdgeScanner());
      [this.rearmFloor, this.upperCeil, this.middleFloor, this.middleCeil, this.middle] = keep;
      this.active = true; this.consensus_.candidate = candidate; this.prefixed = 8;
    }
    finish(samplesPerSecond, result) {
      if (!this.active) return;
      result.pulses = this.edges;
      const periods = this.edges ? this.edges - 1 : 0;
      if (!periods || this.last <= this.first) return;
      const c = this.settled();
      if (4 * c.agreeing < 3 * periods) return;
      if (c.agreeing === periods) {
        result.frequencyHz = periods * samplesPerSecond / (this.last - this.first);
        if (this.periodSamples > 0) result.dutyPercent = 100 * this.highSamples / this.periodSamples;
      } else {
        result.frequencyHz = c.agreeing * samplesPerSecond / c.sum;
        if (c.highPeriods > 0) result.dutyPercent = 100 * c.highSum / c.highPeriods;
      }
      result.hasFrequency = Number.isFinite(result.frequencyHz) && result.frequencyHz > 0;
      result.hasDuty = result.hasFrequency && (c.agreeing === periods ? this.periodSamples > 0 : c.highPeriods > 0) && Number.isFinite(result.dutyPercent);
      if (result.hasFrequency) result.frequencySpan = this.last - this.first;
      if (!result.hasFrequency) result.frequencyHz = 0;
      if (!result.hasDuty) result.dutyPercent = 0;
    }
    count(rising, position) {
      if (!rising) { this.falling = position; this.haveFalling = this.edges && this.falling > this.last; return; }
      if (!this.edges) this.first = position;
      else {
        const period = position - this.last, high = this.haveFalling && this.falling < position;
        if (high) { this.highSamples += this.falling - this.last; this.periodSamples += period; }
        this.log(period);
        this.consensus(period, high ? this.falling - this.last : -1);
      }
      this.last = position; this.haveFalling = false; ++this.edges;
    }
    log(period) {
      const index = this.edges - 1;
      if (index < 32) { this.periods[this.logged++] = period; return; }
      this.sampler = (Math.imul(this.sampler, 1664525) + 1013904223) >>> 0;
      const slot = Number((BigInt(this.sampler) * BigInt(index + 1)) >> 32n);
      if (slot < 32) this.periods[slot] = period;
    }
    consensus(period, high) {
      if (this.prefixed < 8) {
        this.prefix[this.prefixed] = period; this.prefixHigh[this.prefixed] = high;
        if (++this.prefixed < 8) return;
        this.consensus_.candidate = nth(Array.from(this.prefix), this.prefixed);
        for (let i = 0; i < this.prefixed; ++i) this.consensus_.count(this.prefix[i], this.prefixHigh[i]);
        return;
      }
      this.consensus_.count(period, high);
    }
    settled() {
      const c = new Consensus(this.consensus_);
      if (this.prefixed < 8 && this.prefixed) {
        c.candidate = nth(Array.from(this.prefix), this.prefixed);
        for (let i = 0; i < this.prefixed; ++i) c.count(this.prefix[i], this.prefixHigh[i]);
      }
      return c;
    }
    dominant() {
      const count = this.logged;
      if (count < 2) return null;
      const median = nth(Array.from(this.periods), count);
      let agreeing = 0;
      for (let i = 0; i < count; ++i) if (Math.abs(this.periods[i] - median) <= median * 0.2) ++agreeing;
      return median > 0 && 4 * agreeing >= 3 * count ? { period: median } : null;
    }
  }

  // summarize (:366-408).
  function summarize(codes, count, samplesPerSecond) {
    const result = { minimum: 0, maximum: 0, robustMinimum: 0, robustMaximum: 0, hasRobust: false, mean: 0, rms: 0, frequencyHz: 0, dutyPercent: 0, frequencySpan: 0, pulses: 0, hasPulses: true, valid: false, hasFrequency: false, hasDuty: false };
    if (!codes || count <= 0) return result;
    let lo = codes[0], hi = codes[0], sum = 0, squares = 0;
    for (let i = 0; i < count; ++i) { lo = Math.min(lo, codes[i]); hi = Math.max(hi, codes[i]); sum += codes[i]; squares += codes[i] * codes[i]; }
    result.minimum = lo; result.maximum = hi; result.mean = sum / count; result.rms = Math.sqrt(squares / count); result.valid = true;
    const estimate = new BandEstimate(), levels = new StateLevels();
    for (let i = 0; i < count; ++i) { estimate.add(codes[i], codes[i]); levels.add(codes[i]); }
    const band = estimate.band();
    result.hasRobust = band.valid;
    if (band.valid) { result.robustMinimum = band.low; result.robustMaximum = band.high; }
    const edges = new EdgeScanner(), t = levels.thresholds(band);
    edges.begin(t.low, t.high);
    for (let i = 0; i < count; ++i) edges.feed(codes[i]);
    const candidate = edges.retryCandidate();
    if (candidate) { edges.confirm(candidate); for (let i = 0; i < count; ++i) edges.feed(codes[i]); }
    edges.finish(samplesPerSecond, result);
    return result;
  }

  const kTags = ["f", "Vpp", "RMS", "T", "Avg", "Min", "Max", "AC", "Duty", "n", "", "FC", "Amp", "Top", "Bot"];
  const kUnits = ["Hz", "V", "V", "s", "V", "V", "V", "V", "%", "", "", "Hz", "V", "V", "V"];
  const has = (r, k) => r.valid && (r.mask & (1 << k)) !== 0;
  // supported (:421-427).
  function supported(r, k) {
    const u = r.bound[k], v = r.v[k];
    if (!has(r, k) || !(u > 0) || !(Math.abs(v) > 0)) return 3;
    return Math.floor(Math.log10(Math.abs(v))) - Math.floor(Math.log10(u)) + 1;
  }

  // screenBasis (:431-539).
  function screenBasis(codes, n, rate, zero, factor) {
    const r = { valid: false, v: new Float64Array(Count), bound: new Float32Array(Count), mask: 0, clipLow: false, clipHigh: false, span: 0 };
    if (!codes || n <= 0 || !(rate > 0) || !(factor > 0)) return r;
    const aggregated = n >= kColumns, series = new Int8Array(320), spans = new Uint8Array(kColumns);
    let count = 0, lo = 127, hi = -128, seriesRate = rate;
    const bands = new BandEstimate();
    if (aggregated) {
      seriesRate = rate * kColumns / n;
      for (let x = 0; x < kColumns; ++x) {
        const first = Math.floor(n * x / kColumns), last = Math.floor(n * (x + 1) / kColumns);
        if (first >= last) continue;
        let clo = codes[first], chi = codes[first];
        for (let i = first + 1; i < last; ++i) { clo = Math.min(clo, codes[i]); chi = Math.max(chi, codes[i]); }
        series[count] = codes[first]; spans[count] = chi - clo; ++count;
        lo = Math.min(lo, clo); hi = Math.max(hi, chi); bands.add(clo, chi);
      }
    } else {
      for (let i = 0; i < n && count < 320; ++i) { series[count++] = codes[i]; lo = Math.min(lo, codes[i]); hi = Math.max(hi, codes[i]); bands.add(codes[i], codes[i]); }
    }
    const s = summarize(series, count, seriesRate);
    if (!s.valid) return r;
    let edgesOk = true, countOk = true;
    if (aggregated && hi - lo >= 4) {
      const span = hi - lo, twiceMiddle = hi + lo;
      for (let i = 0; i + 1 < count; ++i)
        if (2 * spans[i] > span && (2 * series[i] > twiceMiddle) === (2 * series[i + 1] > twiceMiddle)) { edgesOk = countOk = false; break; }
      if (edgesOk) countOk = !(count && 2 * spans[count - 1] > span);
    }
    if (!edgesOk || (s.hasFrequency && s.frequencyHz * 4 > seriesRate)) { s.hasFrequency = s.hasDuty = s.hasPulses = false; s.frequencyHz = s.dutyPercent = s.frequencySpan = 0; }
    if (!countOk) s.hasPulses = false;
    s.minimum = lo; s.maximum = hi;
    const band = bands.band();
    s.hasRobust = band.valid; s.robustMinimum = band.low; s.robustMaximum = band.high;
    r.valid = true;
    const set = (k, v) => { r.v[k] = v; if (Number.isFinite(v)) r.mask |= 1 << k; };
    if (s.hasPulses) set(Pulses, s.pulses);
    if (s.hasDuty && Number.isFinite(s.dutyPercent) && s.dutyPercent >= 0 && s.dutyPercent <= 100) set(Duty, s.dutyPercent);
    if (s.hasFrequency && Number.isFinite(s.frequencyHz) && s.frequencyHz > 0) { set(Freq, s.frequencyHz); set(Period, 1 / s.frequencyHz); r.span = s.frequencySpan; }
    r.clipLow = (s.hasRobust ? s.robustMinimum : s.minimum) <= -128;
    r.clipHigh = (s.hasRobust ? s.robustMaximum : s.maximum) >= 127;
    set(Vpp, (s.maximum - s.minimum) * factor);
    set(Mean, (s.mean - zero) * factor);
    set(Min, (s.minimum - zero) * factor);
    set(Max, (s.maximum - zero) * factor);
    set(Rms, Math.sqrt(Math.max(0, s.rms * s.rms - 2 * zero * s.mean + zero * zero)) * factor);
    set(AcRms, Math.sqrt(Math.max(0, s.rms * s.rms - s.mean * s.mean)) * factor);
    if (s.hasRobust) { set(Amp, (s.robustMaximum - s.robustMinimum) * factor); set(Top, (s.robustMaximum - zero) * factor); set(Bot, (s.robustMinimum - zero) * factor); }
    if (has(r, Freq) && seriesRate > 0) {
      const hz = r.v[Freq];
      if (r.span > 1) { r.bound[Freq] = f32(hz / (r.span - 1)); r.bound[Period] = f32(1 / (hz * (r.span - 1))); }
      r.bound[Duty] = f32(100 * hz / seriesRate);
    }
    return r;
  }

  // Qt's QString::number(v, 'g', p): %g, trailing zeros dropped.
  const qtG = (v, p) => {
    if (v === 0) return "0";
    const e = Math.floor(Math.log10(Math.abs(Number(v.toPrecision(p)))));
    return e < -4 || e >= p ? Number(v.toPrecision(p)).toExponential().replace(/e([+-])(\d)$/, "e$10$2") : String(Number(v.toPrecision(p)));
  };
  // text (:544-588); [value, mark].
  function text(r, k) {
    if (!has(r, k)) return ["--", ""];
    const sup = supported(r, k);
    let m = sup < 2 ? "~" : "";
    const clip = r.clipLow || r.clipHigh;
    if (k === Vpp || k === Amp) { if (clip) m = ">"; }
    else if (k === Max || k === Top) { if (r.clipHigh) m = ">"; }
    else if (k === Min || k === Bot) { if (r.clipLow) m = "<"; }
    else if (k === Mean || k === Rms || k === AcRms) { if (clip) m = "?"; }
    const v = r.v[k];
    if (k === Pulses) return [String(Math.sign(v) * Math.round(Math.abs(v))), m];
    const digits = Math.min(3, Math.max(2, sup)), unit = kUnits[k];
    if (k === Duty) return [qtG(v, digits) + " %", m];
    if (v === 0) return ["0 " + unit, m];
    const prefixes = ["p", "n", "u", "m", "", "k", "M", "G"];
    let e3 = Math.min(3, Math.max(-4, Math.floor(Math.log10(Math.abs(v)) / 3)));
    let mant = v / Math.pow(1000, e3);
    const scale = Math.pow(10, digits - 1 - Math.floor(Math.log10(Math.abs(mant))));
    // std::round: half away from zero.
    mant = Math.sign(mant) * Math.round(Math.abs(mant) * scale) / scale;
    if (Math.abs(mant) >= 1000 && e3 < 3) { ++e3; mant /= 1000; }
    const intDigits = Math.floor(Math.log10(Math.max(1, Math.abs(mant)))) + 1;
    return [mant.toFixed(Math.max(0, digits - intDigits)) + " " + prefixes[e3 + 4] + unit, m];
  }

  // The firmware's WAV:MEAS? answer as framepump.cpp:550-571 reads it.
  function firmware(answer) {
    const f = answer.trim().split(",");
    const r = { valid: false, v: new Float64Array(Count), bound: new Float32Array(Count), mask: 0, clipLow: false, clipHigh: false, span: 0 };
    if (f.length < Count + 2) return r;
    for (let i = 0; i < Count; ++i) { const v = Number(f[i]); if (f[i].trim() !== "" && Number.isFinite(v)) { r.v[i] = v; r.mask |= 1 << i; } }
    r.clipLow = r.clipHigh = parseInt(f[Count], 10) !== 0;
    r.valid = r.mask !== 0;
    return r;
  }

  return { screenBasis, text, firmware, kTags, Count };
})();
