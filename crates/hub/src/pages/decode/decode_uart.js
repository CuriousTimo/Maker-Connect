// zoyi_gui `core/decode_uart.h`, `core/decode_uart.cpp` (`cfb0c0d`, MIT): UART, and RS-232 / RS-485
// receiver lines (the panel digitizes those with the right threshold, polarity or CH1 - CH2 first).
const UART = (() => {
  const { FramingError, ParityError, Partial, Ambiguous, event, hex, asciiOf, checkRate, lround } = DEC;
  const Parity = { None: 0, Even: 1, Odd: 2, Mark: 3, Space: 4 };
  const Kind = { Data: 0, Break: 1 };
  const Step = { End: 0, Glitch: 1, Cut: 2, Char: 3, Break: 4 };
  // UartOptions (decode_uart.h:11-17).
  const options = (o) => Object.assign({ baud: 115200, dataBits: 8, parity: Parity.None, stopBits: 1, msbFirst: false }, o);

  // nextFall (:36-42).
  function nextFall(line, ei, from) {
    const edges = line.edges;
    while (ei < edges.length && (edges[ei].high || edges[ei].at < from)) ++ei;
    return ei;
  }

  // readFrame (:45-147).
  function readFrame(c, ei) {
    const line = c.line, edges = line.edges, samples = line.samples, spb = c.spb;
    const f = { step: Step.End, e: event(), next: 0, nextEi: 0 };
    const fall = edges[ei].at, s = fall - 0.5;
    const point = (bit) => lround(s + bit * spb);
    const startMid = point(0.5);
    if (startMid >= samples) return f;
    if (line.levelAt(startMid)) { f.step = Step.Glitch; f.next = fall + 1; f.nextEi = ei + 1; return f; }
    let e = f.e;
    e.start = fall; e.bits = c.n;
    let value = 0, ones = 0, got = 0, cut = false;
    for (let k = 0; k < c.n; ++k) {
      const at = point(1.5 + k);
      if (at >= samples) { cut = true; break; }
      const b = line.levelAt(at) ? 1 : 0;
      ones += b;
      value = c.o.msbFirst ? ((value << 1) | b) >>> 0 : (value | (b << k)) >>> 0;
      ++got;
    }
    let parityBit = false;
    if (!cut && c.pbits) { const at = point(1.5 + c.n); if (at >= samples) cut = true; else parityBit = line.levelAt(at); }
    const stopAt = point(1.5 + c.n + c.pbits);
    if (!cut && stopAt >= samples) cut = true;
    e.value = value;
    if (cut) { e.bits = got; e.flags = Partial; e.end = samples; f.step = Step.Cut; return f; }
    if (c.pbits) {
      const p = parityBit ? 1 : 0;
      let ok = true;
      switch (c.o.parity) {
        case Parity.Even: ok = ((ones + p) & 1) === 0; break;
        case Parity.Odd: ok = ((ones + p) & 1) === 1; break;
        case Parity.Mark: ok = parityBit; break;
        case Parity.Space: ok = !parityBit; break;
      }
      if (!ok) e.flags |= ParityError;
    }
    const stopHigh = line.levelAt(stopAt);
    let ri = ei + 1;
    while (ri < edges.length && (!edges[ri].high || edges[ri].at <= stopAt)) ++ri;
    const rise = ri < edges.length ? edges[ri].at : samples;
    if (!stopHigh && value === 0 && !parityBit && rise - fall >= c.frameBits * spb) {
      e = f.e = event({ kind: Kind.Break, start: fall, end: rise, bits: 0 });
      if (rise >= samples) e.flags |= Partial;
      f.step = Step.Break; f.next = rise; f.nextEi = ri;
      return f;
    }
    e.end = Math.min(samples, point(c.frameBits));
    f.step = Step.Char; f.nextEi = ei + 1;
    if (!stopHigh) { e.flags |= FramingError; f.next = rise; } else f.next = stopAt + 1;
    return f;
  }

  const UART_SYNC_MARGIN_START = 2, UART_SYNC_MARGIN_AFTER = 1;

  // chainFrom (:164-179).
  function chainFrom(c, ei, chars) {
    const ch = { starts: [], err: [] };
    for (let k = 0; k < chars; ++k) {
      ei = nextFall(c.line, ei, 0);
      if (ei >= c.line.edges.length) break;
      const f = readFrame(c, ei);
      if (f.step === Step.End || f.step === Step.Cut) break;
      ch.starts.push(ei);
      ch.err.push(f.step === Step.Glitch || (f.e.flags & (FramingError | ParityError)) ? 1 : 0);
      ei = nextFall(c.line, f.nextEi, f.next);
    }
    return ch;
  }

  // gain (:184-200).
  function gain(base, alt) {
    let altErr = 0, join = base.starts.length;
    for (let k = 0; k < alt.starts.length; ++k) {
      const at = base.starts.indexOf(alt.starts[k]); // sorted, unique: the same as lower_bound + ==
      if (at >= 0) { join = at; break; }
      altErr += alt.err[k];
    }
    let baseErr = 0;
    for (let k = 0; k < join; ++k) baseErr += base.err[k];
    return baseErr - altErr;
  }

  // decodeUart (:204-302).
  function decode(line, dt, o, out) {
    o = options(o);
    out.protocol = "UART"; out.dt = dt; out.text = text;
    if (!(dt > 0) || !(o.baud > 0) || line.samples <= 0) return;
    const spb = 1 / (o.baud * dt);
    if (!checkRate(spb, 4, 2, out)) return;
    const n = Math.min(9, Math.max(5, o.dataBits)), pbits = o.parity === Parity.None ? 0 : 1;
    const stops = o.stopBits < 1 ? 1 : o.stopBits;
    const c = { line, o, spb, n, pbits, frameBits: 1 + n + pbits + stops };
    const edges = line.edges, frameSamples = c.frameBits * spb;
    const knownRun = (n + pbits - 0.5) * spb, kScoreChars = 16, kMaxCandidates = 12;
    let needSync = true, first = true, ambiguous = false, ei = 0, from = 0;
    for (;;) {
      ei = nextFall(line, ei, from);
      if (ei >= edges.length) break;
      if (needSync) {
        needSync = false;
        const fall = edges[ei].at, highSince = ei > 0 ? edges[ei - 1].at : 0;
        if (fall - highSince < knownRun) {
          const base = chainFrom(c, ei, kScoreChars);
          let baseErr = 0;
          for (const e of base.err) baseErr += e;
          let best = ei, cand = ei;
          const margin = first ? UART_SYNC_MARGIN_START : UART_SYNC_MARGIN_AFTER;
          let bestGain = margin - 1;
          for (let k = 1; baseErr >= margin && k < kMaxCandidates; ++k) {
            cand = nextFall(line, cand + 1, 0);
            if (cand >= edges.length || edges[cand].at - fall >= frameSamples) break;
            const g = gain(base, chainFrom(c, cand, kScoreChars));
            if (g > bestGain) { bestGain = g; best = cand; }
          }
          if (best !== ei) {
            if (first) out.notes.push(`The record starts inside a character stream: the first ${(edges[best].at * dt * 1e6).toFixed(1)} us are skipped to find a start bit`);
            ambiguous = true; ei = best;
          }
        }
        first = false;
      }
      const f = readFrame(c, ei);
      if (f.step === Step.End) break;
      if (f.step === Step.Glitch) { from = f.next; ei = f.nextEi; continue; }
      const e = { ...f.e };
      if (ambiguous && f.step === Step.Char) { e.flags |= Ambiguous; ambiguous = false; }
      out.events.push(e);
      if (f.step === Step.Cut) break;
      if (e.flags & FramingError) needSync = true;
      from = f.next; ei = f.nextEi;
    }
  }

  // uartText (:304-315).
  function text(r, e) {
    if (e.kind === Kind.Break) return { type: "Break", data: "", label: "BRK" };
    let data = hex(e.value, e.bits);
    const a = e.bits <= 8 ? asciiOf(e.value) : "";
    if (a) data += " " + a;
    return { type: "Data", data, label: (e.value >>> 0).toString(16).toUpperCase().padStart(Math.trunc((e.bits + 3) / 4), "0") };
  }

  return { Parity, Kind, options, decode, text };
})();
