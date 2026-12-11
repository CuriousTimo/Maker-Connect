// zoyi_gui `core/decode_mdio.h`, `core/decode_mdio.cpp` (`cfb0c0d`, MIT): MDIO / MDC, the Ethernet PHY
// management interface (IEEE 802.3 clause 22, and clause 45 frames), on two channels: MDC and MDIO.
const MDIO = (() => {
  const { FramingError, Partial, Ambiguous, NoResponse, Note, event, hex } = DEC;
  // MdioOptions (decode_mdio.h:35-40).
  const options = (o) => Object.assign({ window: 0 }, o);
  // mdio::Kind (:43-62) and the constants (:64-66).
  const Kind = { Frame: 0, Fragment: 1 };
  const FrameBits = 32, PreambleBits = 32;
  const Read = 2, Write = 1;
  const C45Address = 0, C45Write = 1, C45ReadIncrement = 2, C45Read = 3;

  // The accessors of a whole Frame's aux (:73-94).
  const whole = (e) => e.kind === Kind.Frame && !(e.flags & Partial);
  const phy = (e) => e.aux & 0x1F;
  const reg = (e) => (e.aux >>> 8) & 0x1F;
  const op = (e) => (e.aux >>> 16) & 3;
  const startBits = (e) => (e.aux >>> 18) & 3;
  const turnaround = (e) => (e.aux >>> 20) & 3;
  const preamble = (e) => (e.aux >>> 24) & 0xFF;
  const clause45 = (e) => whole(e) && startBits(e) === 0;
  // direction (:83-91): a char code as in C++ ('R', 'W', 'A', 'I'), 0 for none.
  const C = (c) => c.charCodeAt(0);
  function direction(e) {
    if (!whole(e)) return 0;
    if (startBits(e) === 1) return op(e) === Read ? C("R") : op(e) === Write ? C("W") : 0;
    return op(e) === C45Address ? C("A") : op(e) === C45Write ? C("W") : op(e) === C45Read ? C("R") : C("I");
  }
  const deviceDrives = (e) => direction(e) === C("R") || direction(e) === C("I");

  // decodeMdio (decode_mdio.cpp:14-165).
  function decode(mdc, mdioLine, dt, o, out) {
    o = options(o);
    out.protocol = "MDIO"; out.dt = dt; out.text = text;
    const samples = Math.min(mdc.samples, mdioLine.samples);
    if (samples <= 0) return;
    const window = Math.min(1000, Math.max(0, o.window));

    const State = { Hunt: 0, Idle: 1, Frame: 2 };
    let state = State.Hunt;
    let ones = 0, run = 0, aligned = false, idleAfter = true, fragment = false, fragmentFirst = 0, fragmentLast = 0;
    let cur = event(), shift = 0, bits = 0, frameFlags = 0, frameLast = 0, shortHalf = 0, lastEdge = -1;

    const stray = (at) => { if (!fragment) { fragment = true; fragmentFirst = at; } fragmentLast = at; };
    const pushFragment = () => {
      if (fragment && fragmentFirst < fragmentLast)
        out.events.push(event({ kind: Kind.Fragment, start: fragmentFirst, end: fragmentLast, bits: 0, flags: Partial }));
      fragment = false;
    };
    // shift holds the bits after the first start bit: the start's second bit, op 2, PHY 5, register 5, TA 2, data 16.
    const close = (last, flags) => {
      cur.flags |= frameFlags | flags;
      cur.end = last + 1;
      if (bits === FrameBits) {
        const s = shift; // 31 bits: the start's second bit at bit 30
        const start = (s >>> 30) & 1, opcode = (s >>> 28) & 3, ph = (s >>> 23) & 0x1F, rg = (s >>> 18) & 0x1F, ta = (s >>> 16) & 3;
        cur.aux = (cur.aux | ph | rg << 8 | opcode << 16 | start << 18 | ta << 20) >>> 0;
        cur.value = s & 0xFFFF;
        cur.bits = 16;
        let known = true, read = false;
        if (!start) { // ST 00: clause 45, every op code is one
          cur.flags |= Note;
          read = opcode === C45Read || opcode === C45ReadIncrement;
        } else if (opcode === Read || opcode === Write) {
          read = opcode === Read;
        } else {
          known = false;
          cur.flags |= FramingError;
        }
        if (known && read && (ta & 1)) cur.flags |= NoResponse; // the device drives the second turnaround bit to 0
        else if (known && !read && ta !== 2) cur.flags |= FramingError;
      } else {
        cur.value = shift; // the first start bit, a 0, is the highest of `bits`
        cur.bits = bits;
      }
      out.events.push(cur);
    };
    // One bit latched at `at`.
    const bit = (value, at, ambiguous) => {
      run = value ? Math.min(run + 1, 255) : 0;
      if (state !== State.Frame) {
        // 32 ones in a row: no frame holds that many, so the line is idle.
        if (run >= PreambleBits) aligned = true;
        if (value) {
          idleAfter = true;
          if (ones < 255) ++ones;
          if (state === State.Hunt) { stray(at); pushFragment(); state = State.Idle; } // the first idle bit
          return;
        }
        if (state === State.Hunt) { stray(at); return; } // no idle bit seen yet: inside something
        cur = event({ kind: Kind.Frame, start: at, aux: (ones << 24) >>> 0,
          flags: (aligned ? 0 : Ambiguous) | (idleAfter ? 0 : FramingError) | (ambiguous ? Ambiguous : 0) });
        state = State.Frame;
        shift = 0; bits = 1; ones = 0; frameFlags = 0; frameLast = at;
        return;
      }
      if (ambiguous) frameFlags |= Ambiguous;
      shift = ((shift << 1) | (value ? 1 : 0)) >>> 0;
      ++bits;
      frameLast = at;
      if (bits === FrameBits) {
        close(at, 0);
        state = State.Idle; // (a whole frame says nothing of where the next one starts)
        idleAfter = false;
      }
    };

    const de = mdioLine.edges;
    for (const c of mdc.edges) {
      if (c.at >= samples) break;
      if (lastEdge >= 0 && c.at - lastEdge < 3) ++shortHalf; // a whole half period under 3 samples
      lastEdge = c.at;
      if (!c.high) continue; // MDIO is latched on the rising edge
      const t = c.at;
      const value = mdioLine.levelAt(t - 1);
      const k = mdioLine.edgeAtOrAfter(t - window);
      const ambiguous = k < de.length && de[k].at <= t + window;
      bit(value, t, ambiguous);
    }
    if (state === State.Frame) close(frameLast, Partial);
    else if (state === State.Hunt) pushFragment();
    if (shortHalf > 0) out.notes.push(`MDC half period under 3 samples ${shortHalf} times: use a faster timebase`);
  }

  // mdioText (:167-194).
  const X2 = (v) => v.toString(16).toUpperCase().padStart(2, "0");
  function text(r, e) {
    if (e.kind === Kind.Fragment) return { type: "Fragment", data: "before the first idle bit", label: ".." };
    if (!whole(e)) return { type: "Frame", data: `${e.bits} of 32 bits`, label: `${e.bits}/32` };
    const d = String.fromCharCode(direction(e));
    const st = startBits(e), o = op(e), ta = turnaround(e);
    if (clause45(e)) { // the port and device addresses, then what the 16 bits are
      const what = d === "A" ? "address" : d === "W" ? "write" : d === "R" ? "read" : "read+inc";
      const data = `PRT ${X2(phy(e))} DEV ${X2(reg(e))} ${what} ${hex(e.value, 16)}  ST 00 OP ${o >> 1}${o & 1} TA ${ta >> 1}${ta & 1} pre ${preamble(e)}`;
      const type = d === "A" ? "C45 address" : d === "W" ? "C45 write" : d === "R" ? "C45 read" : "C45 read+inc";
      return { type, data, label: `${X2(phy(e))}.${X2(reg(e))} ${d}` };
    }
    const dc = direction(e);
    const data = `PHY ${X2(phy(e))} reg ${X2(reg(e))} ${d === "R" ? "read" : d === "W" ? "write" : "op?"} ${hex(e.value, 16)}  ST 0${st} OP ${o >> 1}${o & 1} TA ${ta >> 1}${ta & 1} pre ${preamble(e)}`;
    const type = d === "R" ? "Read" : d === "W" ? "Write" : "Frame";
    return { type, data, label: `${X2(phy(e))}:${dc ? d : "?"}${X2(reg(e))}` };
  }

  return { Kind, FrameBits, PreambleBits, Read, Write, C45Address, C45Write, C45ReadIncrement, C45Read, options,
    whole, phy, reg, op, startBits, turnaround, preamble, clause45, direction, deviceDrives, decode, text };
})();
