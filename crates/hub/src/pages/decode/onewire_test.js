// zoyi_gui's `tests/decode_onewire_test.cpp` (`cfb0c0d`, MIT), test by test, for check.js.
// 1-Wire decoder on a synthetic DQ line, a sample a microsecond (1 MS/s) unless a test says otherwise. A transaction
// here is a 500 us reset, a 120 us presence pulse 30 us after it and slots of 70 us: a 1 is 5 us low, a 0 is 60 us low.
{
  const { Line, Result, ErrorFlags, NotChecked, Partial, Ambiguous, Note, NoResponse, TimingError, FramingError, CheckError } = DEC;
  const OW = ONEWIRE;
  // Note is none: the last transaction of every record carries it.
  const Problems = ErrorFlags | NotChecked | Partial | Ambiguous;
  // A ROM code with a right CRC: family 02h, serial 0000 01B8 1Ch, CRC A2h (LSB first on the line).
  const Rom = [0x02, 0x1C, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xA2];

  // A line idling high, as runs of whole samples. unit: microseconds a sample.
  class Gen {
    constructor() { this.line = new Line(); this.level = true; this.unit = 1; }
    hold(l, us) {
      l = !!l;
      const n = Math.trunc(us / this.unit);
      if (n <= 0) return;
      if (this.line.samples === 0) this.line.initial = l;
      else if (l !== this.level) this.line.edges.push({ at: this.line.samples, high: l });
      this.level = l;
      this.line.samples += n;
    }
    reset(us = 500) { this.hold(false, us); }
    // The devices' answer, then idle to the end of the 500 us after the reset.
    presence(delay = 30, low = 120) { this.hold(true, delay); this.hold(false, low); this.hold(true, 500 - delay - low); }
    bit(value) { this.hold(false, value ? 5 : 60); this.hold(true, value ? 65 : 10); }
    byte(value) { for (let i = 0; i < 8; ++i) this.bit((value >> i) & 1); }
    bytes(values) { for (const v of values) this.byte(v); }
    transaction(values) { this.reset(); this.presence(); this.bytes(values); }
    points() { return this.line.samples; }
  }

  const decode = (g) => { const r = new Result(); OW.decode(g.line, 1e-6 * g.unit, r); return r; };
  // The first of two transactions: closed by the second one's reset.
  const closed = (values, unit = 1) => {
    const g = new Gen();
    g.unit = unit;
    g.hold(true, 100); g.transaction(values); g.hold(true, 100); g.transaction([0xCC]); g.hold(true, 100);
    return g;
  };
  const payloadIs = (r, e, want) => e.count === want.length && (want.length === 0 || r.payload(e).every((b, i) => b === want[i]));

  // The CRC catalogue's check value of CRC-8/MAXIM-DOW: "123456789" gives A1h.
  TEST("onewire_crc8_check_value", () => {
    let crc = 0;
    for (const c of "123456789") crc = OW.crc8(crc, c.charCodeAt(0));
    CHECK_EQ(crc, 0xA1);
    crc = 0;
    for (let i = 0; i < 7; ++i) crc = OW.crc8(crc, Rom[i]);
    CHECK_EQ(crc, Rom[7]);
  });

  TEST("onewire_transaction_with_reset_presence_and_bytes", () => {
    const r = decode(closed([0xCC, 0x44, 0x00, 0xFF]));
    CHECK(r.protocol === "1-Wire");
    CHECK_EQ(r.events.length, 2);
    if (r.events.length !== 2) return;
    const e = r.events[0];
    CHECK(e.kind === OW.Kind.Transaction);
    CHECK_EQ(e.bits, 8);
    CHECK_EQ(e.value, 0xCC); // Skip ROM
    CHECK(payloadIs(r, e, [0x44, 0x00, 0xFF]));
    CHECK(OW.presence(e));
    CHECK_EQ(OW.resetSamples(e), 500);
    CHECK_EQ(e.start, 100); // the reset's first sample
    CHECK_EQ(e.end, 100 + 500 + 500 + 31 * 70 + 60); // the last slot's start and 60 us (tSLOT)
    CHECK_EQ(OW.spareBits(e), 0);
    CHECK_EQ(e.flags & Problems, 0);
    // Idle after the second transaction at the record's end: closed, no error.
    CHECK_EQ(r.events[1].value, 0xCC);
    CHECK_EQ(r.events[1].flags & Problems, 0);
    CHECK(r.notes.length === 0);
  });

  TEST("onewire_rom_code_crc", () => {
    const r = decode(closed([0x33, ...Rom])); // Read ROM
    CHECK_EQ(r.events.length, 2);
    if (r.events.length === 2) {
      CHECK(payloadIs(r, r.events[0], Rom));
      CHECK(OW.romChecked(r.events[0]));
      CHECK_EQ(r.events[0].checkCalc, 0xA2);
      CHECK_EQ(r.events[0].check, 0xA2);
      CHECK_EQ(r.events[0].flags & Problems, 0);
    }
    // Match ROM, a wrong CRC.
    const m = decode(closed([0x55, ...Rom.slice(0, 7), 0xA3, 0xBE]));
    CHECK(m.events.length && (m.events[0].flags & CheckError));
    if (m.events.length) {
      CHECK_EQ(m.events[0].checkCalc, 0xA2); // as computed
      CHECK_EQ(m.events[0].check, 0xA3); // as received
      CHECK_EQ(m.events[0].count, 9);
    }
    const p = decode(closed([0x33, Rom[0], Rom[1], Rom[2]])); // the ROM code not whole
    CHECK(p.events.length && (p.events[0].flags & NotChecked));
    if (p.events.length) {
      CHECK_EQ(p.events[0].flags & CheckError, 0);
      CHECK(!OW.romChecked(p.events[0]));
    }
    // Skip ROM: no ROM code follows.
    const s = decode(closed([0xCC, ...Rom.slice(0, 7), 0x00]));
    if (s.events.length) {
      CHECK(!OW.romChecked(s.events[0]));
      CHECK_EQ(s.events[0].flags & Problems, 0);
    }
  });

  TEST("onewire_reset_without_presence_is_no_response", () => {
    const g = new Gen();
    g.hold(true, 100); g.reset();
    g.hold(true, 500); // nobody answers in the 480 us after it
    g.bytes([0xCC]); g.hold(true, 100); g.transaction([0xCC]); g.hold(true, 100);
    const r = decode(g);
    CHECK_EQ(r.events.length, 2);
    if (r.events.length === 2) {
      CHECK(r.events[0].flags & NoResponse);
      CHECK(!OW.presence(r.events[0]));
      CHECK_EQ(r.events[0].value, 0xCC); // the slots are still read
      CHECK_EQ(r.events[1].flags & NoResponse, 0);
    }
    const last = new Gen(); // the same when the record ends before another reset
    last.hold(true, 100); last.reset(); last.hold(true, 500); last.bytes([0xCC]); last.hold(true, 100);
    const l = decode(last);
    CHECK_EQ(l.events.length, 1);
    if (l.events.length) CHECK(l.events[0].flags & NoResponse);
    const silent = new Gen(); // a reset and nothing after it, the 300 us long over
    silent.hold(true, 100); silent.reset(); silent.hold(true, 600);
    const q = decode(silent);
    CHECK_EQ(q.events.length, 1);
    if (q.events.length) CHECK_EQ(q.events[0].flags & (NoResponse | Partial), NoResponse);
  });

  TEST("onewire_presence_outside_its_limits_is_a_timing_error", () => {
    const cases = [[30, 120, false], [60, 60, false], [15, 240, false], // tPDHIGH 15..60 us, tPDLOW 60..240 us
      [100, 120, true], [30, 40, true], [30, 300, true]];
    for (const [delay, low, bad] of cases) {
      const g = new Gen();
      g.hold(true, 100); g.reset(); g.presence(delay, low); g.bytes([0xCC]); g.hold(true, 100);
      const r = decode(g);
      CHECK_EQ(r.events.length, 1);
      if (!r.events.length) continue;
      CHECK(OW.presence(r.events[0]));
      CHECK_EQ((r.events[0].flags & TimingError) !== 0, bad);
      CHECK_EQ(r.events[0].value, 0xCC);
    }
    const twice = new Gen(); // two separate pulses in the window: in-limit answers always overlap
    twice.hold(true, 100); twice.reset();
    twice.hold(true, 30); twice.hold(false, 60); twice.hold(true, 30); twice.hold(false, 60); twice.hold(true, 320);
    twice.bytes([0xCC]); twice.hold(true, 100);
    const r = decode(twice);
    CHECK_EQ(r.events.length, 1);
    if (r.events.length) {
      CHECK(r.events[0].flags & TimingError);
      CHECK_EQ(r.events[0].value, 0xCC);
    }
  });

  // The first slot may begin 480 us (tRSTH) after the reset's release; earlier it is still a slot, begun too soon.
  TEST("onewire_first_slot_after_the_reset", () => {
    const cases = [[480, true, false], [479, true, false], [481, true, false], [480, false, false], [400, true, true], [310, false, true]];
    for (const [idle, presence, early] of cases) {
      const g = new Gen();
      g.hold(true, 100); g.reset();
      if (presence) { g.hold(true, 30); g.hold(false, 120); g.hold(true, idle - 150); }
      else g.hold(true, idle);
      g.bytes([0x33, ...Rom]); g.hold(true, 100);
      const r = decode(g);
      CHECK_EQ(r.events.length, 1);
      if (!r.events.length) continue;
      const e = r.events[0];
      CHECK_EQ(e.value, 0x33);
      CHECK(payloadIs(r, e, Rom));
      CHECK_EQ(OW.presence(e), presence);
      CHECK_EQ((e.flags & NoResponse) !== 0, !presence);
      CHECK_EQ((e.flags & TimingError) !== 0, early);
      CHECK_EQ(e.flags & (CheckError | FramingError), 0);
    }
  });

  // Back high within 15 us is a 1; held longer is a 0.
  TEST("onewire_bit_value_by_the_low_time", () => {
    const g = new Gen();
    g.hold(true, 100); g.reset(); g.presence();
    for (const low of [1, 14, 16, 30, 60, 120, 14, 5]) { g.hold(false, low); g.hold(true, 130 - low); } // bits 0..7: 1 1 0 0 0 0 1 1
    g.hold(true, 100);
    const r = decode(g);
    CHECK_EQ(r.events.length, 1);
    if (r.events.length) {
      CHECK_EQ(r.events[0].value, 0xC3);
      CHECK_EQ(r.events[0].flags & Problems, 0);
    }
  });

  TEST("onewire_low_between_a_slot_and_a_reset_is_framing", () => {
    const g = new Gen();
    g.hold(true, 100); g.reset(); g.presence(); g.bytes([0xCC]);
    g.hold(false, 200); // over the 120 us of a 0, under the 480 us of a reset
    g.hold(true, 100);
    const r = decode(g);
    CHECK_EQ(r.events.length, 1);
    if (r.events.length) {
      CHECK(r.events[0].flags & FramingError);
      CHECK_EQ(r.events[0].value, 0xCC);
    }
    const near = new Gen(); // 470 us: still under the 480 us of a reset
    near.hold(true, 100); near.reset(); near.presence(); near.bytes([0xCC]); near.hold(false, 470); near.hold(true, 100);
    const n = decode(near);
    CHECK_EQ(n.events.length, 1);
    if (n.events.length) CHECK(n.events[0].flags & FramingError);
  });

  TEST("onewire_slots_closer_than_60_us_are_a_timing_error", () => {
    const g = new Gen();
    g.hold(true, 100); g.reset(); g.presence();
    for (let i = 0; i < 8; ++i) { g.hold(false, 5); g.hold(true, 10); } // overdrive spacing: 15 us a slot
    g.hold(true, 100);
    const r = decode(g);
    CHECK_EQ(r.events.length, 1);
    if (r.events.length) CHECK(r.events[0].flags & TimingError);
    const ok = decode(closed([0xCC])); // 70 us a slot
    if (ok.events.length) CHECK_EQ(ok.events[0].flags & TimingError, 0);
  });

  TEST("onewire_slots_after_the_last_byte_are_kept_as_bits", () => {
    const g = new Gen();
    g.hold(true, 100); g.transaction([0xCC, 0x44]);
    g.bit(1); g.bit(0); g.bit(1); // read slots: no whole byte
    g.hold(true, 100); g.transaction([0xCC]); g.hold(true, 100);
    const r = decode(g);
    CHECK_EQ(r.events.length, 2);
    if (r.events.length !== 2) return;
    const e = r.events[0];
    CHECK(payloadIs(r, e, [0x44]));
    CHECK_EQ(OW.spareBits(e), 3);
    CHECK_EQ(OW.spareValue(e), 0x05); // the first in bit 0
    CHECK_EQ(e.flags & Problems, 0);
    CHECK(r.textOf(e).data.includes(" +3b 05"));
  });

  TEST("onewire_slots_before_the_first_reset_are_a_fragment", () => {
    const g = new Gen();
    g.hold(true, 100); g.bytes([0x12]); g.hold(true, 100);
    const reset = g.points();
    g.transaction([0xCC]); g.hold(true, 100);
    const r = decode(g);
    CHECK_EQ(r.events.length, 2);
    if (r.events.length !== 2) return;
    CHECK(r.events[0].kind === OW.Kind.Fragment);
    CHECK(r.events[0].flags & Partial);
    CHECK_EQ(r.events[0].start, 100);
    CHECK(r.events[0].end <= reset);
    CHECK(r.events[1].kind === OW.Kind.Transaction);
    CHECK_EQ(r.events[1].start, reset);
  });

  TEST("onewire_record_edges", () => {
    const begins = new Gen(); // low from the first sample: the reset may be longer
    begins.hold(false, 490); begins.presence(); begins.bytes([0xCC]); begins.hold(true, 100);
    const b = decode(begins);
    CHECK_EQ(b.events.length, 1);
    if (b.events.length) {
      CHECK(b.events[0].kind === OW.Kind.Transaction);
      CHECK(b.events[0].flags & Note);
      CHECK_EQ(b.events[0].start, 0);
      CHECK_EQ(b.events[0].value, 0xCC);
      CHECK(b.textOf(b.events[0]).data.includes("reset >=490us"), b.textOf(b.events[0]).data);
    }
    const mid = new Gen(); // the record begins inside a slot, then a whole transaction
    mid.hold(false, 40); mid.hold(true, 30); mid.bytes([0x5A]); mid.hold(true, 100);
    const reset = mid.points();
    mid.transaction([0xCC, 0x44]); mid.hold(true, 100);
    const m = decode(mid);
    CHECK_EQ(m.events.length, 2);
    if (m.events.length === 2) {
      CHECK(m.events[0].kind === OW.Kind.Fragment);
      CHECK_EQ(m.events[0].start, 0);
      CHECK_EQ(m.events[1].start, reset);
      CHECK_EQ(m.events[1].value, 0xCC);
    }
    const waiting = new Gen(); // the record ends 100 us after the reset: the answer may still come
    waiting.hold(true, 100); waiting.reset(); waiting.hold(true, 100);
    const w = decode(waiting);
    CHECK_EQ(w.events.length, 1);
    if (w.events.length) {
      CHECK(w.events[0].flags & Partial);
      CHECK_EQ(w.events[0].flags & NoResponse, 0);
    }
    const inside = new Gen(); // the record ends inside a slot
    inside.hold(true, 100); inside.transaction([0xCC, 0x44]); inside.hold(false, 30);
    const i = decode(inside);
    CHECK_EQ(i.events.length, 1);
    if (i.events.length) {
      CHECK(i.events[0].flags & Partial);
      CHECK_EQ(i.events[0].count, 1);
      CHECK_EQ(i.events[0].end, inside.points());
    }
    const resetting = new Gen(); // the record ends inside a reset
    resetting.hold(true, 100); resetting.transaction([0xCC]); resetting.hold(true, 100); resetting.hold(false, 490);
    const rs = decode(resetting);
    CHECK_EQ(rs.events.length, 2);
    if (rs.events.length === 2) {
      CHECK_EQ(rs.events[0].flags & Problems, 0);
      CHECK(rs.events[1].kind === OW.Kind.Transaction);
      CHECK(rs.events[1].flags & Partial);
      CHECK_EQ(rs.events[1].bits, 0); // no ROM command
    }
  });

  TEST("onewire_beyond_512_transactions", () => {
    const g = new Gen();
    g.hold(true, 100);
    const n = 600;
    for (let i = 0; i < n; ++i) { g.transaction([0xCC, i & 0xFF, (i >> 8) & 0xFF]); g.hold(true, 100); }
    const r = decode(g);
    CHECK_EQ(r.events.length, n);
    let wrong = 0;
    r.events.forEach((e, i) => {
      wrong += e.value !== 0xCC || (e.flags & Problems) || !payloadIs(r, e, [i & 0xFF, (i >> 8) & 0xFF]) || !OW.presence(e) ? 1 : 0;
    });
    CHECK_EQ(wrong, 0);
  });

  TEST("onewire_sample_rate_limits", () => {
    const r = decode(closed([0xCC, 0x44], 5)); // 200 kS/s: 15 us are three samples
    CHECK_EQ(r.notes.length, 1);
    CHECK_EQ(r.events.length, 2);
    if (r.events.length) {
      CHECK_EQ(r.events[0].value, 0xCC); // on clean edges it still reads
      CHECK(r.events[0].count === 1 && r.payload(r.events[0])[0] === 0x44);
    }
    const fast = decode(closed([0xCC, 0x44])); // 1 MS/s: fifteen
    CHECK(fast.notes.length === 0);
    const slow = new Result(); // 50 kS/s: 15 us under two samples
    OW.decode(closed([0xCC, 0x44]).line, 20e-6, slow);
    CHECK_EQ(slow.events.length, 0);
    CHECK_EQ(slow.notes.length, 1);
    const none = new Result();
    OW.decode(closed([0xCC]).line, 0.0, none);
    CHECK_EQ(none.events.length, 0);
  });

  TEST("onewire_text", () => {
    const r = decode(closed([0x33, ...Rom]));
    CHECK_EQ(r.events.length, 2);
    if (r.events.length !== 2) return;
    const t = r.textOf(r.events[0]);
    CHECK_STR(t.type, "Transaction");
    CHECK_STR(t.data, "ROM 33 Read ROM  02 1C B8 01 00 00 00 A2  reset 500us pres yes CRC A2 ok");
    CHECK_STR(t.label, "33");
    CHECK_STR(r.textOf(r.events[1]).data, "ROM CC Skip ROM  reset 500us pres yes");
    const bad = { ...r.events[0] };
    bad.flags |= CheckError;
    CHECK(r.textOf(bad).data.includes("CRC A2 bad"));
  });

  // One transaction of eight slots with the given low times (us), closed by a second transaction's reset.
  const slotsOf = (lows, unit) => {
    const g = new Gen();
    g.unit = unit;
    g.hold(true, 100); g.reset(); g.presence();
    for (let i = 0; i < 8; ++i) { g.hold(false, lows[i]); g.hold(true, 130 - lows[i]); }
    g.hold(true, 100); g.transaction([0xCC]); g.hold(true, 100);
    return decode(g);
  };
  const us = (s, level, microseconds) => s.hold(level, microseconds * 1e-6);
  // A small generator of its own (not the library's, so the stream is the same everywhere).
  class Random {
    constructor(state) { this.state = state >>> 0; }
    next() { this.state = (Math.imul(this.state, 1664525) + 1013904223) >>> 0; return this.state >>> 8; }
    real() { return (this.next() % 10000) / 10000; } // 0 .. 1
  }

  // The 1 / 0 decision is taken on the low time as measured, with no sample of tolerance.
  TEST("onewire_decision_at_15_us_has_no_tolerance", () => {
    const cases = [[1, 14, true, false], [1, 15, true, true], [1, 16, false, false], [1, 17, false, false],
      // 500 kS/s: 15 us are 7.5 samples
      [2, 12, true, false], [2, 14, true, true], [2, 16, false, true], [2, 18, false, false],
      // 250 kS/s: 3.75 samples
      [4, 8, true, false], [4, 12, true, true], [4, 16, false, true], [4, 20, false, false]];
    for (const [unit, low, one, ambiguous] of cases) {
      const r = slotsOf(new Array(8).fill(low), unit);
      CHECK_EQ(r.events.length, 2);
      if (r.events.length !== 2) continue;
      CHECK_EQ(r.events[0].value, one ? 0xFF : 0x00, `unit ${unit} low ${low}`);
      CHECK_EQ((r.events[0].flags & Ambiguous) !== 0, ambiguous, `unit ${unit} low ${low}`);
      CHECK_EQ(r.events[0].flags & ErrorFlags, 0);
    }
  });

  // Nothing but the next reset ends a transaction, so the last one of a record may go on past it: Note, LastBit.
  TEST("onewire_last_transaction_of_the_record_is_noted", () => {
    const g = new Gen();
    g.hold(true, 100); g.transaction([0xCC, 0x44]); g.hold(true, 100);
    g.reset(); g.presence(); g.bytes([0xCC, 0xBE]);
    for (let i = 0; i < 5; ++i) g.bit(0); // the record ends 20 us after the 21st slot, DQ high
    g.hold(true, 10);
    const r = decode(g);
    CHECK_EQ(r.events.length, 2);
    if (r.events.length !== 2) return;
    CHECK_EQ(r.events[0].flags & (Problems | Note), 0);
    CHECK(!OW.last(r.events[0]));
    const e = r.events[1];
    CHECK_EQ(e.flags, Note);
    CHECK(OW.last(e));
    CHECK_EQ(e.value, 0xCC);
    CHECK_EQ(e.count, 1);
    CHECK_EQ(OW.spareBits(e), 5);
    CHECK_EQ(OW.resetSamples(e), 500);
    CHECK(r.textOf(e).data.includes("reset 500us")); // no ">=": its reset is whole

    const none = new Gen(); // a reset no device answers, and nothing after it
    none.hold(true, 100); none.reset(); none.hold(true, 1000);
    const rn = decode(none);
    CHECK_EQ(rn.events.length, 1);
    if (rn.events.length === 1) {
      CHECK_EQ(rn.events[0].flags, Note | NoResponse);
      CHECK(OW.last(rn.events[0]));
    }
    const whole = new Gen(); // a reset as long as the field holds: it saturates, the bit beside it stays clear
    whole.hold(true, 100); whole.hold(false, 600000); whole.hold(true, 100); whole.transaction([0xCC]); whole.hold(true, 100);
    const rw = decode(whole);
    CHECK_EQ(rw.events.length, 2);
    if (rw.events.length === 2) {
      CHECK_EQ(OW.resetSamples(rw.events[0]), OW.ResetMask);
      CHECK(!OW.last(rw.events[0]));
      CHECK(OW.last(rw.events[1]));
    }
  });

  // A low pulse that starts within 300 us of the reset's release is the devices' answer; after 300 us a slot.
  TEST("onewire_answer_window_is_300_us", () => {
    for (const [delay, presence] of [[250, true], [280, true], [300, true], [301, true], [302, false], [350, false]]) {
      const g = new Gen();
      g.hold(true, 100); g.reset();
      g.hold(true, delay);
      g.hold(false, 60); // an answer when it is in the window, else the first slot: a 0
      g.hold(true, 600 - delay);
      g.bytes([0xFF]); g.hold(true, 100); g.transaction([0xCC]); g.hold(true, 100);
      const r = decode(g);
      CHECK_EQ(r.events.length, 2);
      if (r.events.length !== 2) continue;
      const e = r.events[0];
      CHECK_EQ(OW.presence(e), presence);
      CHECK(e.flags & TimingError); // a late answer, or a slot before tRSTH is over
      CHECK_EQ((e.flags & NoResponse) !== 0, !presence);
      CHECK_EQ(e.value, presence ? 0xFF : 0xFE); // the slot is the command's first bit
      CHECK_EQ(OW.spareBits(e), presence ? 0 : 1);
    }
  });

  // In-limit traffic at sample periods that are no whole number of microseconds: every byte reads, no flag.
  TEST("onewire_in_limit_traffic_at_fractional_sample_periods", () => {
    const random = new Random(12345);
    for (const period of [0.4, 1.0, 1.3, 2.7, 3.3, 3.75]) { // us a sample
      let wrong = 0;
      for (let record = 0; record < 60; ++record) {
        const s = new Signal();
        us(s, true, 200 + random.real() * period);
        const sent = [];
        for (let t = 0; t < 3; ++t) {
          us(s, false, 480 + random.next() % 160);
          const delay = 15 + random.next() % 45, low = 60 + random.next() % 180;
          us(s, true, delay);
          us(s, false, low);
          us(s, true, 485 - delay - low > 5 ? 485 - delay - low : 5);
          const bytes = new Array(1 + random.next() % 10);
          for (let k = 0; k < bytes.length; ++k) bytes[k] = random.next() & 0xFF;
          if (bytes[0] === OW.ReadRom || bytes[0] === OW.MatchRom) bytes[0] = OW.SkipRom; // no ROM code to check
          const oneMin = Math.max(6.0, 2 * period), oneMax = 15 - 2 * period, zeroMin = 15 + 2.5 * period;
          for (const byte of bytes)
            for (let i = 0; i < 8; ++i) {
              const one = (byte >> i) & 1;
              const l = one ? oneMin + random.real() * (oneMax - oneMin) : zeroMin + random.real() * (120 - zeroMin);
              const slot = Math.max(61 + 1.5 * period, l + 2 + 2 * period) + random.next() % 30;
              us(s, false, l);
              us(s, true, slot - l);
            }
          sent.push(bytes);
          us(s, true, 100 + random.next() % 100);
        }
        us(s, true, 1000);
        const dt = period * 1e-6;
        const r = new Result();
        OW.decode(digital(s, dt), dt, r);
        let ok = r.events.length === sent.length;
        for (let i = 0; ok && i < sent.length; ++i) {
          const e = r.events[i];
          ok = e.kind === OW.Kind.Transaction && !(e.flags & Problems) && OW.presence(e) && e.bits === 8 &&
            e.value === sent[i][0] && payloadIs(r, e, sent[i].slice(1)) &&
            OW.spareBits(e) === 0 && ((e.flags & Note) !== 0) === (i + 1 === sent.length);
        }
        wrong += ok ? 0 : 1;
      }
      CHECK_EQ(wrong, 0, `period ${period}`);
    }
  });
}
