// zoyi_gui `core/decode_onewire.h`, `core/decode_onewire.cpp` (`cfb0c0d`, MIT): 1-Wire at standard speed on one
// line (DQ, idle high), read from the lengths of its low pulses; the limits are the DS18B20 datasheet's.
const ONEWIRE = (() => {
  const { FramingError, TimingError, NoResponse, CheckError, NotChecked, Ambiguous, Partial, Note, event, hexBytes, lround } = DEC;
  // Kind (decode_onewire.h:35-56).
  const Kind = { Transaction: 0, Fragment: 1 };
  // Limits in s and ROM commands (:58-61).
  const ResetLowMin = 480e-6, ResetHighMin = 480e-6, PresenceHighMax = 60e-6, PresenceLowMin = 60e-6,
    PresenceLowMax = 240e-6, SlotMin = 60e-6, SlotLowMax = 120e-6, OneLowMax = 15e-6;
  const ReadRom = 0x33, MatchRom = 0x55, SkipRom = 0xCC, SearchRom = 0xF0, AlarmSearch = 0xEC;
  // aux of a Transaction (:63-80).
  const PresenceBit = 1, RomCheckedBit = 2, LastBit = 1 << 12, ResetMask = 0x7FFFF, ResetShift = 13;
  const presence = (e) => !!(e.aux & PresenceBit);
  const romChecked = (e) => !!(e.aux & RomCheckedBit);
  const spareBits = (e) => (e.aux >>> 2) & 7;
  const spareValue = (e) => (e.aux >>> 5) & 0x7F;
  const last = (e) => !!(e.aux & LastBit);
  const resetSamples = (e) => (e.aux >>> ResetShift) & ResetMask;
  const resetFromStart = (e) => e.kind === Kind.Transaction && e.start === 0;

  // crc8 (decode_onewire.cpp:17-28).
  function crc8(crc, byte) {
    for (let i = 0; i < 8; ++i) {
      const mix = (crc ^ byte) & 1;
      crc >>= 1;
      byte >>= 1;
      if (mix) crc ^= 0x8C; // X8 + X5 + X4 + 1, reflected
    }
    return crc & 0xFF;
  }
  // romCommandName (:30-40).
  function romCommandName(command) {
    switch (command) {
      case ReadRom: return "Read ROM";
      case MatchRom: return "Match ROM";
      case SkipRom: return "Skip ROM";
      case SearchRom: return "Search ROM";
      case AlarmSearch: return "Alarm Search";
      default: return "";
    }
  }

  // One sample of tolerance on every limit (:46-53).
  const Eps = 1e-6;
  const atLeast = (n, limit) => n + 1 >= limit;
  const atMost = (n, limit) => n <= limit + 1;

  const State = { Hunt: 0, Presence: 1, Slots: 2 };
  // struct OneWire (:55-249).
  class OneWire {
    constructor(r) {
      this.out = r;
      this.resetMin = 0; this.resetHighMin = 0; this.answer = 0; this.presenceHighMax = 0; this.presenceLowMin = 0;
      this.presenceLowMax = 0; this.slotMin = 0; this.slotLowMax = 0;
      this.oneMax = 0; // 15 us in samples, not rounded: the 1 / 0 decision
      this.state = State.Hunt;
      this.open = false;
      this.cur = event();
      this.bytes = [];
      this.resetEnd = 0; this.lastSlot = 0; this.lastEnd = 0;
      this.shift = 0; this.bits = 0; this.romBytes = 0;
      this.crc = 0;
      this.presence = false; this.commandSeen = false; this.romCode = false; this.slotSeen = false;
      this.fragment = false;
      this.fragmentFirst = 0;
    }

    pushFragment(end) {
      if (this.fragment && this.fragmentFirst < end)
        this.out.events.push(event({ kind: Kind.Fragment, start: this.fragmentFirst, end, bits: 0, flags: Partial }));
      this.fragment = false;
    }

    // The open transaction ends at its last slot (never past `limit`).
    close(limit, flags, judgePresence) {
      if (!this.open) return;
      this.open = false;
      const cur = this.cur;
      if (judgePresence && !this.presence) cur.flags |= NoResponse;
      if (this.bits) cur.aux = (cur.aux | (this.bits << 2) | ((this.shift & 0x7F) << 5)) >>> 0;
      if (this.romCode && this.romBytes < 8) cur.flags |= NotChecked;
      cur.flags |= flags;
      cur.end = Math.min(this.lastEnd, limit);
      if (this.bytes.length) this.out.setPayload(cur, this.bytes);
      this.out.events.push(cur);
    }

    reset(first, end, fromStart) {
      this.close(first, 0, true);
      this.pushFragment(first);
      this.cur = event({ kind: Kind.Transaction, start: first, bits: 0, flags: fromStart ? Note : 0 });
      this.cur.aux = (Math.min(end - first, ResetMask) << ResetShift) >>> 0;
      this.bytes = [];
      this.open = true;
      this.state = State.Presence;
      this.resetEnd = this.lastEnd = end;
      this.shift = this.bits = this.romBytes = 0;
      this.crc = 0;
      this.presence = this.commandSeen = this.romCode = this.slotSeen = false;
    }

    byte(value) {
      const cur = this.cur;
      if (!this.commandSeen) {
        this.commandSeen = true;
        cur.value = value;
        cur.bits = 8;
        this.romCode = value === ReadRom || value === MatchRom;
        return;
      }
      this.bytes.push(value);
      if (!this.romCode || this.romBytes >= 8) return;
      if (++this.romBytes < 8) { this.crc = crc8(this.crc, value); return; }
      // The eighth byte: the CRC of the seven before it.
      cur.aux = (cur.aux | RomCheckedBit) >>> 0;
      cur.check = value;
      cur.checkCalc = this.crc;
      if (value !== this.crc) cur.flags |= CheckError;
    }

    slot(first, end) {
      const cur = this.cur, length = end - first;
      if (!atMost(length, this.slotLowMax)) cur.flags |= FramingError; // longer than a 0, shorter than a reset
      if (this.slotSeen && !atLeast(first - this.lastSlot, this.slotMin)) cur.flags |= TimingError;
      this.lastSlot = first;
      this.slotSeen = true;
      // No tolerance on the decision: within a sample of 15 us it may have been either.
      const low = length;
      if (low <= this.oneMax + Eps) this.shift |= 1 << this.bits;
      if (low > this.oneMax - 1 + Eps && low < this.oneMax + 1 - Eps) cur.flags |= Ambiguous;
      this.lastEnd = Math.max(end, first + this.slotMin);
      if (++this.bits < 8) return;
      const value = this.shift & 0xFF;
      this.shift = this.bits = 0;
      this.byte(value);
    }

    // A low pulse from `fall` to `rise`. fromStart: low since the record began.
    pulse(fall, rise, fromStart) {
      if (atLeast(rise - fall, this.resetMin)) { this.reset(fall, rise, fromStart); return; }
      if (this.state === State.Hunt) {
        if (fromStart && !this.fragment) { this.fragment = true; this.fragmentFirst = 0; }
        return;
      }
      if (this.state === State.Presence) {
        const cur = this.cur, after = fall - this.resetEnd;
        if (atMost(after, this.answer)) { // the devices' answer
          const length = rise - fall;
          if (!atMost(after, this.presenceHighMax) || !atLeast(length, this.presenceLowMin) || !atMost(length, this.presenceLowMax))
            cur.flags |= TimingError;
          this.presence = true;
          cur.aux = (cur.aux | PresenceBit) >>> 0;
          this.lastEnd = rise;
          return;
        }
        if (!this.presence) cur.flags |= NoResponse;
        if (!atLeast(after, this.resetHighMin)) cur.flags |= TimingError; // a slot before tRSTH is over
        this.state = State.Slots;
      }
      this.slot(fall, rise);
    }
  }

  // decodeOneWire (:253-342). dq: idle high. dt: s per sample.
  function decode(dq, dt, out) {
    out.protocol = "1-Wire";
    out.dt = dt;
    out.text = text;
    const samples = dq.samples;
    if (!(dt > 0) || samples <= 0) return;
    const one = OneLowMax / dt; // samples in 15 us
    if (one < 4) out.notes.push(`${one.toFixed(1)} samples in 15 us: a 1 and a 0 may not be told apart (4 or more needed)`);
    if (one < 2) return;
    const w = new OneWire(out);
    const n = (seconds) => lround(seconds / dt);
    w.oneMax = one;
    w.resetMin = n(ResetLowMin);
    w.resetHighMin = n(ResetHighMin);
    w.answer = n(PresenceHighMax + PresenceLowMax); // an in-limit answer is over by then
    w.presenceHighMax = n(PresenceHighMax);
    w.presenceLowMin = n(PresenceLowMin);
    w.presenceLowMax = n(PresenceLowMax);
    w.slotMin = n(SlotMin);
    w.slotLowMax = n(SlotLowMax);

    let lowFromStart = !dq.initial; // its length is then a lower bound
    let low = !dq.initial;
    let fall = 0;
    for (const e of dq.edges) {
      if (e.at >= samples) break;
      low = !e.high;
      if (!e.high) {
        fall = e.at;
        if (w.state === State.Hunt && !w.fragment) { w.fragment = true; w.fragmentFirst = fall; }
        continue;
      }
      const fromStart = lowFromStart;
      lowFromStart = false;
      w.pulse(fall, e.at, fromStart);
    }

    if (low) {
      const first = lowFromStart ? 0 : fall;
      if (atLeast(samples - first, w.resetMin)) { // a reset goes on at the record's end
        w.reset(first, samples, lowFromStart);
        w.close(samples, Partial, false);
      } else if (w.open) { // inside a presence pulse or a slot
        w.lastEnd = samples;
        w.close(samples, Partial, false);
      } else {
        if (!w.fragment) { w.fragment = true; w.fragmentFirst = first; }
        w.pushFragment(samples);
      }
    } else if (w.open) {
      const waiting = w.state === State.Presence && !w.presence && samples - w.resetEnd < w.answer;
      if (waiting) { // the answer may be past the record
        w.lastEnd = samples;
        w.close(samples, Partial, false);
      } else { // no reset follows: more slots may come past the record
        w.cur.aux = (w.cur.aux | LastBit) >>> 0;
        w.close(samples, Note, w.state === State.Presence);
      }
    }
    w.pushFragment(samples);
  }

  // printf "%.0f": the nearest whole number, ties to even (toFixed rounds them up).
  const f0 = (v) => { const r = Math.round(v); return String(Math.abs(v - Math.trunc(v)) === 0.5 && r % 2 ? r - 1 : r); };
  const X2 = (v) => (v >>> 0).toString(16).toUpperCase().padStart(2, "0");

  // oneWireText (:344-372).
  function text(r, e) {
    if (e.kind === Kind.Fragment) return { type: "Fragment", data: "before the first reset", label: ".." };
    let data, label = "RST";
    if (e.bits) {
      data = "ROM " + X2(e.value);
      const name = romCommandName(e.value);
      if (name) data += " " + name;
      label = X2(e.value);
    } else {
      data = "no ROM command";
    }
    if (e.count) data += "  " + hexBytes(r.payload(e), e.count);
    data += `  reset ${resetFromStart(e) ? ">=" : ""}${f0(resetSamples(e) * r.dt * 1e6)}us pres ${presence(e) ? "yes" : "no"}`;
    if (romChecked(e)) data += ` CRC ${X2(e.checkCalc)} ${e.flags & CheckError ? "bad" : "ok"}`;
    if (spareBits(e)) data += ` +${spareBits(e)}b ${X2(spareValue(e))}`;
    return { type: "Transaction", data, label };
  }

  return { Kind, ResetLowMin, ResetHighMin, PresenceHighMax, PresenceLowMin, PresenceLowMax, SlotMin, SlotLowMax, OneLowMax,
    ReadRom, MatchRom, SkipRom, SearchRom, AlarmSearch, PresenceBit, RomCheckedBit, LastBit, ResetMask, ResetShift,
    presence, romChecked, spareBits, spareValue, last, resetSamples, resetFromStart, crc8, romCommandName, decode, text };
})();
