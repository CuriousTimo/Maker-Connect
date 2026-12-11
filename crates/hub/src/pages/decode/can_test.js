// zoyi_gui's `tests/decode_can_test.cpp` (`cfb0c0d`, MIT), test by test, for check.js.
// CAN / CAN FD decoder on synthetic bus signals: fields, then the CRC (a reference written below, checked against
// published values), then bit stuffing, then bit timing at a non-integer number of samples per bit. Recessive = high.
{
  const { Result, digitize, FramingError, Nack, Partial, CheckError, StuffError, NotChecked } = DEC;
  const K = CAN.Kind, A = CAN.Aux;

  // ---- Reference CRC: a plain shift register, polynomial from its terms ----
  const polyOf = (exps) => exps.reduce((p, x) => (p | (1 << x)) >>> 0, 0);
  const P15 = polyOf([14, 10, 8, 7, 4, 3, 0]); // CAN 2.0 3.1.1
  const P17 = polyOf([16, 14, 13, 11, 6, 4, 3, 1, 0]); // CAN FD 1.0 3.2.1
  const P21 = polyOf([20, 13, 11, 7, 4, 3, 0]);
  function refCrc(bits, width, poly, init) {
    let reg = init;
    const top = 1 << (width - 1), mask = (1 << width) - 1;
    for (const b of bits) {
      const feedback = b !== ((reg & top) !== 0);
      reg = (reg << 1) & mask;
      if (feedback) reg ^= poly;
    }
    return reg >>> 0;
  }
  const bitsOf = (s) => { const v = []; for (const c of s) for (let i = 7; i >= 0; --i) v.push(!!((c.charCodeAt(0) >> i) & 1)); return v; };

  // ---- Frame builder ----
  const PN = 0, PD = 1, PBrs = 2, PDel = 3;
  const frame = (o) => Object.assign({ id: 0, ext: false, rtr: false, fd: false, brs: false, esi: false, dlc: 0, data: [], ack: true, crcXor: 0, countXor: 0 }, o);

  function build(f) {
    const out = { bits: [], crc: 0, stuffCount: 0, stuffAfterCrc: false, runAtDataEnd: 0, firstDataStuff: -1, crcFieldStart: 0 };
    const u = [];
    const put = (v, n, p) => { for (let i = n - 1; i >= 0; --i) u.push({ v: !!((v >>> i) & 1), p }); };
    let ph = PN;
    put(0, 1, PN); // SOF
    const rtr = f.rtr && !f.fd ? 1 : 0;
    if (!f.ext) { put(f.id, 11, PN); put(rtr, 1, PN); put(0, 1, PN); }
    else { put(f.id >>> 18, 11, PN); put(1, 1, PN); put(1, 1, PN); put(f.id & 0x3FFFF, 18, PN); put(rtr, 1, PN); }
    if (f.fd) {
      put(1, 1, PN); put(0, 1, PN); // FDF, res
      put(f.brs ? 1 : 0, 1, f.brs ? PBrs : PN);
      ph = f.brs ? PD : PN;
      put(f.esi ? 1 : 0, 1, ph);
    } else {
      put(0, 1, PN);
      if (f.ext) put(0, 1, PN); // r0
    }
    put(f.dlc, 4, ph);
    const dataStart = u.length;
    for (const b of f.data) put(b, 8, ph);
    const dataEnd = u.length;
    if (!f.fd) {
      out.crc = refCrc(u.map((b) => b.v), 15, P15, 0);
      put((out.crc ^ f.crcXor) >>> 0, 15, PN);
    }
    // Dynamic stuffing: classical to the CRC's end, FD to the data's end.
    let run = 0, prev = true;
    for (let i = 0; i < u.length; ++i) {
      out.bits.push(u[i]);
      run = (run && u[i].v === prev) ? run + 1 : 1;
      prev = u[i].v;
      const last = i + 1 === u.length;
      if (run === 5 && !(f.fd && last)) {
        const sp = (u[i].p === PBrs || u[i].p === PD) ? PD : PN;
        if (i + 1 >= dataStart && i + 1 < dataEnd && out.firstDataStuff < 0) out.firstDataStuff = out.bits.length;
        out.bits.push({ v: !prev, p: sp });
        ++out.stuffCount;
        prev = !prev;
        run = 1;
        if (last) out.stuffAfterCrc = true;
      }
    }
    out.runAtDataEnd = run;
    if (f.fd) {
      const c = out.stuffCount % 8;
      const gray = c ^ (c >> 1);
      const parity = ((gray >> 2) ^ (gray >> 1) ^ gray) & 1;
      const field = ((gray << 1) | parity) ^ f.countXor;
      const cover = out.bits.map((b) => b.v);
      for (let i = 3; i >= 0; --i) cover.push(!!((field >> i) & 1));
      const width = f.data.length > 16 ? 21 : 17;
      out.crc = refCrc(cover, width, width === 21 ? P21 : P17, 1 << (width - 1));
      const crc = (out.crc ^ f.crcXor) >>> 0;
      const crcField = [];
      for (let i = 3; i >= 0; --i) crcField.push(!!((field >> i) & 1));
      for (let i = width - 1; i >= 0; --i) crcField.push(!!((crc >>> i) & 1));
      out.crcFieldStart = out.bits.length;
      const cp = f.brs ? PD : PN;
      for (let i = 0; i < crcField.length; ++i) {
        if (i % 4 === 0) { out.bits.push({ v: !prev, p: cp }); prev = !prev; } // fixed stuff bit
        out.bits.push({ v: crcField[i], p: cp });
        prev = crcField[i];
      }
    }
    out.bits.push({ v: true, p: f.brs ? PDel : PN }); // CRC delimiter
    out.bits.push({ v: !f.ack, p: PN }); // ACK slot
    out.bits.push({ v: true, p: PN }); // ACK delimiter
    for (let i = 0; i < 7; ++i) out.bits.push({ v: true, p: PN }); // EOF
    return out;
  }

  // The bus: bits to a Signal with the bit timing of the given rates.
  class Bus {
    constructor(nominal, data, spNominal = 0.875, spData = 0.75) { this.s = new Signal(); this.tn = 1 / nominal; this.td = 1 / data; this.spn = spNominal; this.spd = spData; }
    dur(p) {
      switch (p) {
        case PD: return this.td;
        case PBrs: return this.spn * this.tn + (1 - this.spd) * this.td;
        case PDel: return this.spd * this.td + (1 - this.spn) * this.tn;
        default: return this.tn;
      }
    }
    bits(b, n = Infinity) { for (let i = 0; i < b.length && i < n; ++i) this.s.hold(b[i].v, this.dur(b[i].p)); }
    idle(n) { this.s.hold(true, n * this.tn); }
    dominant(n) { this.s.hold(false, n * this.tn); }
    frame(f, ifs = 3) { this.bits(build(f).bits); this.idle(ifs); }
    errorFrame() { this.dominant(6); this.idle(11); } // error flag, delimiter (8) and intermission (3)
  }

  const DtClassic = 1 / 4.3e6; // 8.6 samples a bit at 500 kbit/s
  const DtFd = 1 / 13.7e6; // 27.4 a nominal bit, 6.85 a 2 Mbit/s data bit

  const run = (bus, dt, total = -1, o = {}) => { const r = new Result(); CAN.decode(digital(bus.s, dt, total), dt, o, r); return r; };
  const sameBytes = (p, d) => p && p.length === d.length && p.every((x, i) => x === d[i]);

  function expectFrame(r, i, f, flags = 0) {
    CHECK(i < r.events.length, `event ${i} missing`);
    if (i >= r.events.length) return;
    const e = r.events[i], b = build(f);
    CHECK(e.kind === K.Frame);
    CHECK_EQ(e.value, f.id, `event ${i} id`);
    CHECK_EQ(e.bits, f.ext ? 29 : 11);
    CHECK_EQ(e.flags, flags, `event ${i} flags`);
    CHECK_EQ(e.aux & A.DlcMask, f.dlc);
    CHECK_EQ((e.aux & A.Ide) !== 0, f.ext);
    CHECK_EQ((e.aux & A.Fdf) !== 0, f.fd);
    CHECK_EQ((e.aux & A.Brs) !== 0, f.brs);
    CHECK_EQ((e.aux & A.Esi) !== 0, f.esi);
    CHECK_EQ((e.aux & A.Rtr) !== 0, f.rtr && !f.fd);
    CHECK(e.aux & A.DlcValid);
    CHECK_EQ(e.count, f.data.length);
    if (e.count === f.data.length && e.count) CHECK(sameBytes(r.payload(e), f.data));
    CHECK_EQ(e.check, (b.crc ^ f.crcXor) >>> 0, `event ${i} check`);
    CHECK_EQ(e.checkCalc, b.crc, `event ${i} checkCalc`);
    if (f.fd) {
      CHECK(e.aux & A.StuffValid);
      CHECK_EQ((e.aux >>> A.StuffCalcShift) & 7, b.stuffCount % 8);
      CHECK_EQ((e.aux & A.Crc21) !== 0, f.data.length > 16);
      CHECK_EQ((e.aux & A.Crc17) !== 0, f.data.length <= 16);
    }
  }

  const seq = (n, seed) => Array.from({ length: n }, (_, i) => (seed + i * 37) & 255);
  const classic = (id, data, ext = false) => frame({ id, ext, dlc: data.length, data });
  const fdLen = [0, 1, 2, 3, 4, 5, 6, 7, 8, 12, 16, 20, 24, 32, 48, 64];
  const fdDlc = (n) => fdLen.indexOf(n);
  const fd = (id, data, brs, ext = false) => frame({ id, ext, fd: true, brs, dlc: fdDlc(data.length), data });

  // The signal from `from` seconds on, shifted to start at 0.
  function crop(s, from) {
    const c = new Signal();
    let prevEnd = 0;
    for (const seg of s.segs) {
      if (seg[0] > from) c.hold(seg[1], seg[0] - Math.max(prevEnd, from));
      prevEnd = seg[0];
    }
    return c;
  }

  TEST("can_reference_crc", () => {
    // Check values for "123456789" from the CRC RevEng catalogue (CRC-15/CAN, CRC-17/CAN-FD, CRC-21/CAN-FD, init 0).
    const v = bitsOf("123456789");
    CHECK_EQ(refCrc(v, 15, P15, 0), 0x059E);
    CHECK_EQ(refCrc(v, 17, P17, 0), 0x04F03);
    CHECK_EQ(refCrc(v, 21, P21, 0), 0x0ED841);
    CHECK_EQ(P15, 0x4599); CHECK_EQ(P17, 0x1685B); CHECK_EQ(P21, 0x102899);
  });

  TEST("can_published_frame", () => {
    // Wikimedia Commons, File:CAN-Bus-frame_in_base_format_without_stuffbits.svg: ID 0x014, DLC 1, data 0x01, CRC 0x7753.
    const f = classic(0x014, [0x01]);
    CHECK_EQ(build(f).crc, 0x7753);
    const bus = new Bus(500e3, 2e6);
    bus.idle(12); bus.frame(f); bus.idle(5);
    const r = run(bus, DtClassic);
    CHECK_EQ(r.events.length, 1);
    expectFrame(r, 0, f);
    CHECK(r.events.length && r.events[0].check === 0x7753 && r.events[0].checkCalc === 0x7753);
    CHECK(r.notes.length === 0);
  });

  TEST("can_classic_standard", () => {
    const f = classic(0x123, [0x01, 0x02, 0x03]);
    const bus = new Bus(500e3, 2e6);
    bus.idle(12); bus.frame(f); bus.idle(5);
    const r = run(bus, DtClassic);
    CHECK_EQ(r.events.length, 1);
    expectFrame(r, 0, f);
    CHECK(r.notes.length === 0);
    CHECK_STR(r.protocol, "CAN");
    if (r.events.length) {
      const t = r.textOf(r.events[0]);
      CHECK_STR(t.type, "Frame");
      CHECK_STR(t.data, "ID 0x123 [3] 01 02 03");
      CHECK_STR(t.label, "123");
      CHECK_EQ(r.events[0].start, 104); // SOF 12 bits in: 24 us = sample 103.2
      const endT = (12 + build(f).bits.length) / 500e3;
      CHECK(Math.abs(r.events[0].end * DtClassic - endT) < 1.5 * DtClassic);
    }
  });

  TEST("can_classic_extended", () => {
    const f = classic(0x1ABCDEF0, seq(8, 0x10), true);
    const bus = new Bus(500e3, 2e6);
    bus.idle(12); bus.frame(f); bus.idle(5);
    const r = run(bus, DtClassic);
    CHECK_EQ(r.events.length, 1);
    expectFrame(r, 0, f);
    if (r.events.length) {
      const t = r.textOf(r.events[0]);
      CHECK_STR(t.data, "ID 0x1ABCDEF0 x [8] 10 35 5A 7F A4 C9 EE 13");
      CHECK_STR(t.label, "1ABCDEF0");
    }
  });

  TEST("can_remote_frames", () => {
    const a = classic(0x7FF, []); a.rtr = true; a.dlc = 2; // a remote frame asks for 2 bytes and carries none
    const b = classic(0x00012345, [], true); b.rtr = true; b.dlc = 8;
    const bus = new Bus(500e3, 2e6);
    bus.idle(12); bus.frame(a); bus.frame(b); bus.idle(5);
    const r = run(bus, DtClassic);
    CHECK_EQ(r.events.length, 2);
    expectFrame(r, 0, a); expectFrame(r, 1, b);
    if (r.events.length === 2) {
      CHECK_STR(r.textOf(r.events[0]).data, "ID 0x7FF RTR [2]");
      CHECK_STR(r.textOf(r.events[1]).data, "ID 0x00012345 x RTR [8]");
    }
  });

  TEST("can_data_0_and_8_bytes", () => {
    const a = classic(0x000, []);
    const b = classic(0x7FF, [0xFF, 0xFF, 0xFF, 0xFF, 0x00, 0x00, 0x00, 0x00]);
    const c = classic(0x555, [0xAA]); c.dlc = 15; c.data = seq(8, 1); // classical DLC 9-15 means 8 bytes
    const bus = new Bus(500e3, 2e6);
    bus.idle(12); bus.frame(a); bus.frame(b); bus.frame(c); bus.idle(5);
    const r = run(bus, DtClassic);
    CHECK_EQ(r.events.length, 3);
    expectFrame(r, 0, a); expectFrame(r, 1, b); expectFrame(r, 2, c);
    if (r.events.length === 3) {
      CHECK_STR(r.textOf(r.events[0]).data, "ID 0x000 [0]");
      CHECK_STR(r.textOf(r.events[2]).data, "ID 0x555 [8] 01 26 4B 70 95 BA DF 04");
    }
  });

  TEST("can_fd_frames", () => {
    const frames = [
      fd(0x123, seq(12, 3), false), fd(0x123, seq(12, 3), true), fd(0x456, seq(64, 9), false), fd(0x456, seq(64, 9), true),
      fd(0x0AB, seq(20, 0), true), fd(0x1ABCDEF0, seq(12, 0x40), true, true), fd(0x001, [], true), fd(0x002, seq(16, 0xF0), true),
    ];
    frames[5].esi = true;
    const bus = new Bus(500e3, 2e6);
    bus.idle(12);
    for (const f of frames) bus.frame(f);
    bus.idle(5);
    const r = run(bus, DtFd);
    CHECK_EQ(r.events.length, frames.length);
    frames.forEach((f, i) => expectFrame(r, i, f));
    CHECK(r.notes.length === 0);
    if (r.events.length === frames.length) {
      CHECK_STR(r.textOf(r.events[5]).data, "ID 0x1ABCDEF0 x FD BRS ESI [12] 40 65 8A AF D4 F9 1E 43 68 8D B2 D7");
      CHECK_STR(r.textOf(r.events[0]).data, "ID 0x123 FD [12] 03 28 4D 72 97 BC E1 06 2B 50 75 9A");
    }
  });

  TEST("can_fd_data_ends_in_five_equal_bits", () => {
    // Only the fixed stuff bit follows, and it is not counted in the stuff count.
    const bus = new Bus(500e3, 2e6);
    bus.idle(12);
    const found = [];
    for (let v = 0; v < 256 && found.length < 3; ++v) {
      const f = fd(0x321 + found.length, [0x5A, v], (v & 1) !== 0);
      if (build(f).runAtDataEnd === 5) { found.push(f); bus.frame(f); }
    }
    found.push(fd(0x330, [0x00], false));
    found.push(fd(0x331, [0xFF, 0xFF], true));
    bus.frame(found[found.length - 2]);
    bus.frame(found[found.length - 1]);
    bus.idle(5);
    CHECK(found.length >= 3);
    const r = run(bus, DtFd);
    CHECK_EQ(r.events.length, found.length);
    found.forEach((f, i) => expectFrame(r, i, f));
  });

  TEST("can_classic_stuff_bit_after_crc", () => {
    let f, got = false;
    for (let v = 0; v < 65536 && !got; ++v) { f = classic(0x2A5, [v & 255, (v >> 8) & 255]); got = build(f).stuffAfterCrc; }
    CHECK(got);
    const bus = new Bus(500e3, 2e6);
    bus.idle(12); bus.frame(f); bus.frame(classic(0x100, [0x42])); bus.idle(5);
    const r = run(bus, DtClassic);
    CHECK_EQ(r.events.length, 2);
    expectFrame(r, 0, f);
    expectFrame(r, 1, classic(0x100, [0x42]));
  });

  TEST("can_crc_error", () => {
    const bad = classic(0x0F0, [0xDE, 0xAD]); bad.crcXor = 0x0010;
    const fdBad = fd(0x0F1, seq(24, 5), true); fdBad.crcXor = 0x1;
    const good = classic(0x0F2, [0xBE, 0xEF]);
    const bus = new Bus(500e3, 2e6);
    bus.idle(12);
    // Receivers start their error flag after the ACK delimiter (first EOF bit).
    const b1 = build(bad).bits; bus.bits(b1, b1.length - 7); bus.errorFrame();
    const b2 = build(fdBad).bits; bus.bits(b2, b2.length - 7); bus.errorFrame();
    bus.frame(good); bus.idle(5);
    const r = run(bus, DtFd);
    CHECK_EQ(r.events.length, 5);
    expectFrame(r, 0, bad, CheckError);
    CHECK(r.events.length > 1 && r.events[1].kind === K.ErrorFrame);
    CHECK(r.events.length > 1 && r.events[1].value === 6);
    expectFrame(r, 2, fdBad, CheckError);
    CHECK(r.events.length > 3 && r.events[3].kind === K.ErrorFrame);
    expectFrame(r, 4, good);
    if (r.events.length === 5) CHECK_STR(r.textOf(r.events[1]).type, "Error frame");
  });

  TEST("can_fd_stuff_count_error", () => {
    const f = fd(0x77, seq(8, 0), true); f.countXor = 0xA; // two Gray bits wrong, parity still even
    const g = fd(0x78, seq(8, 0), true); g.countXor = 0x1; // parity only
    const bus = new Bus(500e3, 2e6);
    bus.idle(12);
    let b = build(f).bits; bus.bits(b, b.length - 7); bus.errorFrame();
    b = build(g).bits; bus.bits(b, b.length - 7); bus.errorFrame();
    bus.idle(2);
    const r = run(bus, DtFd);
    CHECK_EQ(r.events.length, 4);
    if (r.events.length === 4) {
      CHECK_EQ(r.events[0].flags, CheckError);
      CHECK_EQ(r.events[0].check, r.events[0].checkCalc);
      CHECK_EQ(r.events[2].flags, CheckError);
      CHECK(r.events[2].aux & A.StuffParity);
      CHECK(!(r.events[0].aux & A.StuffParity));
    }
  });

  TEST("can_stuff_error", () => {
    const f = classic(0x3C3, [0x00, 0x00, 0x11]);
    const g = fd(0x3C4, [0xFF, 0xFF, 0x00, 0x00], true);
    const next = classic(0x3C5, [0x99]);
    const bus = new Bus(500e3, 2e6);
    bus.idle(12);
    for (const x of [f, g]) {
      const b = build(x);
      CHECK(b.firstDataStuff > 0);
      const j = b.firstDataStuff;
      b.bits[j] = { ...b.bits[j], v: !b.bits[j].v }; // the stuff bit sent with the wrong level
      bus.bits(b.bits, j + 1);
      bus.errorFrame();
    }
    bus.frame(next); bus.idle(5);
    const r = run(bus, DtFd);
    CHECK_EQ(r.events.length, 5);
    if (r.events.length === 5) {
      CHECK(r.events[0].kind === K.Frame);
      CHECK_EQ(r.events[0].flags, StuffError | NotChecked);
      CHECK_EQ(r.events[0].value, 0x3C3);
      CHECK_EQ(r.events[0].count, 0);
      CHECK(r.events[1].kind === K.ErrorFrame);
      CHECK_EQ(r.events[2].flags, StuffError | NotChecked);
      CHECK_EQ(r.events[2].value, 0x3C4);
      CHECK(r.events[2].aux & A.Brs);
      CHECK(r.events[3].kind === K.ErrorFrame);
    }
    expectFrame(r, 4, next);
  });

  TEST("can_nack", () => {
    const f = classic(0x055, [0x01]); f.ack = false;
    const g = fd(0x056, seq(12, 7), true); g.ack = false;
    const bus = new Bus(500e3, 2e6);
    bus.idle(12);
    let b = build(f).bits; bus.bits(b, b.length - 8); bus.errorFrame(); // up to the ACK slot
    f.ack = true; bus.frame(f);
    b = build(g).bits; bus.bits(b, b.length - 8); bus.errorFrame();
    bus.idle(2);
    const r = run(bus, DtFd);
    CHECK_EQ(r.events.length, 5);
    f.ack = false;
    expectFrame(r, 0, f, Nack);
    CHECK(r.events.length > 1 && r.events[1].kind === K.ErrorFrame);
    CHECK(r.events.length > 1 && r.events[1].value === 6);
    CHECK(r.events.length > 1 && r.events[1].start === r.events[0].end);
    f.ack = true;
    expectFrame(r, 2, f);
    expectFrame(r, 3, g, Nack);
    CHECK(r.events.length > 4 && r.events[4].kind === K.ErrorFrame && r.events[4].value === 6);
    {
      // A dominant ACK delimiter that is not a flag is a form error of the frame.
      const x = classic(0x058, [0x03]); x.ack = false;
      const one = new Bus(500e3, 2e6);
      one.idle(12);
      const xb = build(x).bits;
      xb[xb.length - 8] = { ...xb[xb.length - 8], v: false }; // the ACK delimiter
      one.bits(xb); one.idle(14);
      const r1 = run(one, DtClassic);
      CHECK_EQ(r1.events.length, 1);
      if (r1.events.length === 1) CHECK_EQ(r1.events[0].flags, Nack | FramingError);
    }
    // No error flag at all after a missing ACK (a lone node on a bench).
    const h = classic(0x057, [0x02]); h.ack = false;
    const lone = new Bus(500e3, 2e6);
    lone.idle(12); lone.frame(h); lone.idle(5);
    const r2 = run(lone, DtClassic);
    CHECK_EQ(r2.events.length, 1);
    expectFrame(r2, 0, h, Nack);
  });

  TEST("can_partial", () => {
    const a = classic(0x101, [0x11]);
    const b = classic(0x102, [0x21, 0x22, 0x23, 0x24]);
    const bus = new Bus(500e3, 2e6);
    bus.idle(12); bus.frame(a);
    const bStart = bus.s.t;
    bus.frame(b);
    const total = bStart + (19 + 20 + 0.3) / 500e3;
    const r = run(bus, DtClassic, total);
    CHECK_EQ(r.events.length, 2);
    expectFrame(r, 0, a);
    if (r.events.length === 2) {
      const e = r.events[1];
      CHECK_EQ(e.flags, Partial | NotChecked);
      CHECK_EQ(e.value, 0x102);
      CHECK_EQ(e.bits, 11);
      CHECK(e.aux & A.DlcValid);
      CHECK_EQ(e.count, 2);
      CHECK_EQ(e.end, Math.trunc(total / DtClassic));
      CHECK_STR(r.textOf(e).data, "ID 0x102 [4] 21 22");
    }
    // Cut inside the ID: no ID.
    const r2 = run(bus, DtClassic, bStart + 6.5 / 500e3);
    CHECK_EQ(r2.events.length, 2);
    if (r2.events.length === 2) {
      CHECK_EQ(r2.events[1].bits, 0);
      CHECK_EQ(r2.events[1].flags, Partial | NotChecked);
      CHECK_STR(r2.textOf(r2.events[1]).label, "?");
    }
  });

  TEST("can_record_starts_mid_frame", () => {
    const a = fd(0x2AA, seq(16, 0x31), true);
    const b = classic(0x155, [0x00, 0x0F, 0xF0]);
    const c = classic(0x156, [0x01]);
    const bus = new Bus(500e3, 2e6);
    bus.idle(12); bus.frame(a);
    const bAt = bus.s.t;
    bus.frame(b); bus.frame(c); bus.idle(5);
    let bad = 0, steps = 0;
    for (let from = 12.2 / 500e3; from < bAt; from += 0.23 / 500e3, ++steps) {
      const r = new Result();
      CAN.decode(digital(crop(bus.s, from), DtFd), DtFd, {}, r);
      const ok = r.events.length === 2 && r.events[0].value === 0x155 && r.events[0].flags === 0 && r.events[1].value === 0x156 && r.events[1].flags === 0;
      if (!ok) { ++bad; if (bad < 4) console.log(`  crop at ${(from * 500e3).toFixed(2)} bits: ${r.events.length} events`); }
    }
    CHECK(steps > 300);
    CHECK_EQ(bad, 0);
    // Cropped inside the data phase: a note says so.
    const r = new Result();
    CAN.decode(digital(crop(bus.s, 12.2 / 500e3 + 30 / 500e3), DtFd), DtFd, {}, r);
    CHECK_EQ(r.notes.length, 1);
  });

  TEST("can_beyond_512_frames", () => {
    // 600 frames back to back, mixed formats, the transmitter's clock 0.4 % slow.
    const bus = new Bus(500e3 / 1.004, 2e6 / 1.004);
    const frames = [];
    for (let i = 0; i < 600; ++i) {
      const kind = i % 4;
      let f;
      if (kind === 0) f = classic((i * 13) & 0x7FF, seq(i % 9, i));
      else if (kind === 1) f = classic((i * 7919) & 0x1FFFFFFF, seq(8, i * 3), true);
      else if (kind === 2) f = fd(i & 0x7FF, seq(64, i), true);
      else f = fd((i * 31) & 0x1FFFFFFF, seq(i % 2 ? 12 : 20, i), i % 3 !== 0, true);
      frames.push(f);
    }
    bus.idle(12);
    for (const f of frames) bus.frame(f);
    bus.idle(5);
    const r = run(bus, DtFd);
    CHECK_EQ(r.events.length, 600);
    let wrong = 0;
    for (let i = 0; i < r.events.length && i < frames.length; ++i) {
      const e = r.events[i], f = frames[i];
      wrong += e.value !== f.id || e.flags !== 0 || e.count !== f.data.length || (e.count && !sameBytes(r.payload(e), f.data)) ? 1 : 0;
    }
    CHECK_EQ(wrong, 0);
    CHECK(r.notes.length === 0);
  });

  TEST("can_overload_frame", () => {
    const a = classic(0x010, [0x01]);
    const b = classic(0x011, [0x02]);
    const bus = new Bus(500e3, 2e6);
    bus.idle(12);
    bus.bits(build(a).bits);
    bus.idle(1); // first intermission bit
    bus.dominant(6); // an overload flag in the second
    bus.idle(8 + 3);
    bus.frame(b); bus.idle(5);
    const r = run(bus, DtClassic);
    CHECK_EQ(r.events.length, 3);
    expectFrame(r, 0, a);
    CHECK(r.events.length > 1 && r.events[1].kind === K.Overload);
    expectFrame(r, 2, b);
    if (r.events.length === 3) CHECK_STR(r.textOf(r.events[1]).label, "OVL");
  });

  TEST("can_sample_rate", () => {
    const f = classic(0x123, [0x01, 0x02]);
    const bus = new Bus(500e3, 2e6);
    bus.idle(12); bus.frame(f); bus.idle(5);
    const r1 = run(bus, 1 / 1.5e6); // 3 samples a bit: a note, nothing decoded
    CHECK_EQ(r1.events.length, 0);
    CHECK_EQ(r1.notes.length, 1);
    const r2 = run(bus, 1 / 2.65e6); // 5.3 samples a bit: a note, still decoded
    CHECK_EQ(r2.notes.length, 1);
    CHECK_EQ(r2.events.length, 1);
    expectFrame(r2, 0, f);
    const r3 = run(bus, 1 / 5e6); // classical bus: no FD note
    CHECK(r3.notes.length === 0);
    const g = fd(0x124, seq(12, 1), true);
    const fdBus = new Bus(500e3, 2e6);
    fdBus.idle(12); fdBus.frame(g); fdBus.frame(f); fdBus.idle(5);
    const r4 = run(fdBus, 1 / 8.6e6);
    CHECK_EQ(r4.notes.length, 1);
    CHECK_EQ(r4.events.length, 2);
    expectFrame(r4, 0, g); expectFrame(r4, 1, f);
    const r5 = run(fdBus, 1 / 4.3e6);
    CHECK_EQ(r5.notes.length, 1);
    CHECK_EQ(r5.events.length, 2);
    if (r5.events.length === 2) {
      CHECK_EQ(r5.events[0].flags, NotChecked);
      CHECK_EQ(r5.events[0].value, 0x124);
      CHECK(!(r5.events[0].aux & A.DlcValid));
    }
    expectFrame(r5, 1, f);
  });

  TEST("can_options_rates", () => {
    const o = { bitrate: 125e3, samplePoint: 750, dataBitrate: 5e6, dataSamplePoint: 800 };
    const bus = new Bus(125e3, 5e6, 0.75, 0.8);
    const a = fd(0x5A5, seq(48, 2), true);
    const b = classic(0x1FFFFFFF, seq(5, 200), true);
    bus.idle(12); bus.frame(a); bus.frame(b); bus.idle(5);
    const dt = 1 / 31.3e6; // 250 a nominal bit, 6.26 a data bit
    const r = new Result();
    CAN.decode(digital(bus.s, dt), dt, o, r);
    CHECK_EQ(r.events.length, 2);
    expectFrame(r, 0, a); expectFrame(r, 1, b);
    CHECK(r.notes.length === 0);
  });

  TEST("can_fd_sample_point_mismatch", () => {
    const bus = new Bus(500e3, 2e6, 0.80, 0.70);
    const frames = [];
    for (let i = 0; i < 8; ++i) {
      const f = fd(0x300 + i, seq(i % 2 ? 12 : 64, i), true, i % 3 === 0);
      f.esi = !!(i & 2);
      frames.push(f);
    }
    bus.idle(12);
    for (const f of frames) bus.frame(f);
    bus.idle(5);
    const r = run(bus, DtFd);
    CHECK_EQ(r.events.length, frames.length);
    frames.forEach((f, i) => expectFrame(r, i, f));
  });

  TEST("can_fd_fixed_stuff_bit_error", () => {
    const f = fd(0x0C0, seq(8, 3), true);
    const b = build(f);
    const j = b.crcFieldStart + 5; // the fixed stuff bit after the stuff count
    b.bits[j] = { ...b.bits[j], v: !b.bits[j].v };
    const bus = new Bus(500e3, 2e6);
    bus.idle(12); bus.bits(b.bits, j + 1); bus.errorFrame();
    bus.frame(classic(0x0C1, [0x01])); bus.idle(2);
    const r = run(bus, DtFd);
    CHECK_EQ(r.events.length, 3);
    if (r.events.length === 3) {
      CHECK_EQ(r.events[0].flags, FramingError | NotChecked);
      CHECK_EQ(r.events[0].count, 8);
      CHECK(r.events[1].kind === K.ErrorFrame);
    }
    expectFrame(r, 2, classic(0x0C1, [0x01]));
  });

  TEST("can_short_lead_in", () => {
    const a = classic(0x061, [0x10, 0x20]); a.ack = false;
    const b = fd(0x062, seq(12, 4), true);
    const bus = new Bus(500e3, 2e6);
    bus.idle(3); bus.frame(a, 11); bus.idle(3); bus.frame(b); bus.idle(2);
    const r = run(bus, DtFd);
    CHECK_EQ(r.events.length, 2);
    expectFrame(r, 0, a, Nack); expectFrame(r, 1, b);
    CHECK(r.notes.length === 0);
    const bus2 = new Bus(500e3, 2e6);
    bus2.idle(2); bus2.frame(b);
    const r2 = run(bus2, DtFd);
    CHECK_EQ(r2.events.length, 1);
    expectFrame(r2, 0, b);
  });

  TEST("can_reference_matches_real_frames", () => {
    // The CRC fields and stuff counts of real ISO CAN FD frames read off a bus (ID 0x42, data 00 01 02 ...).
    const real = [
      [false, false, 8, 0x0B59A, 2], [false, true, 8, 0x1B77F, 2], [true, false, 8, 0x02D8B, 5],
      [true, true, 8, 0x12F6E, 5], [false, false, 64, 0x1BAD13, 2], [false, true, 64, 0x155D3B, 2],
      [true, false, 64, 0x1BC76F, 5], [true, true, 64, 0x153747, 5],
    ];
    for (const [ext, brs, bytes, crc, stuffCount] of real) {
      const b = build(fd(0x42, Array.from({ length: bytes }, (_, i) => i), brs, ext));
      CHECK_EQ(b.crc, crc);
      CHECK_EQ(b.stuffCount % 8, stuffCount);
    }
  });

  TEST("can_fd_switch_point_unknown_esi_recessive", () => {
    const cases = [[2e6, 0.75, 0.80], [2e6, 0.75, 0.60], [2e6, 0.80, 0.60], [5e6, 0.75, 0.80], [5e6, 0.80, 0.70], [5e6, 0.70, 0.75], [2e6, 0.90, 0.60]];
    for (const [data, spn, spd] of cases) {
      for (const lead of [12.0, 12.3, 12.7]) {
        const bus = new Bus(500e3, data, spn, spd);
        const frames = [];
        for (let i = 0; i < 6; ++i) {
          const f = fd(0x470 + i, seq(i % 2 ? 3 : 20, 0xEF + i * 29), true, i === 4);
          f.esi = true;
          frames.push(f);
        }
        bus.idle(lead);
        for (const f of frames) bus.frame(f);
        bus.idle(5);
        const dt = 1 / (data * 6.85);
        const r = run(bus, dt, -1, { dataBitrate: data });
        CHECK_EQ(r.events.length, frames.length);
        if (r.events.length !== frames.length) console.log(`  data ${(data / 1e6).toFixed(0)} M, bus sample points ${spn.toFixed(2)}/${spd.toFixed(2)}, lead ${lead.toFixed(1)}`);
        frames.forEach((f, i) => expectFrame(r, i, f));
      }
    }
    // The frame named in the review: 500k/2M, 75 % / 60 %, ID 0x476, EF BD E6.
    const f = fd(0x476, [0xEF, 0xBD, 0xE6], true);
    f.esi = true;
    const bus = new Bus(500e3, 2e6, 0.75, 0.60);
    bus.idle(12); bus.frame(f); bus.idle(6);
    const r = run(bus, 1 / (500e3 * 20));
    CHECK_EQ(r.events.length, 1);
    expectFrame(r, 0, f);
  });

  TEST("can_sof_after_error_delimiter", () => {
    const f = classic(0x3C3, [0x00, 0x00, 0x11]);
    const next = classic(0x3C5, [0x99]);
    const b = build(f);
    CHECK(b.firstDataStuff > 0);
    const j = b.firstDataStuff;
    b.bits[j] = { ...b.bits[j], v: !b.bits[j].v }; // a stuff error, then the error flag
    {
      const bus = new Bus(500e3, 2e6);
      bus.idle(12); bus.bits(b.bits, j + 1); bus.dominant(6); bus.idle(10); bus.frame(next); bus.idle(5);
      const r = run(bus, DtClassic);
      CHECK_EQ(r.events.length, 3);
      if (r.events.length === 3) {
        CHECK_EQ(r.events[0].flags, StuffError | NotChecked);
        CHECK(r.events[1].kind === K.ErrorFrame);
      }
      expectFrame(r, 2, next);
    }
    {
      const bus = new Bus(500e3, 2e6);
      bus.idle(12); bus.bits(b.bits, j + 1); bus.dominant(6); bus.idle(9);
      bus.dominant(6); // an overload flag from the second intermission bit
      bus.idle(11); bus.frame(next); bus.idle(5);
      const r = run(bus, DtClassic);
      CHECK_EQ(r.events.length, 4);
      if (r.events.length === 4) {
        CHECK_EQ(r.events[0].flags, StuffError | NotChecked);
        CHECK(r.events[1].kind === K.ErrorFrame);
        CHECK(r.events[2].kind === K.ErrorFrame);
        CHECK_EQ(r.events[2].value, 6);
      }
      expectFrame(r, 3, next);
    }
  });

  TEST("can_fd_ack_two_bits", () => {
    const next = classic(0x124, [0x01]);
    for (const isFd of [true, false]) {
      const f = isFd ? fd(0x321, seq(8, 3), true) : classic(0x321, seq(8, 3));
      const bus = new Bus(500e3, 2e6);
      bus.idle(12);
      const b = build(f).bits;
      bus.bits(b, b.length - 8); // up to the ACK slot (dominant)
      bus.dominant(1); // its second bit
      bus.idle(1 + 7 + 3);
      bus.frame(next); bus.idle(5);
      const r = run(bus, DtFd);
      CHECK_EQ(r.events.length, 2);
      expectFrame(r, 0, f, isFd ? 0 : FramingError);
      expectFrame(r, 1, next);
    }
  });

  TEST("can_last_eof_bit_dominant", () => {
    const f = classic(0x123, [0xAA, 0x55]);
    const next = classic(0x124, [0x01]);
    const bus = new Bus(500e3, 2e6);
    bus.idle(12);
    const b = build(f).bits;
    bus.bits(b, b.length - 1); bus.dominant(6); bus.idle(8 + 3); bus.frame(next); bus.idle(5);
    const r = run(bus, DtClassic);
    CHECK_EQ(r.events.length, 3);
    expectFrame(r, 0, f);
    if (r.events.length === 3) {
      CHECK(r.events[1].kind === K.Overload);
      CHECK_EQ(r.events[1].value, 6);
      CHECK_EQ(r.events[1].start, r.events[0].end);
    }
    expectFrame(r, 2, next);
  });

  TEST("can_spike_of_one_sample", () => {
    for (const isFd of [false, true]) {
      const f = isFd ? fd(0x2AB, [0xF0, 0x0F, 0xFF, 0x12, 0x00, 0x81], true) : classic(0x2AB, [0xF0, 0x0F, 0xFF, 0x12]);
      const dt = isFd ? DtFd : DtClassic;
      const bus = new Bus(500e3, 2e6);
      bus.idle(12); bus.frame(f); bus.idle(5);
      const v = bus.s.sample(dt);
      const from = Math.trunc(11 / 500e3 / dt), to = v.length - Math.trunc(6 / 500e3 / dt);
      const tried = [0, 0], bad = [0, 0];
      const w = new Float32Array(v);
      for (let i = from; i < to; ++i) {
        const level = v[i] > 1.65 ? 1 : 0;
        let alone = true; // two samples of its own level on each side
        for (let k = i - 2; k <= i + 2; ++k) alone = alone && ((v[k] > 1.65 ? 1 : 0) === level);
        if (!alone) continue;
        w[i] = level ? 0 : 3.3;
        const r = new Result();
        CAN.decode(digitize(w, w.length, 1.65, 0.2), dt, {}, r);
        w[i] = v[i];
        ++tried[level];
        const ok = r.events.length === 1 && r.events[0].flags === 0 && r.events[0].value === f.id && r.events[0].count === f.data.length && sameBytes(r.payload(r.events[0]), f.data);
        bad[level] += ok ? 0 : 1;
      }
      CHECK(tried[0] > 100 && tried[1] > 100);
      CHECK_EQ(bad[1], 0); // a dominant spike in a recessive stretch
      CHECK_EQ(bad[0], 0); // a recessive spike in a dominant stretch
    }
  });
}
