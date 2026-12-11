// zoyi_gui's scope calibration guide (ui/calwizard.cpp, MIT), ported to the page (part 16 step 10).
// The meter runs each calibration; the guide says what to connect, starts and follows the run through the
// agent's step 10 sets, and measures before and after on the frames it gets.
const CALWIZARD = (() => {
  const kMv = [20, 40, 50, 100, 200, 500, 1000, 2000, 2500, 5000, 10000], kPos = [-3, 0, 3], kTimeoutMs = 8000;
  const kCodesPerDiv = 26.7;
  // inRange (:38-44): the frame's V/div (probe divided out) in range r's band, halfway on a log scale.
  const inRange = (vdiv, r) => {
    const v = vdiv * 1000, m = kMv[r], below = r > 0 ? kMv[r - 1] : m * m / kMv[r + 1], above = r + 1 < kMv.length ? kMv[r + 1] : m * m / kMv[r - 1];
    return v >= Math.sqrt(below * m) && v < Math.sqrt(m * above);
  };
  const g3 = (v) => +v.toPrecision(3) + "";
  const rangeText = (mv) => mv >= 1000 ? `${g3(mv / 1000)} V/div` : `${g3(mv)} mV/div`;
  const num = (v, p) => Number.isFinite(v) ? v.toFixed(p) : "--";
  const mvText = (v) => Math.abs(v) >= 1 ? `${v.toFixed(4)} V` : `${(v * 1000).toFixed(2)} mV`;
  const esc = (t) => String(t).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

  function create(root, api) {
    // api: send(key, value), state() (scope_state), cal() (scope_calibration), caps, oneCh, model.
    root.innerHTML = `<p class="hint">The meter runs each calibration from its own menu, <b>Settings &gt; Device &gt; Scope calibration</b> (<a href="https://github.com/bve/OpenOSC/wiki/Calibration" target="_blank" rel="noopener">wiki</a>). This guide tells you what to connect and what to select, and measures the result before and after with its own captures.</p><button type="button" data-cw-open>Open the guide</button>
<dialog class="cw" data-cw><div data-cw-setup>
<h3>Scope calibration guide</h3>
<p>The meter runs each calibration from its own menu, <b>Settings &gt; Device &gt; Scope calibration</b> (<a href="https://github.com/bve/OpenOSC/wiki/Calibration" target="_blank" rel="noopener">wiki</a>). This guide tells you what to connect and what to select, and measures the result before and after with its own captures.</p>
<p>Let the meter warm up for a few minutes first. While a check runs, the app changes the scope settings; they are restored when you close this window.</p>
<p data-cw-link></p>
<fieldset><label><input type="checkbox" data-cw-zero checked> Zero, both channels</label><br>
<label><input type="radio" name="cwz" data-cw-hw checked> Hardware zero (PWM): inputs grounded, recommended</label><br>
<label><input type="radio" name="cwz"> Software zero: inputs disconnected, for a small drift</label></fieldset>
<fieldset><label><input type="checkbox" data-cw-gain> Gain of one range against a known DC voltage</label>
<div class="cw-f"><span>Channel</span><select data-cw-gch><option value="0">CH1</option><option value="1">CH2</option></select>
<span>Probe ratio</span><input type="number" min="1" max="1000" step="1" value="1" data-cw-gprobe>
<span>V/div</span><select data-cw-grange></select>
<span>Reference at the tip</span><span><input type="number" min="-400" max="400" step="0.001" value="3.3" data-cw-gref> V</span>
<span>Expected span</span><span data-cw-span></span></div></fieldset>
<fieldset data-cw-matchbox><label><input type="checkbox" data-cw-match> Match CH2 to CH1 on the 1 kHz calibration output</label>
<div class="cw-f"><span>Probe ratio, both</span><input type="number" min="1" max="1000" step="1" value="10" data-cw-mprobe>
<span>V/div</span><select data-cw-mrange></select></div></fieldset>
<label><input type="checkbox" data-cw-intl> Interleave offset of CH1 (ZT703S, Interleave CH1 option)</label>
<div class="cw-b"><button type="button" class="ghost" data-cw-close>Close</button><button type="button" data-cw-start>Start</button></div>
</div><div data-cw-run hidden class="cw-run">
<ol data-cw-list></ol>
<div><h3 data-cw-title></h3><div data-cw-text></div><img data-cw-screen hidden alt="The meter's screen">
<div class="cw-table" data-cw-table hidden></div><progress data-cw-progress hidden></progress><p data-cw-status></p>
<div class="cw-b"><button type="button" class="ghost" data-cw-back>Back</button><span class="grow"></span><button type="button" data-cw-act>Measure</button><button type="button" data-cw-next>Next</button></div></div>
</div></dialog>`;
    const $ = (k) => root.querySelector(`[data-cw-${k}]`), dlg = root.querySelector("[data-cw]");
    const calCaps = ((api.caps.CAL || "").split(";")).filter(Boolean);
    let steps = [], cur = -1, busy = false, done = null, want = null, frames = 0, skip = 0, miss = "", acc = null, since = 0;
    let queue = [], zero = [[], []], zeroFail = "", gainErr = [NaN, NaN], gainGnd = [NaN, NaN], matchDiff = [NaN, NaN], intl = [NaN, NaN];
    let saved = null, savedIntl = "", savedOutp = "", taken = false, restored = false, restoreUntil = 0, restoreWant = null, intlTries = 0;
    let cal = "None", calKind = "", calBase = "", calState = "", calSeen = false, calStart = 0, calStateAt = 0, calPress = 0, abortPending = false;
    let tsent = 0, levSent = 0, intlOnAt = 0, shotAt = 0, sentAt = {}, actRun = null, takeAt = 0;
    const scopeShown = () => api.shown();
    const st = () => api.state() || {};
    const up = (k) => (st()[k] ?? "").trim().toUpperCase(), numSt = (k) => parseFloat(up(k));
    const chState = (c) => { const p = `CHAN${c + 1}:`; return { disp: up(p + "DISP?").startsWith("1"), scal: numSt(p + "SCAL?"), offs: numSt(p + "OFFS?"), prob: numSt(p + "PROB?") || 1, ac: up(p + "COUP?") === "AC" }; };
    const tscalNow = () => numSt("TIM:SCAL?");
    const status = (html) => { $("status").innerHTML = html; };
    const fillRanges = (box, probe, keep) => { box.innerHTML = kMv.map((m, i) => `<option value="${i}">${rangeText(m * probe)}</option>`).join(""); box.selectedIndex = keep; };
    fillRanges($("grange"), 1, 6); fillRanges($("mrange"), 10, 3);
    const gprobe = () => Math.max(1, Math.min(1000, Math.round(+$("gprobe").value || 1))), mprobe = () => Math.max(1, Math.min(1000, Math.round(+$("mprobe").value || 10)));
    const gref = () => Math.max(-400, Math.min(400, +$("gref").value || 0));
    // updateSpan (:260-268): the meter's Gain page refuses a span outside 40..110 codes.
    function updateSpan() {
      const r = Math.max(0, $("grange").selectedIndex), codes = Math.abs(gref()) / gprobe() / (kMv[r] / 1000) * kCodesPerDiv, ok = codes >= 40 && codes <= 110;
      $("span").textContent = `${codes.toFixed(0)} codes (${ok ? "OK" : "needs 40 to 110: pick another V/div"})`;
      $("start").disabled = !scopeShown() || ($("gain").checked && !ok);
    }
    $("gprobe").addEventListener("input", () => { fillRanges($("grange"), gprobe(), $("grange").selectedIndex); updateSpan(); });
    $("mprobe").addEventListener("input", () => fillRanges($("mrange"), mprobe(), $("mrange").selectedIndex));
    for (const k of ["grange", "gref", "gain"]) $(k).addEventListener("input", updateSpan);
    // setLink (:275-309), as far as the page knows the model.
    const is703 = api.model === "ZT703S";
    $("intl").disabled = !is703;
    if (api.oneCh) { $("match").checked = false; $("matchbox").disabled = true; $("matchbox").title = "The ZT702S has one input"; $("gch").options[1].disabled = true; }
    $("open").addEventListener("click", () => { dlg.showModal(); showSetup(); });
    $("close").addEventListener("click", () => dlg.close());
    dlg.addEventListener("close", () => { restore(); cur = -1; showSetup(); });
    function showSetup() {
      $("setup").hidden = false; $("run").hidden = true;
      $("link").innerHTML = scopeShown() ? `Meter: ${esc(api.model || "connected")}, scope mode.` : "<b>Connect the meter and switch it to Scope.</b>";
      updateSpan();
    }
    $("start").addEventListener("click", begin);
    // begin (:311-331), take (:333-346).
    function begin() {
      if (cal === "Abort") { $("link").innerHTML = "<b>The meter is still cancelling the last run: wait a moment.</b>"; return; }
      if (!scopeShown() || !(tscalNow() > 0) || !api.lastFrame()) { $("link").innerHTML = "<b>Waiting for the first capture from the meter.</b>"; return; }
      saved = { ch: [chState(0), chState(1)], tscal: tscalNow(), sweep: up("TRIG:SWE?"), run: !up("TRIG:STAT?").startsWith("STOP"), lev: numSt("TRIG:EDGE:LEV?"), src: up("TRIG:EDGE:SOUR?") === "CHAN2" ? 1 : 0 };
      savedIntl = ""; savedOutp = ""; taken = true; restored = false; restoreUntil = 0; takeAt = performance.now();
      api.send("scope_calibration_take", "");
      zero = [[], []]; gainErr = [NaN, NaN]; gainGnd = [NaN, NaN]; matchDiff = [NaN, NaN]; intl = [NaN, NaN];
      buildSteps(); $("setup").hidden = true; $("run").hidden = false; showStep(0);
    }
    // buildSteps (:348-447).
    function buildSteps() {
      steps = [];
      const add = (title, text, action, run) => steps.push({ title, text, action, run, result: "", cal: "", calCmd: null });
      const path = (what) => `On the meter: <b>Settings &gt; Device &gt; Scope calibration &gt; ${what}</b>. `;
      const cancel = "<p>F4, MENU or MODE cancel it; a cancelled or failed run keeps the previous correction.</p>";
      if ($("zero").checked) {
        const hw = $("hw").checked;
        const prep = hw ? "Connect <b>both inputs to ground</b>: each probe tip to its ground clip, or a shorted BNC." : "<b>Disconnect both inputs</b>.";
        const what = "<p>The app measures the zero of both channels on all 11 ranges at three positions (about 40 s). Each value is the error in ADC codes; one division is 26.7 codes.</p>";
        add("Zero: check before", `<p>${prep}</p>${what}`, "Measure", () => zeroSweep(false));
        add(hw ? "Zero: Hardware zero on the meter" : "Zero: Software zero on the meter",
          `<p>${path(hw ? "Hardware zero (PWM)" : "Software zero")}${hw ? "Confirm <b>GROUND BOTH SCOPE INPUTS?</b>." : "Confirm <b>DISCONNECT SCOPE INPUTS?</b>."}</p><p>${hw ? "Keep both inputs grounded while the progress panel runs (about 15 s). When the meter is back on the scope screen, select Next." : "Leave the inputs disconnected until the meter is done, then select Next. If it says <i>Hardware zero in force</i>, run Use factory zero first."}</p>${cancel}`, "Meter");
        Object.assign(steps[steps.length - 1], { cal: "ZERO", calCmd: hw ? "ZERO HARD" : "ZERO SOFT" });
        add("Zero: check after", `<p>${prep}</p>${what}`, "Measure", () => zeroSweep(true));
      }
      if ($("gain").checked) {
        const c = +$("gch").value + 1, r = $("grange").selectedIndex, probe = gprobe(), ref = gref();
        const tip = `the CH${c} probe tip`, range = rangeText(kMv[r] * probe);
        const pair = (after) => {
          const when = after ? "after" : "before";
          add(`Gain: ground (${when})`, `<p>Connect ${tip} to ground (probe x${probe}, ${range}).</p>`, "Measure", () => gainPart(after, false));
          add(`Gain: reference (${when})`, `<p>Connect ${tip} to the reference, <b>${ref.toFixed(3)} V</b>. Measure it with a good multimeter if you can, and enter that value on the setup page next time.</p>`, "Measure", () => gainPart(after, true));
        };
        pair(false);
        add("Gain: on the meter", `<p>${path("Gain")}Open <b>Gain</b> and set <b>Channel</b> CH${c}, <b>V/div</b> ${range}, <b>Reference at tip</b> ${ref.toFixed(3)} V. The channel's probe must be x${probe}. The page should show <b>Expected span</b> close to ${(Math.abs(ref) / probe / (kMv[r] / 1000) * kCodesPerDiv).toFixed(0)} codes.</p><p>Select <b>Start measurement</b>, confirm <b>GROUND THE CH${c} PROBE TIP?</b> with the tip grounded. When it asks for the reference, connect it and select <b>Reference applied</b>. Check the review and select <b>Save</b>.</p>${cancel}`, "Meter");
        Object.assign(steps[steps.length - 1], { cal: "GAIN", calCmd: { channel: c, vdiv: kMv[r] / 1000, reference: ref } });
        pair(true);
      }
      if ($("match").checked && !api.oneCh) {
        const probe = mprobe(), range = rangeText(kMv[$("mrange").selectedIndex] * probe);
        const prep = `<p>Connect <b>both probes</b> (x${probe}, compensated) to the meter's 1 kHz calibration output: the generator jack with the generator output off. The app turns the output off and sets both channels to ${range}.</p>`;
        add("Match: check before", prep, "Measure", () => matchCheck(false));
        add("Match: on the meter", `<p>${path("Gain")}Open <b>Gain</b>, set <b>Channel</b> CH2 and <b>V/div</b> ${range}, then <b>Match to other channel &gt; Measure</b>. With equal probes, select <b>Swap probes</b> when offered and swap them, then swap them back before the check after. Select <b>Save</b>.</p>${cancel}`, "Meter");
        add("Match: check after", prep, "Measure", () => matchCheck(true));
      }
      if ($("intl").checked && is703) {
        const prep = "<p>Connect <b>CH1 to ground</b>. The app turns Interleave CH1 on, CH2 off and sets 25 ns/div. The value is the DC step between the two ADCs in codes.</p>";
        add("Interleave: check before", prep, "Measure", () => interleaveCheck(false));
        add("Interleave: on the meter", `<p>Leave the app's settings as they are (CH1 alone, Interleave CH1 on, Auto, RUN). ${path("Interleave offset")}Select <b>Interleave offset</b> and confirm <b>GROUND CH1?</b>. After 4 captures the row shows the result, for example <i>+9.8 codes</i>. Then select Next.</p><p>The value is per performance profile: repeat for the others you use.</p>`, "Meter");
        Object.assign(steps[steps.length - 1], { cal: "INT", calCmd: "INT" });
        add("Interleave: check after", prep, "Measure", () => interleaveCheck(true));
      }
      add("Summary", "", "None");
      $("list").innerHTML = steps.map((s) => `<li>${esc(s.title)}</li>`).join("");
    }
    // showStep (:449-486).
    function showStep(i) {
      cur = i; const s = steps[i], summary = i === steps.length - 1;
      [...$("list").children].forEach((li, k) => li.classList.toggle("on", k === i));
      $("title").textContent = s.title;
      if (summary) restore();
      const onMeter = s.action === "Meter" && calCaps.includes(s.cal);
      $("text").innerHTML = summary ? summaryHtml() : onMeter ? s.text + "<p>Or select <b>Start on the meter</b>: the app starts it without the meter's confirmation, so prepare the inputs first.</p>" : s.text;
      $("status").innerHTML = esc(s.result);
      $("progress").hidden = true; $("table").hidden = true;
      $("screen").hidden = s.action !== "Meter"; shotAt = 0;
      const act = $("act");
      act.hidden = !(s.action === "Measure" || summary || onMeter);
      act.textContent = summary ? "Save report..." : onMeter ? "Start on the meter" : "Measure";
      act.disabled = false;
      actRun = summary ? saveReport : onMeter && cal === "None" ? startOnMeter : s.run;
      $("next").textContent = summary ? "Close" : "Next";
      $("back").disabled = i <= 0;
    }
    function finishStep(result) {
      busy = false; $("progress").hidden = true;
      if (cur >= 0) { steps[cur].result = result; $("list").children[cur].textContent = "✓ " + steps[cur].title; }
      status(esc(result));
    }
    function fail(why) { busy = false; queue = []; $("progress").hidden = true; status(`<b>${esc(why)}</b>`); }
    $("back").addEventListener("click", () => {
      if (cal === "Sent") return sendAbort(); // "Cancel run"
      if (!busy && cal === "None" && cur > 0) showStep(cur - 1);
    });
    $("next").addEventListener("click", () => {
      if (busy || cal !== "None") return;
      if (cur + 1 < steps.length) showStep(cur + 1); else dlg.close();
    });
    $("act").addEventListener("click", () => { if (!busy && cur >= 0 && actRun) actRun(); });
    // apply (:509-553): one stage per channel and pass, again until the state matches.
    function apply(s, hidden) {
      let all = true; const now = performance.now();
      const send = (c, field, v) => {
        const k = `${c}${field}`, l = sentAt[k];
        if (l && now - l.at < 1500 && Math.abs(l.value - v) <= 1e-9 * Math.max(1, Math.abs(v))) return;
        sentAt[k] = { value: v, at: now };
        api.send("scope_channel", { channel: c + 1, setting: field, value: field === "DISP" ? !!v : field === "COUP" ? (v ? "AC" : "DC") : v });
      };
      for (let c = 0; c < 2; c++) {
        const cs = chState(c), w = s.ch[c];
        if (!w.on && !hidden) { if (cs.disp) { send(c, "DISP", 0); all = false; } continue; }
        let ok = false;
        if (Math.abs(cs.prob - w.prob) > 1e-6) send(c, "PROB", w.prob);
        else if (cs.ac !== !!w.ac) send(c, "COUP", w.ac ? 1 : 0);
        else if (!(Math.abs(cs.scal - w.scal) <= 1e-3 * w.scal)) send(c, "SCAL", w.scal);
        else if (!(Math.abs(cs.offs - w.offs) <= 1e-3 * w.scal)) send(c, "OFFS", w.offs);
        else ok = true;
        if (cs.disp !== w.on && (w.on || ok)) send(c, "DISP", w.on ? 1 : 0);
        all = all && ok && cs.disp === w.on;
      }
      if (!(Math.abs(tscalNow() - s.tscal) <= 1e-3 * s.tscal)) {
        all = false;
        if (now - tsent > 1500) { tsent = now; api.send("scope_timebase", s.tscal); }
      }
      return all;
    }
    const newAcc = () => ({ n: 0, sum: [0, 0], yinc: [0, 0], offs: [0, 0], lo: [1e9, 1e9], hi: [-1e9, -1e9], top: [0, 0], bottom: [0, 0], levels: [0, 0], even: 0, odd: 0, parityFrames: 0 });
    const mean = (a, c) => a.n ? a.sum[c] / a.n : 0;
    const clipped = (a, c) => a.yinc[c] > 0 && ((a.hi[c] + a.offs[c]) / a.yinc[c] > 120 || (a.lo[c] + a.offs[c]) / a.yinc[c] < -120);
    // measure (:555-576).
    function measure(s, n, then) {
      if (restored) { restored = false; restoreUntil = 0; }
      api.send("scope_trigger", { setting: "SWE", value: "AUTO" }); api.send("scope_run", "1");
      busy = true; want = s; done = then; frames = n; skip = 1; miss = "no frame came from the meter"; acc = newAcc();
      if (s.intl) api.send("scope_interleave_watch", "1");
      apply(s); since = performance.now();
    }
    function measureNext() { if (!queue.length) return; const f = queue.shift(); $("progress").value = $("progress").max - queue.length - 1; f(); }
    function end(ok, why) {
      const d = done; done = null; busy = queue.length > 0;
      if (want && want.intl) api.send("scope_interleave_watch", "0");
      d(ok, acc, why || "");
    }
    // onFrame (:624-715), on the page's frame (chans as frame() reads them).
    function frame(chans) {
      if (!busy || !done || performance.now() - since < 300) return;
      if (up("TRIG:STAT?").startsWith("STOP")) return void (miss = "the scope is stopped");
      if (want.intl && !intlActive()) return void (miss = "interleave is not active");
      const ts = tscalNow();
      if (!(Math.abs(ts - want.tscal) <= 0.02 * want.tscal)) return void (miss = `the timebase is ${ts} s/div, not ${want.tscal}`);
      for (let c = 0; c < 2; c++) {
        const w = want.ch[c]; if (!w.on) continue;
        const ch = chans.find((x) => x.c === c + 1), cs = chState(c);
        if (!ch || ch.n <= 0) return void (miss = `CH${c + 1} has no data`);
        const range = kMv.findIndex((mv) => Math.abs(mv * w.prob / 1000 - w.scal) < 1e-3 * w.scal);
        if (range < 0 ? Math.abs(cs.scal - w.scal) > 0.1 * w.scal : !inRange(cs.scal / w.prob, range)) return void (miss = `CH${c + 1} is at ${cs.scal} V/div, not ${w.scal}`);
        if (Math.abs(cs.offs - w.offs) > 0.5 * w.scal) return void (miss = `CH${c + 1}'s position is ${cs.offs} V, not ${w.offs}`);
        if (want.raw && c === 0 && (ch.type === 1 || ch.n >= 4000)) return void (miss = "CH1 frames are decimated");
      }
      if (skip > 0) { skip--; return; }
      for (let c = 0; c < 2; c++) {
        if (!want.ch[c].on) continue;
        const ch = chans.find((x) => x.c === c + 1), peak = ch.type === 1, n = ch.n, cs = chState(c);
        const volt = (b) => (b - ch.yorg - ch.yref) * ch.yinc;
        const lov = (i) => volt(peak ? ch.d[2 * i] : ch.d[i]), hiv = (i) => volt(peak ? ch.d[2 * i + 1] : ch.d[i]), mid = (i) => peak ? 0.5 * (lov(i) + hiv(i)) : lov(i);
        let sum = 0, lo = 1e9, hi = -1e9;
        for (let i = 0; i < n; i++) { sum += mid(i); lo = Math.min(lo, lov(i)); hi = Math.max(hi, hiv(i)); }
        acc.sum[c] += sum / n; acc.yinc[c] = ch.yinc; acc.offs[c] = cs.offs;
        acc.lo[c] = Math.min(acc.lo[c], lo); acc.hi[c] = Math.max(acc.hi[c], hi);
        let t = 0, b = 0, nt = 0, nb = 0;
        for (let i = 0; i < n; i++) { const v = mid(i); if (v > lo + 0.8 * (hi - lo)) { t += v; nt++; } else if (v < lo + 0.2 * (hi - lo)) { b += v; nb++; } }
        if (nt && nb) { acc.top[c] += t / nt; acc.bottom[c] += b / nb; acc.levels[c]++; }
        if (c === 0 && want.raw && !peak && ch.yinc > 0) {
          // ponytail: parity by the window's own index, not the record's (the page has no record start);
          // the window start is the same for the same settings, so before and after compare. Upgrade:
          // the agent's WAV:STAR? answer in scope_state.
          let e = 0, o = 0, ne = 0, no = 0;
          for (let i = 0; i < n; i++) { if ((i & 1) === 0) { e += lov(i); ne++; } else { o += lov(i); no++; } }
          if (ne && no) { acc.even += e / ne / ch.yinc; acc.odd += o / no / ch.yinc; acc.parityFrames++; }
        }
      }
      if (++acc.n < frames) return;
      end(true);
    }
    // zeroSweep (:717-798).
    function zeroSweep(after) {
      const w = after ? 1 : 0; zero[w] = []; queue = []; zeroFail = "";
      for (let r = 0; r < kMv.length; r++) for (const p of kPos) queue.push(() => {
        const vdiv = kMv[r] / 1000, s = { ch: [0, 1].map(() => ({ on: true, scal: vdiv, offs: p * vdiv, prob: 1, ac: false })), tscal: 1e-3 };
        s.ch[1].on = !api.oneCh;
        measure(s, 3, (ok, st, why) => {
          const row = { vdiv, pos: p, codes: [NaN, NaN] };
          for (let c = 0; c < 2 && ok; c++) row.codes[c] = st.yinc[c] > 0 ? mean(st, c) / st.yinc[c] : NaN;
          zero[w].push(row);
          if (!ok) { const at = `${rangeText(kMv[r])} at ${p} div: ${why}`; status(esc(at)); if (!zeroFail) zeroFail = at; }
          if (queue.length) return measureNext();
          const b = zero[0], a = zero[1], n = Math.max(b.length, a.length), worst = [[0, 0], [0, 0]];
          let h = "<table><thead><tr><th>V/div</th><th>Position</th><th>CH1 before</th><th>CH1 after</th><th>CH2 before</th><th>CH2 after</th></tr></thead><tbody>";
          for (let k = 0; k < n; k++) {
            const any = k < b.length ? b[k] : a[k];
            h += `<tr><td>${rangeText(any.vdiv * 1000)}</td><td>${any.pos > 0 ? "+" : ""}${any.pos} div</td>`;
            for (let c = 0; c < 2; c++) for (let x = 0; x < 2; x++) {
              const set = x ? a : b, v = k < set.length ? set[k].codes[c] : NaN;
              h += `<td>${num(v, 2)}</td>`; if (Number.isFinite(v)) worst[x][c] = Math.max(worst[x][c], Math.abs(v));
            }
            h += "</tr>";
          }
          $("table").innerHTML = h + "</tbody></table>"; $("table").hidden = false;
          const mine = after ? a : b;
          if (!mine.some((z) => Number.isFinite(z.codes[0]) || Number.isFinite(z.codes[1]))) return fail(`Nothing was measured. First failure: ${zeroFail}`);
          let result = api.oneCh ? `Largest zero error: CH1 ${worst[w][0].toFixed(2)} codes (${after ? "after" : "before"}).`
            : `Largest zero error: CH1 ${worst[w][0].toFixed(2)} codes, CH2 ${worst[w][1].toFixed(2)} codes (${after ? "after" : "before"}).`;
          if (zeroFail) result += ` Some rows failed, the first: ${zeroFail}`;
          finishStep(result);
        });
      });
      $("progress").max = queue.length; $("progress").value = 0; $("progress").hidden = false;
      status("Measuring..."); busy = true; measureNext();
    }
    // gainPart (:800-833).
    function gainPart(after, reference) {
      const c = +$("gch").value, probe = gprobe(), ref = gref(), vdiv = kMv[$("grange").selectedIndex] / 1000 * probe;
      const s = { ch: [{ on: false, scal: 1, offs: 0, prob: 1 }, { on: false, scal: 1, offs: 0, prob: 1 }], tscal: 1e-3 };
      s.ch[c] = { on: true, prob: probe, scal: vdiv, offs: (ref >= 0 ? -3 : 3) * vdiv, ac: false };
      status("Measuring...");
      measure(s, 6, (ok, st, why) => {
        if (!ok) return fail(why);
        const m = mean(st, c), w = after ? 1 : 0;
        if (!reference) { gainGnd[w] = m; return finishStep(`Ground reads ${mvText(m)}.`); }
        if (!Number.isFinite(gainGnd[w])) return fail("Measure the ground first (the step before).");
        if (Math.abs(ref) < 1e-6) return fail("The reference voltage is 0 V.");
        if (clipped(st, c)) return fail("The reference is at the edge of the ADC range: check the V/div.");
        const read = m - gainGnd[w]; gainErr[w] = (read / ref - 1) * 100;
        finishStep(`Reads ${read.toFixed(4)} V for ${ref.toFixed(3)} V: ${gainErr[w].toFixed(2)} % (${after ? "after" : "before"}).`);
      });
    }
    // matchCheck (:835-866).
    function matchCheck(after) {
      const probe = mprobe(), vdiv = kMv[$("mrange").selectedIndex] / 1000 * probe;
      api.send("scope_output", "0");
      const s = { ch: [0, 1].map(() => ({ on: true, prob: probe, scal: vdiv, offs: 0, ac: false })), tscal: 5e-4 };
      status("Measuring...");
      measure(s, 8, (ok, st, why) => {
        if (!ok) return fail(why);
        const amp = [0, 0];
        for (let c = 0; c < 2; c++) {
          amp[c] = st.levels[c] ? (st.top[c] - st.bottom[c]) / st.levels[c] : 0;
          if (st.yinc[c] <= 0 || amp[c] / st.yinc[c] < 60) return fail(`CH${c + 1} sees less than 60 codes: pick a smaller V/div or check the probes.`);
          if (clipped(st, c)) return fail(`CH${c + 1} clips: pick a larger V/div.`);
        }
        const w = after ? 1 : 0; matchDiff[w] = (amp[1] / amp[0] - 1) * 100;
        finishStep(`Amplitude CH1 ${mvText(amp[0])}, CH2 ${mvText(amp[1])}: CH2 reads ${matchDiff[w].toFixed(2)} % (${after ? "after" : "before"}).`);
      });
    }
    // interleaveCheck (:868-888).
    const intlActive = () => (api.cal()["ACQ:INT:STAT?"] || "").split(",")[0] === "1";
    function interleaveCheck(after) {
      const s = { ch: [{ on: true, scal: 0.1, offs: 0, prob: 1, ac: false }, { on: false, scal: 0.1, offs: 0, prob: 1 }], tscal: 25e-9, raw: true, intl: true };
      status("Measuring...");
      measure(s, 6, (ok, st, why) => {
        if (!ok) return fail(why + (intlActive() ? "" : " (interleave did not come on: it needs CH1 alone, Auto, RUN, no Roll and the generator off)"));
        if (!st.parityFrames) return fail("No raw samples: the app fetched a decimated window.");
        const w = after ? 1 : 0; intl[w] = (st.odd - st.even) / st.parityFrames;
        finishStep(`Odd minus even samples: ${intl[w].toFixed(2)} codes (${after ? "after" : "before"}).`);
      });
    }
    // startOnMeter (:1017-1038) and calStatus's start (:1101-1115): the agent sends the baseline, then
    // WAV:SNAP and the command 400 ms later, and polls SYST:CAL:STAT?.
    function startOnMeter() {
      if (cur < 0 || cal !== "None" || !scopeShown()) return;
      const s = steps[cur];
      calKind = s.cal === "ZERO" ? (s.calCmd.endsWith("HARD") ? "HZERO" : "SZERO") : s.cal;
      cal = "Sent"; calBase = ""; calState = ""; calSeen = false; calStart = performance.now(); calStateAt = calStart;
      $("act").disabled = true; $("back").textContent = "Cancel run"; $("back").disabled = false;
      status("Starting on the meter...");
      api.send("scope_calibration_start", s.calCmd);
    }
    function calIdle() { cal = "None"; calState = ""; api.send("scope_calibration_action", "END"); $("back").textContent = "Back"; $("back").disabled = cur <= 0; }
    function calEnd(html) { calIdle(); status(html); }
    function offerStart() { if (cur < 0) return; const a = $("act"); a.hidden = false; a.disabled = false; a.textContent = "Start on the meter"; actRun = startOnMeter; }
    function sendAbort() { abortPending = !scopeShown(); if (scopeShown()) { api.send("scope_calibration_action", "ABOR"); cal = "Abort"; calStart = performance.now(); } }
    function calButton(text, action) {
      const a = $("act"); a.textContent = text; a.hidden = false; a.disabled = false;
      actRun = () => { a.disabled = true; calPress = performance.now(); api.send("scope_calibration_action", action); };
    }
    // calStatus (:1097-1184), on each telemetry update.
    function calStatus() {
      const c = api.cal(), t = (c["SYST:CAL:STAT?"] || "").trim(), f = t.split(",");
      if (cal === "None" || f.length < 5) return;
      if (!calBase) calBase = (c.base || "").split(",")[4] || "";
      const [kind, state, result] = f;
      if (cal === "Abort") { if (state === "IDLE") { calIdle(); restore(); } return; }
      if (cal !== "Sent" || cur < 0) return;
      if (!calSeen && f[4] === calBase) {
        if (performance.now() - calStart > 3000) { calEnd("<b>The meter refused it.</b> It must show the scope screen with no menu open and USB Remote off; a gain needs its span in range, the interleave CH1 alone with Interleave on. The app's console shows the error."); offerStart(); }
        return;
      }
      calSeen = true;
      if (kind !== calKind) return;
      const a = $("act");
      if (state !== calState) {
        calState = state; calStateAt = performance.now();
        if (state === "WAIT") { calButton("Reference applied", "PROC"); status("Connect the reference to the tip, then select Reference applied."); }
        else if (state === "RETRY") { calButton("Retry ground", "PROC"); status("The ground reading was refused: ground the tip and retry."); }
        else if (state === "REVIEW") { calButton("Save gain", "SAVE"); status(f.length >= 8 ? esc(`Proposed gain ${f[5]} (in force ${f[6]}), span ${f[7]} codes. Save keeps it, Cancel run drops it.`) : "Review the gain on the meter."); }
        else if (state === "RUN") a.hidden = true;
      } else if (a.disabled && !a.hidden && calPress && performance.now() - calPress > 3000) a.disabled = false;
      if (state === "RUN") { status(kind === "INT" ? "Running on the meter..." : esc(`Running on the meter: ${f[3]} %.`)); return; }
      if (state !== "IDLE") return;
      const ok = result === "COMPLETE" || result === "MEASURED";
      let extra = "";
      if (kind === "INT" && f.length >= 8) extra = ` Offset ${f[5]} codes at ${f[7]} MHz.`;
      else if (result === "SHADOWED") extra = " Hardware zero is in force: run Use factory zero on the meter first.";
      else if (["INPUT", "NOTQUIET", "CLIPPED"].includes(result)) extra = " Check the inputs are as the step says.";
      const text = `The meter says ${result.toLowerCase()}.${extra}`;
      calEnd(ok ? esc(text) : `<b>${esc(text)}</b>`);
      a.disabled = false;
      if (ok) { a.hidden = true; return finishStep(text + " Select Next for the check after."); }
      offerStart();
    }
    // restore (:973-1005) and restoreStep (:600-612).
    function restore() {
      if (cal === "Sent") { sendAbort(); return; }
      if (cal === "Abort" || !taken || restored) return;
      queue = []; busy = false; done = null; $("progress").hidden = true;
      restored = true;
      if (savedOutp === "1") api.send("scope_output", "1");
      intlTries = 0;
      if (savedIntl) setTimeout(checkIntl, 1500);
      restoreWant = { ch: saved.ch.map((o) => ({ on: o.disp, scal: o.scal, offs: o.offs, prob: o.prob, ac: o.ac })), tscal: saved.tscal };
      restoreUntil = performance.now() + 10000;
      restoreStep();
      if (saved.sweep) api.send("scope_trigger", { setting: "SWE", value: ["AUTO", "NORM", "SING"].find((w) => saved.sweep.startsWith(w)) || "AUTO" });
      api.send("scope_run", saved.run ? "1" : "0");
    }
    function restoreStep() {
      if (!apply(restoreWant, true)) return false;
      const lev = saved.lev, scal = saved.ch[saved.src].scal;
      if (!Number.isFinite(lev) || Math.abs(numSt("TRIG:EDGE:LEV?") - lev) <= 0.025 * scal) return true;
      if (performance.now() - levSent > 1500) { levSent = performance.now(); api.send("scope_trigger", { setting: "EDGE:LEV", value: lev }); }
      return false;
    }
    // checkIntl (:1186-1189) and its reply (:907-913): ACQ:INT? again through the take.
    let intlCheckAt = 0;
    function checkIntl() { intlCheckAt = performance.now(); api.send("scope_calibration_take", ""); }
    // tick (:928-971), every 250 ms.
    setInterval(() => {
      const now = performance.now(), c = api.cal();
      if (taken && takeAt && now - takeAt > 500) {
        const i = (c["ACQ:INT?"] || "").trim(), o = (c["OUTP?"] || "").trim();
        if (["0", "1", "AUTO"].includes(i)) savedIntl = i;
        if (o === "0" || o === "1") savedOutp = o;
        takeAt = 0;
      }
      if (intlCheckAt && now - intlCheckAt > 1000) {
        intlCheckAt = 0;
        const t = (c["ACQ:INT?"] || "").trim();
        if (restored && t !== savedIntl && savedIntl && ++intlTries <= 4) {
          api.send("scope_interleave", savedIntl === "1" ? "ON" : savedIntl === "0" ? "OFF" : savedIntl);
          setTimeout(checkIntl, 2500);
        }
      }
      const user = ["WAIT", "REVIEW", "RETRY"].includes(calState);
      if (cal === "Sent" && now - calStateAt > (user ? 330000 : 120000)) { sendAbort(); calEnd("<b>No end from the meter: the app cancelled it. Check the meter's screen.</b>"); offerStart(); }
      else if (cal === "Abort" && now - calStart > 30000) { calIdle(); restore(); }
      if (busy && done) {
        if (now - since > kTimeoutMs) end(false, `the meter did not take the settings within ${kTimeoutMs / 1000} s: ${miss}`);
        else if (scopeShown()) apply(want);
      } else if (restoreUntil > now && scopeShown() && restoreStep()) restoreUntil = 0;
      if (busy && want && want.intl && !intlActive()) {
        const blockers = parseInt((c["ACQ:INT:STAT?"] || "").split(",")[1], 10);
        if ((blockers & 128) && now - intlOnAt > 2500) { intlOnAt = now; api.send("scope_interleave", "ON"); }
        if (Number.isFinite(blockers)) status(`Waiting for interleave (ACQ:INT:STAT? blockers ${blockers}).`);
      }
      if (abortPending && scopeShown()) sendAbort();
      if (!dlg.open || cur < 0 || $("run").hidden || steps[cur].action !== "Meter" || !scopeShown()) return;
      if (now - shotAt > 2500) { shotAt = now; api.send("scope_screenshot", ""); }
    }, 250);
    // summaryHtml (:1191-1225).
    function summaryHtml() {
      const back = "<p>The scope settings are back as they were.</p>";
      let h = "", rows = 0;
      const row = (name, b, a) => { h += `<tr><td>${name}</td><td>${b}</td><td>${a}</td></tr>`; rows++; };
      if (zero[0].length || zero[1].length) for (let c = 0; c < 2; c++) {
        const v = [0, 1].map((w) => {
          let worst = NaN, sum = 0, n = 0;
          for (const r of zero[w]) if (Number.isFinite(r.codes[c])) { worst = Number.isFinite(worst) ? Math.max(worst, Math.abs(r.codes[c])) : Math.abs(r.codes[c]); sum += Math.abs(r.codes[c]); n++; }
          return n ? `max ${worst.toFixed(2)}, mean ${(sum / n).toFixed(2)} codes` : "--";
        });
        row(`Zero CH${c + 1}`, v[0], v[1]);
      }
      if (Number.isFinite(gainErr[0]) || Number.isFinite(gainErr[1])) row(`Gain CH${+$("gch").value + 1}`, num(gainErr[0], 2) + " %", num(gainErr[1], 2) + " %");
      if (Number.isFinite(matchDiff[0]) || Number.isFinite(matchDiff[1])) row("CH2 vs CH1 amplitude", num(matchDiff[0], 2) + " %", num(matchDiff[1], 2) + " %");
      if (Number.isFinite(intl[0]) || Number.isFinite(intl[1])) row("Interleave step", num(intl[0], 2) + " codes", num(intl[1], 2) + " codes");
      if (!rows) return back + "<p>No check was measured.</p>";
      return back + `<table><thead><tr><th>Check</th><th>Before</th><th>After</th></tr></thead><tbody>${h}</tbody></table>`;
    }
    // saveReport (:1227-1261).
    function saveReport() {
      const d = new Date(), p = (n) => String(n).padStart(2, "0");
      const iso = `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}T${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
      let o = `Scope calibration report, ${iso}, ${api.model || "meter"}\n\n`;
      for (const s of steps) if (s.result) o += `${s.title}: ${s.result}\n`;
      for (let w = 0; w < 2; w++) {
        if (!zero[w].length) continue;
        o += `\nZero ${w ? "after" : "before"} (codes): V/div,position,CH1,CH2\n`;
        for (const r of zero[w]) o += `${r.vdiv},${r.pos},${num(r.codes[0], 3)},${num(r.codes[1], 3)}\n`;
      }
      const a = document.createElement("a");
      a.href = URL.createObjectURL(new Blob([o], { type: "text/plain" }));
      a.download = `calibration-${d.getFullYear()}${p(d.getMonth() + 1)}${p(d.getDate())}-${p(d.getHours())}${p(d.getMinutes())}.txt`;
      a.click(); setTimeout(() => URL.revokeObjectURL(a.href), 1000);
      status(esc(`Report saved to ${a.download}`));
    }
    // The meter's screen during a meter step (onReply kTagShot, :892-896): true when the guide took it.
    function screen(url) {
      if (!dlg.open || $("screen").hidden) return false;
      $("screen").src = url; return true;
    }
    return { frame, update: () => { calStatus(); if (!$("setup").hidden) showSetup(); }, screen };
  }
  return { create };
})();
