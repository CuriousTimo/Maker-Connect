// zoyi_gui `core/decode_can.h`, `core/decode_can.cpp` (`cfb0c0d`, MIT): CAN (Classical CAN 2.0A/B) and ISO CAN FD
// (ISO 11898-1:2015) on one line, the logical bus level, recessive = high. Written there from Bosch CAN 2.0 (1991),
// Bosch CAN FD 1.0 (2012) and ISO 11898-1:2015; see the top of decode_can.cpp for the frame layout and bit timing.
const CAN = (() => {
  const { FramingError, Nack, Partial, CheckError, StuffError, NotChecked, Line, Result, event, hex, hexBytes, checkRate, lround } = DEC;
  // can::Kind (decode_can.h:21-46), can::Aux (:49-63).
  const Kind = { Frame: 0, ErrorFrame: 1, Overload: 2 };
  const Aux = { DlcMask: 0x0F, Rtr: 1 << 4, Ide: 1 << 5, Fdf: 1 << 6, Brs: 1 << 7, Esi: 1 << 8, DlcValid: 1 << 9, Crc17: 1 << 10, Crc21: 1 << 11,
    StuffShift: 12, StuffParity: 1 << 15, StuffCalcShift: 16, StuffValid: 1 << 19 };
  // CanOptions (decode_can.h:13-18).
  const options = (o) => Object.assign({ bitrate: 500000, samplePoint: 875, dataBitrate: 2000000, dataSamplePoint: 750 }, o);
  const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));

  // canDataLength (decode_can.cpp:63-68).
  const fdLength = [0, 1, 2, 3, 4, 5, 6, 7, 8, 12, 16, 20, 24, 32, 48, 64];
  function canDataLength(dlc, fd) { dlc &= 15; return fd ? fdLength[dlc] : Math.min(dlc, 8); }

  // Generator polynomials without their top term, and the ISO FD initial values (:74-77).
  const Poly15 = 0x4599, Poly17 = 0x1685B, Poly21 = 0x102899, Init17 = 1 << 16, Init21 = 1 << 20;
  // crcStep (:79-84).
  function crcStep(crc, bit, width, poly) {
    const top = !!((crc >>> (width - 1)) & 1);
    crc = (crc << 1) & ((1 << width) - 1);
    return bit !== top ? (crc ^ poly) >>> 0 : crc >>> 0;
  }

  // Timing (:86-94).
  const timing = () => ({ lenN: 1, spN: 0.875, lenD: 1, spD: 0.75, dataOk: true, dataNoted: false, brsShift: 0 });

  // withoutGlitches (:102-141).
  function withoutGlitches(inp, minWidth) {
    const out = new Line();
    out.initial = inp.initial;
    out.samples = inp.samples;
    const ed = inp.edges;
    for (let i = 0; i < ed.length;) {
      let j = i + 1;
      while (j < ed.length && ed[j].at - ed[j - 1].at < minWidth) ++j;
      if (j - i === 1) out.edges.push(ed[i]);
      else if (j - i > 16) { if ((j - i) % 2 === 1) out.edges.push(ed[i]); } // plain noise: only what it changes in the end is kept
      else {
        const burst = ed.slice(i, j);
        for (;;) {
          let pick = burst.length, width = 0;
          for (let k = 0; k + 1 < burst.length; ++k) {
            const w = burst[k + 1].at - burst[k].at;
            if (w < minWidth && (pick === burst.length || w <= width)) { pick = k; width = w; }
          }
          if (pick === burst.length) break;
          burst.splice(pick, 2);
        }
        out.edges.push(...burst);
      }
      i = j;
    }
    return out;
  }

  // Clock (:145-224): the bit clock of one frame, in samples.
  class Clock {
    constructor(l, fall, bitLen, samplePoint) {
      this.line = l; this.start = fall - 0.5; this.len = bitLen; this.sp = samplePoint;
      this.point = 0; this.begin = 0; this.lastIdx = fall - 1; this.last = true; this.ei = l.edgeAtOrAfter(fall);
      this.tail = -1; this.readAt = -1; this.afterSwitch = false; this.switchSynced = false; this.switchJump = 0;
    }
    // Reads the next bit; null when the record ends first.
    sample() {
      const ed = this.line.edges;
      const rest = this.tail >= 0 ? this.tail : (1 - this.sp) * this.len;
      this.tail = -1;
      let at = Math.max(0.5, this.sp * this.len - Math.max(0, 1 - rest));
      if (this.readAt >= 0) at = Math.min(at, Math.max(0.5, this.readAt * this.len));
      this.readAt = -1;
      if (this.last && this.ei < ed.length && !ed[this.ei].high && ed[this.ei].at <= lround(this.start + at)) {
        const edge = ed[this.ei].at - 0.5;
        if (this.afterSwitch) { this.switchSynced = true; this.switchJump = edge - this.start; }
        this.start = (this.afterSwitch || edge < this.start + 0.5 * this.len) ? edge : edge - this.len;
      }
      this.afterSwitch = false;
      this.point = this.start + this.sp * this.len;
      const idx = Math.max(lround(this.start + at), this.lastIdx + 1);
      if (idx >= this.line.samples) return null;
      while (this.ei < ed.length && ed[this.ei].at <= idx) ++this.ei;
      const b = this.ei ? ed[this.ei - 1].high : this.line.initial;
      this.lastIdx = idx;
      this.last = b;
      this.begin = this.start;
      this.start += this.len;
      return b;
    }
    switchRate(bitLen, samplePoint, shift = 0) {
      this.start = this.point + (1 - samplePoint) * bitLen + shift;
      this.len = bitLen; this.sp = samplePoint;
      this.afterSwitch = true; this.switchSynced = false;
    }
    // The dominant run the last bit was read in: [from, to).
    dominantRun() {
      const ed = this.line.edges;
      return [this.ei ? ed[this.ei - 1].at : 0, this.ei < ed.length ? ed[this.ei].at : this.line.samples];
    }
  }

  // Reader (:227-289): bits through the dynamic destuffer, and the CRCs. Reads return the bit, or null on failure.
  class Reader {
    constructor(c) { this.clk = c; this.run = 0; this.prev = true; this.dynamic = true; this.stuffCount = 0; this.c15 = 0; this.c17 = Init17; this.c21 = Init21; this.cut = false; this.stuffError = false; }
    raw() { const b = this.clk.sample(); if (b === null) this.cut = true; return b; }
    feedFd(b) { this.c17 = crcStep(this.c17, b, 17, Poly17); this.c21 = crcStep(this.c21, b, 21, Poly21); }
    unstuff() {
      if (!this.dynamic || this.run < 5) return true;
      const s = this.raw();
      if (s === null) return false;
      if (s === this.prev) { this.stuffError = true; return false; } // six equal bits
      ++this.stuffCount;
      this.feedFd(s); // FD CRCs cover the dynamic stuff bits
      this.prev = s;
      this.run = 1;
      return true;
    }
    bit() {
      if (!this.unstuff()) return null;
      const b = this.raw();
      if (b === null) return null;
      this.run = (this.run > 0 && b === this.prev) ? this.run + 1 : 1;
      this.prev = b;
      this.c15 = crcStep(this.c15, b, 15, Poly15);
      this.feedFd(b);
      return b;
    }
    bits(n) {
      let v = 0;
      for (let i = 0; i < n; ++i) { const b = this.bit(); if (b === null) return null; v = ((v << 1) | (b ? 1 : 0)) >>> 0; }
      return v;
    }
  }

  const Outcome = { Complete: 0, Error: 1, Cut: 2, NotFrame: 3 };
  // toSample (:293-296).
  const toSample = (x, lo, hi) => clamp(lround(x), lo, hi);

  // decodeFrame (:302-528). pos.endPos: where the frame ended (in: start, out: end).
  function decodeFrame(line, fall, t, out, pos, shift) {
    const samples = line.samples;
    const r = new Reader(new Clock(line, fall, t.lenN, t.spN));
    const e = event({ kind: Kind.Frame, start: fall, bits: 0 });
    const data = [];
    let checked = false, measured = shift;

    const emit = (o) => {
      if (o === Outcome.Complete && !(e.flags & ~Nack)) t.brsShift = measured;
      if (o === Outcome.Cut) { e.flags |= Partial; e.end = samples; }
      else e.end = toSample(pos.endPos, e.start + 1, samples);
      if (!checked) e.flags |= NotChecked;
      if (data.length) out.setPayload(e, data, data.length);
      out.events.push({ ...e });
      return o;
    };
    const error = (flag) => { e.flags |= flag; pos.endPos = r.clk.start; return emit(Outcome.Error); };
    const fail = () => r.cut ? emit(Outcome.Cut) : error(StuffError);

    let b = r.bit();
    if (b === null) return r.cut ? Outcome.Cut : Outcome.NotFrame;
    if (b) return Outcome.NotFrame; // recessive again by the sample point: a glitch, not SOF

    let rtr, ide, fdf;
    const base = r.bits(11);
    if (base === null || (rtr = r.bit()) === null || (ide = r.bit()) === null) return fail();
    if (!ide) { e.value = base; e.bits = 11; }
    else {
      e.aux |= Aux.Ide;
      const ext = r.bits(18);
      if (ext === null) return fail();
      e.value = ((base << 18) | ext) >>> 0;
      e.bits = 29;
      if ((rtr = r.bit()) === null) return fail(); // the bit before it was SRR
    }
    if ((fdf = r.bit()) === null) return fail();
    let brs = false;
    if (fdf) {
      e.aux |= Aux.Fdf;
      const res = r.bit();
      if (res === null) return fail();
      if (res) return error(FramingError); // reserved bit recessive
      // BRS ends at the data rate, after the transmitter's sample point: read it at the bit's middle.
      r.clk.tail = (1 - t.spD) * t.lenD;
      r.clk.readAt = 0.5;
      if ((brs = r.bit()) === null) return fail();
      if (brs) {
        e.aux |= Aux.Brs;
        if (!t.dataNoted && t.lenD < 5) {
          t.dataNoted = true;
          out.notes.push(`FD data phase: ${t.lenD.toFixed(1)} samples per bit: use a faster timebase (5 or more needed)${t.dataOk ? "" : "; data fields after BRS not decoded"}`);
        }
        if (!t.dataOk) { pos.endPos = r.clk.start; return emit(Outcome.Error); }
        r.clk.switchRate(t.lenD, t.spD, shift);
      }
      const esi = r.bit();
      if (esi === null) return fail();
      if (esi) e.aux |= Aux.Esi;
      else if (brs && r.clk.switchSynced) measured = shift + r.clk.switchJump; // ESI's edge shows where the switch was
      rtr = false; // FD has no remote frames: that bit was RRS
    } else {
      if (ide && r.bit() === null) return fail(); // r0
      if (rtr) e.aux |= Aux.Rtr;
    }
    const dlc = r.bits(4);
    if (dlc === null) return fail();
    e.aux |= dlc | Aux.DlcValid;
    const n = rtr ? 0 : canDataLength(dlc, fdf);
    for (let i = 0; i < n; ++i) { const v = r.bits(8); if (v === null) return fail(); data.push(v & 255); }

    if (fdf) {
      // CRC field: stuff count (4) and CRC (17 or 21), a fixed stuff bit ahead of every fourth bit.
      r.dynamic = false;
      const width = n > 16 ? 21 : 17;
      e.aux |= width === 21 ? Aux.Crc21 : Aux.Crc17;
      let count = 0, crc = 0, calc = 0, prev = r.prev;
      for (let i = 0; i < 4 + width; ++i) {
        if (i % 4 === 0) {
          const s = r.raw();
          if (s === null) return fail();
          if (s === prev) return error(FramingError); // a fixed stuff bit of the wrong level
          prev = s;
        }
        if (i === 4) calc = width === 21 ? r.c21 : r.c17;
        if ((b = r.raw()) === null) return fail();
        prev = b;
        if (i < 4) { count = (count << 1) | (b ? 1 : 0); r.feedFd(b); } // the CRC covers the stuff count
        else crc = ((crc << 1) | (b ? 1 : 0)) >>> 0;
      }
      const g = count >>> 1; // Gray code
      const g2 = (g >> 2) & 1, g1 = (g >> 1) & 1, g0 = g & 1;
      const got = (g2 << 2) | ((g2 ^ g1) << 1) | (g2 ^ g1 ^ g0);
      const parityOk = (count & 1) === (g2 ^ g1 ^ g0);
      const mine = r.stuffCount & 7;
      e.aux |= (got << Aux.StuffShift) | (mine << Aux.StuffCalcShift) | Aux.StuffValid;
      if (!parityOk) e.aux |= Aux.StuffParity;
      e.check = crc; e.checkCalc = calc;
      checked = true;
      if (crc !== calc || got !== mine || !parityOk) e.flags |= CheckError;
    } else {
      const calc = r.c15;
      const crc = r.bits(15);
      if (crc === null || !r.unstuff()) return fail(); // a stuff bit may follow the CRC's last bit
      r.dynamic = false;
      e.check = crc; e.checkCalc = calc;
      checked = true;
      if (crc !== calc) e.flags |= CheckError;
    }

    if (brs) r.clk.tail = (1 - t.spN) * t.lenN; // the CRC delimiter ends at the nominal rate
    let delim = r.raw();
    if (delim === null) return fail();
    if (brs) r.clk.switchRate(t.lenN, t.spN, -measured); // BRS and this bit together are one bit of each rate
    if (!delim) return error(FramingError); // CRC delimiter
    const ack = r.raw();
    if (ack === null) return fail();
    if (ack) e.flags |= Nack;
    if ((delim = r.raw()) === null) return fail();
    if (!ack && fdf && !delim && (delim = r.raw()) === null) return fail(); // FD: an ACK two bits long is valid
    if (!delim) {
      // ACK delimiter dominant: after a missing ACK, the transmitter's error flag.
      const [from, to] = r.clk.dominantRun();
      if (ack && (to >= samples || to - from >= 5.5 * t.lenN)) { pos.endPos = from; return emit(Outcome.Error); }
      return error(FramingError);
    }
    for (let k = 0; k < 7; ++k) {
      if ((b = r.raw()) === null) return fail();
      if (b) continue;
      pos.endPos = r.clk.begin; // the dominant bit belongs to the flag that follows
      if (k === 6) return emit(Outcome.Complete); // last EOF bit dominant: an overload flag follows
      if (!(e.flags & (CheckError | Nack))) e.flags |= FramingError;
      return emit(Outcome.Error);
    }
    pos.endPos = r.clk.start;
    return emit(Outcome.Complete);
  }

  // cleanFrame (:530-533).
  const cleanFrame = (oc, r) => oc === Outcome.Complete && r.events.length === 1 && !(r.events[0].flags & ~Nack);

  // decodeBest (:539-578): decodeFrame with the search for the bit rate switch.
  function decodeBest(line, fall, t, out, pos) {
    const start = pos.endPos;
    let got = new Result();
    let oc = decodeFrame(line, fall, t, got, pos, t.brsShift);
    if (!cleanFrame(oc, got) && oc !== Outcome.Cut && got.events.length === 1 && t.dataOk && (got.events[0].aux & Aux.Brs)) {
      const step = 0.25 * t.lenD;
      const lo = Math.floor((0.50 - t.spN) * t.lenN / step) - 2;
      const hi = Math.ceil((0.95 - t.spN) * t.lenN / step) + 2;
      const shifts = [];
      for (let n = Math.max(lo, -400); n <= Math.min(hi, 400); ++n) if (Math.abs(n * step - t.brsShift) > 0.1 * step) shifts.push(n * step);
      const tried = t.brsShift;
      // std::sort is not stable; ties (equal distance each way) keep their order here (not checked against libc++).
      shifts.sort((a, b) => Math.abs(a - tried) - Math.abs(b - tried));
      for (const s of shifts) {
        const alt = new Result();
        const end = { endPos: start };
        const oa = decodeFrame(line, fall, t, alt, end, s);
        if (cleanFrame(oa, alt)) { alt.notes = got.notes; got = alt; oc = oa; pos.endPos = end.endPos; break; }
      }
    }
    out.notes.push(...got.notes);
    for (const ge of got.events) {
      const e = { ...ge };
      if (e.count) out.setPayload(e, got.payload(e), e.count);
      out.events.push(e);
    }
    return oc;
  }

  // decodeCan (:582-692).
  function decode(raw, dt, o, out) {
    o = options(o);
    out.protocol = "CAN"; out.dt = dt; out.text = text;
    if (!(dt > 0) || !(o.bitrate > 0) || raw.samples <= 0) return;
    const t = timing();
    t.lenN = 1 / (o.bitrate * dt);
    t.spN = clamp(o.samplePoint, 500, 950) / 1000;
    t.lenD = o.dataBitrate > 0 ? 1 / (o.dataBitrate * dt) : t.lenN;
    t.spD = clamp(o.dataSamplePoint, 500, 950) / 1000;
    t.dataOk = t.lenD >= 3;
    if (!checkRate(t.lenN, 8, 4, out)) return;
    const L = t.lenN;
    const line = withoutGlitches(raw, 0.5 * Math.min(t.lenN, t.lenD));
    const ed = line.edges, samples = line.samples;

    // A dominant run [from, to) of 6 bits or more: an error or overload flag.
    const flag = (from, to, kind) => {
      if (to - from < 5.5 * L) return;
      const e = event({ kind, start: from, end: to, bits: 8, value: lround((to - from) / L) >>> 0 });
      if (to >= samples) e.flags |= Partial;
      out.events.push(e);
    };

    const Mode = { RecordStart: 0, AfterFrame: 1, NeedIdle: 2 };
    let mode = line.initial ? Mode.RecordStart : Mode.NeedIdle;
    let startInside = !line.initial && ed.length > 0;
    let eofEnd = 0, k = 0;
    for (;;) {
      while (k < ed.length && ed[k].high) ++k;
      if (k >= ed.length) break;
      const f = ed[k].at, fall = f - 0.5;
      const rise = k ? ed[k - 1].at - 0.5 : 0;
      let sof;
      switch (mode) {
        case Mode.AfterFrame: sof = fall >= eofEnd + 1.5 * L; break;
        case Mode.RecordStart: sof = k === 0 ? fall >= 8 * L : fall - rise >= 9.5 * L; break;
        default: sof = fall - rise >= 9.5 * L; break;
      }
      const trial = !sof && mode === Mode.RecordStart && k === 0;
      if (!sof && !trial) {
        if (mode === Mode.RecordStart) startInside = true;
        const kind = mode === Mode.AfterFrame ? Kind.Overload : Kind.ErrorFrame;
        mode = Mode.NeedIdle;
        flag(f, k + 1 < ed.length ? ed[k + 1].at : samples, kind);
        ++k;
        continue;
      }
      const pos = { endPos: fall };
      let oc;
      if (trial) {
        const scratch = new Result();
        oc = decodeBest(line, f, t, scratch, pos);
        out.notes.push(...scratch.notes);
        if (cleanFrame(oc, scratch)) {
          const e = { ...scratch.events[0] };
          if (e.count) out.setPayload(e, scratch.payload(e), e.count);
          out.events.push(e);
        } else { startInside = true; mode = Mode.NeedIdle; ++k; continue; }
      } else oc = decodeBest(line, f, t, out, pos);
      if (oc === Outcome.Cut) break;
      if (oc === Outcome.NotFrame) { ++k; continue; }
      const resume = clamp(Math.ceil(pos.endPos), f + 1, samples);
      k = line.edgeAtOrAfter(resume);
      if (oc === Outcome.Complete) { mode = Mode.AfterFrame; eofEnd = pos.endPos; continue; }
      mode = Mode.NeedIdle;
      if (resume < samples && !line.levelAt(resume)) flag(resume, k < ed.length ? ed[k].at : samples, Kind.ErrorFrame);
    }
    if (startInside) out.notes.push("the record starts inside a frame or too close to one: decoding starts at the first idle bus");
  }

  // canText (:694-730).
  function text(r, e) {
    if (e.kind === Kind.ErrorFrame || e.kind === Kind.Overload) {
      const buf = `${e.value >>> 0} dominant bits`;
      return e.kind === Kind.ErrorFrame ? { type: "Error frame", data: buf, label: "ERR" } : { type: "Overload", data: buf, label: "OVL" };
    }
    const a = e.aux;
    let data = "ID ", label;
    if (e.bits === 11 || e.bits === 29) {
      data += hex(e.value, e.bits);
      label = (e.value >>> 0).toString(16).toUpperCase().padStart(e.bits === 11 ? 3 : 8, "0");
    } else { data += "?"; label = "?"; }
    if (a & Aux.Ide) data += " x";
    if (a & Aux.Fdf) data += " FD";
    if (a & Aux.Brs) data += " BRS";
    if (a & Aux.Esi) data += " ESI";
    if (a & Aux.Rtr) data += " RTR";
    if (a & Aux.DlcValid) data += ` [${canDataLength(a & Aux.DlcMask, (a & Aux.Fdf) !== 0)}]`;
    if (e.count) data += " " + hexBytes(r.payload(e), e.count);
    return { type: "Frame", data, label };
  }

  return { Kind, Aux, options, canDataLength, decode, text };
})();
