function factory(k) { return function (x) { return x + k; }; }
function arrows(k) { return (x, y) => x * k + (y === undefined ? 0 : y); }

function roundRobin(n) {
  const fs = [];
  for (let i = 0; i < 8; i++) fs.push(factory(i));
  let s = 0;
  for (let i = 0; i < n; i++) s += fs[i & 7](i);
  return s;
}

function fresh(n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += arrows(i & 7)(i, i & 1 ? 1 : undefined);
  return s;
}

function Counter(start) {
  this.v = start;
  this.inc = function (d) { this.v += d; return this.v; };
}

function perInstance(n) {
  const cs = [];
  for (let i = 0; i < 6; i++) cs.push(new Counter(i));
  let s = 0;
  for (let i = 0; i < n; i++) s += cs[i % 6].inc(i & 3);
  return s;
}

function a1(x) { return x + 1; }
function a2(x) { return x + 2; }
function a3(x) { return x * 3; }
function a4(x) { return x - 4; }
function a5(x) { return x + 5; }
function a6(x) { return x * 6; }
function a7(x) { return x - 7; }
function a8(x) { return x + 8; }
const all = [a1, a2, a3, a4, a5, a6, a7, a8];

function polySite(n, k) {
  let s = 0;
  for (let i = 0; i < n; i++) s += all[i % k](i);
  return s;
}

function mixed(n) {
  const bound = a3.bind(null);
  const fns = [factory(1), Math.abs, bound, factory(2), String, (x) => x, a8];
  const out = [];
  for (let i = 0; i < n; i++) {
    const f = fns[i % fns.length];
    out.push(f === String ? f(i).length : f(-i));
  }
  return out.reduce((a, b) => a + b, 0);
}

class K { constructor(x) { this.x = x; } }

function ctorCall(n) {
  const fs = [factory(3), K, factory(4)];
  let ok = 0, errs = 0;
  for (let i = 0; i < n; i++) {
    try {
      const r = fs[i % 3](i);
      ok += r;
    } catch (e) {
      errs += e instanceof TypeError ? 1 : 100;
    }
  }
  return ok + ":" + errs;
}

function* gen(k) { yield k; yield k + 1; }
async function af(k) { return k * 2; }
function kinds() {
  const out = [];
  const gs = [function* () { yield 1; }, gen, function* () { yield 3; }];
  for (let r = 0; r < 3; r++) {
    for (let i = 0; i < gs.length; i++) {
      const it = gs[i](i);
      out.push(it.next().value);
    }
  }
  const ps = [];
  const afs = [af, async (k) => k + 100, af];
  for (let i = 0; i < 6; i++) ps.push(afs[i % 3](i));
  return Promise.all(ps).then((v) => out.concat(v).join(","));
}

function thisModes() {
  "use strict";
  const sloppy = [function () { return typeof this; }, function () { return this === undefined; }];
  const strict = [function () { "use strict"; return Array.isArray(this); }, function () { "use strict"; return this === undefined ? "u" : "d"; }];
  const r = [];
  for (let i = 0; i < 4; i++) {
    r.push(String(sloppy[i & 1]()));
    r.push(String(strict[i & 1]()));
    const f = sloppy[i & 1], g = strict[i & 1];
    r.push(String(f()), String(g()));
  }
  return r.join(" ");
}

function throwsInside(n) {
  const fs = [factory(1), function (x) { if (x % 5 === 0) throw new Error("e" + x); return x; }, factory(2)];
  let s = 0, e = 0;
  for (let i = 0; i < n; i++) {
    try { s += fs[i % 3](i); } catch (err) { e++; }
  }
  return s + "/" + e;
}

function deep(f, n) { return n === 0 ? 0 : 1 + f(f, n - 1); }
function recursion() {
  const fs = [function r1(f, n) { return n === 0 ? 0 : 1 + f(f, n - 1); }, deep];
  let total = 0;
  for (const f of fs) total += f(f, 500);
  let overflow = "none";
  try {
    const g = function (h) { return h(h) + 1; };
    const h = function (h2) { return g(h2) + 1; };
    g(h);
  } catch (e) {
    overflow = e instanceof RangeError ? "range" : String(e);
  }
  return total + " " + overflow;
}

function arity() {
  const fs = [function (a, b) { return a + (b === undefined ? 100 : b); }, function (a) { return a * 2 + arguments.length; }, function (a, b, c) { return [a, b, c].join("|"); }];
  const r = [];
  for (let i = 0; i < 9; i++) {
    const f = fs[i % 3];
    r.push(i < 3 ? f(i) : i < 6 ? f(i, i) : f(i, i, i, i));
  }
  return r.join(",");
}

function notCallable() {
  const vals = [factory(1), {}, factory(2), 5, null];
  const r = [];
  for (let i = 0; i < vals.length; i++) {
    try { r.push(vals[i](1)); } catch (e) { r.push(e.constructor.name); }
  }
  return r.join(",");
}

function closuresCapture() {
  const fs = [];
  for (let i = 0; i < 5; i++) {
    let c = i * 10;
    fs.push(() => ++c);
  }
  let out = [];
  for (let r = 0; r < 3; r++) for (const f of fs) out.push(f());
  return out.join(",");
}

function callbacks(n) {
  let s = 0;
  const each = (arr, cb) => { for (let j = 0; j < arr.length; j++) cb(arr[j], j); };
  const data = [1, 2, 3, 4];
  for (let i = 0; i < n; i++) each(data, (v, j) => { s += v * j + i; });
  return s;
}

console.log(roundRobin(100000));
console.log(fresh(100000));
console.log(perInstance(100000));
console.log(polySite(100000, 2), polySite(100000, 4), polySite(100000, 8));
console.log(mixed(1000));
console.log(ctorCall(3000));
console.log(thisModes());
console.log(throwsInside(3000));
console.log(recursion());
console.log(arity());
console.log(notCallable());
console.log(closuresCapture());
console.log(callbacks(20000));
kinds().then((v) => console.log(v));
function edgeProfile(n) {
  const mk = (k) => (x) => x + k;
  const fs = [];
  for (let k = 0; k < 6; k++) fs.push(mk(k));
  const other = (x) => x * 2;
  const third = function (x) { return x - 1; };
  let s = 0;
  for (let i = 0; i < n; i++) {
    const f = i % 50 === 0 ? other : i % 97 === 0 ? third : fs[i % 6];
    s += f(i);
  }
  const many = [(x) => x + 0, (x) => x + 1, (x) => x + 2, (x) => x + 3, (x) => x + 4, (x) => x + 5,
    (x) => x + 6, (x) => x + 7, (x) => x + 8, (x) => x + 9, (x) => x + 10, (x) => x + 11];
  for (let i = 0; i < n; i++) s += many[i % 12](1);
  for (let i = 0; i < n; i++) s += many[i % 100 === 0 ? 3 : 7](i);
  return s;
}
console.log(edgeProfile(200000));
