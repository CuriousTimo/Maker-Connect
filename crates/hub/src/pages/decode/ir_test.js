// zoyi_gui's `tests/decode_ir_test.cpp` (`cfb0c0d`, MIT), test by test, for check.js.
// IR remote decoder, NEC and RC-5, on a synthetic receiver output: idle high, low during a burst. Most cases build
// the line in whole samples, 1 MS/s. A NEC frame here is a 9 ms leader burst, 4.5 ms of space, 32 bits of a 560 us
// burst and a distance of 1125 us (0) or 2250 us (1), and a 560 us tail.
{
  const { digitize, event, Result, ErrorFlags, NotChecked, Note, Partial, CheckError, TimingError, FramingError } = DEC;
  const K = IR.Kind;
  const Problems = ErrorFlags | NotChecked | Note | Partial;
  // TI SLAA644B, Figure 13: the example frame's 32 bits as sent, each byte LSB first: A8 57 6D 92.
  const TiBits = "00010101111010101011011001001001";
  // Vishay 80071: "the transmission of the address word ... is performed by sending the bits".
  const VishayBits = "00110111110010000001101011100101";
  // TI SLAA644B, Figure 20: S1 S2 T, address MSB first, command MSB first.
  const TiRc5 = "11010011101110";

  class Wave {
    constructor() { this.levels = []; this.unit = 1; } // microseconds a sample
    hold(level, us) { const n = Math.trunc(us / this.unit); for (let i = 0; i < n; ++i) this.levels.push(level ? 1 : 0); }
    burst(us = 560) { this.hold(0, us); }
    space(us) { this.hold(1, us); }
    bit(value, burstUs = 560) { this.burst(burstUs); this.space((value ? 2250 : 1125) - burstUs); }
    leader(burstUs = 9000, spaceUs = 4500) { this.burst(burstUs); this.space(spaceUs); }
    bits(sent) { for (const c of sent) this.bit(c === "1"); }
    bytes(values) { for (const v of values) for (let i = 0; i < 8; ++i) this.bit((v >> i) & 1); }
    frame(values) { this.leader(); this.bytes(values); this.burst(); }
    repeat() { this.leader(9000, 2250); this.burst(); }
    // RC-5 (TI SLAA644B, Figure 19): a 1 is space then a burst, a 0 a burst then space; `half` stretches every half bit.
    rc5(sent, half = 889) { for (const c of sent) { if (c === "1") { this.space(half); this.burst(half); } else { this.burst(half); this.space(half); } } }
    points() { return this.levels.length; }
    dt() { return this.unit * 1e-6; }
    line() { const v = Float32Array.from(this.levels, (l) => l ? 3.3 : 0); return digitize(v, v.length, 1.65, 0.2); }
  }

  const decode = (w) => { const r = new Result(); IR.decode(w.line(), w.dt(), r); return r; };
  // A frame between idle stretches: its one event (a default one when there is not exactly one, after a failed check).
  const only = (r) => { CHECK_EQ(r.events.length, 1); return r.events.length === 1 ? r.events[0] : event(); };
  const framed = (values) => { const w = new Wave(); w.space(20000); w.frame(values); w.space(20000); return w; };
  const necCommand = (e) => (e.value >>> 16) & 0xFF;
  const rc5Command = (e) => e.value & 0x3F;
  const bytesAre = (r, e, values) => e.count === values.length && r.payload(e).every((b, i) => b === values[i]);

  TEST("ir_nec_ti_example_frame", () => {
    const w = new Wave();
    w.space(20000); w.leader(); w.bits(TiBits); w.burst();
    const end = w.points();
    w.space(20000);
    const r = decode(w), e = only(r);
    CHECK(e.kind === K.NecFrame);
    CHECK(bytesAre(r, e, [0xA8, 0x57, 0x6D, 0x92]));
    CHECK_EQ(e.value, 0x926D57A8);
    CHECK_EQ(e.aux, 0xA8);
    CHECK_EQ(necCommand(e), 0x6D);
    CHECK_EQ(e.bits, 32);
    CHECK_EQ(e.check, 0x92);
    CHECK_EQ(e.checkCalc, 0x92);
    CHECK_EQ(e.start, 20000); // the leader's first sample
    CHECK_EQ(e.end, end); // the end of the tail burst
    CHECK_EQ(e.flags & Problems, 0);
    CHECK(r.notes.length === 0);
  });

  // Both inverse pairs hold however the bits are read: this checks the layout, TI's figure the bit order.
  TEST("ir_nec_vishay_example_bits", () => {
    const w = new Wave();
    w.space(20000); w.leader(); w.bits(VishayBits); w.burst(); w.space(20000);
    const r = decode(w), e = only(r);
    CHECK(bytesAre(r, e, [0xEC, 0x13, 0x58, 0xA7]));
    CHECK_EQ(e.flags & Problems, 0);
  });

  TEST("ir_nec_frame_then_repeat_frames", () => {
    const w = new Wave();
    w.space(20000); w.frame([0x00, 0xFF, 0x45, 0xBA]); w.space(40000); w.repeat(); w.space(96000); w.repeat(); w.space(20000);
    const r = decode(w);
    CHECK_EQ(r.events.length, 3);
    if (r.events.length !== 3) return;
    CHECK(r.events[0].kind === K.NecFrame);
    CHECK_EQ(necCommand(r.events[0]), 0x45);
    for (let i = 1; i < 3; ++i) {
      const e = r.events[i];
      CHECK(e.kind === K.NecRepeat);
      CHECK_EQ(e.count, 0);
      CHECK_EQ(e.end - e.start, 9000 + 2250 + 560);
      CHECK_EQ(e.flags & Problems, 0);
    }
  });

  TEST("ir_nec_inverse_checks", () => {
    const bad = decode(framed([0x00, 0xFF, 0x45, 0xBB])); // the command's inverse is wrong
    const b = only(bad);
    CHECK(b.flags & CheckError);
    CHECK_EQ(b.flags & Note, 0);
    CHECK_EQ(b.check, 0xBB);
    CHECK_EQ(b.checkCalc, 0xBA);
    CHECK(bad.textOf(b).data.includes("cmd inverse BAD"));
    const wide = decode(framed([0x04, 0x10, 0x45, 0xBA])); // a 16-bit address: no error, both bytes shown
    const w = only(wide);
    CHECK(w.flags & Note);
    CHECK_EQ(w.flags & ErrorFlags, 0);
    CHECK(bytesAre(wide, w, [0x04, 0x10, 0x45, 0xBA]));
    CHECK_EQ(w.aux, 0x04);
    CHECK_EQ(w.value & 0xFFFF, 0x1004);
    CHECK(wide.textOf(w).data.includes("addr 16 bit"));
  });

  // The distance decides at 1.6875 ms; 0.84375 ms to 2.8125 ms is a bit.
  TEST("ir_nec_bit_distance", () => {
    const cases = [[1125, 0, false], [1680, 0, false], [1700, 1, false], [2250, 1, false], [2800, 1, false], [850, 0, false], [800, 0, true]];
    for (const [distance, one, timing] of cases) {
      const w = new Wave();
      w.space(20000); w.leader(); w.bytes([0x00, 0xFF]);
      for (let i = 0; i < 16; ++i) { w.burst(); w.space(distance - 560); } // command and its inverse alike
      w.burst(); w.space(20000);
      const e = only(decode(w));
      CHECK_EQ(e.bits, 32);
      CHECK_EQ(necCommand(e), one ? 0xFF : 0x00);
      CHECK_EQ((e.flags & TimingError) !== 0, timing);
    }
    const gap = new Wave(); // 3 ms after the burst that ends bit 20: the frame ends there
    gap.space(20000); gap.leader(); gap.bytes([0x00, 0xFF]);
    for (let i = 0; i < 4; ++i) gap.bit(1);
    gap.burst(); gap.space(3000); gap.frame([0x01, 0xFE, 0x02, 0xFD]); gap.space(20000);
    const r = decode(gap);
    CHECK_EQ(r.events.length, 2); // the short frame (its last burst ends bit 20) and the next frame
    if (r.events.length !== 2) return;
    CHECK(r.events[0].flags & FramingError);
    CHECK(r.events[0].flags & NotChecked);
    CHECK_EQ(r.events[0].bits, 20);
    CHECK(bytesAre(r, r.events[0], [0x00, 0xFF]));
    CHECK(r.events[1].kind === K.NecFrame);
    CHECK_EQ(necCommand(r.events[1]), 0x02);
    CHECK_EQ(r.events[1].flags & Problems, 0);
  });

  TEST("ir_nec_burst_and_leader_windows", () => {
    for (const [burst, timing] of [[280, false], [1120, false], [250, true], [1200, true]]) {
      const w = new Wave();
      w.space(20000); w.leader();
      for (let i = 0; i < 32; ++i) { // the burst under test in every 1 (a 0 is too short for 1200 us)
        const one = (0xBA45FF00 >>> i) & 1;
        w.bit(one, one || burst < 1125 ? burst : 560);
      }
      w.burst(); w.space(20000);
      const e = only(decode(w));
      CHECK_EQ(necCommand(e), 0x45);
      CHECK_EQ((e.flags & TimingError) !== 0, timing);
    }
    const leaders = [[9000, 4500, K.NecFrame, false], [7000, 4500, K.NecFrame, false], [12000, 4500, K.NecFrame, true],
      [9000, 3500, K.NecFrame, false], [9000, 6000, K.NecFrame, true], [9000, 3200, K.NecRepeat, true]];
    for (const [burst, space, kind, timing] of leaders) {
      const w = new Wave();
      w.space(20000); w.leader(burst, space);
      if (kind === K.NecFrame) w.bytes([0x00, 0xFF, 0x45, 0xBA]);
      w.burst(); w.space(20000);
      const e = only(decode(w));
      CHECK_EQ(e.kind, kind);
      CHECK_EQ((e.flags & TimingError) !== 0, timing);
    }
    const shortLeader = new Wave(); // 6 ms is no leader: the bursts after it are no frame
    shortLeader.space(20000); shortLeader.leader(6000, 4500); shortLeader.bytes([0x00, 0xFF, 0x45, 0xBA]); shortLeader.burst(); shortLeader.space(20000);
    CHECK(only(decode(shortLeader)).kind === K.Fragment);
  });

  // A transmitter's LED drive (38 kHz carrier, no receiver module) makes no leader: one fragment.
  TEST("ir_raw_carrier_is_one_fragment", () => {
    const w = new Wave();
    w.space(5000);
    for (let i = 0; i < 760; ++i) { w.burst(13); w.space(13); } // 20 ms of carrier
    w.space(20000); w.frame([0x00, 0xFF, 0x45, 0xBA]); w.space(20000);
    const r = decode(w);
    CHECK_EQ(r.events.length, 2);
    if (r.events.length !== 2) return;
    CHECK(r.events[0].kind === K.Fragment);
    CHECK(r.events[0].flags & Partial);
    CHECK_EQ(r.events[0].start, 5000);
    CHECK(r.events[1].kind === K.NecFrame);
    CHECK_EQ(r.events[1].flags & Problems, 0);
  });

  TEST("ir_record_edges", () => {
    const cut = new Wave(); // Partial at the record end: it ends after 12 bits, inside a burst
    cut.space(20000); cut.leader(); cut.bytes([0x00]);
    for (let i = 0; i < 4; ++i) cut.bit(1);
    cut.burst(300);
    let r = decode(cut);
    const e = only(r);
    CHECK(e.flags & Partial);
    CHECK_EQ(e.bits, 12);
    CHECK_EQ(e.end, cut.points());
    CHECK(bytesAre(r, e, [0x00]));
    CHECK_STR(r.textOf(e).data, "NEC 12 of 32 bits  00");

    const begins = new Wave(); // a record starting mid-frame: low from the first sample, then a whole frame
    begins.burst(400); begins.space(20000); begins.frame([0x00, 0xFF, 0x45, 0xBA]); begins.space(20000);
    r = decode(begins);
    CHECK_EQ(r.events.length, 2);
    if (r.events.length === 2) {
      CHECK(r.events[0].kind === K.Fragment);
      CHECK(r.events[0].flags & Partial);
      CHECK_EQ(r.events[0].start, 0);
      CHECK(r.events[1].kind === K.NecFrame);
      CHECK_EQ(r.events[1].flags & Problems, 0);
    }

    const midBits = new Wave(); // a record starting in a frame's bits: they are one fragment
    midBits.space(700);
    for (let i = 10; i < 32; ++i) midBits.bit((0xBA45FF00 >>> i) & 1);
    midBits.burst(); midBits.space(40000); midBits.frame([0x00, 0xFF, 0x46, 0xB9]); midBits.space(20000);
    r = decode(midBits);
    CHECK_EQ(r.events.length, 2);
    if (r.events.length === 2) {
      CHECK(r.events[0].kind === K.Fragment);
      CHECK(r.events[0].flags & Partial);
      CHECK_EQ(necCommand(r.events[1]), 0x46);
    }

    const leader = new Wave(); // the record ends in a leader's space
    leader.space(20000); leader.frame([0x00, 0xFF, 0x45, 0xBA]); leader.space(40000); leader.leader(9000, 1000);
    r = decode(leader);
    CHECK_EQ(r.events.length, 2);
    if (r.events.length === 2) {
      CHECK_EQ(r.events[0].flags & Problems, 0);
      CHECK(r.events[1].kind === K.NecFrame);
      CHECK(r.events[1].flags & Partial);
      CHECK_EQ(r.events[1].count, 0);
      CHECK_EQ(r.events[1].end, leader.points());
    }

    const between = new Wave(); // stray bursts between two frames: a FramingError fragment
    between.space(20000); between.frame([0x00, 0xFF, 0x45, 0xBA]); between.space(30000);
    between.burst(500); between.space(3000); between.burst(500); between.space(30000);
    between.frame([0x00, 0xFF, 0x46, 0xB9]); between.space(20000);
    r = decode(between);
    CHECK_EQ(r.events.length, 3);
    if (r.events.length === 3) {
      CHECK(r.events[1].kind === K.Fragment);
      CHECK(r.events[1].flags & FramingError);
      CHECK_EQ(r.events[1].flags & Partial, 0);
      CHECK_EQ(necCommand(r.events[2]), 0x46);
      CHECK_STR(r.textOf(r.events[1]).data, "bursts between frames");
    }
  });

  TEST("ir_sample_rate_limits", () => {
    const slow = new Wave(); // 5 kS/s: 560 us are 2.8 samples
    slow.unit = 200;
    slow.space(20000); slow.frame([0x00, 0xFF, 0x45, 0xBA]); slow.space(20000);
    let r = decode(slow);
    const e = only(r);
    CHECK_EQ(r.notes.length, 1);
    CHECK_EQ(necCommand(e), 0x45); // on clean edges it still reads

    const ok = new Wave(); // 10 kS/s: 5.6 samples, no note
    ok.unit = 100;
    ok.space(20000); ok.frame([0x00, 0xFF, 0x45, 0xBA]); ok.space(20000);
    r = decode(ok);
    CHECK_EQ(necCommand(only(r)), 0x45);
    CHECK(r.notes.length === 0);

    const l = ok.line();
    const exact = new Result(); // 25000/7 S/s: 2.0 samples exactly, decoded with a note
    IR.decode(l, 7.0 / 25000.0, exact);
    CHECK_EQ(exact.notes.length, 1);
    if (exact.notes.length) CHECK(!exact.notes[0].includes("nothing decoded"));
    const under = new Result(); // 3 kS/s: 1.68 samples, not rounded up to 2: nothing decoded
    IR.decode(l, 1.0 / 3000.0, under);
    CHECK_EQ(under.events.length, 0);
    CHECK_EQ(under.notes.length, 1);
    if (under.notes.length) CHECK(under.notes[0].includes("nothing decoded"));
    const none = new Result();
    IR.decode(l, 0.0, none);
    CHECK_EQ(none.events.length, 0);
    CHECK_STR(none.protocol, "IR");
  });

  TEST("ir_text", () => {
    const w = new Wave();
    w.space(20000); w.frame([0xA8, 0x57, 0x6D, 0x92]); w.space(40000); w.repeat(); w.space(20000);
    const r = decode(w);
    CHECK_EQ(r.events.length, 2);
    if (r.events.length !== 2) return;
    const f = r.textOf(r.events[0]);
    CHECK_STR(f.type, "NEC frame");
    CHECK_STR(f.data, "NEC addr A8 cmd 6D  A8 57 6D 92  addr 8 bit + inverse  cmd + inverse ok");
    CHECK_STR(f.label, "A8:6D");
    const p = r.textOf(r.events[1]);
    CHECK_STR(p.type, "NEC repeat");
    CHECK_STR(p.label, "RPT");
  });

  TEST("ir_rc5_ti_example_frame", () => {
    const w = new Wave();
    w.space(20000);
    const first = w.points();
    w.rc5(TiRc5);
    const end = w.points(); // the 14th bit is a 0: its second half is space
    w.space(20000);
    const r = decode(w), e = only(r);
    CHECK(e.kind === K.Rc5Frame);
    CHECK_EQ(e.aux, 0x13);
    CHECK_EQ(rc5Command(e), 0x2E);
    CHECK_EQ((e.value >> 11) & 1, 0); // toggle
    CHECK_EQ((e.value >> 12) & 1, 1); // S2: not extended
    CHECK_EQ(e.bits, 14);
    CHECK(bytesAre(r, e, [0x13, 0x2E]));
    CHECK_EQ(e.start, first); // S1's start (its first half is idle)
    CHECK_EQ(e.end, end);
    CHECK_EQ(e.flags & Problems, 0);
    const t = r.textOf(e);
    CHECK_STR(t.type, "RC-5 frame");
    CHECK_STR(t.data, "RC-5 addr 13 cmd 2E  toggle 0  S2 1");
    CHECK_STR(t.label, "13:2E");
  });

  TEST("ir_rc5_bits_and_last_bit_one", () => {
    const w = new Wave(); // toggle 1, address 0x05, command 0x3F: the frame ends in a burst
    w.space(20000); w.rc5("11100101111111");
    const end = w.points();
    w.space(20000); w.frame([0x00, 0xFF, 0x45, 0xBA]); w.space(20000); // the next edge closes the RC-5 frame
    let r = decode(w);
    CHECK_EQ(r.events.length, 2);
    if (r.events.length === 2) {
      const e = r.events[0];
      CHECK_EQ(e.aux, 0x05);
      CHECK_EQ(rc5Command(e), 0x3F);
      CHECK_EQ((e.value >> 11) & 1, 1);
      CHECK_EQ(e.end, end); // the end of the last burst
      CHECK_EQ(e.flags & Problems, 0);
    }
    const ext = new Wave(); // S2 = 0: extended RC-5, noted
    ext.space(20000); ext.rc5("10000000000000"); ext.space(20000);
    r = decode(ext);
    const x = only(r);
    CHECK(x.kind === K.Rc5Frame);
    CHECK_EQ((x.value >> 12) & 1, 0);
    CHECK(x.flags & Note);
    CHECK_EQ(x.flags & ErrorFlags, 0);
    CHECK(r.textOf(x).data.includes("(extended)"));
  });

  // Every half bit 20 % long or short still decodes; 30 % or one half bit 35 % long is a fragment.
  TEST("ir_rc5_timing_windows", () => {
    for (const [half, frame] of [[889, true], [1067, true], [711, true], [1156, false], [622, false]]) {
      const w = new Wave();
      w.space(20000); w.rc5(TiRc5, half); w.space(20000);
      const e = only(decode(w));
      CHECK_EQ(e.kind, frame ? K.Rc5Frame : K.Fragment, `half ${half}`);
      if (!frame) continue;
      CHECK_EQ(rc5Command(e), 0x2E);
      CHECK_EQ(e.flags & Problems, 0);
    }
    const slow = new Wave(); // 10 kS/s: a half bit is 8.89 samples
    slow.unit = 100;
    slow.space(20000); slow.rc5(TiRc5); slow.space(20000);
    const s = only(decode(slow));
    CHECK(s.kind === K.Rc5Frame);
    CHECK_EQ(rc5Command(s), 0x2E);
    for (const extra of [222, 311]) { // S1's burst 1111 us (+25 %) and 1200 us (+35 %)
      const stretched = new Wave();
      stretched.space(20000); stretched.rc5(TiRc5);
      stretched.levels.splice(20000 + 889, 0, ...new Array(extra).fill(0)); // after S1's idle first half
      stretched.space(20000);
      CHECK_EQ(only(decode(stretched)).kind, extra === 222 ? K.Rc5Frame : K.Fragment);
    }
  });

  // A two-half-bit interval within 1.5..2.5 half bits is read; outside it the frame is a fragment.
  TEST("ir_rc5_two_half_bit_window", () => {
    for (const [change, frame] of [[+400, true], [+500, false], [-400, true], [-480, false]]) {
      const w = new Wave();
      w.space(20000); w.rc5(TiRc5);
      const at = 22667 + 100;
      if (change > 0) w.levels.splice(at, 0, ...new Array(change).fill(0));
      else w.levels.splice(at, -change);
      w.space(20000);
      const e = only(decode(w));
      CHECK_EQ(e.kind, frame ? K.Rc5Frame : K.Fragment, `change ${change}`);
      if (frame) CHECK_EQ(rc5Command(e), 0x2E);
    }
  });

  // NEC bits whose leader is not in the record are never an RC-5 frame, at 1 MS/s or at 10 kS/s.
  TEST("ir_leaderless_nec_is_no_rc5_frame", () => {
    let bogus = 0;
    for (const unit of [1, 100])
      for (let skip = 0; skip < 32; ++skip)
        for (const word of [0x00000000, 0xFFFFFFFF, 0xBA45FF00, 0x5555AAAA, 0x936DA857]) {
          const w = new Wave();
          w.unit = unit;
          w.space(20000);
          for (let i = skip; i < 32; ++i) w.bit((word >>> i) & 1);
          w.burst(); w.space(20000);
          for (const e of decode(w).events) bogus += e.kind === K.Rc5Frame ? 1 : 0;
        }
    CHECK_EQ(bogus, 0);
  });

  TEST("ir_rc5_broken_frames_are_fragments", () => {
    const shortFrame = new Wave(); // 13 bits
    shortFrame.space(20000); shortFrame.rc5("1101001110111"); shortFrame.space(20000);
    shortFrame.frame([0x00, 0xFF, 0x45, 0xBA]); shortFrame.space(20000);
    let r = decode(shortFrame);
    CHECK_EQ(r.events.length, 2);
    if (r.events.length === 2) {
      CHECK(r.events[0].kind === K.Fragment);
      CHECK(r.events[0].flags & Partial); // before the record's first frame
      CHECK(r.events[1].kind === K.NecFrame);
    }
    for (const bits of ["110100111011101", "110100111011100", "110100111011111", "110100111011110"]) {
      const longFrame = new Wave(); // 15 bits, the last two each way: no RC-5 frame
      longFrame.space(20000); longFrame.rc5(bits); longFrame.space(20000);
      CHECK(only(decode(longFrame)).kind === K.Fragment, bits);
    }
    const late = new Wave(); // Partial at the record end: a 15th bit may still come
    late.space(20000); late.rc5(TiRc5); late.space(1000);
    r = decode(late);
    const l = only(r);
    CHECK(l.kind === K.Rc5Frame);
    CHECK(l.flags & Partial);
    CHECK_EQ(rc5Command(l), 0x2E);
    const cut = new Wave(); // the record ends inside the frame
    cut.space(20000); cut.rc5("1101001");
    r = decode(cut);
    const c = only(r);
    CHECK(c.kind === K.Fragment);
    CHECK(c.flags & Partial);
    CHECK_EQ(c.end, cut.points());
  });

  // A frame starts after an idle line (more than 2.5 half bits).
  TEST("ir_rc5_needs_idle_before_it", () => {
    const w = new Wave();
    w.space(20000); w.burst(500);
    w.space(1000 - 889); // with S1's idle first half: 1 ms of idle before S1's burst
    w.rc5(TiRc5); w.space(20000);
    for (const e of decode(w).events) CHECK(e.kind !== K.Rc5Frame);
  });

  TEST("ir_rc5_and_nec_in_one_record", () => {
    const w = new Wave();
    w.space(20000); w.frame([0x00, 0xFF, 0x45, 0xBA]); w.space(40000); w.rc5(TiRc5); w.space(40000);
    w.repeat(); w.space(40000); w.rc5("11100101111111"); w.space(20000);
    const r = decode(w);
    CHECK_EQ(r.events.length, 4);
    if (r.events.length !== 4) return;
    CHECK(r.events[0].kind === K.NecFrame);
    CHECK(r.events[1].kind === K.Rc5Frame);
    CHECK(r.events[2].kind === K.NecRepeat);
    CHECK(r.events[3].kind === K.Rc5Frame);
    for (const e of r.events) CHECK_EQ(e.flags & Problems, 0);
    CHECK_STR(r.textOf(r.events[3]).data, "RC-5 addr 05 cmd 3F  toggle 1  S2 1");
    for (let i = 1; i < r.events.length; ++i) CHECK(r.events[i].start >= r.events[i - 1].end);
  });

  // 100 NEC frames, each followed by two repeat frames: 300 events, at 50 kS/s with times that are not whole samples.
  TEST("ir_300_nec_frames_and_repeats", () => {
    const s = new Signal();
    const burst = (us) => s.hold(false, us * 1e-6), space = (us) => s.hold(true, us * 1e-6);
    space(20000);
    for (let n = 0; n < 100; ++n) {
      const a = (n * 7) & 0xFF, c = (n * 13 + 1) & 0xFF;
      burst(9000); space(4500);
      for (const v of [a, ~a & 0xFF, c, ~c & 0xFF])
        for (let i = 0; i < 8; ++i) { burst(562.5); space((v >> i) & 1 ? 1687.5 : 562.5); }
      burst(562.5); space(40000.3);
      for (let k = 0; k < 2; ++k) { burst(9000); space(2250); burst(562.5); space(96000.7); }
    }
    const dt = 1.0 / 50e3;
    const r = new Result();
    IR.decode(digital(s, dt), dt, r);
    CHECK_EQ(r.events.length, 300);
    let wrong = 0;
    r.events.forEach((e, i) => {
      const n = Math.trunc(i / 3);
      if (i % 3 === 0) wrong += e.kind !== K.NecFrame || e.aux !== ((n * 7) & 0xFF) || necCommand(e) !== ((n * 13 + 1) & 0xFF) || e.bits !== 32 || e.flags !== 0 ? 1 : 0;
      else wrong += e.kind !== K.NecRepeat || e.flags !== 0 ? 1 : 0;
    });
    CHECK_EQ(wrong, 0);
    CHECK(r.notes.length === 0);
  });

  // A burst the record's end cuts is Partial, no error. Stray bursts before it keep their own fragment.
  TEST("ir_burst_cut_by_the_record_end_after_a_frame", () => {
    const w = new Wave();
    w.space(20000); w.frame([0x00, 0xFF, 0x16, 0xE9]); w.space(40000);
    const cut = w.points();
    w.burst(3000); // the next frame's leader, 3 ms of it
    const r = decode(w);
    CHECK_EQ(r.events.length, 2);
    if (r.events.length === 2) {
      CHECK_EQ(r.events[0].flags & Problems, 0);
      CHECK(r.events[1].kind === K.Fragment);
      CHECK_EQ(r.events[1].flags, Partial);
      CHECK_EQ(r.events[1].start, cut);
      CHECK_EQ(r.events[1].end, w.points());
    }
    const s = new Wave(); // a stray burst between the frame and the cut one
    s.space(20000); s.frame([0x00, 0xFF, 0x16, 0xE9]); s.space(40000);
    const stray = s.points();
    s.burst(300); s.space(1000);
    const last = s.points();
    s.burst(3000);
    const rs = decode(s);
    CHECK_EQ(rs.events.length, 3);
    if (rs.events.length === 3) {
      CHECK(rs.events[1].kind === K.Fragment);
      CHECK_EQ(rs.events[1].flags, FramingError); // between frames
      CHECK_EQ(rs.events[1].start, stray);
      CHECK_EQ(rs.events[1].end, stray + 300);
      CHECK(rs.events[2].kind === K.Fragment);
      CHECK_EQ(rs.events[2].flags, Partial); // cut by the record
      CHECK_EQ(rs.events[2].start, last);
    }
  });

  // Every window is met within one sample, and no more: a bit's burst of 280 to 1120 us.
  TEST("ir_windows_have_one_sample_of_tolerance", () => {
    for (const [burst, timing] of [[279, false], [278, true], [1121, false], [1122, true]]) {
      const w = new Wave();
      w.space(20000); w.leader();
      for (let i = 0; i < 32; ++i) { const one = (0xBA45FF00 >>> i) & 1; w.bit(one, one ? burst : 560); }
      w.burst(); w.space(20000);
      const e = only(decode(w));
      CHECK_EQ(necCommand(e), 0x45);
      CHECK_EQ((e.flags & TimingError) !== 0, timing, `burst ${burst}`);
    }
  });

  // A distance over 2.8125 ms is no bit: the frame ended at the burst before it, short; the burst after it is stray.
  TEST("ir_nec_distance_that_ends_the_frame", () => {
    for (const [distance, events, bits] of [[2814, 1, 10], [2815, 2, 9], [3200, 2, 9]]) {
      const w = new Wave();
      w.space(20000); w.leader();
      for (let i = 0; i < 9; ++i) w.bit(i & 1);
      w.burst(); w.space(distance - 560);
      const after = w.points();
      w.burst(); w.space(20000);
      const r = decode(w);
      CHECK_EQ(r.events.length, events, `distance ${distance}`);
      if (r.events.length !== events) continue;
      CHECK(r.events[0].kind === K.NecFrame);
      CHECK_EQ(r.events[0].bits, bits);
      CHECK_EQ(r.events[0].flags, FramingError | NotChecked);
      if (events === 2) {
        CHECK_EQ(r.events[0].end, after - (distance - 560));
        CHECK(r.events[1].kind === K.Fragment);
        CHECK_EQ(r.events[1].start, after);
      }
    }
  });

  const us = (s, level, microseconds) => s.hold(level, microseconds * 1e-6);
  // `stretch`: what a receiver module adds to every burst and takes from the space after it (us).
  const necFrame = (s, value, stretch) => {
    us(s, false, 9000 + stretch);
    us(s, true, 4500 - stretch);
    for (let i = 0; i < 32; ++i) { us(s, false, 560 + stretch); us(s, true, ((value >>> i) & 1 ? 2250 : 1125) - 560 - stretch); }
    us(s, false, 560 + stretch);
  };
  const necRepeat = (s, stretch) => { us(s, false, 9000 + stretch); us(s, true, 2250 - stretch); us(s, false, 560 + stretch); };
  const rc5Frame = (s, value, stretch) => { // 14 bits, MSB first
    const halves = []; // 1: a burst
    for (let i = 13; i >= 0; --i) { const one = (value >> i) & 1; halves.push(one ? 0 : 1); halves.push(one ? 1 : 0); }
    for (let i = 1; i < halves.length;) { // S1's first half is the idle line
      let k = i;
      while (k < halves.length && halves[k] === halves[i]) ++k;
      if (halves[i]) us(s, false, 889.0 * (k - i) + stretch);
      else if (k < halves.length) us(s, true, 889.0 * (k - i) - stretch);
      i = k;
    }
  };

  // NEC, repeat and RC-5 frames at sample periods that divide no time of theirs, at every phase, stretched or not.
  TEST("ir_frames_at_fractional_sample_periods", () => {
    for (const period of [1.0, 7.3, 33.3, 111.0]) // us a sample
      for (const stretch of [-150.0, 0.0, 150.0]) {
        let wrong = 0;
        for (let phase = 0; phase < 16; ++phase) {
          const address = (0x10 + phase) & 0xFF, command = (0xC7 - 9 * phase) & 0xFF;
          const nec = (address | ((~address & 0xFF) << 8) | (command << 16) | ((~command & 0xFF) << 24)) >>> 0;
          const rc5 = 0x3000 | ((0x5A5 * (phase + 1)) & 0xFFF);
          const s = new Signal();
          us(s, true, 6000 + phase * period / 16.0);
          necFrame(s, nec, stretch);
          us(s, true, 40000);
          necRepeat(s, stretch);
          us(s, true, 30000);
          rc5Frame(s, rc5, stretch);
          us(s, true, 30000);
          const dt = period * 1e-6;
          const r = new Result();
          IR.decode(digital(s, dt), dt, r);
          let ok = r.events.length === 3;
          if (ok)
            ok = r.events[0].kind === K.NecFrame && r.events[0].value === nec && !r.events[0].flags &&
              r.events[1].kind === K.NecRepeat && !r.events[1].flags &&
              r.events[2].kind === K.Rc5Frame && r.events[2].value === rc5 && !r.events[2].flags;
          wrong += ok ? 0 : 1;
        }
        CHECK_EQ(wrong, 0, `period ${period} stretch ${stretch}`);
      }
  });
}
