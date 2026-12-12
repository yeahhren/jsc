function A(x) { this.v = x; this.a = 1; }
function B(x) { this.b = 2; this.v = x; }
function C(x) { this.c = 3; this.d = 4; this.v = x; }
function D(x) { this.v = x; }
D.prototype.w = 5;
var P = { get v() { return 7; } };
function E() {}
E.prototype = P;

function readV(o) { return o.v; }
function readW(o) { return o.w; }
function inc(x) { return x + 1; }
function dbl(x) { return x * 2; }
function neg(x) { return -x; }
function mk(k) { return function (x) { return x + k; }; }

function copyProps(src) {
  var out = {};
  for (var k in src) {
    if (k !== "skip") out[k] = src[k];
  }
  return out;
}

function keyed(o, keys) {
  var s = 0;
  for (var i = 0; i < keys.length; i++) {
    var v = o[keys[i]];
    s += typeof v === "number" ? v : 0;
    o[keys[i]] = i;
  }
  return s;
}

function run(n) {
  var objs = [new A(1), new B(2), new C(3), new D(4), new E(), { v: 6 }, { w: 9, v: 8 }];
  var fns = [inc, dbl, neg, mk(3), mk(10)];
  var total = 0;
  for (var i = 0; i < n; i++) {
    var o = objs[i % objs.length];
    total += readV(o);
    var w = readW(o);
    total += w === undefined ? 1 : w;
    total += fns[i % fns.length](i & 15);
    var c = copyProps({ a: i & 7, skip: 100, b: 2, c: "x" });
    total += c.a + c.b + (c.skip === undefined ? 1 : 0) + c.c.length;
    total += keyed({ p: 1, q: 2, r: 3 }, ["p", "q", "zz", "r"]);
  }
  return total;
}

function readU(o) { return o.v; }
function readX(o) { return o.w; }
function plain(n) {
  var objs = [new A(1), new B(2), new C(3), new D(4), { v: 6 }, { w: 9, v: 8 }];
  var fns = [inc, dbl, neg, mk(3), mk(10)];
  var t = 0;
  for (var i = 0; i < n; i++) {
    var o = objs[i % objs.length];
    t += readU(o);
    var w = readX(o);
    t += w === undefined ? 1 : w;
    t += fns[i % fns.length](i & 15);
  }
  return t;
}

var r = 0;
for (var j = 0; j < 40; j++) r = run(3000);
var q = 0;
for (var j = 0; j < 40; j++) q = plain(5000);
console.log(r, q);
function eqs(a, b) {
  var n = 0;
  if (a === b) n += 1;
  if (a !== b) n += 2;
  if (a == b) n += 4;
  if (a != b) n += 8;
  if (a == null) n += 16;
  return n;
}
var vals = [1, 1.5, "a", "ab", "a" + "b", null, undefined, true, false, {}, [], 10n, 10n, NaN, 0, -0, "1"];
var es = 0;
for (var j = 0; j < 4000; j++) {
  for (var x = 0; x < vals.length; x++) {
    for (var y = 0; y < vals.length; y++) es = (es * 31 + eqs(vals[x], vals[y])) % 1000003;
  }
}
console.log(es);
function tof(v) {
  var n = 0;
  if (typeof v === "undefined") n += 1;
  if (typeof v === "number") n += 2;
  if (typeof v === "string") n += 4;
  if (typeof v === "boolean") n += 8;
  if (typeof v === "symbol") n += 16;
  if (typeof v === "bigint") n += 32;
  if (typeof v === "object") n += 64;
  if (typeof v === "function") n += 128;
  if (typeof v !== "object") n += 256;
  if ("function" === typeof v) n += 512;
  if (typeof v === "nope") n += 1024;
  var t = typeof v;
  if (t === "string" || v === "ab") n += 2048;
  return n;
}
var tv = [1, "x", "ab", true, Symbol("s"), 5n, null, undefined, {}, [], function () {}, class {}, new Map(), Math.max, (function () {}).bind(null), new Proxy({}, {}), new Proxy(function () {}, {})];
var ts = 0;
for (var j = 0; j < 30000; j++) for (var x = 0; x < tv.length; x++) ts = (ts * 33 + tof(tv[x])) % 1000003;
console.log(ts);
function makeCounter() {
  var base = 3, sym = Symbol.for("k"), label = "c";
  function step(i) {
    var r = base + (~i & 7) + (~(i * 1.5) & 3) + (~"5") + (typeof sym === "symbol" ? 1 : 0) + label.length;
    return r;
  }
  return step;
}
function tdzProbe(f) { try { return f(); } catch (e) { return e instanceof ReferenceError ? -1 : -2; } }
function nested(o) {
  var s = 0;
  for (var a in o) {
    for (var b in o[a]) s += o[a][b] + (b === "y" ? 1 : 0);
    if (a === "q") o.extra = { z: 4 };
  }
  return s;
}
var stepper = makeCounter();
var oc = 0;
for (var j = 0; j < 200000; j++) oc = (oc + stepper(j)) % 1000003;
var lateRead = function () { return later + 1; };
var tz = tdzProbe(lateRead);
let later = 5;
var tz2 = 0;
for (var j = 0; j < 50000; j++) tz2 += tdzProbe(lateRead);
var ns = 0;
var NF = [nested]; for (var j = 0; j < 200000; j++) ns += NF[j & 0]({ p: { x: 1, y: 2 }, q: { y: 3 }, r: { w: 5, y: 1, v: 2 } });
console.log(oc, tz, tz2, ns);
function natives(s, arr, m, re) {
  var t = 0;
  for (var i = 0; i < s.length; i++) t += s.charCodeAt(i);
  t += s.indexOf("c") + s.substring(1, 3).length + (Array.isArray(arr) ? 1 : 0);
  arr.push(t & 7);
  if (arr.length > 8) arr.length = 0;
  t += Object.prototype.hasOwnProperty.call(m, "k") ? 1 : 0;
  t += m.get("k") || 0;
  var mm = re.exec(s);
  t += mm ? mm.index : -1;
  try { s.normalize("bogus"); } catch (e) { t += 100; }
  return t;
}
var NN = [natives];
var nt = 0, narr = [], nmap = new Map([["k", 5]]), nre = /c+/g;
for (var j = 0; j < 60000; j++) nt = (nt + NN[j & 0]("abccd" + (j & 3), narr, nmap, nre)) % 1000003;
console.log(nt);
function bn(v) { return ~v; }
var BN = [bn], bvals = [0, -0.5, 7.9, -7.9, 2147483648, 4294967301, 1e20, -1e20, NaN, Infinity, "7", null, undefined, true, 2 ** 53, -(2 ** 40) - 3];
var bacc = 0;
for (var j = 0; j < 160000; j++) bacc = (bacc + BN[0](bvals[j & 15])) | 0;
console.log(bacc, bvals.map(bn).join(","), (1e20 | 0), (1e20 ^ 5), (-1e20 & 0xffff));
