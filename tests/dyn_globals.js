let seed = 42;
const rnd = () => { seed = (seed * 1103515245 + 12345) & 0x7fffffff; return seed; };
const objs = Array.from({ length: 1000 }, (_, i) => ({ key: rnd() % 1000000, i }));
const cmp = (x, y) => x.key - y.key;
let s = 0;
for (let r = 0; r < 34; r++) for (let i = 1; i < 1000; i++) s += cmp(objs[i], objs[i - 1]) < 0 ? 1 : 0;
console.log("seq", s);
class Pt { constructor(x) { this.x = x; } }
let sum = 0;
for (let i = 0; i < 5000; i++) { const p = new Pt(i); sum += p.x; }
console.log("class", sum);

let K = 0;
let acc = 0;
var V = 1;
const C = 7;
for (let i = 0; i < 20000; i++) {
  K = Math.abs(i - 3);
  acc = (acc + K + C) | 0;
  V = V + 1;
}
console.log(acc, K, V);
for (let i = 0; i < 3; i++) {
  try { C = i; } catch (e) { console.log("const", e.constructor.name); }
}

function readLate() { return late; }
function writeLate(v) { late = v; }
for (let i = 0; i < 3; i++) {
  try { console.log(readLate()); } catch (e) { console.log("tdz-read", e.constructor.name); }
  try { writeLate(i); } catch (e) { console.log("tdz-write", e.constructor.name); }
}
let late = 1;
for (let i = 0; i < 2000; i++) writeLate(readLate() + 1);
console.log(late);

var shadow = 10;
function sh() {
  let t = 0;
  for (let i = 0; i < 1000; i++) { shadow = shadow + 1; t += shadow; }
  return t;
}
function sh2() {
  let shadow = 5;
  for (let i = 0; i < 100; i++) shadow += 1;
  return shadow;
}
console.log(sh(), shadow, sh2(), shadow);

globalThis.implicitG = 1;
for (let i = 0; i < 1000; i++) implicitG = implicitG + 2;
console.log(implicitG);
Object.defineProperty(globalThis, "ro", { value: 1, writable: false, configurable: true });
function writeRo() { "use strict"; ro = 2; }
for (let i = 0; i < 3; i++) { try { writeRo(); } catch (e) { console.log("ro", e.constructor.name); } }
console.log(ro);
let calls = 0;
Object.defineProperty(globalThis, "acc2", { get() { return calls; }, set(v) { calls = v * 2; }, configurable: true });
for (let i = 0; i < 50; i++) acc2 = acc2 + 1;
console.log(calls);
var gone = 1;
globalThis.tmpG = 0;
for (let i = 0; i < 100; i++) { tmpG = tmpG + 1; if (i === 50) { delete globalThis.tmpG; globalThis.tmpG = 1000; } }
console.log(typeof tmpG, tmpG);
let str = "";
for (let i = 0; i < 1000; i++) str = str + (i % 10);
console.log(str.length, str.slice(0, 12));
let ob = { n: 0 };
for (let i = 0; i < 1000; i++) ob = { n: ob.n + 1 };
console.log(ob.n, gone);

let wLast = 0;
var wVar = 0;
const wConst = 1;
function* wGen(n) { for (let i = 0; i < n; i++) { wLast = i; wVar = i * 2; yield i; } }
let gs = 0;
for (const v of wGen(2000)) gs += v;
console.log("gen", gs, wLast, wVar);
function wSet(v) { wConst2 = v; }
for (let i = 0; i < 3; i++) { try { wSet(i); } catch (e) { console.log("tdz-only-write", e.constructor.name); } }
let wConst2 = 5;
for (let i = 0; i < 1000; i++) wSet(i);
console.log(wConst2);
function wC(v) { wConst = v; }
for (let i = 0; i < 3; i++) { try { wC(i); } catch (e) { console.log("const-only-write", e.constructor.name); } }
function wRo(v) { "use strict"; ro2 = v; }
Object.defineProperty(globalThis, "ro2", { value: 7, writable: true, configurable: true });
let roErr = 0;
for (let i = 0; i < 1000; i++) { try { wRo(i); } catch (e) { if (e instanceof TypeError) roErr++; } if (i === 500) Object.defineProperty(globalThis, "ro2", { writable: false }); }
console.log(ro2, roErr);
let acc3 = 0;
function wAcc(v) { accW = v; }
globalThis.accW = 0;
for (let i = 0; i < 100; i++) { wAcc(i); if (i === 50) Object.defineProperty(globalThis, "accW", { set(v) { acc3 += v; }, get() { return -1; }, configurable: true }); }
console.log(acc3, accW);
function wNew(v) { brandNew = v; }
for (let i = 0; i < 100; i++) wNew(i);
console.log(brandNew);
function wStrict(v) { "use strict"; undeclaredStrict = v; }
for (let i = 0; i < 3; i++) { try { wStrict(i); } catch (e) { console.log("strict", e.constructor.name); } }
async function wAsync(n) { for (let i = 0; i < n; i++) { wLast = -i; if ((i & 63) === 0) await null; } }
wAsync(1000).then(() => console.log("async", wLast));
