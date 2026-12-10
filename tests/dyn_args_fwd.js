function sumArgs() {
  let s = 0;
  for (let i = 0; i < arguments.length; i++) s += arguments[i];
  return s;
}

function argLoop(n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += sumArgs(i, 1, 2) + sumArgs() + sumArgs(i);
  return s;
}

function outOfRange() {
  const r = [];
  for (let i = -1; i < arguments.length + 2; i++) r.push(String(arguments[i]));
  r.push(String(arguments["0"]), String(arguments[1.5]), String(arguments.foo));
  return r.join(",");
}

function sloppyMapped(a, b) {
  arguments[0] = 10;
  b = 20;
  return [a, b, arguments[0], arguments[1], arguments.length].join(",");
}

function strictUnmapped(a, b) {
  "use strict";
  arguments[0] = 10;
  b = 20;
  return [a, b, arguments[0], arguments[1], arguments.length].join(",");
}

function sloppyDefaults(a, b = 2) {
  arguments[0] = 10;
  return [a, b, arguments[0], arguments.length].join(",");
}

function escapes() { return arguments; }
function escapeStore() { const o = { a: arguments }; return o.a.length + ":" + o.a[1]; }
function lengthWrite() { arguments.length = 1; let s = 0; for (let i = 0; i < 3; i++) s += arguments[i] || 0; return s + ":" + arguments.length; }
function indexWrite() { arguments[1] = 7; return arguments[1] + arguments.length; }

function argsKinds() {
  const r = [];
  for (let i = 0; i < 3; i++) {
    r.push(sloppyMapped(1, 2), sloppyMapped(1), strictUnmapped(1, 2), strictUnmapped(1), sloppyDefaults(1), sloppyDefaults(1, 5));
    const e = escapes(1, 2, 3);
    r.push(e.length + "/" + e[2] + "/" + Object.prototype.toString.call(e) + "/" + Array.prototype.slice.call(e).join("-"));
    r.push(escapeStore(4, 5), lengthWrite(1, 2, 3), indexWrite(1, 2));
    r.push(outOfRange(1, 2));
  }
  return r.join(" | ");
}

function restSum(...xs) {
  let s = 0;
  for (let i = 0; i < xs.length; i++) s += xs[i];
  return s;
}

function restAfter(a, ...xs) { return a + ":" + xs.length + ":" + xs.join("-"); }
function restEscapes(...xs) { xs.push(9); return xs; }

function restLoop(n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += restSum(i, 1, 2) + restSum();
  return s + " " + restAfter(1) + " " + restAfter(1, 2, 3) + " " + restEscapes(1, 2).join(",");
}

function target(a, b, c) { return [this === undefined ? "u" : typeof this, a, b, c, arguments.length].join("/"); }
function targetStrict(a, b, c) { "use strict"; return [this === undefined ? "u" : this === null ? "n" : typeof this, a, b, c, arguments.length].join("/"); }

function fwdSpread(...args) { return target(...args); }
function fwdSpreadStrict(...args) { return targetStrict(...args); }
function fwdSpreadPrefix(...args) { return target(0, ...args); }
function fwdApply() { return target.apply(this, arguments); }
function fwdApplyStrict() { return targetStrict.apply(this, arguments); }
function fwdApplyObj() { return targetStrict.apply({ k: 1 }, arguments); }
function fwdCall() { return targetStrict.call(5, arguments[0], arguments[1]); }

function forwarding(n) {
  const r = [];
  let s = 0;
  for (let i = 0; i < n; i++) {
    s += fwdSpread(i, 1, 2).length + fwdApply(i, 1).length + fwdApplyStrict(i).length;
  }
  r.push(s);
  r.push(fwdSpread(), fwdSpread(1), fwdSpread(1, 2, 3, 4), fwdSpreadStrict(1, 2), fwdSpreadPrefix(1, 2));
  r.push(fwdApply(), fwdApply(1, 2, 3, 4), fwdApplyStrict(1), fwdApplyObj(1, 2), fwdCall(1, 2, 3));
  r.push(fwdApply.call("str", 1), fwdApplyStrict.call("str", 1), fwdApplyStrict.call(null, 1));
  r.push(target.apply(null, [1, , 3]), target.apply(null, { length: 2, 0: "x", 1: "y" }), target.apply(null), target.apply(null, undefined));
  try { target.apply(null, 5); } catch (e) { r.push(e.constructor.name); }
  r.push(target(..."ab"), target(...[1, 2].map((x) => x * 2)), Math.max(...[3, 9, 1]), Math.max.apply(null, [3, 9, 1]));
  return r.join(" | ");
}

function binding(n) {
  const b0 = target.bind({ q: 1 });
  const b1 = targetStrict.bind(null, 1);
  const b2 = b1.bind(7, 2);
  const r = [];
  let s = 0;
  for (let i = 0; i < n; i++) s += b0(i).length + b1(i, 3).length + b2(i).length;
  r.push(s, b0(1, 2), b1(), b2(), b2(3, 4), b1.length, b2.length, b0.name, b2.name);
  class P { constructor(x, y) { this.x = x; this.y = y; } }
  const BP = P.bind(null, 1);
  const p = new BP(2);
  r.push(p.x + "," + p.y + "," + (p instanceof P) + "," + (p instanceof BP));
  const bm = Math.max.bind(null, 5);
  r.push(bm(1, 9), bm());
  const arrow = ((x) => x * 2).bind(null);
  r.push(arrow(21));
  try { new (target.bind(null))(); r.push("constructed"); } catch (e) { r.push(e.constructor.name); }
  const thrower = function () { throw new Error("bound " + this.t); }.bind({ t: 3 });
  try { thrower(); } catch (e) { r.push(e.message); }
  return r.join(" | ");
}

function pushLen() { const o = []; o.push(arguments.length); o.push(arguments[0]); o.push(Math.max(arguments.length, arguments[1] || 0)); return o.join(","); }
function pushRest(...xs) { const o = []; o.push(xs.length, xs[xs.length - 1]); return o.join(","); }
function arrowCap() { const g = () => arguments[0] + arguments.length; return g(); }
function nonIndex() { return [arguments[-1], arguments[1.5], arguments["0"], arguments[1e10]].join(","); }
function fwdRestTo(...xs) { return [].concat(xs.length, Math.max(...xs)).join(","); }
function patched(n) {
  const r = [];
  for (let i = 0; i < n; i++) r.push(fwdSpread(i, 2).length);
  const saved = Array.prototype[Symbol.iterator];
  Array.prototype[Symbol.iterator] = function* () { yield "p"; };
  r.push(fwdSpread(1, 2));
  Array.prototype[Symbol.iterator] = saved;
  r.push(fwdSpread(1, 2));
  const fa = function () { return target(...arguments); };
  for (let i = 0; i < n; i++) r.push(fa(i).length);
  const savedV = Array.prototype.values;
  Array.prototype.values = function* () { yield "v"; };
  r.push(fa(1, 2));
  Array.prototype.values = savedV;
  r.push(fa(1, 2));
  const savedApply = Function.prototype.apply;
  Function.prototype.apply = function (t, a) { return "hooked:" + a.length; };
  r.push(fwdApply(1, 2, 3));
  Function.prototype.apply = savedApply;
  r.push(fwdApply(1, 2, 3));
  return r.filter((x) => typeof x === "string").join(" | ") + " | " + r.length;
}
function edgeArgs(n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += pushLen(i, 3).length + pushRest(i, i).length + arrowCap(i, 1) + fwdRestTo(i, 4).length;
  return [s, pushLen(), pushLen(1, 2), pushRest(), arrowCap(), nonIndex(4, 5), fwdRestTo(), fwdRestTo(7, 3)].join(" | ");
}

console.log(argLoop(100000));
console.log(argsKinds());
console.log(restLoop(100000));
console.log(forwarding(30000));
console.log(binding(30000));
console.log(patched(2000));
console.log(edgeArgs(20000));
