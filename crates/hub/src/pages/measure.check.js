// Self-check of measure.js on known signals: node crates/hub/src/pages/measure.check.js
const fs=require("fs");eval(fs.readFileSync(require("path").join(__dirname,"measure.js"),"utf8")+";globalThis.MEAS=MEAS;");
const assert=require("assert");
// 1 kHz square, 50 %, 1 MSa/s, 10 ms window (10000 pts), codes -50 / +50
const n=10000,c=new Int8Array(n);for(let i=0;i<n;i++)c[i]=((i%1000)<500)?50:-50;
let r=MEAS.screenBasis(c,n,1e6,0,0.04);
const t=k=>MEAS.text(r,k).join("|");
console.log([0,1,2,3,4,5,6,8].map(t).join("  "));
assert.equal(MEAS.text(r,0)[0],"1.00 kHz");assert.equal(MEAS.text(r,8)[0],"50 %");assert.equal(MEAS.text(r,1)[0],"4.00 V");
assert.equal(MEAS.text(r,5)[0],"-2.00 V");assert.equal(MEAS.text(r,4)[0],"0 V");
// sine, 200 pts, not aggregated
const s=new Int8Array(200);for(let i=0;i<200;i++)s[i]=Math.round(100*Math.sin(2*Math.PI*i/40));
r=MEAS.screenBasis(s,200,1e5,0,0.01);console.log([0,1,2,8].map(t).join("  "));
assert.equal(MEAS.text(r,0)[0],"2.50 kHz");
// clipped at +127 marks Vpp '>'
const k=new Int8Array(400);for(let i=0;i<400;i++)k[i]=(i%100<50)?127:-20;
r=MEAS.screenBasis(k,400,1e5,0,0.01);assert.equal(MEAS.text(r,1)[1],">");
// firmware parse
r=MEAS.firmware("1000,3.3,1.17,0.001,0.002,-1.65,1.65,1.17,50,3,NAN,NAN,3.3,1.65,-1.65,0,TIME");
assert.equal(MEAS.text(r,0)[0],"1.00 kHz");assert.equal(MEAS.text(r,10)[0],"--");
console.log("ok");
