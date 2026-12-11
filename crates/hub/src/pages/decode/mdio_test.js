// zoyi_gui's `tests/decode_mdio_test.cpp` (`cfb0c0d`, MIT), test by test, for check.js.
// MDIO decoder on synthetic MDC and MDIO lines: 20 samples a clock period, MDIO set 5 samples after MDC
// falls and latched when it rises 5 samples later. The example frames are TI DP83848 (SNLS266E) Figures 6-2 and 6-3.
{
  const { Line, Result, ErrorFlags, NotChecked, Note, Partial, Ambiguous, FramingError, NoResponse } = DEC;
  const M = MDIO;
  const Problems = ErrorFlags | NotChecked | Note | Partial | Ambiguous;
  const Dt = 1e-8; // 100 MS/s: MDC at 5 MHz
  // Figure 6-2, read: start, op, PHY address 0Ch, register 00h (BMCR), turnaround (Z0), data 3100h.
  const ReadFrame = "01" + "10" + "01100" + "00000" + "10" + "0011000100000000";
  // Figure 6-3, write: the same PHY and register, turnaround 10, data 0000h.
  const WriteFrame = "01" + "01" + "01100" + "00000" + "10" + "0000000000000000";
  const C = (c) => c.charCodeAt(0);

  class Bus {
    constructor(initialData = true) {
      this.mdc = new Line(); this.mdio = new Line();
      this.t = 1000; this.half = 10; this.clock = false; this.data = initialData;
      this.mdc.initial = false; this.mdio.initial = initialData;
    }
    // One clock period: MDIO set while MDC is low, latched at its rising edge.
    bit(value, dataDelay = 5) {
      if (this.data !== !!value) { this.data = !!value; this.mdio.edges.push({ at: this.t + dataDelay, high: this.data }); }
      if (!this.clock) { this.clock = true; this.mdc.edges.push({ at: this.t + this.half, high: true }); }
      if (this.clock) { this.clock = false; this.mdc.edges.push({ at: this.t + 2 * this.half, high: false }); }
      this.t += 2 * this.half;
    }
    bits(s) { for (const ch of s) this.bit(ch === "1"); }
    ones(n) { for (let i = 0; i < n; ++i) this.bit(1); }
    pause(samples) { this.t += samples; }
    // The rising edge of the bit sent `k` bits from now.
    rise(k) { return this.t + k * 2 * this.half + this.half; }
  }
  // decode() takes the Bus by value in C++: the lines here are only read, so a shared copy is enough.
  const decode = (b, window = 0) => {
    const copy = (l) => Object.assign(new Line(), { initial: l.initial, edges: l.edges.slice(), samples: b.t + 1000 });
    const r = new Result();
    M.decode(copy(b.mdc), copy(b.mdio), Dt, { window }, r);
    return r;
  };

  TEST("mdio_ti_read_frame", () => {
    const bus = new Bus();
    bus.ones(32);
    const first = bus.rise(0);
    bus.bits(ReadFrame);
    const last = bus.t - bus.half; // the 16th data bit's rising edge
    bus.ones(4);
    const r = decode(bus);
    CHECK_STR(r.protocol, "MDIO");
    CHECK_EQ(r.events.length, 1);
    if (r.events.length !== 1) return;
    const e = r.events[0];
    CHECK(e.kind === M.Kind.Frame);
    CHECK(M.whole(e));
    CHECK_EQ(M.phy(e), 0x0C);
    CHECK_EQ(M.reg(e), 0x00);
    CHECK_EQ(M.op(e), M.Read);
    CHECK_EQ(M.startBits(e), 1);
    CHECK_EQ(M.turnaround(e), 2);
    CHECK_EQ(M.preamble(e), 32);
    CHECK_EQ(e.value, 0x3100);
    CHECK_EQ(e.bits, 16);
    CHECK_EQ(e.start, first);
    CHECK_EQ(e.end, last + 1);
    CHECK_EQ(e.flags & Problems, 0);
    CHECK(M.direction(e) === C("R"));
    CHECK(r.notes.length === 0);
  });

  TEST("mdio_ti_write_frame", () => {
    const bus = new Bus();
    bus.ones(32); bus.bits(WriteFrame); bus.ones(4);
    const r = decode(bus);
    CHECK_EQ(r.events.length, 1);
    if (r.events.length !== 1) return;
    const e = r.events[0];
    CHECK_EQ(M.op(e), M.Write);
    CHECK_EQ(M.phy(e), 0x0C);
    CHECK_EQ(M.turnaround(e), 2);
    CHECK_EQ(e.value, 0x0000);
    CHECK_EQ(e.flags & Problems, 0);
    CHECK(M.direction(e) === C("W"));
  });

  // After the first frame one idle bit is enough (preamble suppression); none is a framing error.
  TEST("mdio_frames_without_preamble", () => {
    const bus = new Bus();
    bus.ones(32);
    bus.bits(ReadFrame);
    bus.ones(1);
    bus.bits("01" + "01" + "00001" + "00100" + "10" + "1010101111001101"); // PHY 01h register 04h: ABCDh
    bus.bits(WriteFrame); // no idle bit before it
    bus.ones(2);
    const r = decode(bus);
    CHECK_EQ(r.events.length, 3);
    if (r.events.length !== 3) return;
    CHECK_EQ(r.events[0].flags & Problems, 0);
    const e = r.events[1];
    CHECK_EQ(M.phy(e), 0x01);
    CHECK_EQ(M.reg(e), 0x04);
    CHECK_EQ(e.value, 0xABCD);
    CHECK_EQ(M.preamble(e), 1);
    CHECK_EQ(e.flags & Problems, 0);
    CHECK(r.events[2].flags & FramingError);
  });

  // Before 32 ones, where a frame starts is not known: Ambiguous. A whole frame does not change that; 32 ones do.
  TEST("mdio_frames_before_32_ones_are_ambiguous", () => {
    const bus = new Bus();
    bus.ones(3); bus.bits(ReadFrame);
    bus.ones(1); bus.bits(WriteFrame);
    bus.ones(32); bus.bits(WriteFrame);
    bus.ones(1); bus.bits(ReadFrame); // preamble suppressed, after a frame whose start was known
    bus.ones(2);
    const r = decode(bus);
    CHECK_EQ(r.events.length, 4);
    if (r.events.length !== 4) return;
    CHECK(r.events[0].flags & Ambiguous);
    CHECK_EQ(r.events[0].value, 0x3100);
    CHECK_EQ(r.events[1].flags & Problems, Ambiguous); // a whole frame before it is no proof
    CHECK_EQ(r.events[2].flags & Problems, 0);
    CHECK_EQ(r.events[3].flags & Problems, 0);
    CHECK_EQ(r.events[3].value, 0x3100);
  });

  // It takes 32 ones, not fewer: an unanswered read of register 1Fh of PHY 1Fh ends in 28 of them.
  TEST("mdio_alignment_needs_32_ones", () => {
    for (const ones of [16, 28, 31, 32, 40]) {
      const bus = new Bus();
      bus.ones(ones); bus.bits(ReadFrame); bus.ones(2);
      const r = decode(bus);
      CHECK_EQ(r.events.length, 1);
      if (r.events.length !== 1) continue;
      CHECK_EQ((r.events[0].flags & Ambiguous) !== 0, ones < 32);
      CHECK_EQ(M.preamble(r.events[0]), ones);
    }
  });

  // A record that begins inside a stream with its preambles suppressed: no frame read from the wrong bit may pass for a sound one.
  TEST("mdio_misaligned_frames_are_flagged", () => {
    let state = 7;
    const random = () => { state = (Math.imul(state, 1664525) + 1013904223) >>> 0; return state >>> 8; };
    let misalignedUnflagged = 0, frames = 0;
    for (let record = 0; record < 200; ++record) {
      let stream = "";
      const starts = [];
      for (let f = 0; f < 10; ++f) {
        starts.push(stream.length);
        stream += random() & 1 ? "0110" : "0101";
        for (let i = 0; i < 10; ++i) stream += random() & 1 ? "1" : "0";
        stream += "10";
        for (let i = 0; i < 16; ++i) stream += random() & 1 ? "1" : "0";
        stream += "1"; // the one idle bit
      }
      const skip = 1 + random() % 31; // the record begins inside the first frame
      const bus = new Bus(stream[skip - 1] === "1");
      const rises = [];
      for (let i = skip; i < stream.length; ++i) {
        for (const start of starts) if (start === i) rises.push(bus.rise(0));
        bus.bit(stream[i] === "1");
      }
      const r = decode(bus);
      for (const e of r.events) {
        if (e.kind !== M.Kind.Frame) continue;
        ++frames;
        const sent = rises.includes(e.start);
        misalignedUnflagged += !sent && !(e.flags & (Ambiguous | Partial)) ? 1 : 0;
      }
    }
    CHECK(frames > 1000);
    CHECK_EQ(misalignedUnflagged, 0);
  });

  // An MDIO edge after the latching edge counts as one before it does: both ends of the window.
  TEST("mdio_window_reaches_both_sides_of_the_latch", () => {
    const bus = new Bus();
    bus.ones(32);
    bus.bits("01" + "10" + "01100" + "00000" + "10" + "0011000");
    bus.bit(1, 12); // MDIO rises two samples after MDC does: latched as the 0 before it
    bus.bits("00000000");
    bus.ones(2);
    const r = decode(bus, 2);
    CHECK_EQ(r.events.length, 1);
    if (r.events.length === 1) { CHECK(r.events[0].flags & Ambiguous); CHECK_EQ(r.events[0].value, 0x3000); }
    const r1 = decode(bus, 1);
    CHECK_EQ(r1.events.length, 1);
    if (r1.events.length === 1) { CHECK_EQ(r1.events[0].flags & Ambiguous, 0); CHECK_EQ(r1.events[0].value, 0x3000); }
  });

  TEST("mdio_frame_checks", () => {
    const cases = [
      ["01" + "10" + "01100" + "00000" + "11" + "1111111111111111", NoResponse], // a read no PHY answered
      ["01" + "00" + "01100" + "00000" + "10" + "0000000000000000", FramingError], // op code 00
      ["01" + "11" + "01100" + "00000" + "10" + "0000000000000000", FramingError], // op code 11
      ["01" + "01" + "01100" + "00000" + "01" + "0000000000000000", FramingError], // a write turnaround of 01
      ["00" + "01" + "01100" + "00000" + "10" + "0000000000000000", Note], // start 00: clause 45
    ];
    for (const [frame, flags] of cases) {
      const bus = new Bus();
      bus.ones(32); bus.bits(frame); bus.ones(4);
      const r = decode(bus);
      CHECK_EQ(r.events.length, 1);
      if (r.events.length !== 1) continue;
      CHECK_EQ(r.events[0].flags & (ErrorFlags | Note), flags);
      CHECK(M.whole(r.events[0]));
    }
  });

  TEST("mdio_clock_pauses_end_nothing", () => {
    const bus = new Bus();
    bus.ones(32);
    bus.bits("01" + "10" + "01100" + "00000");
    bus.pause(100000); // MDC stops inside the frame
    bus.bits("10" + "0011000100000000");
    bus.pause(100000);
    bus.ones(4);
    const r = decode(bus);
    CHECK_EQ(r.events.length, 1);
    if (r.events.length === 1) { CHECK_EQ(r.events[0].value, 0x3100); CHECK_EQ(r.events[0].flags & Problems, 0); }
  });

  TEST("mdio_record_edges", () => {
    const cut = new Bus(); // the record ends after 19 bits of the frame
    cut.ones(32);
    cut.bits("01" + "10" + "01100" + "00000" + "10" + "001");
    const lastRise = cut.t - cut.half; // the 19th bit's rising edge
    const r = decode(cut);
    CHECK_EQ(r.events.length, 1);
    if (r.events.length === 1) {
      const e = r.events[0];
      CHECK_EQ(e.end, lastRise + 1);
      CHECK(e.flags & Partial);
      CHECK_EQ(e.bits, 19);
      CHECK_EQ(e.value, 0x33011); // 0 1 10 01100 00000 10 001
      CHECK(!M.whole(e));
      CHECK_EQ(M.direction(e), 0);
      CHECK_STR(r.textOf(e).data, "19 of 32 bits");
    }

    const begins = new Bus(false); // the record begins inside a frame: zeros before the first idle bit are a fragment
    begins.bits("0000000"); begins.ones(32); begins.bits(ReadFrame); begins.ones(2);
    const b = decode(begins);
    CHECK_EQ(b.events.length, 2);
    if (b.events.length === 2) {
      CHECK(b.events[0].kind === M.Kind.Fragment);
      CHECK(b.events[0].flags & Partial);
      CHECK_EQ(b.events[1].value, 0x3100);
      CHECK_EQ(b.events[1].flags & Problems, 0);
    }

    // A 1 inside the cut frame reads as an idle bit, so a frame starts after it: Ambiguous.
    const misread = new Bus(false);
    misread.bits("0001000"); misread.ones(32); misread.bits(ReadFrame); misread.ones(2);
    const m = decode(misread);
    CHECK_EQ(m.events.length, 3);
    if (m.events.length === 3) {
      CHECK(m.events[0].kind === M.Kind.Fragment);
      CHECK(m.events[1].flags & Ambiguous);
      CHECK_EQ(m.events[2].value, 0x3100);
      CHECK_EQ(m.events[2].flags & Problems, 0);
    }
  });

  // An MDIO edge within the window of a rising MDC edge: their order is not known.
  TEST("mdio_data_edge_at_the_latch_is_ambiguous", () => {
    const bus = new Bus();
    bus.ones(32);
    bus.bits("01" + "10" + "01100" + "00000" + "10" + "0011000");
    bus.bit(1, 8); // MDIO changes two samples before MDC rises
    bus.bits("00000000");
    bus.ones(2);
    const r = decode(bus, 2);
    CHECK_EQ(r.events.length, 1);
    if (r.events.length === 1) CHECK(r.events[0].flags & Ambiguous);
    const r1 = decode(bus, 1); // with a window of one sample, two apart are in order
    CHECK_EQ(r1.events.length, 1);
    if (r1.events.length === 1) { CHECK_EQ(r1.events[0].flags & Ambiguous, 0); CHECK_EQ(r1.events[0].value, 0x3100); }

    const tie = new Bus(); // on the same sample: ambiguous with the default window, the level before the edge taken
    tie.ones(32);
    tie.bits("01" + "10" + "01100" + "00000" + "10" + "0011000");
    tie.bit(1, 10);
    tie.bits("00000000");
    tie.ones(2);
    const t = decode(tie);
    CHECK_EQ(t.events.length, 1);
    if (t.events.length === 1) { CHECK(t.events[0].flags & Ambiguous); CHECK_EQ(t.events[0].value, 0x3000); }
  });

  TEST("mdio_fast_clock_is_noted", () => {
    const bus = new Bus();
    bus.half = 2; // a half period of 2 samples
    bus.ones(32);
    for (const c of ReadFrame) bus.bit(c === "1", 1);
    bus.bit(1, 1); bus.bit(1, 1);
    const r = decode(bus);
    CHECK_EQ(r.notes.length, 1);
    CHECK_EQ(r.events.length, 1);
    if (r.events.length === 1) CHECK_EQ(r.events[0].value, 0x3100); // on clean edges it still reads

    const middle = new Bus(); // the usual clock, then a fast stretch inside the frame
    middle.ones(32);
    middle.bits("01" + "10" + "01100" + "00000" + "10");
    middle.half = 2;
    for (const c of "00110001") middle.bit(c === "1", 1);
    middle.half = 10;
    middle.bits("00000000");
    middle.ones(2);
    const m = decode(middle);
    CHECK_EQ(m.notes.length, 1);
    CHECK_EQ(m.events.length, 1);
    if (m.events.length === 1) CHECK_EQ(m.events[0].value, 0x3100);
  });

  // Clause 45 (start 00): the op code says what the 16 bits are, and the turnaround is checked by who drives them.
  TEST("mdio_clause_45_op_codes_and_turnaround", () => {
    const cases = [
      ["00" + "00" + "01100" + "00011" + "10" + "0011000100000000", "A", 0, "C45 address", "PRT 0C DEV 03 address 0x3100  ST 00 OP 00 TA 10 pre 32", "0C.03 A"],
      ["00" + "01" + "01100" + "00011" + "10" + "1010101111001101", "W", 0, "C45 write", "PRT 0C DEV 03 write 0xABCD  ST 00 OP 01 TA 10 pre 32", "0C.03 W"],
      ["00" + "11" + "01100" + "00011" + "10" + "0011000100000000", "R", 0, "C45 read", "PRT 0C DEV 03 read 0x3100  ST 00 OP 11 TA 10 pre 32", "0C.03 R"],
      ["00" + "10" + "01100" + "00011" + "00" + "0011000100000000", "I", 0, "C45 read+inc", "PRT 0C DEV 03 read+inc 0x3100  ST 00 OP 10 TA 00 pre 32", "0C.03 I"],
      // No device answers a read or a read-increment: the turnaround's second bit stays high.
      ["00" + "11" + "01100" + "00011" + "11" + "1111111111111111", "R", NoResponse, "C45 read", null, "0C.03 R"],
      ["00" + "10" + "01100" + "00011" + "11" + "1111111111111111", "I", NoResponse, "C45 read+inc", null, "0C.03 I"],
      // The station drives an address or a write: its turnaround is 10.
      ["00" + "00" + "01100" + "00011" + "11" + "0011000100000000", "A", FramingError, "C45 address", null, "0C.03 A"],
      ["00" + "01" + "01100" + "00011" + "00" + "0011000100000000", "W", FramingError, "C45 write", null, "0C.03 W"],
    ];
    for (const [frame, dir, flags, type, data, label] of cases) {
      const bus = new Bus();
      bus.ones(32); bus.bits(frame); bus.ones(2);
      const r = decode(bus);
      CHECK_EQ(r.events.length, 1);
      if (r.events.length !== 1) continue;
      const e = r.events[0];
      CHECK(M.clause45(e));
      CHECK_EQ(M.direction(e), C(dir));
      CHECK_EQ(M.deviceDrives(e), dir === "R" || dir === "I");
      CHECK_EQ(e.flags, Note | flags);
      CHECK_EQ(M.phy(e), 0x0C);
      CHECK_EQ(M.reg(e), 0x03);
      const t = r.textOf(e);
      CHECK_STR(t.type, type);
      CHECK_STR(t.label, label);
      if (data) CHECK_STR(t.data, data);
    }
    const bad = new Bus(); // clause 22 with op code 11: neither a read nor a write
    bad.ones(32); bad.bits("01" + "11" + "01100" + "00000" + "10" + "0011000100000000"); bad.ones(2);
    const rb = decode(bad);
    CHECK_EQ(rb.events.length, 1);
    if (rb.events.length === 1) {
      const e = rb.events[0];
      CHECK(!M.clause45(e));
      CHECK_EQ(M.direction(e), 0);
      CHECK_EQ(e.flags, FramingError);
      const t = rb.textOf(e);
      CHECK_STR(t.label, "0C:?00");
      CHECK(t.data.indexOf("PHY 0C reg 00 op?") === 0, t.data);
      CHECK_STR(t.type, "Frame");
    }
    const bus = new Bus(); // clause 22 read and write
    bus.ones(32); bus.bits(ReadFrame); bus.ones(1); bus.bits(WriteFrame); bus.ones(2);
    const r = decode(bus);
    CHECK_EQ(r.events.length, 2);
    if (r.events.length === 2) { CHECK(M.direction(r.events[0]) === C("R")); CHECK(M.direction(r.events[1]) === C("W")); }
  });

  TEST("mdio_beyond_512_frames", () => {
    const bus = new Bus();
    bus.ones(32);
    const n = 600;
    for (let i = 0; i < n; ++i) {
      let f = "01" + (i & 1 ? "01" : "10");
      for (let k = 4; k >= 0; --k) f += (i >> k) & 1; // PHY i % 32
      f += "00010" + "10";
      for (let k = 15; k >= 0; --k) f += (i >> k) & 1; // data i
      bus.bits(f);
      bus.ones(1);
    }
    bus.ones(2);
    const r = decode(bus);
    CHECK_EQ(r.events.length, n);
    let wrong = 0;
    r.events.forEach((e, i) => {
      wrong += e.value !== i || M.phy(e) !== (i & 31) || M.reg(e) !== 2 || (e.flags & Problems) || M.direction(e) !== C(i & 1 ? "W" : "R") ? 1 : 0;
    });
    CHECK_EQ(wrong, 0);
  });

  TEST("mdio_text", () => {
    const bus = new Bus();
    bus.ones(32); bus.bits(ReadFrame); bus.ones(1); bus.bits(WriteFrame); bus.ones(2);
    const r = decode(bus);
    CHECK_EQ(r.events.length, 2);
    if (r.events.length !== 2) return;
    const t = r.textOf(r.events[0]);
    CHECK_STR(t.type, "Read");
    CHECK_STR(t.data, "PHY 0C reg 00 read 0x3100  ST 01 OP 10 TA 10 pre 32");
    CHECK_STR(t.label, "0C:R00");
    const w = r.textOf(r.events[1]);
    CHECK_STR(w.type, "Write");
    CHECK(w.data.indexOf("PHY 0C reg 00 write 0x0000") === 0, w.data);
    CHECK_STR(w.label, "0C:W00");
  });

  // MDC at 2.5 MHz and MDIO changing 100 ns after each rising edge, sampled at periods that divide neither, at every phase.
  TEST("mdio_frames_at_fractional_sample_periods", () => {
    const frames = [ReadFrame, WriteFrame, "01" + "01" + "00001" + "00100" + "10" + "1010101111001101"];
    for (const period of [8.0, 13.0, 27.0, 37.0]) { // ns a sample
      let wrong = 0;
      for (let phase = 0; phase < 16; ++phase) {
        let stream = "1".repeat(40);
        for (const frame of frames) stream += frame + "1".repeat(33);
        const mdc = new Signal(), mdio = new Signal();
        const start = (500 + phase * period / 16.0) * 1e-9;
        mdc.hold(false, start);
        mdio.hold(true, start + 300e-9); // each bit is on the line from 100 ns after the rise before its own
        for (const bit of stream) {
          mdc.hold(false, 200e-9);
          mdc.hold(true, 200e-9);
          mdio.hold(bit === "1", 400e-9);
        }
        mdc.hold(false, 2000e-9);
        const dt = period * 1e-9;
        const r = new Result();
        M.decode(digital(mdc, dt, mdc.t), digital(mdio, dt, mdc.t), dt, {}, r);
        let ok = r.events.length === 3 && r.notes.length === 0;
        if (ok) {
          const e = r.events;
          ok = !e[0].flags && e[0].value === 0x3100 && M.direction(e[0]) === C("R") &&
            !e[1].flags && e[1].value === 0x0000 && M.direction(e[1]) === C("W") &&
            !e[2].flags && e[2].value === 0xABCD && M.phy(e[2]) === 0x01 && M.reg(e[2]) === 0x04 && M.preamble(e[2]) === 33;
        }
        wrong += ok ? 0 : 1;
      }
      CHECK_EQ(wrong, 0, `period ${period}`);
    }
  });

  // The 32 ones count in a row, also those read as the end of a frame that began on the wrong bit.
  TEST("mdio_ones_at_the_end_of_a_misread_frame_count", () => {
    for (const ones of [31, 32]) {
      const bus = new Bus(false);
      bus.bits("0010");
      bus.ones(30);
      bus.bits("0"); // the misread frame's last bit
      bus.ones(ones);
      bus.bits(ReadFrame);
      bus.ones(2);
      const r = decode(bus);
      CHECK_EQ(r.events.length, 3);
      if (r.events.length !== 3) continue;
      CHECK(r.events[0].kind === M.Kind.Fragment);
      CHECK(r.events[1].flags & Ambiguous);
      CHECK_EQ(r.events[2].value, 0x3100);
      CHECK_EQ((r.events[2].flags & Ambiguous) !== 0, ones < 32);
      CHECK_EQ(M.preamble(r.events[2]), ones);
    }
    const bus = new Bus(false); // ones at the end of the misread frame and after it: 20 and 12 are 32
    bus.bits("0010");
    bus.ones(10);
    bus.bits("0");
    bus.ones(20); // the misread frame ends here: 0, 10 ones, 0, 20 ones
    bus.ones(12);
    bus.bits(ReadFrame);
    bus.ones(2);
    const r = decode(bus);
    CHECK_EQ(r.events.length, 3);
    if (r.events.length === 3) { CHECK_EQ(r.events[2].flags & Problems, 0); CHECK_EQ(M.preamble(r.events[2]), 12); }
  });
}
