// zoyi_gui's `tests/decode_ws2812_test.cpp` (`cfb0c0d`, MIT), test by test, for check.js.
// Most cases build the DIN line in whole samples, 10 ns a sample (100 MS/s). A bit here has the WS2812B
// datasheet's times: a 0 is 400 ns high and 850 ns low, a 1 is 800 ns high and 450 ns low; a reset is 60 us of low.
{
  const { digitize, Result, ErrorFlags, Ambiguous, NotChecked, Partial, Note, TimingError, FramingError, flagText } = DEC;
  const W = WS2812;
  const Problems = ErrorFlags | Ambiguous | NotChecked | Partial | Note;

  // A line idling low, in whole samples. `unit`: nanoseconds a sample.
  class Wave {
    constructor() { this.levels = []; this.unit = 10; }
    hold(level, ns) { for (let i = Math.trunc(ns / this.unit); i > 0; --i) this.levels.push(level); }
    reset(ns = 60000) { this.hold(0, ns); }
    pulse(high, low) { this.hold(1, high); this.hold(0, low); }
    bit(value) { if (value) this.pulse(800, 450); else this.pulse(400, 850); }
    bits(value, count) { for (let i = count; i-- > 0;) this.bit((value >>> i) & 1); }
    led(green, red, blue) { this.bits(((green << 16) | (red << 8) | blue) >>> 0, 24); }
    points() { return this.levels.length; }
    dt() { return this.unit * 1e-9; }
    line() {
      const v = new Float32Array(this.levels.length);
      for (let i = 0; i < v.length; ++i) v[i] = this.levels[i] ? 3.3 : 0;
      return digitize(v, v.length, 1.65, 0.2);
    }
  }
  const decode = (w) => { const r = new Result(); W.decode(w.line(), w.dt(), r); return r; };
  const isLed = (r, i, number, green, red, blue) => {
    if (i >= r.events.length) return false;
    const e = r.events[i], p = r.payload(e);
    return e.kind === W.Kind.Led && e.aux === number && e.bits === 24 && e.count === 3 && !!p && p[0] === green &&
      p[1] === red && p[2] === blue && e.value === (((green << 16) | (red << 8) | blue) >>> 0);
  };
  // One LED made of 24 pulses of the same shape, between two resets.
  const same = (high, low) => {
    const w = new Wave();
    w.reset();
    for (let i = 0; i < 24; ++i) w.pulse(high, low);
    w.reset();
    return decode(w);
  };

  TEST("ws2812_leds_in_two_refresh_cycles", () => {
    const w = new Wave();
    w.reset();
    w.led(0x12, 0x34, 0x56); w.led(0x00, 0xFF, 0x80); w.led(0xA5, 0x5A, 0x01);
    w.reset();
    w.led(0xC3, 0x3C, 0x0F);
    w.reset();
    const r = decode(w);
    CHECK_EQ(r.events.length, 4);
    CHECK(isLed(r, 0, 1, 0x12, 0x34, 0x56)); // green, red, blue, each MSB first
    CHECK(isLed(r, 1, 2, 0x00, 0xFF, 0x80));
    CHECK(isLed(r, 2, 3, 0xA5, 0x5A, 0x01));
    CHECK(isLed(r, 3, 1, 0xC3, 0x3C, 0x0F)); // the reset starts the count again
    for (const e of r.events) CHECK_EQ(e.flags & Problems, 0);
    CHECK(r.notes.length === 0);
    if (r.events.length === 4) {
      CHECK_EQ(r.events[0].start, 6000); // the first rise
      CHECK_EQ(r.events[0].end, 6000 + 24 * 125); // the next LED's first rise
      CHECK_EQ(r.events[1].start, 6000 + 24 * 125);
      CHECK_EQ(r.events[2].end, 6000 + 3 * 24 * 125 - 45); // its last fall: a reset follows
    }
  });

  // The older WS2812's own times: a 0 is 350 ns high and 800 ns low, a 1 is 700 ns high and 600 ns low.
  TEST("ws2812_older_ws2812_times", () => {
    const w = new Wave();
    w.reset();
    for (let i = 24; i-- > 0;) { if ((0x1234A5 >>> i) & 1) w.pulse(700, 600); else w.pulse(350, 800); }
    w.reset();
    const r = decode(w);
    CHECK_EQ(r.events.length, 1);
    CHECK(isLed(r, 0, 1, 0x12, 0x34, 0xA5));
    if (r.events.length) CHECK_EQ(r.events[0].flags & Problems, 0);
  });

  // 0.6 us of high or more is a 1; between the codes Ambiguous; under 0.25 us or over 0.95 us a timing error.
  TEST("ws2812_bit_value_by_the_high_time", () => {
    const cases = [[250, false, false, false], [400, false, false, false], [550, false, false, false],
      [580, false, true, false], [600, true, true, false], [620, true, true, false],
      [650, true, false, false], [800, true, false, false], [950, true, false, false],
      [220, false, false, true], [1000, true, false, true]];
    for (const [high, one, ambiguous, timing] of cases) {
      const r = same(high, 1250 - high);
      CHECK_EQ(r.events.length, 1);
      if (r.events.length !== 1) continue;
      const e = r.events[0];
      CHECK_EQ(e.value, one ? 0xFFFFFF : 0);
      CHECK_EQ(r.payload(e)[0], one ? 0xFF : 0x00);
      CHECK_EQ(r.payload(e)[2], one ? 0xFF : 0x00);
      if (((e.flags & Ambiguous) !== 0) !== ambiguous || ((e.flags & TimingError) !== 0) !== timing)
        console.log(`  high ${high} ns: flags ${flagText(e.flags)}`);
      CHECK_EQ((e.flags & Ambiguous) !== 0, ambiguous);
      CHECK_EQ((e.flags & TimingError) !== 0, timing);
    }
  });

  // A bit, rise to rise, is 1.25 us +-600 ns.
  TEST("ws2812_bit_length_limits", () => {
    CHECK_EQ(same(400, 250).events[0].flags & TimingError, 0); // 0.65 us
    CHECK(same(400, 220).events[0].flags & TimingError); // 0.62 us
    CHECK_EQ(same(800, 1050).events[0].flags & TimingError, 0); // 1.85 us
    CHECK(same(800, 1100).events[0].flags & TimingError); // 1.90 us
    const r = same(800, 20000); // 20 us of low: no reset, no bit
    CHECK(r.events[0].flags & TimingError);
    CHECK_EQ(r.payload(r.events[0])[1], 0xFF); // the bits are still read
  });

  TEST("ws2812_reset_length", () => {
    for (const low of [49990, 50000, 60000]) { // 50 us or more, to a sample (10 ns)
      const w = new Wave();
      w.reset(); w.led(1, 2, 3);
      w.hold(0, low - 450); // after the last bit's own low time
      w.led(4, 5, 6); w.reset();
      const r = decode(w);
      CHECK_EQ(r.events.length, 2);
      CHECK(isLed(r, 1, 1, 4, 5, 6)); // a new cycle
    }
    const w = new Wave(); // 40 us: the same cycle goes on
    w.reset(); w.led(1, 2, 3); w.hold(0, 40000); w.led(4, 5, 6); w.reset();
    const r = decode(w);
    CHECK_EQ(r.events.length, 2);
    CHECK(isLed(r, 1, 2, 4, 5, 6));
    if (r.events.length) CHECK(r.events[0].flags & TimingError); // the bit before the gap was too long
  });

  TEST("ws2812_led_cut_short_by_a_reset", () => {
    const w = new Wave();
    w.reset(); w.led(1, 2, 3);
    w.bits(0xABCDE, 20); // twenty of the second LED's bits
    w.reset(); w.led(4, 5, 6); w.reset();
    const r = decode(w);
    CHECK_EQ(r.events.length, 3);
    if (r.events.length !== 3) return;
    const e = r.events[1];
    CHECK(e.flags & FramingError);
    CHECK_EQ(e.aux, 2);
    CHECK_EQ(e.bits, 20);
    CHECK_EQ(e.value, 0xABCDE);
    CHECK_EQ(e.count, 2); // the whole bytes
    CHECK_EQ(r.payload(e)[0], 0xAB);
    CHECK_EQ(r.payload(e)[1], 0xCD);
    CHECK(isLed(r, 2, 1, 4, 5, 6));
    CHECK_EQ(r.events[2].flags & Problems, 0);
    CHECK_STR(r.textOf(e).data, "LED 2  20 of 24 bits  AB CD");
  });

  TEST("ws2812_record_edges", () => {
    const open = new Wave(); // idle after the last LED, but no reset before the record ends
    open.reset(); open.led(1, 2, 3); open.hold(0, 10000);
    let r = decode(open);
    CHECK_EQ(r.events.length, 1);
    CHECK(isLed(r, 0, 1, 1, 2, 3));
    if (r.events.length) { CHECK(r.events[0].flags & Note); CHECK_EQ(r.events[0].flags & Partial, 0); }

    const inside = new Wave(); // Partial at the record end: it ends in the high time of a bit
    inside.reset(); inside.led(1, 2, 3); inside.bits(0x5, 4); inside.hold(1, 300);
    r = decode(inside);
    CHECK_EQ(r.events.length, 2);
    CHECK(isLed(r, 0, 1, 1, 2, 3));
    if (r.events.length === 2) {
      CHECK(r.events[1].flags & Partial);
      CHECK_EQ(r.events[1].bits, 4);
      CHECK_EQ(r.events[1].value, 0x5);
      CHECK_EQ(r.events[1].end, inside.points());
    }

    const low = new Wave(); // Partial at the record end, in a low time shorter than a reset
    low.reset(); low.led(1, 2, 3); low.bits(0x3, 2); low.hold(0, 5000);
    r = decode(low);
    CHECK_EQ(r.events.length, 2);
    if (r.events.length === 2) { CHECK_EQ(r.events[1].flags & (Partial | FramingError), Partial); CHECK_EQ(r.events[1].bits, 2); }

    const begins = new Wave(); // the record begins inside a cycle: where a LED starts is not known
    begins.hold(0, 300); begins.bits(0x12345, 20); begins.reset();
    const first = begins.points();
    begins.led(7, 8, 9); begins.reset();
    r = decode(begins);
    CHECK_EQ(r.events.length, 2);
    if (r.events.length === 2) {
      CHECK(r.events[0].kind === W.Kind.Fragment);
      CHECK(r.events[0].flags & Partial);
      CHECK_EQ(r.events[0].start, 30);
      CHECK(isLed(r, 1, 1, 7, 8, 9));
      CHECK_EQ(r.events[1].start, first);
      CHECK_STR(r.textOf(r.events[0]).label, "..");
    }

    const midBit = new Wave(); // the record begins inside a bit's high time
    midBit.hold(1, 200); midBit.hold(0, 850); midBit.bits(0xFF, 8); midBit.reset();
    midBit.led(0x10, 0x20, 0x30); midBit.reset();
    r = decode(midBit);
    CHECK_EQ(r.events.length, 2);
    if (r.events.length === 2) {
      CHECK(r.events[0].kind === W.Kind.Fragment);
      CHECK_EQ(r.events[0].start, 0);
      CHECK(isLed(r, 1, 1, 0x10, 0x20, 0x30));
    }

    const never = new Wave(); // no reset in the whole record: one fragment, ended by the record
    never.hold(0, 300); never.bits(0xABCDEF, 24);
    r = decode(never);
    CHECK_EQ(r.events.length, 1);
    if (r.events.length === 1) { CHECK(r.events[0].kind === W.Kind.Fragment); CHECK_EQ(r.events[0].end, never.points()); }
  });

  TEST("ws2812_sample_rate_limits", () => {
    const w = new Wave(); // 10 MS/s: 0.4 us are four samples
    w.unit = 100;
    w.reset();
    for (let i = 24; i-- > 0;) { if ((0x1234A5 >>> i) & 1) w.pulse(800, 500); else w.pulse(400, 900); }
    w.reset();
    let r = decode(w);
    CHECK_EQ(r.events.length, 1);
    CHECK(isLed(r, 0, 1, 0x12, 0x34, 0xA5)); // on clean edges it still reads
    CHECK_EQ(r.notes.length, 1);

    const fast = new Wave(); // 12.5 MS/s: five samples in 0.4 us, no note
    fast.unit = 80;
    fast.reset();
    for (let i = 24; i-- > 0;) { if ((0x1234A5 >>> i) & 1) fast.pulse(800, 480); else fast.pulse(400, 880); }
    fast.reset();
    r = decode(fast);
    CHECK(isLed(r, 0, 1, 0x12, 0x34, 0xA5));
    CHECK(r.notes.length === 0);

    const s = new Signal(); // 4 MS/s: under two samples in 0.4 us, nothing decoded
    s.hold(false, 60e-6);
    for (let i = 0; i < 24; ++i) { s.hold(true, 0.8e-6); s.hold(false, 0.45e-6); }
    s.hold(false, 60e-6);
    const dt4 = 1 / 4e6;
    const r4 = new Result();
    W.decode(digital(s, dt4), dt4, r4);
    CHECK_EQ(r4.events.length, 0);
    CHECK_EQ(r4.notes.length, 1);
    if (r4.notes.length) CHECK(r4.notes[0].includes("nothing decoded"));

    const r0 = new Result(); // no sample rate: nothing at all
    W.decode(w.line(), 0.0, r0);
    CHECK_EQ(r0.events.length, 0);
    CHECK_STR(r0.protocol, "WS2812");
  });

  TEST("ws2812_text", () => {
    const w = new Wave();
    w.reset(); w.led(0x12, 0x34, 0x56); w.led(0x00, 0xFF, 0x80); w.reset();
    const r = decode(w);
    CHECK_EQ(r.events.length, 2);
    if (r.events.length !== 2) return;
    const t = r.textOf(r.events[1]);
    CHECK_STR(t.type, "LED");
    CHECK_STR(t.data, "LED 2  G 00 R FF B 80  RGB #FF0080"); // the LED number, then green, red, blue
    CHECK_STR(t.label, "2");
  });

  // A 600-LED strip sampled as on the meter: 24 MS/s, so the bit times are not whole numbers of samples.
  TEST("ws2812_600_led_strip", () => {
    const s = new Signal();
    s.hold(false, 80e-6);
    const colour = (i) => (Math.imul(i, 0x9E3779B1) >>> 8) & 0xFFFFFF;
    for (let i = 0; i < 600; ++i) {
      const v = colour(i);
      for (let k = 23; k >= 0; --k) {
        const b = (v >>> k) & 1;
        s.hold(true, b ? 0.8e-6 : 0.4e-6);
        s.hold(false, b ? 0.45e-6 : 0.85e-6);
      }
    }
    s.hold(false, 80e-6);
    const dt = 1 / 24e6;
    const r = new Result();
    W.decode(digital(s, dt), dt, r);
    CHECK_EQ(r.events.length, 600);
    let wrong = 0;
    r.events.forEach((e, i) => { wrong += e.value !== colour(i) || e.aux !== i + 1 || e.bits !== 24 || e.flags !== 0 ? 1 : 0; });
    CHECK_EQ(wrong, 0);
    CHECK(r.notes.length === 0);
  });

  // The 50 us of a reset have one sample of tolerance and no more: 10 ns here.
  TEST("ws2812_reset_has_one_sample_of_tolerance", () => {
    for (const [low, number] of [[49980, 2], [49990, 1]]) {
      const w = new Wave();
      w.reset(); w.led(1, 2, 3); w.hold(0, low - 450); w.led(4, 5, 6); w.reset();
      const r = decode(w);
      CHECK_EQ(r.events.length, 2);
      CHECK(isLed(r, 1, number, 4, 5, 6));
    }
  });

  const decodeV5 = (w) => { const r = new Result(); W.decode(w.line(), w.dt(), { timing: W.Timing.Ws2812bV5 }, r); return r; };
  // One LED of 24 equal pulses between two resets of 300 us.
  const sameV5 = (high, low) => {
    const w = new Wave();
    w.reset(300000);
    for (let i = 0; i < 24; ++i) w.pulse(high, low);
    w.reset(300000);
    return w;
  };
  class Random { // the same stream everywhere
    constructor(state) { this.state = state >>> 0; }
    next() { this.state = (Math.imul(this.state, 1664525) + 1013904223) >>> 0; return this.state >>> 8; }
    real() { return (this.next() % 10000) / 10000.0; } // 0 .. 1
  }

  // The WS2812B-V5's times: a 0 is high for 220..380 ns, a 1 for 580 ns..1 us, decided at 480 ns; a reset is 280 us.
  TEST("ws2812b_v5_timing", () => {
    const cases = [[220, false, false, false], [210, false, false, false], [200, false, false, true],
      [300, false, false, false], [380, false, false, false], [390, false, true, false],
      [470, false, true, false], [480, true, true, false], [570, true, true, false],
      [580, true, false, false], [800, true, false, false], [1000, true, false, false],
      [1010, true, false, false], [1020, true, false, true]];
    for (const [high, one, ambiguous, timing] of cases) {
      const r = decodeV5(sameV5(high, 700));
      CHECK_EQ(r.events.length, 1);
      if (r.events.length !== 1) continue;
      const e = r.events[0];
      CHECK_EQ(e.value, one ? 0xFFFFFF : 0);
      CHECK_EQ((e.flags & Ambiguous) !== 0, ambiguous, `high ${high}`);
      CHECK_EQ((e.flags & TimingError) !== 0, timing, `high ${high}`);
    }
    // Its shortest 1 with the default times: under 0.6 us, a 0, in the gap.
    const b = decode(sameV5(580, 700));
    CHECK_EQ(b.events.length, 1);
    if (b.events.length === 1) { CHECK_EQ(b.events[0].value, 0); CHECK(b.events[0].flags & Ambiguous); }
    // A bit, rise to rise, of 0.8 to 2 us.
    CHECK_EQ(decodeV5(sameV5(220, 570)).events[0].flags & TimingError, 0); // 0.79 us: a sample of tolerance
    CHECK(decodeV5(sameV5(220, 560)).events[0].flags & TimingError);
    CHECK_EQ(decodeV5(sameV5(1000, 1010)).events[0].flags & TimingError, 0);
    CHECK(decodeV5(sameV5(1000, 1020)).events[0].flags & TimingError);

    // A reset is 280 us: 60 us of low goes on with the same cycle.
    for (const [low, number] of [[60000, 2], [279980, 2], [279990, 1], [300000, 1]]) {
      const w = new Wave();
      w.reset(300000);
      for (let i = 0; i < 24; ++i) w.pulse((0x010203 >>> (23 - i)) & 1 ? 800 : 300, 700);
      w.hold(0, low - 700);
      for (let i = 0; i < 24; ++i) w.pulse((0x040506 >>> (23 - i)) & 1 ? 800 : 300, 700);
      w.reset(300000);
      const r = decodeV5(w);
      CHECK_EQ(r.events.length, 2);
      CHECK(isLed(r, 0, 1, 1, 2, 3));
      CHECK(isLed(r, 1, number, 4, 5, 6), `low ${low}`);
      if (low === 60000) CHECK(isLed(decode(w), 1, 1, 4, 5, 6)); // the default times take it for a reset
    }

    // A record that starts inside a cycle: the fragment says which reset it waits for.
    const mid = new Wave();
    mid.hold(0, 1000);
    for (let i = 0; i < 8; ++i) mid.pulse(300, 700);
    mid.reset(300000);
    for (let i = 0; i < 24; ++i) mid.pulse(800, 700);
    mid.reset(300000);
    const rm = decodeV5(mid);
    CHECK_EQ(rm.events.length, 2);
    if (rm.events.length === 2) {
      CHECK(rm.events[0].kind === W.Kind.Fragment);
      CHECK_EQ(rm.events[0].aux, 280);
      CHECK_STR(rm.textOf(rm.events[0]).data, "before the first reset (280 us low)");
    }
    const rd = decode(mid);
    CHECK(rd.events.length > 0 && rd.events[0].kind === W.Kind.Fragment &&
      rd.textOf(rd.events[0]).data === "before the first reset (50 us low)");

    // The sample rate is judged by its 0.3 us: 10 MS/s is three samples.
    const slow = new Wave();
    slow.unit = 100;
    slow.reset(300000);
    for (let i = 0; i < 24; ++i) slow.pulse(i & 1 ? 800 : 300, 700);
    slow.reset(300000);
    const rs = decodeV5(slow);
    CHECK_EQ(rs.notes.length, 1);
    if (rs.notes.length === 1) CHECK_STR(rs.notes[0], "3.0 samples in a 0.3 us high time: use a faster timebase (16.7 MS/s or more)");
    const rb = decode(slow);
    CHECK_EQ(rb.notes.length, 1);
    if (rb.notes.length === 1) CHECK_STR(rb.notes[0], "4.0 samples in a 0.4 us high time: use a faster timebase (12.5 MS/s or more)");
  });

  // In-limit bits at sample periods that divide no time of theirs, at every phase of the sample clock.
  TEST("ws2812_bits_at_fractional_sample_periods", () => {
    const random = new Random(2812);
    const parts = [[W.Timing.Ws2812b, 250, 550, 650, 950, 650, 1850, 60000],
      [W.Timing.Ws2812bV5, 220, 380, 580, 1000, 800, 2000, 300000]];
    for (const [timing, zeroMin, zeroMax, oneMin, oneMax, bitMin, bitMax, reset] of parts)
      for (const period of [8.0, 12.5, 31.25, 37.0, 50.0]) { // ns a sample
        const m = 1.5 * period;
        let wrong = 0;
        for (let phase = 0; phase < 16; ++phase) {
          const s = new Signal();
          s.hold(false, (reset + phase * period / 16.0) * 1e-9);
          const leds = new Array(1 + random.next() % 12);
          for (let li = 0; li < leds.length; ++li) {
            const led = random.next() & 0xFFFFFF;
            leds[li] = led;
            for (let b = 23; b >= 0; --b) {
              const one = (led >>> b) & 1;
              const lo = (one ? oneMin : zeroMin) + m, hi = (one ? oneMax : zeroMax) - m;
              const high = lo + random.real() * (hi - lo);
              const shortest = Math.max(bitMin + m, high + 150), longest = bitMax - m;
              const bit = shortest + random.real() * (longest - shortest);
              s.hold(true, high * 1e-9);
              s.hold(false, (bit - high) * 1e-9);
            }
          }
          s.hold(false, reset * 1e-9);
          const dt = period * 1e-9;
          const r = new Result();
          W.decode(digital(s, dt), dt, { timing }, r);
          let ok = r.events.length === leds.length && r.notes.length === 0;
          for (let i = 0; ok && i < leds.length; ++i) {
            const e = r.events[i];
            ok = e.kind === W.Kind.Led && !e.flags && e.bits === 24 && e.value === leds[i] && e.aux === i + 1;
          }
          wrong += ok ? 0 : 1;
        }
        CHECK_EQ(wrong, 0, `timing ${timing} period ${period}`);
      }
  });
}
