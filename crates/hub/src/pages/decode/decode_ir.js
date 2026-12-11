// zoyi_gui `core/decode_ir.h`, `core/decode_ir.cpp` (`cfb0c0d`, MIT): IR remote codes (NEC and RC-5) on an IR
// receiver module's output: idle high, low during a burst of carrier. See decode_ir.h for the formats and windows.
const IR = (() => {
  const { TimingError, FramingError, CheckError, NotChecked, Partial, Note, event, hexBytes, lround } = DEC;
  // Kind (decode_ir.h:48-87).
  const Kind = { NecFrame: 0, NecRepeat: 1, Rc5Frame: 2, Fragment: 3 };
  // Microseconds (decode_ir.cpp:19-23).
  const LeaderBurstUs = 9000, LeaderBurstMinUs = 6750, DataSpaceUs = 4500, RepeatSpaceUs = 2250,
    BurstUs = 560, BurstMinUs = 280, BurstMaxUs = 1120, ZeroUs = 1125, OneUs = 2250, Rc5HalfUs = 889;
  const Bits = 32, Rc5Bits = 14;
  const WantedPoints = 5.0, MinimumPoints = 2.0; // samples in a 560 us burst

  // rateOk (:25-37).
  function rateOk(dt, out) {
    const points = BurstUs * 1e-6 / dt;
    // A relative margin: 2.0 samples exactly must not read as 1.9999999.
    if (points >= WantedPoints * (1.0 - 1e-9)) return true;
    const usable = points >= MinimumPoints * (1.0 - 1e-9);
    out.notes.push(`${points.toFixed(1)} samples in a 560 us burst: use a faster timebase (9 kS/s or more)${usable ? "" : "; under 2, nothing decoded"}`);
    return usable;
  }

  const State = { Hunt: 0, Idle: 1, Space: 2, Bits: 3, Repeat: 4, Rc5: 5 };
  // Within [low, high], one sample of tolerance each side (:88).
  const within = (n, low, high) => n + 1 >= low && n <= high + 1;

  // struct IrDecoder (:39-399).
  class IrDecoder {
    constructor(r, dt) {
      this.out = r;
      const at = (us) => lround(us * 1e-6 / dt);
      this.leaderMin = at(LeaderBurstMinUs);
      this.leaderLow = at(LeaderBurstUs * 0.75);
      this.leaderHigh = at(LeaderBurstUs * 1.25);
      this.spaceDecide = at((DataSpaceUs + RepeatSpaceUs) / 2);
      this.dataLow = at(DataSpaceUs * 0.75);
      this.dataHigh = at(DataSpaceUs * 1.25);
      this.repeatLow = at(RepeatSpaceUs * 0.75);
      this.repeatHigh = at(RepeatSpaceUs * 1.25);
      this.burstLow = at(BurstMinUs);
      this.burstHigh = at(BurstMaxUs);
      this.bitDecide = at((ZeroUs + OneUs) / 2);
      this.bitLow = at(ZeroUs * 0.75);
      this.bitHigh = at(OneUs * 1.25);
      this.half = at(Rc5HalfUs);
      this.half1Low = at(Rc5HalfUs * 0.75);
      this.half1High = at(Rc5HalfUs * 1.25);
      this.half2Low = at(Rc5HalfUs * 1.5);
      this.half2High = at(Rc5HalfUs * 2.5);

      this.state = State.Hunt;
      this.open = -1; // index in out.events of the frame being read
      this.necBytes = [0, 0, 0, 0];
      this.shift = 0;
      this.bits = 0;
      this.leaderFlags = 0;
      this.burstStart = 0; this.leaderStart = 0; this.leaderEnd = 0; this.lastBurst = 0; this.lastRise = 0;
      this.burstKnown = false; // false while low since the record began: that burst's start is not known
      this.high = true; // the line's level after the last edge
      // Stray bursts waiting to become one fragment.
      this.fragmentOpen = false; this.fragmentCut = false;
      this.fragmentFirst = 0; this.fragmentLast = 0;
      // RC-5 candidate: S1's start, the last edge, the last bit's middle.
      this.rc5First = 0; this.rc5Last = 0; this.rc5Mid = 0;
      this.rc5Shift = 0;
      this.rc5Phase = 0; this.rc5Count = 0; // half bits since S1's middle; bits read
      this.rc5FromHunt = false; this.rc5Ended = false; // rc5Ended: the 14th bit's closing rise was seen (a 1)
    }

    // Half bits in an interval: 1 or 2, 0 for neither.
    halves(n) { return within(n, this.half1Low, this.half1High) ? 1 : within(n, this.half2Low, this.half2High) ? 2 : 0; }
    openEvent() { return this.out.events[this.open]; }

    run(line) {
      this.high = line.initial;
      this.burstKnown = this.high;
      for (const e of line.edges) {
        this.high = e.high;
        if (e.high) this.rise(e.at);
        else this.fall(e.at);
      }
      this.finish(line.samples);
    }

    // A burst starts. In a frame its distance from the burst before it is the bit that burst began.
    fall(index) {
      this.burstStart = index;
      this.burstKnown = true;
      if (this.state === State.Rc5 && this.rc5Edge(index, false)) return;
      if (this.state === State.Space) { // the leader's space: a data frame or the repeat frame
        const space = index - this.leaderEnd;
        const h = event({ start: this.leaderStart, end: this.leaderStart, bits: 0, flags: this.leaderFlags });
        if (space >= this.spaceDecide) {
          if (!within(space, this.dataLow, this.dataHigh)) h.flags |= TimingError;
          h.kind = Kind.NecFrame;
          this.state = State.Bits;
          this.bits = 0;
          this.shift = 0;
          this.lastBurst = index;
        } else {
          if (!within(space, this.repeatLow, this.repeatHigh)) h.flags |= TimingError;
          h.kind = Kind.NecRepeat;
          this.state = State.Repeat;
        }
        this.out.events.push(h);
        this.open = this.out.events.length - 1;
        this.leaderFlags = 0;
        return;
      }
      if (this.state === State.Bits) {
        const distance = index - this.lastBurst;
        if (distance > this.bitHigh + 1) { // no bit: the frame ended at its last burst, short of its 32 bits
          this.close(this.lastRise, FramingError);
          this.state = State.Idle;
          return;
        }
        if (!within(distance, this.bitLow, this.bitHigh)) this.openEvent().flags |= TimingError;
        if (distance >= this.bitDecide) this.shift = (this.shift | (1 << this.bits)) >>> 0;
        ++this.bits;
        this.lastBurst = index;
        if (this.bits % 8 === 0) this.necBytes[this.bits / 8 - 1] = (this.shift >>> (this.bits - 8)) & 0xFF;
      }
    }

    // A burst ends: a leader by its length, else a bit's burst, the tail, the repeat's burst, an RC-5 frame's
    // first burst or a stray one.
    rise(index) {
      const before = this.lastRise; // the end of the burst before this one
      this.lastRise = index;
      if (this.state === State.Rc5 && this.rc5Edge(index, true)) return;
      if (!this.burstKnown) { // low since the record began
        this.stray(0, index);
        this.fragmentCut = true;
        return;
      }
      const burst = index - this.burstStart;
      if (burst >= this.leaderMin) {
        if (this.open >= 0) this.close(before, FramingError); // a leader inside a frame: it ended short
        this.fragment(this.burstStart);
        this.leaderStart = this.burstStart;
        this.leaderEnd = index;
        this.leaderFlags = within(burst, this.leaderLow, this.leaderHigh) ? 0 : TimingError;
        this.state = State.Space;
        return;
      }
      const shapely = within(burst, this.burstLow, this.burstHigh);
      switch (this.state) {
        case State.Bits:
          if (!shapely) this.openEvent().flags |= TimingError;
          if (this.bits === Bits) { // the tail burst
            this.close(index, 0);
            this.state = State.Idle;
          }
          return;
        case State.Repeat:
          if (!shapely) this.openEvent().flags |= TimingError;
          this.close(index, 0);
          this.state = State.Idle;
          return;
        default: // an RC-5 frame's first burst after an idle line, else a burst outside any frame
          if (this.burstStart - before > this.half2High + 1 && this.halves(burst)) {
            this.rc5Start(this.burstStart, index);
            return;
          }
          if (this.state === State.Hunt) this.fragmentCut = true;
          this.stray(this.burstStart, index);
      }
    }

    // S1's middle is the burst's fall: S1 = 1. Its rise is the first interval.
    rc5Start(fallAt, riseAt) {
      this.rc5FromHunt = this.state === State.Hunt;
      this.state = State.Rc5;
      this.rc5First = Math.max(0, fallAt - this.half);
      this.rc5Last = this.rc5Mid = fallAt;
      this.rc5Shift = 1;
      this.rc5Count = 1;
      this.rc5Phase = 0;
      this.rc5Ended = false;
      this.rc5Edge(riseAt, true); // one or two half bits: the caller checked halves()
    }

    // An edge of a candidate frame. False: the candidate is over and the edge is not its.
    rc5Edge(index, level) {
      const interval = index - this.rc5Last;
      const n = this.halves(interval);
      if (this.rc5Count === Rc5Bits) { // whole: it ends at its last bit's end once the line stays idle
        const lastOne = !!(this.rc5Shift & 1);
        if (lastOne && !this.rc5Ended && level && n === 1) {
          this.rc5Ended = true;
          this.rc5Last = index;
          return true;
        }
        if ((this.rc5Ended || !lastOne) && interval > this.half2High + 1) { // no 15th bit
          this.rc5Emit(lastOne ? this.rc5Last : this.rc5Mid + this.half, 0);
          return false;
        }
        this.rc5Fail(); // a 15th bit: no RC-5 frame
        return false;
      }
      if (!n) { this.rc5Fail(); return false; }
      this.rc5Phase += n;
      this.rc5Last = index;
      if (this.rc5Phase & 1) return true; // a boundary: the line goes back to where the bit before it began
      this.rc5Shift = ((this.rc5Shift << 1) | (level ? 0 : 1)) & 0xFFFF;
      ++this.rc5Count;
      this.rc5Mid = index;
      return true;
    }

    rc5Emit(last, flags) {
      this.fragment(this.rc5First);
      const s2 = (this.rc5Shift >> 12) & 1;
      const address = (this.rc5Shift >> 6) & 0x1F, command = this.rc5Shift & 0x3F;
      const e = event({ kind: Kind.Rc5Frame, start: this.rc5First, end: last, bits: Rc5Bits, value: this.rc5Shift, aux: address,
        flags: (flags | (s2 ? 0 : Note)) & 0xFFFF });
      this.out.setPayload(e, [address, command], 2);
      this.out.events.push(e);
      this.state = State.Idle;
    }

    rc5Fail() { // not an RC-5 frame: its bursts are stray ones
      if (this.rc5FromHunt) this.fragmentCut = true;
      this.stray(this.rc5First + this.half, this.rc5Last);
      this.state = this.rc5FromHunt ? State.Hunt : State.Idle;
    }

    // The open frame, whole or not.
    close(last, flags) {
      if (this.open < 0) return;
      const e = this.openEvent();
      this.open = -1;
      if (e.kind === Kind.NecFrame) {
        const shift = this.shift, a = shift & 0xFF, na = (shift >>> 8) & 0xFF, c = (shift >>> 16) & 0xFF, nc = (shift >>> 24) & 0xFF;
        e.value = shift >>> 0;
        e.bits = this.bits & 0xFF;
        if (this.bits >= 8) e.aux = a;
        if (this.bits >= 16 && (~a & 0xFF) !== na) flags |= Note; // a 16-bit address
        if (this.bits === Bits) {
          e.check = nc;
          e.checkCalc = ~c & 0xFF;
          if (e.check !== e.checkCalc) flags |= CheckError;
        } else {
          flags |= NotChecked;
        }
        this.out.setPayload(e, this.necBytes, Math.trunc(this.bits / 8));
      }
      e.end = last;
      e.flags |= flags;
    }

    // A burst outside any frame.
    stray(first, last) {
      if (!this.fragmentOpen) { this.fragmentOpen = true; this.fragmentFirst = first; }
      this.fragmentLast = last;
    }

    // The stray bursts so far as one fragment, up to `end` at most.
    fragment(end) {
      if (this.fragmentOpen)
        this.out.events.push(event({ kind: Kind.Fragment, start: this.fragmentFirst, end: Math.min(this.fragmentLast, end), bits: 0,
          flags: this.fragmentCut ? Partial : FramingError }));
      this.fragmentOpen = this.fragmentCut = false;
    }

    // A unit complete by its last bit may end past the record: hold it to it.
    clampToRecord(samples) {
      const ev = this.out.events;
      if (ev.length && ev[ev.length - 1].end > samples) ev[ev.length - 1].end = samples;
    }

    finish(samples) {
      if (this.state === State.Rc5) { // whole and idle after it: complete; else the record cuts it
        const lastOne = !!(this.rc5Shift & 1), ended = this.rc5Ended || !lastOne;
        const end = lastOne ? this.rc5Last : this.rc5Mid + this.half;
        // Idle long enough after the 14th bit: whole. Else a 15th bit may still come.
        if (this.rc5Count === Rc5Bits && ended && this.high && samples - this.rc5Last > this.half2High + 1) this.rc5Emit(end, 0);
        else if (this.rc5Count === Rc5Bits) this.rc5Emit(ended && this.high ? end : samples, Partial);
        else {
          this.fragmentCut = true;
          this.stray(this.rc5First + this.half, samples);
          this.state = State.Idle;
        }
        this.fragment(samples);
        this.clampToRecord(samples);
        return;
      }
      const inBurst = !this.high;
      const leaderOnly = (first, flags) => { // a leader whose frame is past the record
        this.fragment(first);
        this.out.events.push(event({ kind: Kind.NecFrame, start: first, end: samples, bits: 0, flags: (flags | Partial | NotChecked) & 0xFFFF }));
      };
      if (this.open >= 0) { // idle since a burst that is no bit: the frame ended there, short; else the record cuts it
        const ended = this.state === State.Bits && !inBurst && samples - this.lastBurst > this.bitHigh + 1;
        this.close(ended ? this.lastRise : samples, ended ? FramingError : Partial);
      } else if (this.state === State.Space) {
        leaderOnly(this.leaderStart, this.leaderFlags);
      } else if (inBurst && this.burstKnown && samples - this.burstStart >= this.leaderMin) {
        leaderOnly(this.burstStart, 0);
      } else if (inBurst) { // a burst the record cuts, outside any frame: Partial
        if (this.burstKnown && this.state !== State.Hunt) this.fragment(this.burstStart); // the stray bursts before it keep their own flag
        this.fragmentCut = true;
        this.stray(this.burstKnown ? this.burstStart : 0, samples);
      }
      this.fragment(samples);
      this.clampToRecord(samples);
    }
  }

  // decodeIr (:402-413). line: the receiver's output, idle high. dt: s per sample.
  function decode(line, dt, out) {
    out.protocol = "IR";
    out.dt = dt;
    out.text = text;
    if (!(dt > 0) || line.samples <= 0) return;
    if (!rateOk(dt, out)) return;
    new IrDecoder(out, dt).run(line);
  }

  const X2 = (v) => (v >>> 0).toString(16).toUpperCase().padStart(2, "0");
  // irText (:415-454).
  function text(r, e) {
    switch (e.kind) {
      case Kind.NecRepeat: return { type: "NEC repeat", data: "repeat", label: "RPT" };
      case Kind.Fragment: return { type: "Fragment", data: e.flags & Partial ? "bursts cut by the record" : "bursts between frames", label: ".." };
      case Kind.Rc5Frame: {
        const command = e.value & 0x3F, toggle = (e.value >> 11) & 1, s2 = (e.value >> 12) & 1;
        return { type: "RC-5 frame", data: `RC-5 addr ${X2(e.aux)} cmd ${X2(command)}  toggle ${toggle}  S2 ${s2}${s2 ? "" : " (extended)"}`,
          label: `${X2(e.aux)}:${X2(command)}` };
      }
    }
    // NEC frame.
    const bytes = hexBytes(r.payload(e), e.count);
    if (e.bits < 24) {
      let d = `NEC ${e.bits} of 32 bits`;
      if (e.count) d += "  " + bytes;
      return { type: "NEC frame", data: d, label: e.bits >= 8 ? X2(e.aux) : ".." };
    }
    const command = (e.value >>> 16) & 0xFF;
    let d = `NEC addr ${X2(e.aux)} cmd ${X2(command)}  ${bytes}  addr ${e.flags & Note ? "16 bit" : "8 bit + inverse"}`;
    if (e.bits === Bits) d += e.flags & CheckError ? "  cmd inverse BAD" : "  cmd + inverse ok";
    return { type: "NEC frame", data: d, label: `${X2(e.aux)}:${X2(command)}` };
  }

  return { Kind, decode, text };
})();
