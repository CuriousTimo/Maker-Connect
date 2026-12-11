// zoyi_gui's `tests/decode_lin_test.cpp` (`cfb0c0d`, MIT), test by test, for check.js.
// LIN decoder on synthetic bus signals built from the LIN 2.2A frame format. PIDs and checksums are computed here
// independently of decode_lin.js, and checked against fixed vectors.
{
  const { Result, digitize, hex, ParityError, FramingError, Partial, CheckError, TimingError, NoResponse, Note, NotChecked } = DEC;
  const K = LIN.Kind, C = LIN.Checksum;

  // PID from the parity equations as masks: P0 covers ID bits 0,1,2,4; P1 is the inverted parity of ID bits 1,3,4,5.
  function refPid(id) {
    const parity = (v) => { let p = 0; for (; v; v &= v - 1) p ^= 1; return p; };
    const p0 = parity(id & 0x17), p1 = 1 - parity(id & 0x3A);
    return ((id & 0x3F) | (p0 << 6) | (p1 << 7)) & 255;
  }
  // Sum in 16 bits, then fold the carries back in until it fits a byte; invert.
  function refSum(bytes) {
    let s = 0;
    for (const b of bytes) s += b;
    while (s > 0xFF) s = (s & 0xFF) + (s >> 8);
    return ~s & 255;
  }
  const classicOf = (d) => refSum(d);
  const enhancedOf = (pid, d) => refSum([pid, ...d]);

  class LinGen {
    constructor(baud) { this.s = new Signal(); this.bit = 1 / baud; }
    idle(bits) { this.s.hold(true, bits * this.bit); }
    ch(v, stopLow = false) {
      this.s.hold(false, this.bit);
      for (let k = 0; k < 8; ++k) this.s.hold(!!((v >> k) & 1), this.bit);
      this.s.hold(!stopLow, this.bit);
    }
    brk(bits = 13, delimiter = 1) { this.s.hold(false, bits * this.bit); this.s.hold(true, delimiter * this.bit); }
    header(pid, sync = 0x55) { this.brk(); this.ch(sync); this.ch(pid); }
    // A response: data bytes then the checksum, `space` bits of response space.
    response(d, chk, space = 1, interByte = 0) {
      this.idle(space);
      for (const b of d) { this.ch(b); if (interByte > 0) this.idle(interByte); }
      this.ch(chk);
    }
    frame(pid, d, chk) { this.header(pid); this.response(d, chk); this.idle(10); }
  }

  const payloadOf = (r, e) => r.payload(e) || [];
  const same = (a, b) => a.length === b.length && a.every((x, i) => x === b[i]);
  const kDt = 1 / 500e3; // 500 kS/s: 26.04 samples a bit at 19200
  const opts = (o = {}) => LIN.options(o);

  TEST("lin_pid_and_checksum_vectors", () => {
    CHECK_EQ(refPid(0x00), 0x80);
    CHECK_EQ(refPid(0x01), 0xC1);
    CHECK_EQ(refPid(0x10), 0x50);
    CHECK_EQ(refPid(0x3C), 0x3C);
    CHECK_EQ(refPid(0x3D), 0x7D);
    // Microchip online docs, section 18.4.2.2 "LIN/J2602", Table 18-17 "LIN Checksum Example".
    CHECK_EQ(refSum([0x4A, 0x55, 0x93, 0xE5]), 0xE6);
  });

  TEST("lin_valid_frames", () => {
    const g = new LinGen(19200);
    g.idle(20);
    const d1 = [0x01, 0x02, 0x03, 0x04], p1 = refPid(0x12);
    g.frame(p1, d1, enhancedOf(p1, d1));
    const d2 = [0x4A, 0x55, 0x93, 0xE5]; // the published classic vector as a frame (ID 0x20, classic)
    g.frame(refPid(0x20), d2, 0xE6);
    const d3 = [0xFF], p3 = refPid(0x01);
    g.frame(p3, d3, enhancedOf(p3, d3));
    const r = new Result();
    LIN.decode(digital(g.s, kDt), kDt, {}, r);
    CHECK_EQ(r.events.length, 9);
    CHECK(r.notes.length === 0);
    if (r.events.length !== 9) return;
    for (let f = 0; f < 3; ++f) {
      CHECK(r.events[3 * f].kind === K.Break);
      CHECK(r.events[3 * f + 1].kind === K.Sync);
      CHECK(r.events[3 * f + 2].kind === K.Frame);
      CHECK_EQ(r.events[3 * f].flags | r.events[3 * f + 1].flags | r.events[3 * f + 2].flags, 0);
      CHECK_EQ(r.events[3 * f + 1].value, 0x55);
      CHECK(r.events[3 * f + 1].aux > 19000 && r.events[3 * f + 1].aux < 19400);
      CHECK(r.events[3 * f].value >= 128 && r.events[3 * f].value <= 132); // 13.0 bits
    }
    const a = r.events[2];
    CHECK_EQ(a.value, 0x12);
    CHECK_EQ(a.aux, p1);
    CHECK(same(payloadOf(r, a), d1));
    CHECK_EQ(a.check, enhancedOf(p1, d1));
    CHECK_EQ(a.checkCalc, a.check);
    const t = r.textOf(a);
    CHECK_STR(t.type, "Frame");
    CHECK_STR(t.data, "ID 0x12 [4] 01 02 03 04 chk " + hex(enhancedOf(p1, d1), 8) + " enhanced");
    CHECK_STR(t.label, "ID 12");
    const b = r.events[5];
    CHECK_EQ(b.value, 0x20);
    CHECK_EQ(b.check, 0xE6);
    CHECK_EQ(b.checkCalc, 0xE6);
    CHECK_STR(r.textOf(b).data, "ID 0x20 [4] 4A 55 93 E5 chk 0xE6 classic");
    CHECK(same(payloadOf(r, r.events[8]), d3));
    CHECK(r.events[2].start > r.events[1].start && r.events[1].start > r.events[0].start);
    CHECK(r.events[0].end <= r.events[1].start);
    CHECK_STR(r.textOf(r.events[0]).label, "BRK");
    CHECK_STR(r.textOf(r.events[1]).label, "SYNC");
  });

  TEST("lin_checksum_models", () => {
    const d = [0x10, 0x20, 0x30], pid = refPid(0x05);
    const enh = enhancedOf(pid, d), cls = classicOf(d);
    CHECK(enh !== cls);
    const g = new LinGen(19200);
    g.idle(5);
    g.frame(pid, d, enh);
    g.frame(pid, d, cls);
    g.idle(200); // past the frame slot: the last frame is known to be complete
    for (let m = 0; m < 3; ++m) {
      const o = opts({ checksum: m === 0 ? C.Classic : m === 1 ? C.Enhanced : C.Auto });
      const r = new Result();
      LIN.decode(digital(g.s, kDt), kDt, o, r);
      CHECK_EQ(r.events.length, 6);
      if (r.events.length !== 6) continue;
      const e1 = r.events[2], e2 = r.events[5];
      CHECK_EQ(e1.flags, m === 0 ? CheckError : 0);
      CHECK_EQ(e2.flags, m === 1 ? CheckError : 0);
      CHECK_EQ(e1.checkCalc, m === 0 ? cls : enh);
      CHECK_EQ(e2.checkCalc, m === 1 ? enh : cls);
      if (m === 2) {
        CHECK(r.textOf(e1).data.includes(" enhanced"));
        CHECK(r.textOf(e2).data.includes(" classic"));
      }
    }
  });

  TEST("lin_diagnostic_ids_classic", () => {
    // IDs 60 and 61 always use the classic checksum and carry 8 bytes.
    const req = [0x7F, 0x06, 0xB2, 0x00, 0xFF, 0x7F, 0xFF, 0xFF];
    const rsp = [0x01, 0x06, 0xF2, 0xFF, 0x7F, 0x01, 0x02, 0x03];
    const g = new LinGen(19200);
    g.idle(5);
    g.frame(0x3C, req, classicOf(req));
    g.frame(0x7D, rsp, classicOf(rsp));
    g.frame(0x3C, req, enhancedOf(0x3C, req)); // wrong model for a diagnostic frame
    const r = new Result();
    LIN.decode(digital(g.s, kDt), kDt, opts({ checksum: C.Enhanced }), r);
    CHECK_EQ(r.events.length, 9);
    if (r.events.length !== 9) return;
    CHECK_EQ(r.events[2].value, 60);
    CHECK_EQ(r.events[2].flags, 0);
    CHECK(same(payloadOf(r, r.events[2]), req));
    CHECK_EQ(r.events[5].value, 61);
    CHECK_EQ(r.events[5].aux, 0x7D);
    CHECK_EQ(r.events[5].flags, 0);
    CHECK(r.textOf(r.events[5]).data.includes("classic"));
    CHECK_EQ(r.events[8].flags, CheckError);
    CHECK_EQ(r.events[8].checkCalc, classicOf(req));
  });

  TEST("lin_parity_and_checksum_errors", () => {
    const d = [0xAA, 0x55];
    const good = refPid(0x12), bad = good ^ 0x40, bad2 = good ^ 0x80; // P0, P1 flipped
    const g = new LinGen(19200);
    g.idle(5);
    g.frame(bad, d, enhancedOf(bad, d));
    g.frame(bad2, d, enhancedOf(bad2, d));
    g.frame(good, d, (enhancedOf(good, d) ^ 0x01) & 255); // checksum off by one bit
    g.header(good);
    g.response(d, enhancedOf(good, d));
    g.s.hold(false, 0.4 * g.bit); // part of the last stop bit low: still high at its middle
    g.idle(5);
    g.header(good);
    g.idle(1);
    g.ch(0xAA, true); // stop bit low
    g.idle(2);
    g.ch(0x55);
    g.ch(enhancedOf(good, d));
    g.idle(10);
    g.header(refPid(0x12), 0x54); // a sync that is not 0x55
    g.response(d, enhancedOf(good, d));
    g.idle(10);
    const r = new Result();
    LIN.decode(digital(g.s, kDt), kDt, {}, r);
    CHECK_EQ(r.events.length, 18);
    if (r.events.length !== 18) return;
    CHECK_EQ(r.events[2].flags, ParityError);
    CHECK_EQ(r.events[2].value, 0x12);
    CHECK_EQ(r.events[2].aux, bad);
    CHECK(r.textOf(r.events[2]).data.includes("(PID " + hex(bad, 8) + ")"));
    CHECK_EQ(r.events[5].flags, ParityError);
    CHECK_EQ(r.events[8].flags, CheckError);
    CHECK_EQ(r.events[8].check, enhancedOf(good, d) ^ 0x01);
    CHECK_EQ(r.events[8].checkCalc, enhancedOf(good, d));
    CHECK(r.textOf(r.events[8]).data.includes("expected " + hex(enhancedOf(good, d), 8)));
    CHECK_EQ(r.events[11].flags, 0);
    CHECK_EQ(r.events[14].flags, FramingError);
    CHECK(same(payloadOf(r, r.events[14]), d));
    CHECK(r.events[16].kind === K.Sync);
    CHECK_EQ(r.events[16].flags, FramingError);
    CHECK_EQ(r.events[16].value, 0x54);
    CHECK_EQ(r.events[17].flags, 0); // the rest read at the configured rate
  });

  TEST("lin_clock_off_nominal_uses_sync", () => {
    // Master and slave both 10% off the configured 19200: the sync measurement keeps every byte right.
    const d = [0x00, 0xFF, 0x81, 0x7E, 0x55, 0xAA, 0x0F, 0xF0];
    const pid = refPid(0x2A);
    for (const f of [0.9, 1.1]) {
      const g = new LinGen(19200 * f);
      g.idle(5);
      for (let i = 0; i < 3; ++i) g.frame(pid, d, enhancedOf(pid, d));
      const r = new Result();
      LIN.decode(digital(g.s, kDt), kDt, {}, r);
      CHECK_EQ(r.events.length, 9);
      for (const e of r.events) CHECK_EQ(e.flags, 0);
      if (r.events.length === 9) {
        CHECK(Math.abs(r.events[1].aux - 19200 * f) < 19200 * f * 0.01);
        CHECK_EQ(r.events[2].value, 0x2A);
        CHECK(same(payloadOf(r, r.events[2]), d));
      }
      CHECK(r.notes.length === 0);
    }
    // 20% slow: still read, but the sync gets a Note and the record a note.
    const d2 = [0x81, 0x7E, 0x33];
    const g = new LinGen(19200 * 0.8);
    g.idle(5);
    g.frame(pid, d2, enhancedOf(pid, d2));
    const r = new Result();
    LIN.decode(digital(g.s, kDt), kDt, {}, r);
    CHECK_EQ(r.events.length, 3);
    if (r.events.length === 3) {
      CHECK_EQ(r.events[1].flags, Note);
      CHECK_EQ(r.events[2].flags, 0);
    }
    CHECK_EQ(r.notes.length, 1);
  });

  TEST("lin_no_response_and_known_length", () => {
    const pid = refPid(0x08), d = [0x11, 0x22];
    const g = new LinGen(19200);
    g.idle(5);
    g.header(pid); // no slave answers
    g.idle(60);
    g.frame(pid, d, enhancedOf(pid, d));
    // A known 2-byte ID followed by an extra byte inside the slot.
    g.header(pid);
    g.response(d, enhancedOf(pid, d));
    g.idle(2);
    g.ch(0x99);
    g.idle(10);
    // A response shorter than the known length, then the next break.
    g.header(refPid(0x09));
    g.response([0x01], 0x02);
    g.idle(20);
    // Header only, then a response that starts after the longest frame slot.
    g.header(refPid(0x0A));
    g.idle(200);
    g.ch(0x42);
    g.idle(20);
    const o = opts();
    o.dataLength[0x08] = 2;
    o.dataLength[0x09] = 4;
    const r = new Result();
    LIN.decode(digital(g.s, kDt), kDt, o, r);
    CHECK_EQ(r.events.length, 17);
    if (r.events.length !== 17) return;
    CHECK(r.events[2].kind === K.Frame);
    CHECK_EQ(r.events[2].flags, NoResponse);
    CHECK_EQ(r.events[2].count, 0);
    CHECK_STR(r.textOf(r.events[2]).data, "ID 0x08 no response");
    CHECK_EQ(r.events[5].flags, 0);
    CHECK(same(payloadOf(r, r.events[5]), d));
    CHECK_EQ(r.events[8].flags, 0);
    CHECK(r.events[9].kind === K.Byte);
    CHECK_EQ(r.events[9].value, 0x99);
    CHECK_EQ(r.events[9].flags, Note);
    CHECK_EQ(r.events[12].flags, FramingError | Partial | NotChecked);
    CHECK_EQ(r.events[12].count, 2); // both bytes kept; no checksum identified
    CHECK_EQ(r.events[15].flags, NoResponse);
    CHECK(r.events[16].kind === K.Byte);
    CHECK_EQ(r.events[16].value, 0x42);
  });

  TEST("lin_frame_timing", () => {
    const pid = refPid(0x15);
    const g = new LinGen(19200);
    g.idle(5);
    g.header(pid);
    g.response([0x33], enhancedOf(pid, [0x33]), 40); // about 94 bits: TimingError
    g.idle(10);
    g.header(pid);
    g.response([0x33], enhancedOf(pid, [0x33]), 15); // 69 bits: fine
    g.idle(10);
    g.brk(11.6, 1.0); // under 13 bits
    g.ch(0x55); g.ch(pid);
    g.response([0x33], enhancedOf(pid, [0x33]));
    g.idle(10);
    g.brk(13.0, 0.5); // delimiter under a bit
    g.ch(0x55); g.ch(pid);
    g.response([0x33], enhancedOf(pid, [0x33]));
    g.idle(10);
    const r = new Result();
    LIN.decode(digital(g.s, kDt), kDt, {}, r);
    CHECK_EQ(r.events.length, 12);
    if (r.events.length !== 12) return;
    CHECK_EQ(r.events[2].flags, TimingError);
    CHECK(same(payloadOf(r, r.events[2]), [0x33]));
    CHECK_EQ(r.events[5].flags, 0);
    CHECK_EQ(r.events[6].flags, TimingError);
    CHECK(r.events[6].value >= 114 && r.events[6].value <= 118);
    CHECK_EQ(r.events[8].flags, 0);
    CHECK_EQ(r.events[9].flags, TimingError);
    CHECK(r.events[9].aux >= 3 && r.events[9].aux <= 7);
    CHECK_EQ(r.events[11].flags, 0);
  });

  TEST("lin_partial_and_mid_frame_record", () => {
    const pid = refPid(0x31), d = [0x0A, 0x0B, 0x0C];
    const g = new LinGen(19200);
    g.idle(5);
    g.frame(pid, d, enhancedOf(pid, d));
    g.frame(pid, d, enhancedOf(pid, d));
    const v = g.s.sample(kDt);
    const spb = 1 / (19200 * kDt);
    // Frame 1 starts at 5 bits; it is 13+1+10+10+1+40+10 = 85 bits long.
    const cut = (fromBits, toBits) => {
      const a = Math.trunc(fromBits * spb), b = Math.trunc(toBits * spb);
      return digitize(v.subarray(a, b), b - a, 1.65, 0.2);
    };
    {
      // Starts inside frame 1's response: its bytes are skipped (a note), then frame 2 decodes whole.
      const r = new Result();
      LIN.decode(cut(45, g.s.t * 19200), kDt, {}, r);
      CHECK_EQ(r.events.length, 3);
      if (r.events.length === 3) {
        CHECK(r.events[0].kind === K.Break);
        CHECK_EQ(r.events[2].flags, 0);
        CHECK(same(payloadOf(r, r.events[2]), d));
      }
      CHECK_EQ(r.notes.length, 1);
    }
    {
      // Starts inside frame 2's break: a partial break, then the frame.
      const r = new Result();
      LIN.decode(cut(5 + 85 + 1, g.s.t * 19200), kDt, {}, r);
      CHECK_EQ(r.events.length, 3);
      if (r.events.length === 3) {
        CHECK_EQ(r.events[0].flags, Partial);
        CHECK_EQ(r.events[0].start, 0);
        CHECK_EQ(r.events[2].flags, 0);
      }
      CHECK(r.notes.length === 0);
    }
    {
      // Ends inside frame 2's response (after its second data byte).
      const r = new Result();
      LIN.decode(cut(0, 5 + 85 + 13 + 1 + 20 + 1 + 25), kDt, {}, r);
      CHECK_EQ(r.events.length, 6);
      if (r.events.length === 6) {
        CHECK_EQ(r.events[2].flags, 0);
        CHECK_EQ(r.events[5].flags, Partial | NotChecked);
        CHECK_EQ(r.events[5].count, 2);
      }
    }
    {
      // Ends right after a header: Partial, not NoResponse.
      const r = new Result();
      LIN.decode(cut(0, 5 + 85 + 13 + 1 + 20 + 0.5), kDt, {}, r);
      CHECK_EQ(r.events.length, 6);
      if (r.events.length === 6) CHECK_EQ(r.events[5].flags, Partial | NotChecked);
    }
    {
      // Ends inside the sync byte: Partial only.
      const r = new Result();
      LIN.decode(cut(0, 5 + 85 + 13 + 1 + 5), kDt, {}, r);
      CHECK_EQ(r.events.length, 5);
      if (r.events.length === 5) {
        CHECK(r.events[4].kind === K.Sync);
        CHECK_EQ(r.events[4].flags, Partial);
      }
    }
    {
      // Ends inside a break.
      const r = new Result();
      LIN.decode(cut(0, 5 + 85 + 12), kDt, {}, r);
      CHECK_EQ(r.events.length, 4);
      if (r.events.length === 4) {
        CHECK(r.events[3].kind === K.Break);
        CHECK_EQ(r.events[3].flags, Partial);
      }
    }
  });

  TEST("lin_200_frames", () => {
    const g = new LinGen(19200);
    g.idle(5);
    const sent = [];
    for (let i = 0; i < 200; ++i) {
      const id = i % 60;
      const d = [];
      for (let k = 0; k < 1 + i % 8; ++k) d.push((i * 31 + k * 7) & 255);
      const pid = refPid(id);
      g.frame(pid, d, enhancedOf(pid, d));
      sent.push(d);
    }
    const r = new Result();
    LIN.decode(digital(g.s, kDt), kDt, {}, r);
    CHECK_EQ(r.events.length, 600);
    let wrong = 0;
    for (let i = 0; i + 2 < r.events.length && Math.trunc(i / 3) < sent.length; i += 3) {
      const e = r.events[i + 2], j = Math.trunc(i / 3);
      wrong += e.kind !== K.Frame || e.flags || e.value !== j % 60 || !same(payloadOf(r, e), sent[j]) ? 1 : 0;
    }
    CHECK_EQ(wrong, 0);
  });

  TEST("lin_sample_rate_notes", () => {
    const pid = refPid(0x01);
    const g = new LinGen(19200);
    g.idle(5);
    g.frame(pid, [0x01], enhancedOf(pid, [0x01]));
    const r3 = new Result(), dt3 = 1 / 67200; // 3.5 samples a bit
    LIN.decode(digital(g.s, dt3), dt3, {}, r3);
    CHECK(r3.notes.length > 0);
    CHECK_EQ(r3.events.length, 3);
    const r1 = new Result(), dt1 = 1 / 30000; // 1.6 samples a bit
    LIN.decode(digital(g.s, dt1), dt1, {}, r1);
    CHECK_EQ(r1.events.length, 0);
    CHECK_EQ(r1.notes.length, 1);
    // No break at all: a note.
    const u = new LinGen(19200);
    u.idle(5); u.ch(0x41); u.idle(5);
    const r0 = new Result();
    LIN.decode(digital(u.s, kDt), kDt, {}, r0);
    CHECK_EQ(r0.events.length, 0);
    CHECK_EQ(r0.notes.length, 1);
  });

  TEST("lin_rate_note_under_8_samples_a_bit", () => {
    // Master 0.5 % fast and the slave 1.5 % slower than it, at 4 samples a bit: some frames read wrong, none without the note.
    const d = [0xC7, 0x72, 0x7D, 0xCD, 0x8D, 0xAF, 0xA1];
    const pid = refPid(0x23);
    const record = (samplesPerBit) => {
      const dt = 1 / (19200 * samplesPerBit);
      let wrong = 0, notes = 0;
      for (let lead = 0; lead < 40; ++lead) {
        const g = new LinGen(19200 * 1.005);
        g.idle(20 + lead * 0.025); // every phase of the samples against the bits
        g.header(pid);
        g.bit = g.bit * 1.015; // the slave answers on its own clock
        g.response(d, enhancedOf(pid, d));
        g.idle(15);
        const r = new Result();
        LIN.decode(digital(g.s, dt), dt, {}, r);
        let ok = false;
        for (const e of r.events) if (e.kind === K.Frame) ok = e.flags === 0 && e.value === 0x23 && same(payloadOf(r, e), d);
        wrong += ok ? 0 : 1;
        notes += r.notes.length ? 1 : 0;
      }
      return [wrong, notes];
    };
    let [wrong, notes] = record(4.0);
    CHECK(wrong > 0);
    CHECK_EQ(notes, 40);
    [wrong, notes] = record(6.0);
    CHECK_EQ(notes, 40);
    [wrong, notes] = record(8.0); // enough: all read, no note
    CHECK_EQ(wrong, 0);
    CHECK_EQ(notes, 0);
    [wrong, notes] = record(26.04);
    CHECK_EQ(wrong, 0);
    CHECK_EQ(notes, 0);
  });

  TEST("lin_break_minimum_and_frame_budget", () => {
    const pid = refPid(0x15), chk = enhancedOf(pid, [0x33]);
    // A break must be 13 bits: 12.4 is short (TimingError), 13 is not, wherever the samples fall on the bits.
    for (const dt of [kDt, 1 / (19200 * 8.6)]) {
      for (const bits of [12.4, 13.0]) {
        let flagged = 0, frames = 0;
        for (let lead = 0; lead < 40; ++lead) {
          const g = new LinGen(19200);
          g.idle(5 + lead * 0.025);
          g.brk(bits, 1.0);
          g.ch(0x55); g.ch(pid);
          g.response([0x33], chk);
          g.idle(10);
          const r = new Result();
          LIN.decode(digital(g.s, dt), dt, {}, r);
          if (r.events.length === 3) {
            flagged += r.events[0].flags === TimingError ? 1 : 0;
            frames += r.events[2].flags === 0 ? 1 : 0;
          }
        }
        CHECK_EQ(flagged, bits < 13 ? 40 : 0, `dt ${dt} bits ${bits}`);
        CHECK_EQ(frames, 40);
      }
    }
    // The frame may take 1.4 times its nominal time: response space 20 bits fine, 27 TimingError.
    for (const space of [20.0, 27.0]) {
      const g = new LinGen(19200);
      g.idle(5);
      g.header(pid);
      g.response([0x33], chk, space);
      g.idle(10);
      const r = new Result();
      LIN.decode(digital(g.s, kDt), kDt, {}, r);
      CHECK_EQ(r.events.length, 3);
      if (r.events.length === 3) CHECK_EQ(r.events[2].flags, space > 21.6 ? TimingError : 0);
    }
  });

  TEST("lin_cut_frame_payload_stored_once", () => {
    const d = [0x11, 0x22, 0x33, 0x44], pid = refPid(0x12);
    const g = new LinGen(19200);
    g.idle(5);
    g.header(pid);
    g.response(d, enhancedOf(pid, d));
    g.idle(10);
    const total = (5 + 34 + 1 + 25) / 19200; // two bytes and a half: cut there
    const r = new Result();
    LIN.decode(digital(g.s, kDt, total), kDt, {}, r);
    CHECK_EQ(r.events.length, 3);
    if (r.events.length !== 3) return;
    const e = r.events[2];
    CHECK_EQ(e.flags, Partial | NotChecked);
    CHECK(same(payloadOf(r, e), [0x11, 0x22]));
    CHECK_EQ(e.data, 0);
    CHECK_EQ(r.bytes.length, 2);
  });
}
