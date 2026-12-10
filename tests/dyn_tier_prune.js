"use strict";
const out = [];
const log = (...a) => out.push(a.map(String).join(" "));

class Base { get g() { return "getter:" + this.k; } set s(v) { this.k = "set:" + v; } }
Base.prototype.inherited = "proto";

function readSite(o, mode) {
  let r = o.k;
  if (mode === 1) r = r + "|" + o.inherited;
  if (mode === 2) r = r + "|" + o.g;
  if (mode === 3) r = r + "|" + o.charAt(1);
  if (mode === 4) r = r + "|" + o.toFixed(2);
  if (mode === 5) r = r + "|" + o.missing;
  if (mode === 6) r = r + "|" + o.nope.deeper;
  return r;
}

function writeSite(o, v, mode) {
  o.k = v;
  if (mode === 1) o.fresh = v;
  if (mode === 2) o.s = v;
  if (mode === 3) o.frozen = v;
  if (mode === 4) o[String(v)] = v;
  return o.k;
}

function callSite(f, x, mode) {
  let r = 0;
  r = r + x;
  if (mode === 1) r = f(x);
  if (mode === 2) r = Math.max(x, 7);
  if (mode === 3) r = f(x, 1);
  if (mode === 4) r = String.fromCharCode(65 + (x % 26));
  if (mode === 5) { const arr = [1]; arr.push(x); r = arr.length + arr[1]; }
  return r;
}

function jsOnly(f, x) {
  return f(x);
}

function sparse(o, a, b) {
  const p = o.p;
  const q = o.q;
  const s1 = p.name;
  const s2 = q.name;
  const t1 = typeof s1;
  const t2 = typeof s2;
  o.last = s1;
  o.prev = s2;
  o.kind = t1 === t2 ? "same" : "diff";
  o.flag = !o.flag;
  return a + b;
}

function polyRead(o) {
  return o.v;
}

function polyWrite(o, v) {
  o.v = v;
  return o;
}

function loopy(n, f) {
  let acc = "";
  for (let i = 0; i < n; i++) {
    const o = { k: i };
    if (i === n - 1) acc = acc + f(o);
  }
  return acc;
}

const warm = { k: 1 };
let sink = 0;
for (let i = 0; i < 300000; i++) {
  sink += readSite(warm, 0) === 1 ? 1 : 0;
  sink += writeSite({ k: 0 }, i, 0);
  sink += callSite(null, i, 0);
  sink += jsOnly((x) => x + 1, i);
  sink += sparse({ p: { name: "a" }, q: { name: "b" } }, i, 1);
  sink += polyRead({ v: 1 });
  polyWrite({ v: 0 }, i);
}
log("sink", sink);

const b = new Base();
b.k = "bk";
log(readSite({ k: 2 }, 0));
log(readSite(b, 1));
log(readSite(b, 2));
log(readSite(Object.assign(Object.create(String.prototype), { k: 3 }), 0));
try { log(readSite(Object.assign(new String("xyz"), { k: 4 }), 3)); } catch (e) { log("E3", e.constructor.name); }
try { log(readSite(Object.assign(Object.create(Number.prototype), { k: 5 }), 4)); } catch (e) { log("E4", e.constructor.name); }
log(readSite({ k: 6 }, 5));
try { log(readSite({ k: 7 }, 6)); } catch (e) { log("E6", e.constructor.name); }
try { log(readSite(undefined, 0)); } catch (e) { log("Eu", e.constructor.name); }

const w1 = { k: 0 };
log(writeSite(w1, 10, 1), JSON.stringify(w1));
const w2 = new Base();
log(writeSite(w2, 11, 2), w2.k);
const w3 = Object.freeze({ k: 0 });
try { writeSite(w3, 12, 0); log("no throw"); } catch (e) { log("E frozen", e.constructor.name); }
const w4 = Object.defineProperty({ k: 0 }, "frozen", { value: 1, writable: false });
try { writeSite(w4, 13, 3); log("no throw"); } catch (e) { log("E ro", e.constructor.name); }
const w5 = { k: 0 };
log(writeSite(w5, 14, 4), JSON.stringify(w5));
for (let i = 0; i < 5; i++) {
  const o = { k: 0 };
  o["x" + i] = i;
  writeSite(o, i, 1);
  log(JSON.stringify(o));
}

log(callSite((x) => x * 2, 21, 1));
log(callSite(null, 3, 2));
log(callSite(Math.min, 9, 3));
log(callSite(null, 30, 4));
log(callSite(null, 40, 5));
log(callSite(function (a, b2) { return a + (b2 === undefined ? "u" : b2); }.bind(null, "bound"), 5, 1));
try { callSite(class K {}, 1, 1); } catch (e) { log("E class", e.constructor.name); }
try { callSite(42, 1, 1); } catch (e) { log("E noncall", e.constructor.name); }
log(jsOnly(Math.abs, -5));
log(jsOnly(String.fromCharCode, 66));
log(jsOnly(Number.isInteger, 4.5));
log(jsOnly((x) => [x], 9)[0]);

log(sparse({ p: { name: 1 }, q: { name: "b" } }, "s", 2));
log(sparse({ p: { name: "a" }, q: { name: "b" } }, { valueOf() { return 40; } }, 2));
log(sparse({ p: { name: "a" }, q: { name: "b" } }, 1.5, 2.25));
try { sparse({ p: null, q: {} }, 1, 2); } catch (e) { log("E sparse", e.constructor.name); }

const shapes = [{ v: 1 }, { a: 0, v: 2 }, { b: 0, c: 0, v: 3 }, Object.create({ v: 4 }), { get v() { return 5; } }, { d: 1, e: 2, f: 3, v: 6 }, { g: 1, v: 7 }, { h: 1, i: 2, v: 8 }];
let ps = "";
for (let r = 0; r < 3; r++) for (const s of shapes) ps += polyRead(s);
log(ps);
const ws = [{ v: 0 }, { a: 1 }, { b: 1, v: 0 }, Object.create({ set v(x) { this.got = x; } }), {}];
for (const o of ws) log(JSON.stringify(polyWrite(o, "w")), o.got);

log(loopy(5000, (o) => "loop" + o.k));
log(loopy(5000, (o) => o.k + 1));

log(out.length);
console.log(out.join("\n"));
