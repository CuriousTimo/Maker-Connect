// zoyi_gui `core/decode_lin.h`, `core/decode_lin.cpp` (`cfb0c0d`, MIT): LIN (LIN 2.2A / ISO 17987) on one line,
// the bus, idle high (recessive). Written there from the LIN 2.2A specification; see the top of decode_lin.cpp for
// the frame, the sync measurement and the frame time budget. Two passes: every break first, then each header and
// response up to the next break.
const LIN = (() => {
  const { ParityError, FramingError, Partial, CheckError, TimingError, NoResponse, Note, NotChecked, event, hex, hexBytes, asciiOf, checkRate, lround } = DEC;
  // LinChecksum (decode_lin.h:11-15), lin::Kind (:39-76).
  const Checksum = { Classic: 0, Enhanced: 1, Auto: 2 };
  const Kind = { Break: 0, Sync: 1, Frame: 2, Byte: 3 };
  // LinOptions (decode_lin.h:17-36): dataLength per ID, 0 = unknown; IDs 60 and 61 are 8 by default.
  const defaultLengths = () => { const a = new Array(64).fill(0); a[60] = 8; a[61] = 8; return a; };
  const options = (o) => Object.assign({ baud: 19200, checksum: Checksum.Auto, dataLength: defaultLengths() }, o);

  // readChar (decode_lin.cpp:57-105): one 8N1 character read at mid-bit points from its start bit's falling edge.
  function readChar(line, fall, bit, limit) {
    const c = { ok: false, cut: false, stopHigh: true, got: 0, value: 0, start: fall, end: 0, next: 0 };
    const s = fall - 0.5;
    const point = (b) => lround(s + b * bit);
    const startMid = point(0.5);
    if (startMid >= limit) { c.ok = true; c.cut = true; c.end = limit; c.next = limit; return c; }
    if (line.levelAt(startMid)) { c.next = fall + 1; return c; }
    c.ok = true;
    for (let k = 0; k < 8; ++k) {
      const at = point(1.5 + k);
      if (at >= limit) { c.cut = true; c.end = limit; c.next = limit; return c; }
      c.value |= (line.levelAt(at) ? 1 : 0) << k;
      ++c.got;
    }
    const stopAt = point(9.5);
    if (stopAt >= limit) { c.cut = true; c.end = limit; c.next = limit; return c; }
    c.stopHigh = line.levelAt(stopAt);
    c.end = Math.min(limit, point(10.0));
    if (c.stopHigh) c.next = stopAt + 1;
    else {
      // Wait for the line to go high again before the next start bit.
      const ri = line.edgeAtOrAfter(stopAt + 1);
      c.next = ri < line.edges.length ? Math.min(limit, line.edges[ri].at) : limit;
    }
    return c;
  }

  // nextChar (:108-119): the next valid character whose start bit falls in [from, limit), or null.
  function nextChar(line, from, limit, bit) {
    for (let i = line.edgeAtOrAfter(from); i < line.edges.length && line.edges[i].at < limit; ++i) {
      if (line.edges[i].high) continue;
      const c = readChar(line, line.edges[i].at, bit, limit);
      if (c.ok) return c;
    }
    return null;
  }

  // pidOf (:121-127).
  function pidOf(id) {
    const b = (k) => (id >> k) & 1;
    const p0 = b(0) ^ b(1) ^ b(2) ^ b(4);
    const p1 = (b(1) ^ b(3) ^ b(4) ^ b(5)) ? 0 : 1;
    return ((id & 0x3F) | (p0 << 6) | (p1 << 7)) & 255;
  }

  // checksumOf (:130-139): sum with carry folded back, inverted. pid < 0: classic (data only).
  function checksumOf(pid, p, n) {
    let sum = pid >= 0 ? pid : 0;
    for (let i = 0; i < n; ++i) { sum += p[i]; if (sum > 0xFF) sum -= 0xFF; }
    return ~sum & 0xFF;
  }

  // tenths (:141).
  const tenths = (samples, bit) => lround(samples / bit * 10) >>> 0;

  // decodeLin (:145-413).
  function decode(line, dt, o, out) {
    o = options(o);
    out.protocol = "LIN"; out.dt = dt; out.text = text;
    const baud = Math.min(1e6, Math.max(50, o.baud));
    if (!(dt > 0) || !(o.baud > 0) || line.samples <= 0) return;
    const nb = 1 / (baud * dt); // samples per nominal bit
    if (!checkRate(nb, 8, 2, out)) return;
    const edges = line.edges, samples = line.samples;
    const breakMin = 11 * nb;

    // Pass 1: every low run of 11 bits or more.
    const breaks = [];
    if (!line.initial) {
      const r = edges.length ? edges[0].at : samples;
      if (r >= breakMin) breaks.push({ start: 0, end: r, cutStart: true });
    }
    for (let i = 0; i < edges.length; ++i) {
      if (edges[i].high) continue;
      const r = i + 1 < edges.length ? edges[i + 1].at : samples;
      if (r - edges[i].at >= breakMin) breaks.push({ start: edges[i].at, end: r, cutStart: false });
    }
    {
      // Anything before the first break: byte alignment unknown.
      const first = breaks.length ? breaks[0].start : samples;
      const lowFirst = !line.initial && (!breaks.length || !breaks[0].cutStart);
      if (lowFirst || (edges.length && edges[0].at < first))
        out.notes.push(!breaks.length ? "no break found: nothing decoded (LIN frames start with a break)" : "data before the first break is not decoded");
    }

    let rateNoted = false;
    for (let k = 0; k < breaks.length; ++k) {
      const b = breaks[k];
      const segEnd = k + 1 < breaks.length ? breaks[k + 1].start : samples;
      const brk = event({ kind: Kind.Break, start: b.start, end: b.end, bits: 0 });
      if (b.cutStart) brk.flags |= Partial;
      if (b.end >= samples) { // the record ends inside the break
        brk.flags |= Partial;
        brk.value = tenths(b.end - b.start, nb);
        out.events.push(brk);
        break;
      }

      // Sync: measure the bit time from the five falling edges.
      const si = line.edgeAtOrAfter(b.end + 1);
      if (si >= edges.length || edges[si].at >= segEnd) {
        brk.value = tenths(b.end - b.start, nb);
        brk.aux = tenths(segEnd - b.end, nb);
        if (!b.cutStart && b.end - b.start < 13 * nb - 1) brk.flags |= TimingError;
        out.events.push(brk);
        continue;
      }
      const f0 = edges[si].at;
      let bit = nb, syncOk = false, sc = null;
      if (si + 8 < edges.length && edges[si + 8].at < segEnd) {
        const m = (edges[si + 8].at - f0) / 8;
        if (m >= 0.5 * nb && m <= 2 * nb) {
          sc = readChar(line, f0, m, segEnd);
          if (sc.ok && !sc.cut && sc.stopHigh && sc.value === 0x55) { bit = m; syncOk = true; }
        }
      }
      if (!syncOk && !(sc = nextChar(line, f0, segEnd, nb))) {
        // Only glitches before the next break or the record's end.
        brk.value = tenths(b.end - b.start, nb);
        brk.aux = tenths(f0 - b.end, nb);
        if (!b.cutStart && b.end - b.start < 13 * nb - 1) brk.flags |= TimingError;
        out.events.push(brk);
        continue;
      }

      // The break, judged at the measured rate.
      brk.value = tenths(b.end - b.start, bit);
      brk.aux = tenths(f0 - b.end, bit);
      if (!b.cutStart && b.end - b.start < 13 * bit - (syncOk ? 1 + 13 / 8 : 1)) brk.flags |= TimingError;
      if (f0 - b.end < bit - 1) brk.flags |= TimingError;
      out.events.push(brk);

      const sync = event({ kind: Kind.Sync, start: sc.start, end: sc.end, value: sc.value, aux: lround(1 / (bit * dt)) >>> 0 });
      if (sc.cut) {
        // Cut by the record's end: only Partial; by a break: malformed.
        sync.flags = Partial | (segEnd < samples ? FramingError : 0);
        sync.bits = sc.got;
        out.events.push(sync);
        continue;
      }
      const ratio = nb / bit; // measured rate / configured rate
      if (syncOk && Math.abs(ratio - 1) > 0.14) {
        sync.flags |= Note;
        if (!rateNoted) { out.notes.push(`sync measured ${(1 / (bit * dt)).toFixed(0)} bit/s, configured ${baud.toFixed(0)}: set the bit rate`); rateNoted = true; }
      }
      if (!syncOk) sync.flags |= FramingError;
      out.events.push(sync);

      // Protected ID.
      const pc = nextChar(line, sc.next, segEnd, bit);
      if (!pc) continue; // header ends after the sync
      const fr = event({ kind: Kind.Frame, start: pc.start, bits: 6 });
      if (pc.cut) {
        fr.value = pc.value & 0x3F; fr.aux = pc.value; fr.end = pc.end;
        fr.flags = Partial | NotChecked | (segEnd < samples ? FramingError : 0);
        out.events.push(fr);
        continue;
      }
      const pid = pc.value & 255, id = pid & 0x3F;
      fr.value = id; fr.aux = pid; fr.end = pc.end;
      if (pidOf(id) !== pid) fr.flags |= ParityError;
      if (!pc.stopHigh) fr.flags |= FramingError;

      // Response.
      const len = Math.min(o.dataLength[id] | 0, 8);
      const nMax = len ? len : 8;
      const budget = (n) => 1.4 * (34 + 10 * (n + 1)) * bit;
      const frameStart = b.cutStart ? f0 - 14 * bit : b.start;
      const limit = frameStart + (len ? 2 * budget(len) : budget(nMax));
      const maxBytes = len ? len + 1 : 9;
      const bytes = [];
      let recordCut = false, breakCut = false, pos = pc.next;
      while (bytes.length < maxBytes) {
        const c = nextChar(line, pos, segEnd, bit);
        if (!c) { if (segEnd >= samples && samples < limit) recordCut = true; pos = segEnd; break; }
        if (c.start + 9 * bit > limit) { pos = c.start; break; } // outside the frame slot: a stray byte
        if (c.cut) { if (segEnd >= samples) recordCut = true; else breakCut = true; fr.end = c.end; pos = segEnd; break; }
        if (!c.stopHigh) fr.flags |= FramingError;
        bytes.push(c.value & 255);
        fr.end = c.end;
        pos = c.next;
      }
      const n = bytes.length;

      if (breakCut) fr.flags |= FramingError | Partial;
      if (n === 0) {
        if (recordCut || breakCut) fr.flags |= Partial | NotChecked;
        else fr.flags |= NoResponse;
      } else if (len && n < len + 1) { // fewer bytes than the ID's length
        fr.flags |= Partial | NotChecked;
        if (!recordCut) fr.flags |= FramingError;
        out.setPayload(fr, bytes, n);
      } else {
        const nd = n - 1, chk = bytes[n - 1];
        const classic = checksumOf(-1, bytes, nd), enhanced = checksumOf(pid, bytes, nd);
        let calc;
        if (id === 60 || id === 61 || o.checksum === Checksum.Classic) calc = classic;
        else if (o.checksum === Checksum.Enhanced) calc = enhanced;
        else calc = chk === enhanced ? enhanced : chk === classic ? classic : enhanced;
        if (recordCut && chk !== calc) {
          // Unknown length cut by the record: the last byte read is probably not the checksum.
          fr.flags |= Partial | NotChecked;
          out.setPayload(fr, bytes, n);
        } else {
          fr.check = chk; fr.checkCalc = calc;
          out.setPayload(fr, bytes, nd);
          if (nd === 0) fr.flags |= FramingError | NotChecked; // a checksum and no data
          else if (chk !== calc) fr.flags |= CheckError;
        }
        if (!(fr.flags & Partial) && fr.end - frameStart > budget(nd) + 1) fr.flags |= TimingError;
      }
      out.events.push(fr);

      // Bytes after the frame, before the next break.
      let c;
      while (pos < segEnd && (c = nextChar(line, pos, segEnd, bit))) {
        const by = event({ kind: Kind.Byte, start: c.start, end: c.end, value: c.value, flags: Note });
        if (c.cut) { by.bits = c.got; by.flags |= Partial | (segEnd < samples ? FramingError : 0); }
        else if (!c.stopHigh) by.flags |= FramingError;
        out.events.push(by);
        pos = c.cut ? segEnd : c.next;
      }
    }
  }

  // linText (:415-457).
  function text(r, e) {
    const X2 = (v) => (v >>> 0).toString(16).toUpperCase().padStart(2, "0");
    switch (e.kind) {
      case Kind.Break: return { type: "Break", data: `${(e.value / 10).toFixed(1)} bits, delimiter ${(e.aux / 10).toFixed(1)} bits`, label: "BRK" };
      case Kind.Sync: return { type: "Sync", data: `${hex(e.value, 8)}, ${e.aux >>> 0} bit/s`, label: "SYNC" };
      case Kind.Byte: {
        let d = hex(e.value, 8);
        const a = asciiOf(e.value);
        if (a) d += " " + a;
        return { type: "Byte", data: d, label: X2(e.value) };
      }
    }
    // Frame
    let d = "ID " + hex(e.value, 6);
    if (e.flags & ParityError) d += " (PID " + hex(e.aux, 8) + ")";
    const label = "ID " + X2(e.value);
    if (e.flags & NoResponse) return { type: "Frame", data: d + " no response", label };
    const p = r.payload(e);
    d += ` [${e.count >>> 0}]`;
    if (e.count) d += " " + hexBytes(p, e.count);
    if (!(e.flags & NotChecked)) {
      d += " chk " + hex(e.check, 8);
      if (e.flags & CheckError) d += " expected " + hex(e.checkCalc, 8);
      // Name the model from the sum that checkCalc holds.
      const enhanced = checksumOf(e.aux & 0xFF, p || [], e.count) === e.checkCalc;
      d += enhanced ? " enhanced" : " classic";
    }
    return { type: "Frame", data: d, label };
  }

  return { Checksum, Kind, options, defaultLengths, decode, text };
})();
