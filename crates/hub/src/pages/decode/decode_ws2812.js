// zoyi_gui `core/decode_ws2812.h`, `core/decode_ws2812.cpp` (`cfb0c0d`, MIT): WS2812 / WS2812B ("NeoPixel")
// LED strip data on one channel, DIN, idle low; read from the lengths of the high and low times.
const WS2812 = (() => {
  const { FramingError, Partial, Ambiguous, TimingError, Note, event, hexBytes, lround } = DEC;
  // ws2812::Kind (decode_ws2812.h:43-57), ws2812::Timing (:59-62), Ws2812Options (:65-67).
  const Kind = { Led: 0, Fragment: 1 };
  const Timing = { Ws2812b: 0, Ws2812bV5: 1 };
  const options = (o) => Object.assign({ timing: Timing.Ws2812b }, o);

  // The constants (decode_ws2812.cpp:17-21).
  const T0H = 0.4e-6, T1H = 0.8e-6, HighTolerance = 150e-9, Decide = 0.6e-6, BitTime = 1.25e-6, BitTolerance = 600e-9, Reset = 50e-6;
  const BitsPerLed = 24;
  const WantedPoints = 5.0, MinimumPoints = 2.0; // samples in the nominal T0H
  // Limits (:23-37): one part's times, in seconds.
  const Ws2812b = { highMin: T0H - HighTolerance, zeroMax: T0H + HighTolerance, oneMin: T1H - HighTolerance, highMax: T1H + HighTolerance,
    decide: Decide, bitMin: BitTime - BitTolerance, bitMax: BitTime + BitTolerance, reset: Reset, zero: T0H };
  // WS2812B-V5/W: T0H 220..380 ns, T1H 580 ns..1 us, T0L and T1L 580 ns..1 us, RES > 280 us.
  const Ws2812bV5 = { highMin: 220e-9, zeroMax: 380e-9, oneMin: 580e-9, highMax: 1000e-9, decide: 480e-9, bitMin: 800e-9, bitMax: 2000e-9, reset: 280e-6, zero: 300e-9 };
  // A length that close to a limit is taken as on it (:38-40).
  const Eps = 1e-6;

  // rateOk (:42-55).
  function rateOk(dt, l, out) {
    const points = l.zero / dt;
    if (points >= WantedPoints * (1.0 - 1e-9)) return true;
    const usable = points >= MinimumPoints * (1.0 - 1e-9);
    out.notes.push(`${points.toFixed(1)} samples in a ${(l.zero * 1e6).toFixed(1)} us high time: use a faster timebase (${(WantedPoints / l.zero * 1e-6).toFixed(1)} MS/s or more)${usable ? "" : "; under 2, nothing decoded"}`);
    return usable;
  }

  // decodeWs2812 (:58-217).
  function decode(line, dt, o, out) {
    if (out === undefined) { out = o; o = undefined; } // decodeWs2812(line, dt, out): the default options (:57)
    o = options(o);
    out.protocol = "WS2812"; out.dt = dt; out.text = text;
    if (!(dt > 0) || line.samples <= 0) return;
    const l = o.timing === Timing.Ws2812bV5 ? Ws2812bV5 : Ws2812b;
    if (!rateOk(dt, l, out)) return;
    const samples = line.samples;

    // Limits in samples. One sample of tolerance on every limit but the decision.
    const resetMin = l.reset / dt - 1.0;
    const bitShort = l.bitMin / dt - 1.0, bitLong = l.bitMax / dt + 1.0;
    const highShort = l.highMin / dt - 1.0, highLong = l.highMax / dt + 1.0;
    const gapLow = l.zeroMax / dt, gapHigh = l.oneMin / dt; // the WS2812B's: 0.55, 0.65 us
    const one = l.decide / dt;

    let cycle = false; // a reset has been seen: LEDs are counted
    let lowKnown = !line.initial; // `fall` is where the line went low (or the record began low)
    let risen = false; // `rise` is valid
    let fragment = line.initial; // high at sample 0: inside a bit already
    let fragmentFirst = 0, rise = 0, fall = 0, first = 0, shift = 0, led = 0, bits = 0, flags = 0;

    const emit = (end, extra) => {
      const e = event({ kind: Kind.Led, start: first, end, bits, value: shift, aux: ++led, flags: flags | extra });
      const aligned = (shift << (BitsPerLed - bits)) >>> 0; // the first bit received in bit 23
      out.setPayload(e, [(aligned >>> 16) & 255, (aligned >>> 8) & 255, aligned & 255], Math.trunc(bits / 8));
      out.events.push(e);
      bits = 0; flags = 0; shift = 0;
    };
    const flushFragment = (end) => {
      if (fragment && fragmentFirst < end)
        out.events.push(event({ kind: Kind.Fragment, start: fragmentFirst, end, bits: 0, aux: lround(l.reset * 1e6), flags: Partial }));
      fragment = false;
    };

    for (const edge of line.edges) {
      const at = edge.at;
      if (edge.high) {
        const reset = lowKnown && at - fall >= resetMin - Eps;
        if (reset) { // a new refresh cycle: what is left of the one before ends at its last fall
          if (cycle && bits) emit(fall, bits < BitsPerLed ? FramingError : 0);
          flushFragment(fall);
          cycle = true;
          led = 0; bits = 0; flags = 0; shift = 0;
        } else if (!cycle) {
          if (!fragment) { fragment = true; fragmentFirst = at; }
        } else if (risen) { // the bit before this one ends here: its whole time is known
          const bit = at - rise;
          if (bit < bitShort - Eps || bit > bitLong + Eps) flags |= TimingError;
          if (bits === BitsPerLed) emit(at, 0);
        }
        rise = at;
        risen = true;
        continue;
      }
      fall = at;
      lowKnown = true;
      if (!cycle || !risen) continue;
      const high = at - rise;
      if (high < highShort - Eps || high > highLong + Eps) flags |= TimingError;
      if (high > gapLow + Eps && high < gapHigh - Eps) flags |= Ambiguous;
      if (!bits) first = rise;
      shift = ((shift << 1) | (high >= one - Eps ? 1 : 0)) >>> 0;
      ++bits;
    }

    const endHigh = line.edges.length === 0 ? line.initial : line.edges[line.edges.length - 1].high;
    const endReset = !endHigh && lowKnown && samples - fall >= resetMin - Eps;
    if (!cycle) {
      flushFragment(samples);
    } else if (endHigh) { // the record ends inside a bit: that bit is not known
      if (bits === BitsPerLed) emit(rise, 0);
      if (!bits) first = rise;
      emit(samples, Partial);
    } else if (bits) {
      // A whole LED with no reset after it: more may follow (Note). One not whole: a reset cuts it short
      // (FramingError), the record's end leaves it unknown (Partial).
      if (bits === BitsPerLed) emit(fall, endReset ? 0 : Note);
      else emit(endReset ? fall : samples, endReset ? FramingError : Partial);
    }
  }

  // ws2812Text (:219-241).
  const X2 = (v) => v.toString(16).toUpperCase().padStart(2, "0");
  function text(r, e) {
    if (e.kind === Kind.Fragment) return { type: "Fragment", data: `before the first reset (${e.aux} us low)`, label: ".." };
    const label = `${e.aux}`;
    const p = r.payload(e);
    if (e.bits === BitsPerLed && e.count === 3)
      return { type: "LED", data: `LED ${e.aux}  G ${X2(p[0])} R ${X2(p[1])} B ${X2(p[2])}  RGB #${X2(p[1])}${X2(p[0])}${X2(p[2])}`, label };
    let d = `LED ${e.aux}  ${e.bits} of 24 bits`;
    if (e.count) d += "  " + hexBytes(p, e.count);
    return { type: "LED", data: d, label };
  }

  return { Kind, Timing, options, decode, text };
})();
