// zoyi_gui `core/decode_i2c.h`, `core/decode_i2c.cpp` (`cfb0c0d`, MIT): I2C on two channels, SCL and SDA.
const I2C = (() => {
  const { FramingError, Partial, Ambiguous, Nack, EndNack, event, hex } = DEC;
  const Kind = { Data: 0, Start: 1, Restart: 2, Stop: 3, Address: 4 };
  const MAX = Number.MAX_SAFE_INTEGER;

  // decodeI2c (:25-185).
  function decode(scl, sda, dt, out) {
    out.protocol = "I2C"; out.dt = dt; out.text = text;
    const samples = Math.min(scl.samples, sda.samples);
    if (samples <= 0) return;
    let sclHigh = scl.initial, sdaHigh = sda.initial;
    let active = false, expectAddress = false, reading = false, bit = 0, value = 0, byteStart = 0, byteFlags = 0;
    let pending = -1, bitsBeforeStart = false, shortHigh = 0, lastSclRise = -1;
    const cutByte = (at) => {
      if (bit > 0) { --bit; value >>>= 1; }
      if (bit > 0) out.events.push(event({ kind: expectAddress ? Kind.Address : Kind.Data, start: byteStart, end: at, bits: bit > 8 ? 8 : bit, value, flags: byteFlags | FramingError | Partial }));
      bit = 0; value = 0; byteFlags = 0;
    };
    const closePending = (at) => { if (pending >= 0) { out.events[pending].end = at; pending = -1; } };
    let ci = 0, di = 0;
    const ce = scl.edges, de = sda.edges;
    while (ci < ce.length || di < de.length) {
      const ca = ci < ce.length ? ce[ci].at : MAX, da = di < de.length ? de[di].at : MAX;
      const same = ca === da;
      if (da < ca || (same && ce[ci].high)) {
        const d = de[di++];
        if (d.at >= samples) break;
        sdaHigh = d.high;
        if (sclHigh) {
          if (!d.high) {
            closePending(d.at); cutByte(d.at);
            out.events.push(event({ kind: active ? Kind.Restart : Kind.Start, start: d.at, end: d.at + 1, bits: 0 }));
            active = true; expectAddress = true;
          } else if (active) {
            closePending(d.at); cutByte(d.at);
            out.events.push(event({ kind: Kind.Stop, start: d.at, end: d.at + 1, bits: 0 }));
            active = false; expectAddress = false;
          }
        }
        continue;
      }
      const c = ce[ci++];
      if (c.at >= samples) break;
      sclHigh = c.high;
      if (!c.high) {
        if (lastSclRise >= 0 && c.at - lastSclRise < 2) ++shortHigh;
        closePending(c.at);
        continue;
      }
      lastSclRise = c.at;
      if (!active) { bitsBeforeStart = true; continue; }
      if (bit === 0) { byteStart = c.at; value = 0; }
      if (di > 0 && de[di - 1].at === c.at) byteFlags |= Ambiguous;
      if (bit < 8) { value = ((value << 1) | (sdaHigh ? 1 : 0)) >>> 0; ++bit; continue; }
      const e = event({ start: byteStart, end: samples, flags: byteFlags });
      if (expectAddress) {
        e.kind = Kind.Address; e.value = value >>> 1; e.aux = value & 1; e.bits = 7;
        expectAddress = false; reading = !!e.aux;
        if (sdaHigh) e.flags |= Nack;
      } else {
        e.kind = Kind.Data; e.value = value; e.bits = 8;
        if (sdaHigh) e.flags |= reading ? EndNack : Nack;
      }
      out.events.push(e);
      pending = out.events.length - 1;
      bit = 0; value = 0; byteFlags = 0;
    }
    if (bit > 0) out.events.push(event({ kind: expectAddress ? Kind.Address : Kind.Data, start: byteStart, end: samples, bits: bit > 8 ? 8 : bit, value, flags: byteFlags | Partial }));
    if (bitsBeforeStart) out.notes.push("clocks before the first START are not decoded");
    if (shortHigh > 0) out.notes.push(`SCL high for under 2 samples ${shortHigh} times: use a faster timebase`);
  }

  const X = (v, w) => (v >>> 0).toString(16).toUpperCase().padStart(w, "0");
  // i2cText (:187-213).
  function text(r, e) {
    switch (e.kind) {
      case Kind.Start: return { type: "START", data: "", label: "S" };
      case Kind.Restart: return { type: "Sr", data: "", label: "Sr" };
      case Kind.Stop: return { type: "STOP", data: "", label: "P" };
    }
    if (e.flags & Partial)
      return { type: e.kind === Kind.Address ? "Address" : "Data", data: hex(e.value, e.bits) + ` (${e.bits} bit${e.bits === 1 ? "" : "s"})`, label: X(e.value, Math.trunc((e.bits + 3) / 4)) };
    if (e.kind === Kind.Address)
      return { type: "Address", data: (e.aux ? "read " : "write ") + hex(e.value, 7) + (e.flags & Nack ? " NACK" : " ACK"), label: `${e.aux ? "R" : "W"} ${X(e.value, 2)}` };
    return { type: "Data", data: hex(e.value, e.bits) + (e.flags & (Nack | EndNack) ? " NACK" : " ACK"), label: X(e.value, 2) };
  }

  return { Kind, decode, text };
})();
