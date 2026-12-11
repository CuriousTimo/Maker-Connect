// zoyi_gui's `tests/decode_dmx_test.cpp` (`cfb0c0d`, MIT), test by test, for check.js.
// DMX512 decoder on synthetic signals built from ANSI E1.11 timing.
{
  const { digitize, Result, Partial, FramingError, Ambiguous, TimingError } = DEC;
  const { Kind } = DMX;

  class DmxGen {
    constructor() { this.s = new Signal(); this.bit = 4e-6; } // 250 kbit/s
    mark(us) { this.s.hold(true, us * 1e-6); }
    brk(us = 176, mab = 12) { this.s.hold(false, us * 1e-6); this.s.hold(true, mab * 1e-6); }
    // One slot: start bit, 8 data bits LSB first, 2 stop bits.
    slot(v, stopLow = false) {
      this.s.hold(false, this.bit);
      for (let k = 0; k < 8; ++k) this.s.hold(!!((v >> k) & 1), this.bit);
      this.s.hold(!stopLow, this.bit);
      this.s.hold(true, this.bit);
    }
    packet(sc, d, breakUs = 176, mabUs = 12) { this.brk(breakUs, mabUs); this.slot(sc); for (const v of d) this.slot(v); }
  }
  const payloadOf = (r, e) => r.payload(e) || [];
  const same = (a, b) => a.length === b.length && a.every((v, i) => v === b[i]);
  const decode = (line, dt, o = {}) => { const r = new Result(); DMX.decode(line, dt, o, r); return r; };
  const kDt = 1 / 3.3e6; // 13.2 samples a bit
  const at = (us) => Math.trunc(us * 1e-6 / kDt); // size_t(us * 1e-6 / kDt)

  TEST("dmx_packet", () => {
    const g = new DmxGen();
    g.mark(50);
    const d = [];
    for (let i = 0; i < 24; ++i) d.push((i * 11) & 0xFF);
    d[16] = 0xFF;
    g.packet(0x00, d);
    g.mark(20);
    g.packet(0x00, [0x01, 0x02]);
    g.mark(200); // the line rests: the last packet is complete
    const r = decode(digital(g.s, kDt), kDt);
    CHECK_EQ(r.events.length, 3 + 24 + 3 + 2);
    CHECK(r.notes.length === 0);
    if (r.events.length !== 32) return;
    CHECK(r.events[0].kind === Kind.Break);
    CHECK(r.events[0].value >= 175 && r.events[0].value <= 177);
    CHECK(r.events[1].kind === Kind.Mab);
    CHECK(r.events[1].value >= 11 && r.events[1].value <= 13);
    const p = r.events[2];
    CHECK(p.kind === Kind.Packet);
    CHECK_EQ(p.value, 0x00);
    CHECK_EQ(p.aux, 24);
    CHECK(same(payloadOf(r, p), d));
    CHECK_EQ(p.flags, 0);
    CHECK_EQ(p.end, r.events[26].end);
    CHECK_STR(r.textOf(p).data, "SC 0x00 24 slots");
    CHECK_STR(r.textOf(p).label, "SC 00");
    for (let i = 0; i < 24; ++i) {
      const s = r.events[3 + i];
      CHECK(s.kind === Kind.Slot);
      CHECK_EQ(s.aux, i + 1);
      CHECK_EQ(s.value, d[i]);
      CHECK_EQ(s.flags, 0);
    }
    CHECK_STR(r.textOf(r.events[19]).data, "Slot 17 = 0xFF (255)");
    CHECK_STR(r.textOf(r.events[19]).label, "17:FF");
    CHECK(r.textOf(r.events[19]).label.length <= 10);
    CHECK_EQ(r.events[29].aux, 2);
    CHECK_EQ(r.events[29].flags, 0);
    for (let i = 1; i < r.events.length; ++i) CHECK(r.events[i].start >= r.events[i - 1].start);
  });

  TEST("dmx_two_full_packets", () => {
    const g = new DmxGen();
    g.mark(30);
    const a = [], b = [];
    for (let i = 0; i < 512; ++i) { a.push(i & 0xFF); b.push((255 - i * 3) & 0xFF); }
    g.packet(0x00, a);
    g.packet(0x00, b, 92, 8); // transmitter break minimum, receiver MAB minimum
    g.mark(10); // ends soon after: complete anyway, 512 slots
    const r = decode(digital(g.s, kDt), kDt);
    CHECK_EQ(r.events.length, 2 * (3 + 512));
    let wrong = 0;
    for (const e of r.events) wrong += e.flags !== 0 ? 1 : 0;
    CHECK_EQ(wrong, 0);
    if (r.events.length === 1030) {
      CHECK(same(payloadOf(r, r.events[2]), a));
      CHECK(same(payloadOf(r, r.events[517]), b));
      CHECK_EQ(r.events[517].aux, 512);
      CHECK_EQ(r.events[1029].aux, 512);
      CHECK_EQ(r.events[1029].value, b[511]);
      let bad = 0;
      for (let i = 0; i < 512; ++i) bad += r.events[518 + i].value !== b[i] || r.events[518 + i].aux !== i + 1 ? 1 : 0;
      CHECK_EQ(bad, 0);
    }
  });

  TEST("dmx_break_and_mab_timing", () => {
    const g = new DmxGen();
    g.mark(20);
    g.packet(0x00, [1], 80, 12); // break under 88 us
    g.packet(0x00, [2], 88, 12); // receiver minimum: accepted
    g.packet(0x00, [3], 92, 6); // MAB under 8 us
    g.packet(0x00, [4], 92, 8); // MAB at the minimum
    g.packet(0x00, [5], 60, 4); // both short
    g.mark(200);
    for (const checkTiming of [true, false]) {
      const r = decode(digital(g.s, kDt), kDt, { checkTiming });
      CHECK_EQ(r.events.length, 5 * 4);
      if (r.events.length !== 20) continue;
      const T = checkTiming ? TimingError : 0;
      const brk = [T, 0, 0, 0, T], mab = [0, 0, T, 0, T];
      for (let k = 0; k < 5; ++k) {
        CHECK_EQ(r.events[4 * k].flags, brk[k], `break ${k}`);
        CHECK_EQ(r.events[4 * k + 1].flags, mab[k], `mab ${k}`);
        CHECK_EQ(r.events[4 * k + 3].value, k + 1);
      }
    }
  });

  TEST("dmx_errors_and_start_codes", () => {
    const g = new DmxGen();
    g.mark(20);
    g.brk();
    g.slot(0xCC); // RDM
    g.slot(0x01);
    g.slot(0x02, true); // stop bit low
    g.mark(8);
    g.slot(0x03);
    g.mark(20);
    const big = new Array(514).fill(0x80); // over 512 slots
    g.packet(0x17, big);
    g.mark(200);
    const r = decode(digital(g.s, kDt), kDt);
    CHECK_EQ(r.events.length, 3 + 3 + 3 + 514);
    if (r.events.length !== 523) return;
    CHECK_EQ(r.events[2].value, 0xCC);
    CHECK_STR(r.textOf(r.events[2]).data, "SC 0xCC 3 slots (RDM)");
    CHECK_EQ(r.events[2].flags, FramingError);
    CHECK_EQ(r.events[3].flags, 0);
    CHECK_EQ(r.events[4].flags, FramingError);
    CHECK_EQ(r.events[4].value, 0x02);
    CHECK_EQ(r.events[5].flags, 0);
    CHECK_EQ(r.events[5].aux, 3);
    CHECK_EQ(r.events[8].value, 0x17);
    CHECK_EQ(r.events[8].aux, 514);
    CHECK_EQ(r.events[8].flags, FramingError);
    CHECK_EQ(r.events[9 + 511].flags, 0); // slot 512
    CHECK_EQ(r.events[9 + 512].flags, FramingError); // slot 513
    CHECK_EQ(r.events[9 + 512].aux, 513);
  });

  TEST("dmx_partial_and_mid_packet_record", () => {
    const g = new DmxGen();
    g.mark(20);
    const d = [];
    for (let i = 0; i < 40; ++i) d.push(0x40 + i);
    g.packet(0x00, d); // starts at 20 us; break 176, MAB 12, then 41 slots of 44 us
    g.mark(10);
    g.packet(0x00, d); // starts at 20 + 188 + 1804 + 10 = 2022 us
    g.mark(200);
    const v = g.s.sample(kDt);
    const cut = (fromUs, toUs) => { const a = at(fromUs), b = at(toUs); return digitize(v.subarray(a), b - a, 1.65, 0.2); };
    // Starts in the middle of packet 1's slots: skipped with a note.
    {
      const r = decode(cut(1000, g.s.t * 1e6), kDt);
      CHECK_EQ(r.events.length, 3 + 40);
      if (r.events.length === 43) {
        CHECK(r.events[0].kind === Kind.Break);
        CHECK_EQ(r.events[0].flags, 0);
        CHECK_EQ(r.events[2].flags, 0);
        CHECK_EQ(r.events[3].aux, 1);
      }
      CHECK_EQ(r.notes.length, 1);
    }
    // Starts inside packet 2's break: Partial break (no timing check), then the whole packet.
    {
      const r = decode(cut(2022 + 100, g.s.t * 1e6), kDt);
      CHECK_EQ(r.events.length, 3 + 40);
      if (r.events.length === 43) {
        CHECK_EQ(r.events[0].flags, Partial);
        CHECK_EQ(r.events[0].start, 0);
        CHECK(same(payloadOf(r, r.events[2]), d));
      }
      CHECK(r.notes.length === 0);
    }
    // Ends inside packet 2's 11th slot (start code + 10 slots + half a slot).
    {
      const r = decode(cut(0, 2022 + 188 + 44 * 11 + 22), kDt);
      CHECK_EQ(r.events.length, 43 + 3 + 11);
      if (r.events.length === 57) {
        CHECK_EQ(r.events[2].flags, 0);
        const p = r.events[45];
        CHECK_EQ(p.flags, Partial);
        CHECK_EQ(p.aux, 10);
        CHECK_EQ(r.events[56].flags, Partial);
        CHECK_EQ(r.events[56].aux, 11);
      }
    }
    // Ends just after a slot, with no break or rest after it: Partial.
    {
      const r = decode(cut(0, 2022 + 188 + 44 * 11 + 2), kDt);
      CHECK_EQ(r.events.length, 43 + 3 + 10);
      if (r.events.length === 56) {
        CHECK_EQ(r.events[45].flags, Partial);
        CHECK_EQ(r.events[45].aux, 10);
        CHECK_EQ(r.events[55].flags, 0);
      }
    }
    // Ends inside a break, and inside a MAB.
    {
      const r = decode(cut(0, 2022 + 100), kDt);
      CHECK_EQ(r.events.length, 44);
      if (r.events.length === 44) {
        CHECK(r.events[43].kind === Kind.Break);
        CHECK_EQ(r.events[43].flags, Partial);
        CHECK_EQ(r.events[2].flags, 0); // packet 1 ended by the break
      }
      const m = decode(cut(0, 2022 + 182), kDt);
      CHECK_EQ(m.events.length, 45);
      if (m.events.length === 45) {
        CHECK(m.events[44].kind === Kind.Mab);
        CHECK_EQ(m.events[44].flags, Partial);
      }
    }
  });

  TEST("dmx_sample_rate_notes", () => {
    const g = new DmxGen();
    g.mark(20);
    g.packet(0x00, [0x10, 0x20]);
    g.mark(200);
    const dt3 = 1 / 875e3; // 3.5 samples a bit
    const r3 = decode(digital(g.s, dt3), dt3);
    CHECK_EQ(r3.notes.length, 1);
    CHECK_EQ(r3.events.length, 5);
    const dt1 = 1 / 400e3; // 1.6 samples a bit
    const r1 = decode(digital(g.s, dt1), dt1);
    CHECK_EQ(r1.events.length, 0);
    CHECK_EQ(r1.notes.length, 1);
    // A different rate through the override.
    const h = new DmxGen();
    h.bit = 1 / 125000;
    h.mark(40);
    h.packet(0x00, [0x5A], 300, 24);
    h.mark(400);
    const r = decode(digital(h.s, kDt), kDt, { baud: 125000 });
    CHECK_EQ(r.events.length, 4);
    if (r.events.length === 4) CHECK_EQ(r.events[3].value, 0x5A);
  });

  TEST("dmx_misaligned_start_keeps_next_break", () => {
    // The record starts at every few us across the last slots of a packet: the break and the next packet come out whole.
    const d = [];
    for (let i = 0; i < 30; ++i) d.push(i & 1 ? 0x00 : (0xFE - i) & 0xFF);
    let bad = 0, runs = 0;
    for (const mbb of [0, 20]) {
      const g = new DmxGen();
      g.mark(20);
      g.packet(0x00, d); // 20 + 188 + 31 x 44 = 1572 us
      g.mark(mbb);
      const next = 1572 + mbb;
      g.packet(0x00, d);
      g.mark(200);
      const v = g.s.sample(kDt);
      for (let from = next - 3 * 44; from < next + 10; from += 1.7) {
        const a = at(from);
        const r = decode(digitize(v.subarray(a), v.length - a, 1.65, 0.2), kDt);
        ++runs;
        const ok = r.events.length === 3 + 30 && r.events[0].kind === Kind.Break && (r.events[0].flags & ~Partial) === 0 &&
          r.events[2].kind === Kind.Packet && r.events[2].flags === 0 && same(payloadOf(r, r.events[2]), d);
        if (!ok) { ++bad; console.log(`  mbb ${mbb} from ${from.toFixed(1)} us: ${r.events.length} events`); }
      }
    }
    CHECK(runs > 100);
    CHECK_EQ(bad, 0);
  });

  TEST("dmx_realigned_slots_ambiguous", () => {
    // A slot sent without its stop bits runs into the next one: the slot after the re-alignment is Ambiguous, as is the packet.
    const g = new DmxGen();
    g.mark(20);
    g.brk();
    g.slot(0x00);
    for (let i = 0; i < 5; ++i) g.slot(0x55);
    g.s.hold(false, g.bit); // start bit, then 0x12 and no stop bits
    for (let k = 0; k < 8; ++k) g.s.hold(!!((0x12 >> k) & 1), g.bit);
    for (let i = 0; i < 20; ++i) g.slot(0x5A);
    g.mark(200);
    const r = decode(digital(g.s, kDt), kDt);
    let amb = 0, framing = 0;
    for (let i = 3; i < r.events.length; ++i) {
      amb += (r.events[i].flags & Ambiguous) !== 0 ? 1 : 0;
      framing += (r.events[i].flags & FramingError) !== 0 ? 1 : 0;
    }
    CHECK(r.events.length > 20);
    CHECK_EQ(amb, 1);
    CHECK(framing >= 1);
    if (r.events.length > 2) CHECK_EQ(r.events[2].flags & (Ambiguous | FramingError), Ambiguous | FramingError);
    for (let i = 0; i + 1 < r.events.length; ++i) CHECK(r.events[i].kind !== Kind.Slot || r.events[i].aux <= 512);
  });

  TEST("dmx_break_found_whatever_the_slots_read", () => {
    // Breaks come from the line, not from the slot reader.
    let bad = 0, runs = 0;
    for (const mbb of [0, 4, 20]) {
      for (let seed = 1; seed <= 4; ++seed) {
        let x = Math.imul(seed, 2654435761) >>> 0;
        const next = () => { x = (Math.imul(x, 1664525) + 1013904223) >>> 0; return x >>> 24; };
        const d = [[], [], []];
        const g = new DmxGen();
        g.mark(50);
        let second = 0;
        for (let p = 0; p < 3; ++p) {
          for (let i = 0; i < 11; ++i) d[p].push(next());
          if (p === 1) second = g.s.t * 1e6;
          g.packet(0x00, d[p]);
          g.mark(mbb);
        }
        g.mark(300);
        const v = g.s.sample(kDt);
        for (let from = second - 3 * 44; from < second - 1; from += 0.9) {
          const a = at(from);
          const r = decode(digitize(v.subarray(a), v.length - a, 1.65, 0.2), kDt);
          ++runs;
          const packets = [];
          let breaks = 0;
          for (const e of r.events) { breaks += e.kind === Kind.Break ? 1 : 0; if (e.kind === Kind.Packet) packets.push(e); }
          const ok = breaks === 2 && packets.length === 2 && packets[0].flags === 0 && packets[1].flags === 0 &&
            same(payloadOf(r, packets[0]), d[1]) && same(payloadOf(r, packets[1]), d[2]);
          if (!ok && ++bad <= 3) console.log(`  mbb ${mbb} seed ${seed} from ${from.toFixed(1)} us: ${breaks} breaks, ${packets.length} packets`);
        }
      }
    }
    CHECK(runs > 1000);
    CHECK_EQ(bad, 0);
  });

  TEST("dmx_second_stop_bit_and_slot_cut_by_break", () => {
    const g = new DmxGen();
    // A slot with its second stop bit low: a framing error on that slot.
    g.mark(50);
    g.brk();
    g.slot(0x00);
    g.slot(0x11);
    g.s.hold(false, g.bit); // slot 2 = 0xFF: start bit,
    g.s.hold(true, 9 * g.bit); // 8 data bits and the first stop bit,
    g.s.hold(false, g.bit); // the second stop bit low,
    g.mark(100); // then the line rests
    // A slot cut by the next break after 5 bits: a framing error too, and not Partial; the break itself is whole.
    g.brk();
    g.slot(0x00);
    g.slot(0x22);
    g.s.hold(false, g.bit); // start bit
    g.s.hold(true, 4 * g.bit);
    g.brk();
    g.slot(0x00);
    g.slot(0x33);
    g.mark(200);
    const r = decode(digital(g.s, kDt), kDt);
    const packets = [], slots = [];
    let breaks = 0;
    for (const e of r.events) {
      breaks += e.kind === Kind.Break && e.flags === 0 ? 1 : 0;
      if (e.kind === Kind.Packet) packets.push(e);
      if (e.kind === Kind.Slot) slots.push(e);
    }
    CHECK_EQ(breaks, 3);
    CHECK_EQ(packets.length, 3);
    CHECK(slots.length >= 5);
    if (packets.length !== 3 || slots.length < 5) return;
    CHECK_EQ(slots[0].flags, 0);
    CHECK_EQ(slots[1].value, 0xFF);
    CHECK_EQ(slots[1].flags, FramingError);
    CHECK_EQ(packets[0].flags & FramingError, FramingError);
    CHECK_EQ(slots[slots.length - 3].value, 0x22);
    CHECK_EQ(slots[slots.length - 3].flags, 0);
    const c = slots[slots.length - 2];
    CHECK_EQ(c.flags, FramingError);
    CHECK(c.bits < 8);
    CHECK_EQ(packets[1].flags, FramingError);
    CHECK_EQ(packets[1].aux, 1); // the cut slot is not in the payload
    CHECK(same(payloadOf(r, packets[1]), [0x22]));
    CHECK_EQ(packets[2].flags, 0);
    CHECK(same(payloadOf(r, packets[2]), [0x33]));
  });

  TEST("dmx_mark_after_break_of_a_second", () => {
    // E1.11: a mark after break of 1 s or more is out of limits; just under is not.
    const dt = 1e-6;
    for (const mabUs of [990e3, 1001e3]) {
      const g = new DmxGen();
      g.mark(100);
      g.brk(176, mabUs);
      g.slot(0x00);
      g.slot(0x42);
      g.mark(300);
      const r = decode(digital(g.s, dt), dt);
      CHECK_EQ(r.events.length, 4);
      if (r.events.length !== 4) continue;
      CHECK(r.events[1].kind === Kind.Mab);
      CHECK_EQ(r.events[1].flags, mabUs > 1e6 ? TimingError : 0);
      CHECK_EQ(r.events[3].value, 0x42);
      CHECK_EQ(r.events[2].flags, 0);
    }
  });
}
