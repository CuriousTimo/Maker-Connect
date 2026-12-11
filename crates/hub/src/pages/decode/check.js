// zoyi_gui's decoder test harness (`tests/check.h`, `tests/check.cpp`, `cfb0c0d`, MIT), for node.
// Usage: node crates/hub/src/pages/decode/check.js [name-substring]
// Loads decode.js and every decode_*.js beside it, then every *_test.js, and runs their TESTs.
const fs = require("fs"), path = require("path"), vm = require("vm");
const dir = __dirname;
const ctx = { console, Math, Number, String, Array, Object, BigInt, Float32Array, Float64Array, Uint8Array, Uint16Array, Int8Array, Uint32Array, Int32Array, Map, Set, JSON, Error };
vm.createContext(ctx);
// The decoders export one const each; vm keeps top-level consts in the context's scope.
const files = fs.readdirSync(dir).sort();
vm.runInContext(fs.readFileSync(path.join(dir, "decode.js"), "utf8") + "\nglobalThis.DEC = DEC;", ctx, { filename: "decode.js" });
for (const f of files) if (/^decode_\w+\.js$/.test(f)) vm.runInContext(fs.readFileSync(path.join(dir, f), "utf8"), ctx, { filename: f });

let failed = 0, checks = 0;
const tests = [];
const where = () => { const l = new Error().stack.split("\n")[3] || ""; const m = l.match(/(\w+_test\.js):(\d+)/); return m ? `${m[1]}:${m[2]}` : "?"; };
ctx.TEST = (name, fn) => tests.push([name, fn]);
ctx.CHECK = (cond, text = "") => { ++checks; if (!cond) { ++failed; console.log(`  FAIL ${where()}: ${text}`); } };
// CHECK_EQ: integers compare exactly, floats as doubles (check.h:46-63).
ctx.CHECK_EQ = (a, b, text = "") => { ++checks; if (!(Number(a) === Number(b) || (typeof a === "bigint" && a === BigInt(b)))) { ++failed; console.log(`  FAIL ${where()}: ${text} (${a} vs ${b})`); } };
ctx.CHECK_NEAR = (a, b, tol, text = "") => { ++checks; if (!(a - b <= tol && b - a <= tol)) { ++failed; console.log(`  FAIL ${where()}: ${text} near (${a} vs ${b}, tolerance ${tol})`); } };
ctx.CHECK_STR = (a, b, text = "") => { ++checks; if (a !== b) { ++failed; console.log(`  FAIL ${where()}: ${text} ("${a}" vs "${b}")`); } };

// Signal (check.h:66-78, check.cpp:22-35): levels held for durations, sampled at 1/dt.
ctx.Signal = class Signal {
  constructor() { this.segs = []; this.t = 0; }
  hold(level, seconds) { this.t += seconds; this.segs.push([this.t, level]); }
  sample(dt, total = -1, vHigh = 3.3, vLow = 0) {
    const end = total > 0 ? total : this.t, v = new Float32Array(Math.trunc(end / dt));
    let k = 0;
    for (let i = 0; i < v.length; ++i) {
      const ti = i * dt;
      while (k + 1 < this.segs.length && ti >= this.segs[k][0]) ++k;
      v[i] = !this.segs.length ? vLow : this.segs[k][1] ? vHigh : vLow;
    }
    return v;
  }
};
// digital (check.cpp:37-41).
ctx.digital = (s, dt, total = -1) => { const v = s.sample(dt, total); return ctx.DEC.digitize(v, v.length, 1.65, 0.2); };

for (const f of files) if (/_test\.js$/.test(f)) vm.runInContext(fs.readFileSync(path.join(dir, f), "utf8"), ctx, { filename: f });
const only = process.argv[2];
let run = 0;
for (const [name, fn] of tests) {
  if (only && !name.includes(only)) continue;
  const before = failed;
  fn(); ++run;
  console.log(`${failed === before ? "PASS" : "FAIL"} ${name}`);
}
console.log(`${run} tests, ${checks} checks, ${failed} failed`);
process.exit(failed ? 1 : 0);
