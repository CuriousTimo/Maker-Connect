// zoyi_gui's `tests/decode_modbus_test.cpp` (`cfb0c0d`, MIT), test by test, for check.js.
// Modbus RTU on a synthetic line, MARK = 1: 384 kS/s at 19200 Bd, 20 samples a bit, 8E1 (220 samples a
// character: t1.5 is 330 samples, t3.5 is 770). Built from whole-sample runs so the gap limits are tested to the sample.
{
  const { Line, digitize, Result, ErrorFlags, NotChecked, Note, Partial, Ambiguous, CheckError, FramingError, ParityError, TimingError } = DEC;
  const { Kind } = MODBUS;
  const Bit = 20, Char = 11 * Bit;
  const Dt = 1 / 384000;
  const Problems = ErrorFlags | NotChecked | Note | Partial | Ambiguous;
  const div = (a, b) => Math.trunc(a / b); // int64 division
  // Read Holding Registers from slave 17, three registers from 006Bh, with its CRC 8776h (low byte first).
  const Request = [0x11, 0x03, 0x00, 0x6B, 0x00, 0x03, 0x76, 0x87];

  // The test's own CRC.
  const crcOf = (bytes) => {
    let value = 0xFFFF;
    for (const byte of bytes) {
      value ^= byte;
      for (let i = 0; i < 8; ++i) value = value & 1 ? (value >>> 1) ^ 0xA001 : value >>> 1;
    }
    return value;
  };
  const withCrc = (bytes) => { const v = crcOf(bytes); return [...bytes, v & 0xFF, (v >> 8) & 0xFF]; };

  // A line as runs of whole samples.
  class Gen {
    constructor() { this.line = new Line(); this.level = true; this.bit = Bit; this.parity = true; }
    hold(l, n) {
      l = !!l;
      if (n <= 0) return;
      if (this.line.samples === 0) this.line.initial = l;
      else if (l !== this.level) this.line.edges.push({ at: this.line.samples, high: l });
      this.level = l;
      this.line.samples += n;
    }
    idle(characters = 4) { this.hold(true, characters * 11 * this.bit); }
    // last: the level of the character's last bit (the stop bit, or the second of two).
    character(value, parityFlip = 0, last = 1) {
      this.hold(false, this.bit);
      let ones = 0;
      for (let i = 0; i < 8; ++i) { this.hold((value >> i) & 1, this.bit); ones += (value >> i) & 1; }
      this.hold(this.parity ? !!((ones & 1) ^ parityFlip) : true, this.bit);
      this.hold(last !== 0, this.bit);
    }
    frame(bytes) { for (const b of bytes) this.character(b); }
    points() { return this.line.samples; }
  }

  const decode = (g, o = {}, dt = Dt) => { const r = new Result(); MODBUS.decode(g.line, dt, o, r); return r; };
  // One frame with four characters of idle on both sides.
  const one = (bytes) => { const g = new Gen(); g.idle(); g.frame(bytes); g.idle(); return g; };
  const checkRequest = (r, e) => {
    const pdu = [0x03, 0x00, 0x6B, 0x00, 0x03];
    CHECK(e.kind === Kind.Frame);
    CHECK_EQ(e.value, 0x11);
    CHECK_EQ(e.count, 5); // the function code and its data
    CHECK(e.count === 5 && r.payload(e).every((b, i) => b === pdu[i]));
    CHECK_EQ(e.aux, 8);
    CHECK_EQ(e.check, 0x8776);
    CHECK_EQ(e.checkCalc, 0x8776);
    CHECK_EQ(e.flags & Problems, 0);
  };

  // The CRC catalogue's check value of CRC-16/MODBUS: "123456789" gives 4B37h.
  TEST("modbus_crc16_check_value", () => {
    let value = 0xFFFF;
    for (const c of "123456789") value = MODBUS.crc16(value, c.charCodeAt(0));
    CHECK_EQ(value, 0x4B37);
    CHECK_EQ(crcOf([..."123456789"].map((c) => c.charCodeAt(0))), 0x4B37); // the test's own
    CHECK_EQ(crcOf([0x11, 0x03, 0x00, 0x6B, 0x00, 0x03]), 0x8776);
  });

  TEST("modbus_frame_with_address_pdu_and_crc", () => {
    const r = decode(one(Request));
    CHECK_STR(r.protocol, "Modbus RTU");
    CHECK_EQ(r.events.length, 1);
    if (r.events.length === 1) {
      checkRequest(r, r.events[0]);
      CHECK_EQ(r.events[0].start, 4 * Char); // the first START
      CHECK_EQ(r.events[0].end, 12 * Char); // the end of the last stop bit
    }
    CHECK(r.notes.length === 0);
  });

  TEST("modbus_inverted_line_and_no_parity_with_two_stop_bits", () => {
    // An idle-low line: the panel digitizes it with invert.
    const g = one(Request);
    const v = new Float32Array(g.points());
    for (let i = 0; i < v.length; ++i) v[i] = g.line.levelAt(i) ? 0 : 3.3;
    const r = new Result();
    MODBUS.decode(digitize(v, v.length, 1.65, 0.2, true), Dt, {}, r);
    CHECK_EQ(r.events.length, 1);
    if (r.events.length === 1) checkRequest(r, r.events[0]);

    const o = { parity: UART.Parity.None, stopBits: 2 };
    const two = new Gen();
    two.parity = false;
    two.idle(); two.frame(Request); two.idle();
    const r2 = decode(two, o);
    CHECK_EQ(r2.events.length, 1);
    if (r2.events.length === 1) checkRequest(r2, r2.events[0]);

    const second = new Gen(); // the second stop bit is checked too
    second.parity = false;
    second.idle();
    second.frame([0x11, 0x03, 0x00, 0x6B, 0x00, 0x03, 0x76]);
    second.character(0x87, 0, 0);
    second.idle();
    const r3 = decode(second, o);
    CHECK_EQ(r3.events.length, 1);
    if (r3.events.length) CHECK(r3.events[0].flags & FramingError);
  });

  // 3.5 character times of silence end a frame; less keeps it open, and more than 1.5 is a timing error.
  TEST("modbus_silent_intervals", () => {
    const cases = [[0, 1, false], [div(Char * 3, 2), 1, false], [div(Char * 3, 2) + 2, 1, true], [Char * 3, 1, true],
      [div(Char * 7, 2) - 2, 1, true], [div(Char * 7, 2), 2, false], [Char * 5, 2, false]];
    for (const [gap, frames, timing] of cases) {
      const g = new Gen();
      g.idle();
      g.frame([0x11, 0x03, 0x00, 0x6B]);
      g.hold(true, gap);
      g.frame([0x00, 0x03, 0x76, 0x87]);
      g.idle();
      const r = decode(g);
      CHECK_EQ(r.events.length, frames, `gap ${gap}`);
      if (!r.events.length) continue;
      CHECK_EQ((r.events[0].flags & TimingError) !== 0, timing, `gap ${gap}`);
      if (frames === 1) { // the gap changes no byte: the same frame, its CRC right
        CHECK_EQ(r.events[0].count, 5);
        CHECK_EQ(r.events[0].flags & (CheckError | NotChecked), 0);
      }
    }
  });

  // Above 19200 Bd the two times are fixed: 750 us and 1.750 ms, whatever the character time.
  TEST("modbus_fixed_times_above_19200_baud", () => {
    const o = { baud: 115200 };
    const dt = 1 / 1152000; // ten samples a bit: a character is 110, 1 ms is 1152
    const cases = [[385, 1, false], [1152, 1, true], [2014, 1, true], [2016, 2, false]];
    for (const [gap, frames, timing] of cases) {
      const g = new Gen();
      g.bit = 10;
      g.hold(true, 3000);
      g.frame([0x11, 0x03, 0x00, 0x6B]);
      g.hold(true, gap);
      g.frame([0x00, 0x03, 0x76, 0x87]);
      g.hold(true, 3000);
      const r = decode(g, o, dt);
      CHECK_EQ(r.events.length, frames, `gap ${gap}`);
      if (r.events.length) CHECK_EQ((r.events[0].flags & TimingError) !== 0, timing, `gap ${gap}`);
    }
  });

  TEST("modbus_wrong_crc_parity_and_stop_bit", () => {
    const bad = [...Request];
    bad[7] ^= 0x01;
    const r = decode(one(bad));
    CHECK_EQ(r.events.length, 1);
    if (r.events.length === 1) {
      CHECK(r.events[0].flags & CheckError);
      CHECK_EQ(r.events[0].check, 0x8676);
      CHECK_EQ(r.events[0].checkCalc, 0x8776);
    }

    const parity = new Gen();
    parity.idle();
    parity.frame([0x11, 0x03, 0x00]);
    parity.character(0x6B, 1); // its parity bit the other way
    parity.frame([0x00, 0x03, 0x76, 0x87]);
    parity.idle();
    const rp = decode(parity);
    CHECK_EQ(rp.events.length, 1);
    if (rp.events.length === 1) {
      CHECK(rp.events[0].flags & ParityError);
      CHECK_EQ(rp.events[0].flags & (CheckError | FramingError), 0); // the byte itself was right
    }

    const stop = new Gen();
    stop.idle();
    stop.frame([0x11, 0x03, 0x00]);
    stop.character(0x6B, 0, 0); // a stop bit at space
    stop.frame([0x00, 0x03, 0x76, 0x87]);
    stop.idle();
    const rs = decode(stop);
    CHECK(rs.events.length >= 1);
    if (rs.events.length) CHECK(rs.events[0].flags & FramingError);
  });

  TEST("modbus_exception_response_is_noted", () => {
    const r = decode(one(withCrc([0x11, 0x83, 0x02]))); // function 03 with its top bit set, code 02
    CHECK_EQ(r.events.length, 1);
    if (r.events.length !== 1) return;
    const e = r.events[0];
    CHECK(e.flags & Note);
    CHECK_EQ(e.flags & (ErrorFlags | NotChecked), 0);
    CHECK_EQ(e.count, 2);
    if (e.count === 2) { CHECK_EQ(r.payload(e)[0], 0x83); CHECK_EQ(r.payload(e)[1], 0x02); }
  });

  TEST("modbus_frame_lengths", () => {
    const r = decode(one([0x11, 0x03, 0x00])); // fewer than address, function and CRC
    CHECK_EQ(r.events.length, 1);
    if (r.events.length === 1) {
      CHECK_EQ(r.events[0].flags & (FramingError | NotChecked), FramingError | NotChecked);
      CHECK_EQ(r.events[0].value, 0x11);
      CHECK_EQ(r.events[0].count, 2); // every byte after the address is shown
    }

    const longest = [0x11, 0x10];
    for (let i = 0; i < 252; ++i) longest.push(i & 0xFF);
    const r2 = decode(one(withCrc(longest))); // 256 bytes: the largest frame
    CHECK_EQ(r2.events.length, 1);
    if (r2.events.length === 1) {
      CHECK_EQ(r2.events[0].count, 253);
      CHECK_EQ(r2.events[0].aux, 256);
      if (r2.events[0].count === 253) CHECK_EQ(r2.payload(r2.events[0])[252], 251);
      CHECK_EQ(r2.events[0].flags & Problems, 0);
    }

    longest.push(0xEE);
    const r3 = decode(one(withCrc(longest))); // 257 bytes
    CHECK_EQ(r3.events.length, 1);
    if (r3.events.length === 1) {
      CHECK(r3.events[0].flags & FramingError);
      CHECK_EQ(r3.events[0].count, 253);
      CHECK_EQ(r3.events[0].aux, 257);
    }
  });

  // More than 65535 characters with no silent interval: one frame, too long, that stays open to the end.
  TEST("modbus_endless_frame_does_not_wrap", () => {
    const g = new Gen();
    g.idle();
    g.character(0x11);
    g.character(0x03);
    for (let i = 0; i < 65540; ++i) g.character(0x83);
    g.idle();
    const r = decode(g);
    CHECK_EQ(r.events.length, 1);
    if (r.events.length !== 1) return;
    const e = r.events[0];
    CHECK(e.kind === Kind.Frame);
    CHECK_EQ(e.value, 0x11);
    CHECK_EQ(e.count, 253);
    if (e.count) CHECK_EQ(r.payload(e)[0], 0x03);
    CHECK_EQ(e.aux, 65542);
    CHECK(e.flags & FramingError);
    CHECK_EQ(e.flags & Note, 0);
    CHECK_EQ(e.end, g.points() - 4 * Char); // the end of the last stop bit
  });

  TEST("modbus_record_edges", () => {
    const cut = new Gen(); // the record ends 1.5 characters after the last byte: more may follow
    cut.idle(); cut.frame(Request); cut.hold(true, div(Char * 3, 2));
    const r = decode(cut);
    CHECK_EQ(r.events.length, 1);
    if (r.events.length === 1) {
      CHECK_EQ(r.events[0].flags & (Partial | NotChecked), Partial | NotChecked);
      CHECK_EQ(r.events[0].flags & CheckError, 0);
      CHECK_EQ(r.events[0].count, 7); // no byte is known to be the CRC: all are data
    }

    const inside = new Gen(); // the record ends inside a character
    inside.idle(); inside.frame([0x11, 0x03, 0x00]); inside.hold(false, 3 * Bit);
    const ri = decode(inside);
    CHECK_EQ(ri.events.length, 1);
    if (ri.events.length === 1) {
      CHECK(ri.events[0].flags & Partial);
      CHECK_EQ(ri.events[0].count, 2);
      CHECK_EQ(ri.events[0].end, inside.points());
    }

    const begins = new Gen(); // the record begins inside a frame
    begins.hold(true, Char);
    begins.frame([0x00, 0x03, 0x76, 0x87]);
    begins.idle();
    const second = begins.points();
    begins.frame(Request);
    begins.idle();
    const rb = decode(begins);
    CHECK_EQ(rb.events.length, 2);
    if (rb.events.length === 2) {
      CHECK(rb.events[0].kind === Kind.Fragment);
      CHECK(rb.events[0].flags & Partial);
      CHECK_EQ(rb.events[0].start, Char);
      CHECK(rb.events[0].end <= second);
      CHECK_EQ(rb.events[1].start, second);
      checkRequest(rb, rb.events[1]);
      CHECK_STR(rb.textOf(rb.events[0]).type, "Fragment");
    }

    const low = new Gen(); // the record begins low, inside a character
    low.hold(false, 3 * Bit);
    low.hold(true, 2 * Bit);
    low.idle(); low.frame(Request); low.idle();
    const rl = decode(low);
    CHECK_EQ(rl.events.length, 2);
    if (rl.events.length === 2) {
      CHECK(rl.events[0].kind === Kind.Fragment);
      CHECK_EQ(rl.events[0].start, 0);
      checkRequest(rl, rl.events[1]);
    }
  });

  TEST("modbus_beyond_512_frames", () => {
    const g = new Gen();
    g.idle();
    const n = 600;
    for (let i = 0; i < n; ++i) { g.frame(withCrc([1 + (i % 247), 0x03, (i >> 8) & 0xFF, i & 0xFF, 0x00, 0x01])); g.idle(); }
    const r = decode(g);
    CHECK_EQ(r.events.length, n);
    let wrong = 0;
    r.events.forEach((e, i) => {
      const p = r.payload(e);
      wrong += e.value !== 1 + (i % 247) || e.flags || e.count !== 5 || !p || p[1] !== ((i >> 8) & 0xFF) || p[2] !== (i & 0xFF) ? 1 : 0;
    });
    CHECK_EQ(wrong, 0);
  });

  TEST("modbus_sample_rate_and_options", () => {
    const g = new Gen(); // 57.6 kS/s: three samples a bit
    g.bit = 3;
    g.idle(); g.frame(Request); g.idle();
    const r = decode(g, {}, 1 / 57600);
    CHECK_EQ(r.notes.length, 1);
    CHECK_EQ(r.events.length, 1); // on clean edges it still reads
    if (r.events.length === 1) checkRequest(r, r.events[0]);

    const slow = decode(one(Request), {}, 1 / 19200); // one sample a bit
    CHECK_EQ(slow.events.length, 0);
    CHECK_EQ(slow.notes.length, 1);
    const none = decode(one(Request), { baud: 0 });
    CHECK_EQ(none.events.length, 0);
  });

  TEST("modbus_text", () => {
    const g = new Gen();
    g.idle(); g.frame(Request);
    g.idle(); g.frame(withCrc([0x11, 0x83, 0x02]));
    g.idle(); g.frame(withCrc([0x00, 0x06, 0x00, 0x01, 0x00, 0x02]));
    g.idle();
    const r = decode(g);
    CHECK_EQ(r.events.length, 3);
    if (r.events.length !== 3) return;
    const t = r.textOf(r.events[0]);
    CHECK_STR(t.type, "Frame");
    CHECK_STR(t.data, "addr 17 fn 03 Read Holding Registers  03 00 6B 00 03  CRC rx 8776 calc 8776");
    CHECK_STR(t.label, "11 F03");
    const x = r.textOf(r.events[1]);
    CHECK_STR(x.type, "Exception");
    CHECK(x.data.indexOf("addr 17 fn 03 exception 02") === 0, x.data);
    const b = r.textOf(r.events[2]);
    CHECK(b.data.indexOf("broadcast fn 06 Write Single Register") === 0, b.data);
    const bad = { ...r.events[0] };
    bad.flags |= NotChecked;
    CHECK(r.textOf(bad).data.includes("CRC not received"));
  });

  // A line built in seconds, so a bit is no whole number of samples. 8E1.
  const character = (s, value, bit) => {
    s.hold(false, bit);
    let ones = 0;
    for (let i = 0; i < 8; ++i) { s.hold(!!((value >> i) & 1), bit); ones += (value >> i) & 1; }
    s.hold(!!(ones & 1), bit);
    s.hold(true, bit);
  };
  const frame = (s, bytes, bit) => { for (const b of bytes) character(s, b, bit); };
  // The request in two halves with `gap` seconds between them, sent at `sent` Bd, the record's first sample `phase` of a sample early.
  const halves = (sent, rate, gap, phase, o) => {
    const bit = 1 / sent, dt = 1 / rate;
    const s = new Signal();
    s.hold(true, 5 * 11 * bit + 2e-3 + phase * dt);
    frame(s, [0x11, 0x03, 0x00, 0x6B], bit);
    s.hold(true, gap);
    frame(s, [0x00, 0x03, 0x76, 0x87], bit);
    s.hold(true, 5 * 11 * bit + 2e-3);
    const r = new Result();
    MODBUS.decode(digital(s, dt), dt, o, r);
    return r;
  };

  // The two gap limits where a bit is no whole number of samples, at every phase of the sample clock.
  TEST("modbus_gap_limits_at_fractional_samples_per_bit", () => {
    const rates = [[19200, 1e6], [38400, 1.25e6], [19200, 100e3], [9600, 500e3], [2400, 125e3], [115200, 1.25e6], [4800, 25e3]];
    for (const [baud, rate] of rates) {
      const o = { baud };
      const dt = 1 / rate, ch = 11 / baud;
      const t15 = baud > 19200 ? 750e-6 : 1.5 * ch;
      const t35 = baud > 19200 ? 1750e-6 : 3.5 * ch;
      const cases = [[t15, 1, false], [t15 + 3 * dt, 1, true], [t35 - 3 * dt, 1, true], [t35, 2, false]];
      for (const [gap, frames, timing] of cases) {
        let wrong = 0;
        for (let phase = 0; phase < 32; ++phase) {
          const r = halves(baud, rate, gap, phase / 32, o);
          let ok = r.events.length === frames;
          if (ok) ok = ((r.events[0].flags & TimingError) !== 0) === timing;
          if (ok && frames === 1) ok = r.events[0].count === 5 && !(r.events[0].flags & (CheckError | NotChecked | FramingError));
          wrong += ok ? 0 : 1;
        }
        CHECK_EQ(wrong, 0, `baud ${baud} rate ${rate} gap ${gap}`);
      }
    }
  });

  // Whole frames at rates where a bit is no whole number of samples.
  TEST("modbus_frames_at_fractional_samples_per_bit", () => {
    const rates = [[9600, 1e6], [19200, 250e3], [57600, 500e3], [115200, 625e3], [4800, 25e3]];
    for (const [baud, rate] of rates) {
      const bit = 1 / baud, dt = 1 / rate;
      const idle = baud > 19200 ? 1750e-6 : 38.5 * bit;
      let wrong = 0;
      for (let phase = 0; phase < 16; ++phase) {
        const s = new Signal();
        s.hold(true, idle + (4 + phase / 16) * dt);
        for (let i = 0; i < 3; ++i) {
          frame(s, withCrc([0x21 + i, 0x04, phase, 0xA5, 0x00, i]), bit);
          s.hold(true, idle + (3 + i) * dt);
        }
        const r = new Result();
        MODBUS.decode(digital(s, dt), dt, { baud }, r);
        let ok = r.events.length === 3;
        for (let i = 0; ok && i < 3; ++i) {
          const e = r.events[i];
          ok = e.kind === Kind.Frame && !e.flags && e.value === 0x21 + i && e.count === 5 && r.payload(e)[1] === phase && r.payload(e)[4] === i;
        }
        wrong += ok ? 0 : 1;
      }
      CHECK_EQ(wrong, 0, `baud ${baud} rate ${rate}`);
    }
  });

  // Above 19200 Bd t1.5 is 750 us to the sample: 864 samples here.
  TEST("modbus_fixed_inter_character_time_is_750_us", () => {
    const o = { baud: 115200 };
    const dt = 1 / 1152000;
    for (const [gap, timing] of [[864, false], [865, false], [866, true], [900, true]]) { // one sample of tolerance
      const g = new Gen();
      g.bit = 10;
      g.hold(true, 3000);
      g.frame([0x11, 0x03, 0x00, 0x6B]);
      g.hold(true, gap);
      g.frame([0x00, 0x03, 0x76, 0x87]);
      g.hold(true, 3000);
      const r = decode(g, o, dt);
      CHECK_EQ(r.events.length, 1);
      if (r.events.length) CHECK_EQ((r.events[0].flags & TimingError) !== 0, timing, `gap ${gap}`);
    }
  });

  // Before the first frame the idle is counted from the end of the character before it.
  TEST("modbus_first_frame_needs_t35_after_the_character_before_it", () => {
    const cases = [[div(Char * 5, 2), 2], [div(Char * 7, 2) - 5 * Bit, 2], [div(Char * 7, 2) - 2, 2], [div(Char * 7, 2), 3]];
    for (const [gap, events] of cases) {
      const g = new Gen();
      g.hold(true, Char);
      g.frame([0x03, 0xFE]);
      g.hold(true, gap);
      g.frame([0x76, 0x87]);
      g.idle();
      const request = g.points();
      g.frame(Request);
      g.idle();
      const r = decode(g);
      CHECK_EQ(r.events.length, events, `gap ${gap}`);
      if (r.events.length !== events) continue;
      CHECK(r.events[0].kind === Kind.Fragment);
      CHECK_EQ(r.events[0].start, Char);
      CHECK_EQ(r.events[r.events.length - 1].start, request);
      checkRequest(r, r.events[r.events.length - 1]);
      if (events === 3) { // two bytes with t3.5 on both sides: a frame, too short
        CHECK(r.events[1].kind === Kind.Frame);
        CHECK_EQ(r.events[1].aux, 2);
        CHECK(r.events[1].flags & FramingError);
      }
    }
  });

  // A break that begins t3.5 or more after a frame ends it whole; one that begins sooner is a FramingError of that frame.
  TEST("modbus_break_after_the_silent_interval_ends_the_frame", () => {
    for (const [gap, whole] of [[div(Char * 7, 2), true], [Char * 5, true], [Char * 2, false]]) {
      const g = new Gen();
      g.idle();
      g.frame(Request);
      g.hold(true, gap);
      g.hold(false, 2 * Char); // a break
      g.idle();
      const r = decode(g);
      CHECK_EQ(r.events.length, 1, `gap ${gap}`);
      if (r.events.length !== 1) continue;
      if (whole) { checkRequest(r, r.events[0]); CHECK_EQ(r.events[0].end, 12 * Char); }
      else CHECK(r.events[0].flags & FramingError);
    }
  });

  // The line falls a quarter of a bit before the record's end: a START too short for UART.decode to read.
  TEST("modbus_line_low_at_the_record_end", () => {
    const whole = new Gen();
    whole.idle(); whole.frame(Request); whole.idle(); // 4 characters
    whole.hold(false, div(Bit, 4));
    const r = decode(whole);
    CHECK_EQ(r.events.length, 1);
    if (r.events.length === 1) checkRequest(r, r.events[0]);

    const cut = new Gen();
    cut.idle(); cut.frame(Request); cut.hold(true, 3 * Char); cut.hold(false, div(Bit, 4));
    const rc = decode(cut);
    CHECK_EQ(rc.events.length, 1);
    if (rc.events.length === 1) {
      CHECK_EQ(rc.events[0].flags & (Partial | NotChecked), Partial | NotChecked);
      CHECK_EQ(rc.events[0].count, 7);
    }

    // The silence is counted up to the fall, not up to the record's end.
    const late = new Gen();
    late.idle(); late.frame(Request); late.hold(true, div(7 * Char, 2) - 3); late.hold(false, div(Bit, 4));
    const rl = decode(late);
    CHECK_EQ(rl.events.length, 1);
    if (rl.events.length === 1) {
      CHECK_EQ(rl.events[0].flags & (Partial | NotChecked), Partial | NotChecked);
      CHECK_EQ(rl.events[0].count, 7);
    }
  });

  // The record ends inside a frame's first character: a frame of no bytes, Partial.
  TEST("modbus_record_ends_in_a_frame_first_character", () => {
    const g = new Gen();
    g.idle(); g.frame(Request); g.idle();
    const start = g.points();
    g.hold(false, Bit); // START
    g.hold(true, 3 * Bit); // three data bits, then the record ends
    const r = decode(g);
    CHECK_EQ(r.events.length, 2);
    if (r.events.length !== 2) return;
    checkRequest(r, r.events[0]);
    const e = r.events[1];
    CHECK(e.kind === Kind.Frame);
    CHECK_EQ(e.start, start);
    CHECK_EQ(e.end, g.points());
    CHECK_EQ(e.flags, Partial | NotChecked);
    CHECK_EQ(e.bits, 0);
    CHECK_EQ(e.aux, 0);
    CHECK_EQ(e.count, 0);
    CHECK_STR(r.textOf(e).data, "the record ends in its first character");

    const only = new Gen(); // nothing but idle and the cut character
    only.idle(); only.hold(false, Bit); only.hold(true, 3 * Bit);
    const ro = decode(only);
    CHECK_EQ(ro.events.length, 1);
    if (ro.events.length === 1) CHECK_EQ(ro.events[0].flags, Partial | NotChecked);
  });

  // A sender whose clock is 1 % fast replies after its own 3.5 characters; clockTolerance allows for it.
  TEST("modbus_clock_tolerance", () => {
    const baud = 9600, rate = 1e6;
    const exact = { baud }, lenient = { baud, clockTolerance: 0.02 };
    let merged = 0, split = 0, late = 0, slow = 0, slowAllowed = 0;
    for (let phase = 0; phase < 16; ++phase) {
      const fast = baud * 1.01, ch = 11 / fast;
      merged += halves(fast, rate, 3.5 * ch, phase / 16, exact).events.length === 1 ? 1 : 0;
      const r = halves(fast, rate, 3.5 * ch, phase / 16, lenient);
      split += r.events.length === 2 && !(r.events[0].flags & TimingError) ? 1 : 0;
      // 3.3 characters is under t3.5 on any clock within 2 %.
      const l = halves(baud, rate, 3.3 * 11 / baud, phase / 16, lenient);
      late += l.events.length === 1 && (l.events[0].flags & TimingError) ? 1 : 0;
      // 1.5 characters of a clock 1.5 % slow.
      const slowBaud = baud / 1.015;
      const s = halves(slowBaud, rate, 1.5 * 11 / slowBaud, phase / 16, exact);
      slow += s.events.length === 1 && (s.events[0].flags & TimingError) ? 1 : 0;
      const sa = halves(slowBaud, rate, 1.5 * 11 / slowBaud, phase / 16, lenient);
      slowAllowed += sa.events.length === 1 && !(sa.events[0].flags & TimingError) ? 1 : 0;
    }
    CHECK_EQ(merged, 16);
    CHECK_EQ(split, 16);
    CHECK_EQ(late, 16);
    CHECK_EQ(slow, 16);
    CHECK_EQ(slowAllowed, 16);

    // out of range: held to ClockToleranceMax, a negative one to 0
    CHECK_EQ(halves(baud, rate, 3.0 * 11 / baud, 0, { baud, clockTolerance: 10 }).events.length, 1);
    CHECK_EQ(halves(baud, rate, 3.5 * 11 / baud, 0, { baud, clockTolerance: -1 }).events.length, 2);
  });
}
