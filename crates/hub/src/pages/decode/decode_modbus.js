// zoyi_gui `core/decode_modbus.h`, `core/decode_modbus.cpp` (`cfb0c0d`, MIT): Modbus RTU on one logic line,
// MARK = 1. UART.decode reads the characters, this groups them into frames by the silent intervals between
// them and checks each frame's CRC. UART loads after this file (check.js loads by name): used inside functions.
const MODBUS = (() => {
  const { Partial, ParityError, FramingError, CheckError, TimingError, Note, NotChecked, event, Result, hexBytes, lround } = DEC;
  // modbus::Kind (decode_modbus.h:49-67).
  const Kind = { Frame: 0, Fragment: 1 };
  // decode_modbus.h:69-72.
  const FixedTimingAbove = 19200, InterCharacter = 750e-6, InterFrame = 1750e-6, MaximumFrame = 256, ClockToleranceMax = 0.05;
  // ModbusOptions (decode_modbus.h:37-46): parity Even (UART.Parity.Even).
  const options = (o) => Object.assign({ baud: 19200, parity: 1, stopBits: 1, clockTolerance: 0 }, o);

  // crc16 (:20-26).
  function crc16(crc, byte) {
    crc = (crc ^ byte) & 0xFFFF;
    for (let i = 0; i < 8; ++i) crc = crc & 1 ? (crc >>> 1) ^ 0xA001 : crc >>> 1;
    return crc;
  }
  // functionName (:28-52).
  const NAMES = { 0x01: "Read Coils", 0x02: "Read Discrete Inputs", 0x03: "Read Holding Registers", 0x04: "Read Input Registers",
    0x05: "Write Single Coil", 0x06: "Write Single Register", 0x07: "Read Exception Status", 0x08: "Diagnostics",
    0x0B: "Get Comm Event Counter", 0x0C: "Get Comm Event Log", 0x0F: "Write Multiple Coils", 0x10: "Write Multiple Registers",
    0x11: "Report Slave ID", 0x14: "Read File Record", 0x15: "Write File Record", 0x16: "Mask Write Register",
    0x17: "Read/Write Registers", 0x18: "Read FIFO Queue" };
  const functionName = (code) => NAMES[code] || "";

  // atLeast (:57): one sample of tolerance on both gaps.
  const atLeast = (samples, limit) => samples + 1 >= limit;

  // decodeModbus (:60-255).
  function decode(line, dt, o, out) {
    o = options(o);
    const { Parity } = UART;
    out.protocol = "Modbus RTU"; out.dt = dt; out.text = text;
    if (!(dt > 0) || !(o.baud > 0) || line.samples <= 0) return;
    const chars = new Result(); // UART.decode sets its own protocol and text: a Result of its own
    UART.decode(line, dt, { baud: o.baud, dataBits: 8, parity: o.parity, stopBits: o.stopBits }, chars);
    out.notes.push(...chars.notes);
    const spb = 1 / (o.baud * dt); // samples per bit
    if (spb < 2) return; // UART.decode's own minimum: nothing was decoded

    const samples = line.samples;
    const pbits = o.parity === Parity.None ? 0 : 1;
    const stops = o.stopBits < 1 ? 1 : o.stopBits;
    const charLen = (1 + 8 + pbits + stops) * spb; // samples a character
    let t15, t35;
    if (o.baud > FixedTimingAbove) { t15 = InterCharacter / dt; t35 = InterFrame / dt; }
    else { t15 = 1.5 * charLen; t35 = 3.5 * charLen; }
    const tolerance = o.clockTolerance > 0 ? Math.min(o.clockTolerance, ClockToleranceMax) : 0;
    const t35min = (charLen + t35) / (1 + tolerance) - charLen;
    const t15max = (charLen + t15) * (1 + tolerance) - charLen;

    const Hunt = 0, Idle = 1, Frame = 2;
    let state = Hunt;
    let fragment = !line.initial; // at space when the record begins: inside something
    let fragmentFirst = 0;
    let frame = event({});
    let bytes = []; // every byte of the open frame, the address first
    let lastEnd = 0; // nominal end of the frame's last character
    let huntEnd = 0; // while hunting: nominal end of the last character, or a break's end
    let lastEndSample = 0; // ... as its event end
    let cut = false; // the record ends inside a character or a break

    const pushFragment = (end) => {
      if (fragment && fragmentFirst < end) out.events.push(event({ kind: Kind.Fragment, start: fragmentFirst, end, bits: 0, flags: Partial }));
      fragment = false;
    };
    // complete: a silent interval ended the frame, so its last two bytes are the CRC.
    const close = (complete, limit) => {
      if (state !== Frame) return;
      state = Idle;
      const count = bytes.length;
      if (!count) return;
      const e = { ...frame };
      e.aux = Math.min(count, 0xFFFFFFFF);
      let dataEnd = count; // the PDU is bytes [1, dataEnd)
      if (count > MaximumFrame) e.flags |= FramingError;
      if (complete && count >= 4) {
        let crc = 0xFFFF;
        for (let i = 0; i + 2 < count; ++i) crc = crc16(crc, bytes[i]);
        const received = (bytes[count - 2] | (bytes[count - 1] << 8)) & 0xFFFF; // the low byte first
        e.check = received;
        e.checkCalc = crc;
        if (received !== crc) e.flags |= CheckError;
        if (bytes[1] & 0x80) e.flags |= Note; // an exception response
        dataEnd = count - 2;
      } else {
        e.flags |= NotChecked;
        e.flags |= complete ? FramingError : Partial;
      }
      // size_t arithmetic: dataEnd - 1 is never negative here (count >= 1).
      const n = Math.min(dataEnd - 1, MaximumFrame - 3);
      if (n) out.setPayload(e, bytes.slice(1, 1 + n), n);
      e.end = Math.min(lastEndSample, limit);
      out.events.push(e);
    };

    const edges = line.edges;
    for (const c of chars.events) {
      if (c.kind === UART.Kind.Break) {
        if (state === Frame) {
          if (atLeast(c.start - lastEnd, t35min)) close(true, c.start);
          else { frame.flags |= FramingError; lastEnd = c.end; lastEndSample = c.end; }
        } else if (state === Hunt) {
          if (!fragment) { fragment = true; fragmentFirst = c.start; }
          huntEnd = c.end;
        }
        if (c.flags & Partial) cut = state === Frame;
        continue;
      }
      if (state === Hunt) {
        // Idle before this START: since the character before it ended, else since the line last rose, or since sample 0.
        const k = line.edgeAtOrAfter(c.start);
        const rise = k ? edges[k - 1].at : 0;
        const idleFrom = Math.max(rise, huntEnd);
        if (!atLeast(c.start - idleFrom, t35min)) { // not known to be a frame's first START
          if (!fragment) { fragment = true; fragmentFirst = c.start; }
          huntEnd = c.start + charLen;
          if (c.flags & Partial) break;
          continue;
        }
        pushFragment(rise);
        state = Idle;
      }
      if (state === Frame) {
        const gap = c.start - lastEnd;
        if (atLeast(gap, t35min)) close(true, c.start);
        else if (gap > t15max + 1) frame.flags |= TimingError;
      }
      if (c.flags & Partial) { // the record ends inside this character: no byte
        cut = state === Frame;
        if (state === Idle) // a frame's first character: a frame of no bytes
          out.events.push(event({ kind: Kind.Frame, start: c.start, end: samples, bits: 0, flags: Partial | NotChecked }));
        break;
      }
      if (state === Idle) {
        state = Frame;
        frame = event({ kind: Kind.Frame, start: c.start, bits: 8, value: c.value & 0xFF }); // the address
        bytes = [];
      }
      bytes.push(c.value & 0xFF);
      frame.flags |= c.flags & (ParityError | FramingError);
      if (stops > 1) { // UART.decode reads the first stop bit only: the later one here
        const at = lround(c.start - 0.5 + (2 + 8 + pbits + (stops - 1) / 2) * spb);
        if (at < samples && !line.levelAt(at)) frame.flags |= FramingError;
      }
      lastEnd = c.start + charLen;
      lastEndSample = c.end;
    }

    if (state === Frame) {
      if (cut) { lastEndSample = samples; close(false, samples); }
      else {
        // The line low at the record's end with no character read: a START whose middle is past the end.
        const quiet = edges.length && !edges[edges.length - 1].high ? edges[edges.length - 1].at : samples;
        close(atLeast(quiet - lastEnd, t35min), samples);
      }
    } else if (state === Hunt) {
      pushFragment(samples);
    }
  }

  // modbusText (:257-297).
  const X = (v, w) => (v >>> 0).toString(16).toUpperCase().padStart(w, "0");
  function text(r, e) {
    if (e.kind === Kind.Fragment) return { type: "Fragment", data: "before the first 3.5 characters of idle", label: ".." };
    if (!e.bits) return { type: "Frame", data: "the record ends in its first character", label: ".." };
    let data = e.value ? `addr ${e.value >>> 0}` : "broadcast";
    let label = X(e.value, 2);
    const p = r.payload(e);
    if (p) {
      const fn = p[0];
      data += ` fn ${X(fn & 0x7F, 2)}`;
      if (!(fn & 0x80)) { const name = functionName(fn); if (name) data += " " + name; }
      else if (e.count > 1) data += ` exception ${X(p[1], 2)}`;
      else data += " exception";
      data += "  " + hexBytes(p, e.count);
      label = `${X(e.value, 2)} F${X(fn, 2)}`;
    }
    if (e.flags & NotChecked) data += "  CRC not received";
    else data += `  CRC rx ${X(e.check, 4)} calc ${X(e.checkCalc, 4)}`;
    return { type: e.flags & Note ? "Exception" : "Frame", data, label };
  }

  return { Kind, FixedTimingAbove, InterCharacter, InterFrame, MaximumFrame, ClockToleranceMax, options, crc16, functionName, decode, text };
})();
