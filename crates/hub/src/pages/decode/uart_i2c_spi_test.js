// zoyi_gui's `tests/decode_uart_i2c_spi_test.cpp` (`cfb0c0d`, MIT), test by test, for check.js.
// UART, I2C and SPI decoders on synthetic signals built from the protocol specifications.
{
  const { Line, digitize, levels, Result, ErrorFlags, ParityError, FramingError, Nack, EndNack, Partial, Ambiguous } = DEC;
  const { Parity } = UART;

  // ---- UART ----
  class UartGen {
    constructor(baud) { this.s = new Signal(); this.bit = 1 / baud; this.n = 8; this.parity = Parity.None; this.stops = 1; this.msbFirst = false; }
    idle(bits) { this.s.hold(true, bits * this.bit); }
    // flipParity: send the wrong parity; stopLow: a framing error.
    ch(value, flipParity = false, stopLow = false) {
      const { s, bit, n } = this;
      s.hold(false, bit);
      let ones = 0;
      for (let k = 0; k < n; ++k) {
        const b = this.msbFirst ? (value >> (n - 1 - k)) & 1 : (value >> k) & 1;
        ones += b;
        s.hold(!!b, bit);
      }
      if (this.parity !== Parity.None) {
        let p = false;
        if (this.parity === Parity.Even) p = !!(ones & 1);
        if (this.parity === Parity.Odd) p = !(ones & 1);
        if (this.parity === Parity.Mark) p = true;
        s.hold(p !== flipParity, bit);
      }
      s.hold(!stopLow, this.stops * bit);
    }
  }
  const code = (c) => c.charCodeAt(0);

  TEST("digitize_hysteresis", () => {
    const v = new Float32Array([0.0, 1.60, 1.70, 1.62, 1.72, 3.3, 1.70, 1.60, 1.5, 0.0]);
    const l = digitize(v, 10, 1.65, 0.2);
    CHECK(!l.initial);
    CHECK_EQ(l.edges.length, 2);
    CHECK_EQ(l.edges[0].at, 5);
    CHECK(l.edges[0].high);
    CHECK_EQ(l.edges[1].at, 8);
    CHECK(l.levelAt(4) === false);
    CHECK(l.levelAt(7) === true);
    CHECK(l.levelAt(9) === false);
    const inv = digitize(v, 10, 1.65, 0.2, true);
    CHECK(inv.initial);
    CHECK_EQ(inv.edges.length, 2);
    CHECK(inv.edges.length && !inv.edges[0].high);
  });

  // ---- levels (the automatic threshold) ----
  // What the panel does with a line: levels, their middle, a tenth of the swing as hysteresis.
  const autoDigitize = (v, out) => {
    const [lo, hi] = levels(v, v.length);
    if (out) out.threshold = Math.fround((lo + hi) / 2);
    return digitize(v, v.length, Math.fround((lo + hi) / 2), Math.max(0.02, Math.fround(0.1 * (hi - lo))));
  };
  // A little noise on every point, the same on every run (xorshift32).
  const addNoise = (v, volts) => {
    let x = 2463534242;
    for (let i = 0; i < v.length; ++i) {
      x = (x ^ (x << 13)) >>> 0; x = (x ^ (x >>> 17)) >>> 0; x = (x ^ (x << 5)) >>> 0;
      v[i] += Math.fround(volts * Math.fround(Math.fround(x & 0xFFFF) / 32768 - 1));
    }
  };

  TEST("levels_of_plain_signals", () => {
    let [lo, hi] = levels(null, 0);
    CHECK_EQ(lo, 0); CHECK_EQ(hi, 0);
    const flat = new Float32Array(1000).fill(2.5);
    [lo, hi] = levels(flat, flat.length);
    CHECK_EQ(lo, 2.5); CHECK_EQ(hi, 2.5);
    // A square wave with overshoot on every edge: the levels, not the peaks.
    const sq = [];
    for (let k = 0; k < 200; ++k) { sq.push(-0.6); for (let j = 0; j < 49; ++j) sq.push(0); sq.push(4.1); for (let j = 0; j < 49; ++j) sq.push(3.3); }
    const sqf = Float32Array.from(sq);
    [lo, hi] = levels(sqf, sqf.length);
    CHECK_NEAR(lo, 0.0, 0.01); CHECK_NEAR(hi, 3.3, 0.01);
    // A sine: the threshold is its middle.
    const sine = new Float32Array(10000);
    for (let i = 0; i < sine.length; ++i) sine[i] = 1 + 2 * Math.fround(Math.sin(i * 0.05));
    [lo, hi] = levels(sine, sine.length);
    CHECK_NEAR(Math.fround((lo + hi) / 2), 1.0, 0.05);
    CHECK(hi - lo > 2);
    // Not-a-number points are skipped.
    const nan = new Float32Array([0, 0, NaN, 3.3, 3.3, 0, 3.3]);
    [lo, hi] = levels(nan, nan.length);
    CHECK_NEAR(lo, 0.0, 0.01); CHECK_NEAR(hi, 3.3, 0.01);
  });

  // One short burst in a long idle record: the threshold must still sit between the levels.
  TEST("levels_of_a_short_burst", () => {
    const dt = 1e-6;
    for (const msg of ["Hello decoder burst!", "U"]) {
      for (const points of [32768, 524288]) {
        const g = new UartGen(115200);
        g.idle(1000);
        for (const c of msg) g.ch(code(c));
        g.idle(10);
        for (const noise of [0.0, 0.03]) {
          const v = g.s.sample(dt, points * dt);
          addNoise(v, Math.fround(noise));
          const t = {};
          const l = autoDigitize(v, t);
          CHECK_NEAR(t.threshold, 1.65, 0.1);
          const r = new Result();
          UART.decode(l, dt, {}, r);
          const got = r.events.map((e) => e.flags ? "?" : String.fromCharCode(e.value)).join("");
          CHECK(got === msg, `"${got}" vs "${msg}"`);
        }
      }
    }
    // The same for a line that idles low with rare high pulses (WS2812, IR).
    const v = new Float32Array(200000);
    for (let i = 100000; i < 100040; ++i) v[i] = 5;
    addNoise(v, 0.02);
    const [lo, hi] = levels(v, v.length);
    CHECK_NEAR(lo, 0.0, 0.02); CHECK_NEAR(hi, 5.0, 0.02);
  });

  // A lone spike far outside the logic levels does not move the threshold; nor does the stride.
  TEST("levels_with_spikes_and_fast_clocks", () => {
    const v = new Float32Array(2000 * 120);
    for (let k = 0; k < 2000; ++k) v.fill(3.3, k * 120 + 60, k * 120 + 120);
    v[1234] = 25; v[77777] = -18;
    let [lo, hi] = levels(v, v.length);
    CHECK_NEAR(lo, 0.0, 0.05); CHECK_NEAR(hi, 3.3, 0.05);
    const fast = new Float32Array(524288);
    for (let i = 0; i < fast.length; ++i) fast[i] = i & 1 ? 3.3 : 0;
    [lo, hi] = levels(fast, fast.length);
    CHECK_NEAR(lo, 0.0, 0.01); CHECK_NEAR(hi, 3.3, 0.01);
    CHECK_EQ(autoDigitize(fast).edges.length, fast.length - 1);
  });

  TEST("uart_text", () => {
    const dt = 1e-6; // 1 MS/s: 8.68 samples a bit at 115200
    const g = new UartGen(115200);
    g.idle(3);
    const text = "Hello, world";
    for (const c of text) g.ch(code(c));
    g.idle(3);
    const r = new Result();
    UART.decode(digital(g.s, dt), dt, {}, r);
    CHECK_EQ(r.events.length, text.length);
    for (let i = 0; i < r.events.length && i < text.length; ++i) {
      CHECK_EQ(r.events[i].value, code(text[i]));
      CHECK_EQ(r.events[i].flags, 0);
      CHECK(r.events[i].kind === UART.Kind.Data);
    }
    CHECK(r.notes.length === 0);
    if (!r.events.length) return;
    // The first start bit begins 3 bits in: at 26.04 us, sample 27.
    CHECK_EQ(r.events[0].start, 27);
    CHECK_STR(r.textOf(r.events[0]).data, "0x48 'H'");
  });

  TEST("uart_beyond_512_events", () => {
    const dt = 1e-6;
    const g = new UartGen(115200);
    g.idle(2);
    for (let i = 0; i < 3000; ++i) g.ch((i * 7) & 0xFF);
    g.idle(2);
    const r = new Result();
    UART.decode(digital(g.s, dt), dt, {}, r);
    CHECK_EQ(r.events.length, 3000);
    let wrong = 0;
    r.events.forEach((e, i) => { wrong += e.value !== ((i * 7) & 0xFF) || e.flags ? 1 : 0; });
    CHECK_EQ(wrong, 0);
  });

  // Back-to-back characters, the record starting inside a start bit; a framing error later must not lose the alignment.
  TEST("uart_starts_inside_traffic", () => {
    const dt = 1e-7; // 86.8 samples a bit
    const g = new UartGen(115200);
    const msg = "Hello OpenOSC desktop decoder! ";
    for (let i = 0; i < 120; ++i) g.ch(code(msg[i % 31]), false, i === 60);
    const cut = new Signal(); // drop the first 0.3 bit: the record starts in 'H''s start bit
    for (const sg of g.s.segs) if (sg[0] > 0.3 * g.bit) cut.segs.push([sg[0] - 0.3 * g.bit, sg[1]]);
    cut.t = g.s.t - 0.3 * g.bit;
    const r = new Result();
    UART.decode(digital(cut, dt), dt, {}, r);
    CHECK_EQ(r.notes.length, 1);
    let want = "", got = "", errors = 0;
    for (let i = 1; i < 120; ++i) if (i !== 61) want += msg[i % 31];
    for (const e of r.events) { got += String.fromCharCode(e.value); errors += (e.flags & ErrorFlags) !== 0 ? 1 : 0; }
    CHECK_STR(got, want);
    CHECK_EQ(errors, 1); // the stop bit sent low
    CHECK(r.events.length && (r.events[0].flags & Ambiguous));
    CHECK(r.events.length > 59 && (r.events[59].flags & FramingError));
  });

  TEST("uart_parity_and_framing", () => {
    const dt = 1 / 100e3; // 10.4 samples a bit at 9600
    const g = new UartGen(9600);
    g.n = 7; g.parity = Parity.Even;
    g.idle(2);
    g.ch(code("A"));
    g.ch(code("B"), true); // wrong parity
    g.ch(code("C"), false, true); // stop bit low
    g.idle(2);
    g.ch(code("D"));
    g.idle(2);
    const r = new Result();
    UART.decode(digital(g.s, dt), dt, { baud: 9600, dataBits: 7, parity: Parity.Even }, r);
    CHECK_EQ(r.events.length, 4);
    if (r.events.length !== 4) return;
    CHECK_EQ(r.events[0].value, code("A")); CHECK_EQ(r.events[0].flags, 0);
    CHECK_EQ(r.events[1].value, code("B")); CHECK_EQ(r.events[1].flags, ParityError);
    CHECK_EQ(r.events[2].value, code("C")); CHECK_EQ(r.events[2].flags, FramingError);
    CHECK_EQ(r.events[3].value, code("D")); CHECK_EQ(r.events[3].flags, 0);
  });

  TEST("uart_break_and_glitch", () => {
    const dt = 1e-6;
    const g = new UartGen(115200);
    g.idle(2);
    g.ch(code("x"));
    g.s.hold(false, 0.3 * g.bit); // a glitch shorter than half a bit
    g.idle(2);
    g.s.hold(false, 30 * g.bit); // a break: low for three characters
    g.idle(2);
    g.ch(code("y"));
    g.idle(2);
    const r = new Result();
    UART.decode(digital(g.s, dt), dt, {}, r);
    CHECK_EQ(r.events.length, 3);
    if (r.events.length !== 3) return;
    CHECK_EQ(r.events[0].value, code("x"));
    CHECK(r.events[1].kind === UART.Kind.Break);
    CHECK_EQ(r.events[1].flags, 0);
    CHECK((r.events[1].end - r.events[1].start) * dt > 29 * g.bit);
    CHECK_EQ(r.events[2].value, code("y"));
    CHECK_EQ(r.events[2].flags, 0);
  });

  TEST("uart_options_and_edges", () => {
    const dt = 1e-6;
    const g = new UartGen(50000); // 20 samples a bit
    g.n = 9; g.stops = 2; g.msbFirst = true;
    g.idle(2);
    g.ch(0x1A5);
    g.ch(0x0FF);
    g.idle(2);
    g.ch(0x155); // cut: the record ends inside it
    const o = { baud: 50000, dataBits: 9, stopBits: 2, msbFirst: true };
    const r = new Result();
    const total = g.s.t - 5.5 * g.bit; // stop 5.5 bits before its end
    UART.decode(digital(g.s, dt, total), dt, o, r);
    CHECK_EQ(r.events.length, 3);
    if (r.events.length !== 3) return;
    CHECK_EQ(r.events[0].value, 0x1A5);
    CHECK_EQ(r.events[0].bits, 9);
    CHECK_EQ(r.events[1].value, 0x0FF);
    CHECK_EQ(r.events[2].flags, Partial);
    CHECK_EQ(r.events[2].bits, 5); // 6.5 bits fit: the start bit and five data bits' middles
    CHECK_EQ(r.events[2].value, 0x155 >> 4); // MSB first: the top five bits
    CHECK_STR(r.textOf(r.events[0]).data, "0x1A5");

    // Under four samples a bit: a note; under two: nothing decoded.
    const slow = new UartGen(115200);
    slow.idle(2); slow.ch(code("z")); slow.idle(2);
    const r3 = new Result(), dt3 = 1 / 400e3; // 3.5 samples a bit
    UART.decode(digital(slow.s, dt3), dt3, {}, r3);
    CHECK_EQ(r3.notes.length, 1);
    const r1 = new Result(), dt1 = 1 / 200e3; // 1.7 samples a bit
    UART.decode(digital(slow.s, dt1), dt1, {}, r1);
    CHECK_EQ(r1.events.length, 0);
    CHECK_EQ(r1.notes.length, 1);
  });

  // ---- I2C ----
  // Built a quarter bit at a time: SDA changes in the middle of SCL low.
  class I2cGen {
    constructor(hz) { this.scl = new Signal(); this.sda = new Signal(); this.q = 0.25 / hz; }
    step(clk, data) { this.scl.hold(!!clk, this.q); this.sda.hold(!!data, this.q); }
    idle() { this.step(1, 1); this.step(1, 1); }
    start() { this.step(1, 1); this.step(1, 0); this.step(0, 0); }
    repeatedStart() { this.step(0, 1); this.step(1, 1); this.step(1, 0); this.step(0, 0); }
    bit(b) { this.step(0, b); this.step(1, b); this.step(1, b); this.step(0, b); }
    byte(v, ack) { for (let k = 7; k >= 0; --k) this.bit((v >> k) & 1); this.bit(!ack); }
    stop() { this.step(0, 0); this.step(1, 0); this.step(1, 1); }
  }
  const K = I2C.Kind;

  TEST("i2c_write_then_read", () => {
    const dt = 1 / 4e6; // 4 MS/s at 100 kHz: 10 samples a quarter bit
    const g = new I2cGen(100e3);
    g.idle(); g.start();
    g.byte(0x50 << 1, true); // address 0x50, write
    g.byte(0x00, true);
    g.byte(0xAB, false); // the slave refuses it
    g.repeatedStart();
    g.byte((0x50 << 1) | 1, true); // read
    g.byte(0x5A, false); // master NACKs the last byte
    g.stop(); g.idle();
    const r = new Result();
    I2C.decode(digital(g.scl, dt), digital(g.sda, dt), dt, r);
    const want = [K.Start, K.Address, K.Data, K.Data, K.Restart, K.Address, K.Data, K.Stop];
    CHECK_EQ(r.events.length, 8);
    for (let i = 0; i < 8 && i < r.events.length; ++i) CHECK(r.events[i].kind === want[i], `event ${i}`);
    if (r.events.length === 8) {
      const e = r.events;
      CHECK_EQ(e[1].value, 0x50); CHECK(!e[1].aux); CHECK_EQ(e[1].flags, 0);
      CHECK_EQ(e[2].value, 0x00); CHECK_EQ(e[2].flags, 0);
      CHECK_EQ(e[3].value, 0xAB); CHECK_EQ(e[3].flags, Nack);
      CHECK_EQ(e[5].value, 0x50); CHECK(e[5].aux);
      CHECK_EQ(e[6].value, 0x5A);
      CHECK_EQ(e[6].flags, EndNack); // the master ends its read: not an error
      CHECK(!(e[6].flags & ErrorFlags));
      CHECK(r.textOf(e[6]).data.includes("NACK"));
      for (let i = 1; i < 8; ++i) CHECK(e[i].start >= e[i - 1].start);
      CHECK(e[2].end > e[2].start);
      CHECK_STR(r.textOf(e[1]).label, "W 50");
    }
    CHECK(r.notes.length === 0);
  });

  TEST("i2c_mid_transfer_and_cut_byte", () => {
    const dt = 1 / 4e6;
    const g = new I2cGen(100e3);
    g.bit(1); g.bit(0); // clocks before any START
    g.idle(); g.start();
    g.byte(0x3C << 1, true);
    g.bit(1); g.bit(0); g.bit(1); // three bits of a byte, then STOP
    g.stop(); g.idle();
    const r = new Result();
    I2C.decode(digital(g.scl, dt), digital(g.sda, dt), dt, r);
    CHECK_EQ(r.events.length, 4); // START, address, the cut byte, STOP
    if (r.events.length === 4) {
      CHECK_EQ(r.events[1].value, 0x3C);
      CHECK(r.events[2].kind === K.Data);
      CHECK_EQ(r.events[2].bits, 3);
      CHECK_EQ(r.events[2].value, 0x5);
      CHECK_EQ(r.events[2].flags, FramingError | Partial);
      CHECK(r.events[3].kind === K.Stop);
    }
    CHECK_EQ(r.notes.length, 1); // clocks before the first START
  });

  // ---- SPI ----
  class SpiGen {
    constructor(hz, m) { this.clk = new Signal(); this.data = new Signal(); this.half = 0.5 / hz; this.mode = m; }
    cpol() { return !!(this.mode >> 1); }
    cpha() { return !!(this.mode & 1); }
    idle(seconds) { this.clk.hold(this.cpol(), seconds); this.data.hold(false, seconds); }
    // One word, MSB first unless lsb; the data changes on the shift edge as a real device does.
    word(v, bits, lsb = false) {
      const { clk, data, half } = this, cpol = this.cpol(), cpha = this.cpha();
      const bitOf = (k) => k < bits ? !!(lsb ? (v >> k) & 1 : (v >> (bits - 1 - k)) & 1) : false;
      clk.hold(cpol, half / 2); // setup before the first leading edge
      data.hold(cpha ? !bitOf(0) : bitOf(0), half / 2);
      for (let k = 0; k < bits; ++k) {
        clk.hold(!cpol, half); // leading edge at its start
        clk.hold(cpol, half); // trailing edge at its start
        if (!cpha) { data.hold(bitOf(k), half); data.hold(k + 1 < bits ? bitOf(k + 1) : !bitOf(k), half); }
        else { data.hold(bitOf(k), half); data.hold(bitOf(k), half); }
      }
    }
  }

  TEST("spi_modes", () => {
    const dt = 1 / 10e6; // 10 MS/s at 500 kHz: 20 samples a bit
    for (let mode = 0; mode < 4; ++mode) {
      const g = new SpiGen(500e3, mode);
      g.idle(20e-6); g.word(0xA5, 8); g.word(0x3C, 8); g.idle(50e-6); g.word(0x81, 8); g.idle(20e-6);
      const r = new Result();
      SPI.decode(digital(g.clk, dt), digital(g.data, dt), dt, { mode }, r);
      CHECK_EQ(r.events.length, 3, `mode ${mode}`);
      if (r.events.length === 3) {
        CHECK_EQ(r.events[0].value, 0xA5); CHECK_EQ(r.events[1].value, 0x3C); CHECK_EQ(r.events[2].value, 0x81);
        CHECK_EQ(r.events[0].flags | r.events[1].flags | r.events[2].flags, 0);
        CHECK(r.events[0].end <= r.events[1].start);
      }
      CHECK(r.notes.length === 0);
    }
  });

  TEST("spi_words_partial_and_mode_check", () => {
    const dt = 1 / 10e6;
    const g = new SpiGen(500e3, 0);
    g.idle(20e-6);
    g.word(0xABC, 12, true); // 12-bit LSB first
    g.idle(50e-6);
    g.word(0x5, 3); // three clocks, then a pause: a partial word
    g.idle(50e-6);
    const r = new Result();
    SPI.decode(digital(g.clk, dt), digital(g.data, dt), dt, { bits: 12, msbFirst: false }, r);
    CHECK_EQ(r.events.length, 2);
    if (r.events.length === 2) {
      CHECK_EQ(r.events[0].value, 0xABC);
      CHECK_EQ(r.events[0].bits, 12);
      CHECK_EQ(r.events[1].bits, 3);
      CHECK_EQ(r.events[1].flags, Partial);
      CHECK_STR(r.textOf(r.events[0]).data, "0xABC");
    }
    // Mode 0 chosen for a clock that idles high (mode 3 signal): noted.
    const h = new SpiGen(500e3, 3);
    h.idle(20e-6); h.word(0x42, 8); h.idle(20e-6);
    const r2 = new Result();
    SPI.decode(digital(h.clk, dt), digital(h.data, dt), dt, {}, r2);
    CHECK_EQ(r2.notes.length, 1);
  });

  // ---- regressions ----
  // Two lines built sample by sample: transitions land on exact samples.
  class Samples {
    constructor() { this.a = []; this.b = []; }
    push(la, lb, n) { for (let i = 0; i < n; ++i) { this.a.push(la ? 3.3 : 0); this.b.push(lb ? 3.3 : 0); } }
    lineA() { return digitize(Float32Array.from(this.a), this.a.length, 1.65, 0.2); }
    lineB() { return digitize(Float32Array.from(this.b), this.b.length, 1.65, 0.2); }
  }

  // SDA takes its next bit on the very sample SCL falls: a data change, not a START or a STOP.
  TEST("i2c_sda_changes_on_the_scl_fall_sample", () => {
    const s = new Samples(); // a = SCL, b = SDA
    s.push(1, 1, 10);
    s.push(1, 0, 5); // START
    const byte = (v, ack) => {
      for (let k = 8; k >= 0; --k) {
        const b = k ? (v >> (k - 1)) & 1 : !ack;
        s.push(0, b, 5); // SCL falls, SDA changes: the same sample
        s.push(1, b, 5);
      }
    };
    byte(0x50 << 1, true); byte(0xA5, true); byte(0x5A, false);
    s.push(0, 0, 5); s.push(1, 0, 5);
    s.push(1, 1, 10); // STOP
    const r = new Result();
    I2C.decode(s.lineA(), s.lineB(), 1e-6, r);
    CHECK_EQ(r.events.length, 5); // START, address, two bytes, STOP
    if (r.events.length === 5) {
      const e = r.events;
      CHECK(e[0].kind === K.Start); CHECK(e[1].kind === K.Address);
      CHECK_EQ(e[1].value, 0x50); CHECK_EQ(e[1].flags, 0);
      CHECK_EQ(e[2].value, 0xA5); CHECK_EQ(e[2].flags, 0);
      CHECK_EQ(e[3].value, 0x5A); CHECK_EQ(e[3].flags, Nack);
      CHECK(e[4].kind === K.Stop);
    }
    CHECK(r.notes.length === 0);
  });

  // The same on signals with times that are not whole samples: 100 kHz, SDA 300 ns after SCL falls.
  TEST("i2c_hold_time_under_a_sample", () => {
    for (const rate of [1e6, 2e6]) {
      for (const phase of [130e-9, 420e-9]) {
        const scl = new Signal(), sda = new Signal();
        let d = true, c = true, t = 50e-6 + phase, lastC = 0, lastD = 0;
        const setC = (v, at) => { scl.hold(c, at - lastC); lastC = at; c = v; };
        const setD = (v, at) => { sda.hold(d, at - lastD); lastD = at; d = v; };
        setD(false, t); // START
        t += 5e-6;
        const bit = (b) => {
          setC(false, t);
          if (b !== d) setD(b, t + 300e-9);
          t += 5e-6;
          setC(true, t);
          t += 5e-6;
        };
        const bytes = [0xA0, 0x00, 0xFF, 0x55, 0xAA, 0x81, 0x7E, 0x33];
        for (const v of bytes) { for (let k = 7; k >= 0; --k) bit(!!((v >> k) & 1)); bit(false); } // ACK
        setC(false, t);
        if (d) setD(false, t + 300e-9);
        t += 5e-6;
        setC(true, t);
        t += 5e-6;
        setD(true, t); // STOP
        t += 50e-6;
        scl.hold(c, t - lastC);
        sda.hold(d, t - lastD);
        const dt = 1 / rate;
        const r = new Result();
        I2C.decode(digital(scl, dt, t), digital(sda, dt, t), dt, r);
        CHECK_EQ(r.events.length, 10, `rate ${rate} phase ${phase}`); // START, 8 bytes, STOP
        let wrong = 0;
        for (let i = 1; i + 1 < r.events.length && i <= 8; ++i) {
          const e = r.events[i], want = i === 1 ? bytes[0] >> 1 : bytes[i - 1];
          wrong += e.value !== want || (e.flags & (ErrorFlags | Partial)) !== 0 ? 1 : 0;
        }
        CHECK_EQ(wrong, 0);
      }
    }
  });

  // SDA changing on the very sample SCL rises: the bit read is a guess, and its byte says so.
  TEST("i2c_sda_changes_on_the_scl_rise_sample", () => {
    const s = new Samples();
    s.push(1, 1, 10);
    s.push(1, 0, 5); // START
    s.push(0, 0, 5);
    const byte = (v, ack, late) => {
      for (let k = 8; k >= 0; --k) {
        const b = k ? (v >> (k - 1)) & 1 : !ack;
        if (!late) s.push(0, b, 2); // set up two samples before the rise
        s.push(1, b, 5); // late: changes on the rise sample itself
        s.push(0, b, late ? 5 : 3);
      }
    };
    byte(0x50 << 1, true, false); byte(0xA5, true, true); byte(0x3C, true, false);
    s.push(0, 0, 5); s.push(1, 0, 5);
    s.push(1, 1, 10); // STOP
    const r = new Result();
    I2C.decode(s.lineA(), s.lineB(), 1e-6, r);
    CHECK_EQ(r.events.length, 5);
    if (r.events.length === 5) {
      CHECK_EQ(r.events[1].value, 0x50); CHECK_EQ(r.events[1].flags, 0);
      CHECK_EQ(r.events[2].value, 0xA5); CHECK_EQ(r.events[2].flags, Ambiguous);
      CHECK_EQ(r.events[3].value, 0x3C); CHECK_EQ(r.events[3].flags, 0);
    }
  });

  // A byte cut by a STOP has no acknowledge bit and, as an address, no R/W bit.
  TEST("i2c_text_of_a_cut_byte", () => {
    const g = new I2cGen(100e3);
    g.idle(); g.start();
    g.bit(1); g.bit(0); g.bit(1); // three address bits, then STOP
    g.stop(); g.idle(); g.start();
    g.byte(0x3C << 1, true);
    g.bit(1); g.bit(1);
    g.stop(); g.idle();
    const dt = 1 / 4e6;
    const r = new Result();
    I2C.decode(digital(g.scl, dt), digital(g.sda, dt), dt, r);
    CHECK_EQ(r.events.length, 7); // S, cut address, P, S, address, cut data, P
    if (r.events.length === 7) {
      const a = r.textOf(r.events[1]), d = r.textOf(r.events[5]);
      CHECK(r.events[1].kind === K.Address);
      CHECK_EQ(r.events[1].flags, FramingError | Partial);
      CHECK_STR(a.data, "0x5 (3 bits)");
      CHECK_STR(a.label, "5");
      CHECK_STR(d.data, "0x3 (2 bits)");
      CHECK_STR(r.textOf(r.events[4]).data, "write 0x3C ACK");
    }
  });

  // A word after a pause starts at its own first clock edge, in every mode.
  TEST("spi_word_start_after_a_pause", () => {
    const dt = 1 / 10e6;
    for (let mode = 0; mode < 4; ++mode) {
      const g = new SpiGen(500e3, mode);
      g.idle(20e-6); g.word(0xA5, 8); g.idle(500e-6); g.word(0x81, 8); g.idle(20e-6);
      const r = new Result();
      SPI.decode(digital(g.clk, dt), digital(g.data, dt), dt, { mode }, r);
      CHECK_EQ(r.events.length, 2, `mode ${mode}`);
      if (r.events.length === 2) {
        CHECK_EQ(r.events[1].value, 0x81);
        // 20 us + 16.5 us of word + 500 us of idle + half a clock: sample 5370.
        CHECK(r.events[1].start >= 5365 && r.events[1].start <= 5375, `start ${r.events[1].start}`);
        CHECK(r.events[1].end - r.events[1].start < 200); // 16 us, not 516
        CHECK(r.events[0].end <= r.events[1].start);
      }
    }
  });

  // A slow clock: the default word gap follows the clock; a fixed gap under the half period says so.
  TEST("spi_slow_clock", () => {
    const dt = 1e-6;
    const g = new SpiGen(20e3, 0); // 25 us a half period
    g.idle(200e-6); g.word(0xA5, 8); g.word(0x3C, 8); g.idle(400e-6); g.word(0x0F, 8); g.idle(200e-6);
    const r = new Result();
    SPI.decode(digital(g.clk, dt), digital(g.data, dt), dt, {}, r);
    CHECK_EQ(r.events.length, 3);
    if (r.events.length === 3) {
      CHECK_EQ(r.events[0].value, 0xA5); CHECK_EQ(r.events[1].value, 0x3C); CHECK_EQ(r.events[2].value, 0x0F);
      CHECK_EQ(r.events[0].flags | r.events[1].flags | r.events[2].flags, 0);
    }
    CHECK(r.notes.length === 0);
    const r2 = new Result();
    SPI.decode(digital(g.clk, dt), digital(g.data, dt), dt, { gap: 10e-6 }, r2);
    CHECK_EQ(r2.notes.length, 1);
  });

  // Every decoder gives events in start order, inside the record, on any input.
  TEST("events_in_start_order_on_garbage", () => {
    const n = 60000;
    for (const maxRun of [1, 3, 8, 40]) {
      const va = new Float32Array(n), vb = new Float32Array(n);
      let x = (12345 + maxRun) >>> 0;
      const fill = (v) => {
        let level = true, i = 0;
        while (i < n) {
          x = (Math.imul(x, 1664525) + 1013904223) >>> 0;
          const run = 1 + ((x >>> 16) % maxRun);
          for (let k = 0; k < run && i < n; ++k) v[i++] = level ? 3.3 : 0;
          level = !level;
        }
      };
      fill(va); fill(vb);
      const a = digitize(va, n, 1.65, 0.2), b = digitize(vb, n, 1.65, 0.2);
      const bad = (r) => r.events.reduce((c, e, i) => c + ((i && e.start < r.events[i - 1].start) || e.start < 0 || e.end < e.start || e.end > n ? 1 : 0), 0);
      for (const spb of [2.5, 4.0, 8.7]) {
        const r = new Result();
        UART.decode(a, 1e-6, { baud: 1 / (spb * 1e-6) }, r);
        CHECK_EQ(bad(r), 0);
      }
      const ri = new Result();
      I2C.decode(a, b, 1e-6, ri);
      CHECK(maxRun === 1 || ri.events.length > 0); // runs of 1: both lines toggle together
      CHECK_EQ(bad(ri), 0);
      for (let mode = 0; mode < 4; ++mode) {
        const r = new Result();
        SPI.decode(a, b, 1e-6, { mode }, r);
        CHECK(r.events.length > 0);
        CHECK_EQ(bad(r), 0);
      }
    }
  });
}
