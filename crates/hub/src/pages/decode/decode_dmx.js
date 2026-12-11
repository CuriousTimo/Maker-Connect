// zoyi_gui `core/decode_dmx.h`, `core/decode_dmx.cpp` (`cfb0c0d`, MIT): DMX512 (ANSI E1.11 DMX512-A) on one
// line, idle (mark) high. Breaks are found from the line itself; the slots between one break and the next
// are read by UART.decode (8N2 at the DMX rate) after an idle lead-in. UART loads after this file
// (check.js loads by name): used inside functions.
const DMX = (() => {
  const { Partial, FramingError, Ambiguous, TimingError, Line, Result, event, checkRate, hex, lround } = DEC;
  // dmx::Kind (decode_dmx.h:14-37).
  const Kind = { Break: 0, Mab: 1, Packet: 2, Slot: 3 };
  // DmxOptions (decode_dmx.h:8-11).
  const options = (o) => Object.assign({ baud: 250000, checkTiming: true }, o);
  // micros (:43): uint32_t(llround(...)).
  const micros = (samples, dt) => lround(samples * dt * 1e6) >>> 0;
  const clamp = (v, lo, hi) => Math.min(Math.max(v, lo), hi);

  // decodeDmx (:46-209).
  function decode(line, dt, o, out) {
    o = options(o);
    out.protocol = "DMX512"; out.dt = dt; out.text = text;
    if (!(dt > 0) || !(o.baud > 0) || line.samples <= 0) return;
    const bit = 1 / (o.baud * dt); // samples per bit
    const samples = line.samples;
    const edges = line.edges;
    if (!checkRate(bit, 4, 2, out)) return;

    // Pass 1: every low run of a whole slot or longer is a break.
    const breaks = []; // { start, end, cutStart }
    const slotLen = 11 * bit;
    if (!line.initial) {
      const r = edges.length ? edges[0].at : samples;
      if (r >= slotLen) breaks.push({ start: 0, end: r, cutStart: true });
    }
    for (let i = 0; i < edges.length; ++i) {
      if (edges[i].high) continue;
      const r = i + 1 < edges.length ? edges[i + 1].at : samples;
      if (r - edges[i].at >= slotLen) breaks.push({ start: edges[i].at, end: r, cutStart: false });
    }
    if (!breaks.length) {
      if (edges.length) out.notes.push("no break found: nothing decoded (DMX packets start with a break)");
      return;
    }
    {
      // Slots before the first break: a start bit before it, or a record that starts low inside a slot.
      const firstFall = !edges.length || !edges[0].high ? 0 : 1;
      const fallBefore = firstFall < edges.length && edges[firstFall].at < breaks[0].start;
      if (fallBefore || (!line.initial && !breaks[0].cutStart)) out.notes.push("slots before the first break are not decoded (slot numbers unknown)");
    }

    const u = { baud: o.baud, dataBits: 8, stopBits: 2 };
    // The idle line the slot reader sees before each stretch: longer than a slot.
    const lead = Math.trunc(Math.ceil(slotLen + bit)) + 1;
    const breakMin = 88e-6 / dt - 1;
    const mabMin = 8e-6 / dt - 1;
    const mabMax = 1 / dt;
    let data = [];

    // Pass 2: each break, its mark and the slots up to the next break.
    for (let k = 0; k < breaks.length; ++k) {
      const b = breaks[k];
      const segEnd = k + 1 < breaks.length ? breaks[k + 1].start : samples;
      const byBreak = segEnd < samples; // the next break ends this packet
      const brk = event({ kind: Kind.Break, start: b.start, end: b.end, bits: 0 });
      if (b.cutStart || b.end >= samples) brk.flags = Partial;
      brk.value = micros(b.end - b.start, dt);
      if (o.checkTiming && !(brk.flags & Partial) && b.end - b.start < breakMin) brk.flags |= TimingError;
      out.events.push(brk);
      if (b.end >= samples) break; // the record ends inside the break

      // The stretch [b.end, segEnd) as a line of its own, after the lead-in.
      const seg = new Line();
      seg.initial = true;
      seg.samples = lead + (segEnd - b.end);
      for (let i = line.edgeAtOrAfter(b.end + 1); i < edges.length && edges[i].at < segEnd; ++i)
        seg.edges.push({ at: edges[i].at - b.end + lead, high: edges[i].high });
      const ur = new Result();
      UART.decode(seg, dt, u, ur);
      // ur.notes are not carried over: the rate note is made above.

      const m = event({ kind: Kind.Mab, start: b.end, bits: 0 });
      if (!ur.events.length) {
        // No start code: the next break follows the mark, or the record ends in the mark after break.
        m.end = segEnd;
        if (!byBreak) m.flags = Partial;
        m.value = micros(m.end - m.start, dt);
        out.events.push(m);
        continue;
      }

      let packet = 0; // index of this packet's event
      let slot = 0;
      data = [];
      for (let j = 0; j < ur.events.length; ++j) {
        const c = ur.events[j];
        const s = event({});
        s.start = clamp(c.start - lead + b.end, b.end, segEnd);
        s.end = clamp(c.end - lead + b.end, s.start, segEnd);
        s.bits = c.bits;
        s.value = c.value;
        // Ambiguous: the slot reader re-aligned on this character after a framing error.
        s.flags = c.flags & (FramingError | Partial | Ambiguous);
        const complete = c.kind !== UART.Kind.Break && !(c.flags & Partial);
        if (c.kind === UART.Kind.Break) {
          // Low for a slot as the slot reader counts it, yet not a break as counted above.
          s.bits = 8; s.value = 0; s.flags = FramingError;
        } else if (!complete && byBreak) {
          // Cut by the next break, not by the record: a malformed slot.
          s.flags = (s.flags & ~Partial) | FramingError;
        } else if (complete) {
          // The second stop bit, at its middle.
          const at = lround(s.start - 0.5 + 10.5 * bit);
          if (at < segEnd && !line.levelAt(at)) s.flags |= FramingError;
        }
        if (j === 0) {
          m.end = s.start;
          m.value = micros(m.end - m.start, dt);
          const len = m.end - m.start;
          if (o.checkTiming && (len < mabMin || len >= mabMax)) m.flags |= TimingError;
          out.events.push(m);
          s.kind = Kind.Packet;
          s.flags &= ~Ambiguous;
          packet = out.events.length;
          out.events.push(s);
          continue;
        }
        ++slot;
        s.kind = Kind.Slot;
        s.aux = slot;
        if (slot > 512) s.flags |= FramingError;
        out.events.push(s);
        const p = out.events[packet];
        p.end = s.end;
        p.flags |= s.flags;
        if (complete) data.push(s.value & 0xFF);
      }
      const p = out.events[packet];
      p.aux = data.length; // complete slots only, as in the payload
      if (!byBreak && slot < 512 && !(p.flags & Partial) && samples - p.end <= 88e-6 / dt) p.flags |= Partial;
      out.setPayload(p, data, data.length);
    }
  }

  // dmxText (:211-239).
  const X2 = (v) => (v >>> 0).toString(16).toUpperCase().padStart(2, "0");
  function text(r, e) {
    switch (e.kind) {
      case Kind.Break:
      case Kind.Mab: {
        const buf = `${((e.end - e.start) * r.dt * 1e6).toFixed(1)} us`;
        return e.kind === Kind.Break ? { type: "Break", data: buf, label: "BRK" } : { type: "MAB", data: buf, label: "MAB" };
      }
      case Kind.Packet: {
        let d = `SC ${hex(e.value, 8)} ${e.aux >>> 0} slots`;
        if (e.value === 0xCC) d += " (RDM)"; // alternate start codes get their name
        else if (e.value === 0x17) d += " (text)";
        else if (e.value === 0xCF) d += " (system info)";
        return { type: "Packet", data: d, label: `SC ${X2(e.value)}` };
      }
      default:
        return { type: "Slot", data: `Slot ${e.aux >>> 0} = ${hex(e.value, 8)} (${e.value >>> 0})`, label: `${e.aux >>> 0}:${X2(e.value)}` };
    }
  }

  return { Kind, options, decode, text };
})();
