"use strict";
const out = [];
function p(...a) { out.push(a.map(String).join(" ")); }

function replaceMidLoop() {
  class A { m() { return 1; } }
  class B extends A {}
  class C extends B {}
  const objs = [new A(), new B(), new C()];
  let s = 0;
  for (let i = 0; i < 4000; i++) {
    if (i === 2000) A.prototype.m = function () { return 10; };
    if (i === 3000) B.prototype.m = function () { return 100; };
    s += objs[i % 3].m();
  }
  p("replace", s);
}

function replaceInsideCall() {
  class K { v() { return 1; } }
  const k = new K();
  let s = 0;
  function patch(i) { if (i === 700) K.prototype.v = () => 5; return 0; }
  for (let i = 0; i < 1500; i++) s += k.v() + patch(i) + k.v();
  p("inside", s);
}

function shadowing() {
  class A { f() { return "A"; } }
  class B extends A {}
  class C extends B {}
  const c = new C();
  const seen = [];
  for (let i = 0; i < 3000; i++) {
    if (i === 1000) B.prototype.f = function () { return "B"; };
    if (i === 1500) C.prototype.f = function () { return "C"; };
    if (i === 2000) c.f = function () { return "own"; };
    if (i === 2500) delete c.f;
    if (i === 2700) delete C.prototype.f;
    if (i === 2800) delete B.prototype.f;
    const r = c.f();
    if (seen[seen.length - 1] !== r) seen.push(r);
  }
  p("shadow", seen.join(","));
}

function absentThenAdded() {
  function Base() {}
  Base.prototype.k = 1;
  const o = new Base();
  const seen = [];
  for (let i = 0; i < 3000; i++) {
    if (i === 800) Base.prototype.missing = "proto";
    if (i === 1600) Object.prototype.missing = "object";
    if (i === 1700) delete Base.prototype.missing;
    if (i === 2400) delete Object.prototype.missing;
    const r = String(o.missing);
    if (seen[seen.length - 1] !== r) seen.push(r);
  }
  p("absent", seen.join(","));
  const seen2 = [];
  const q = {};
  for (let i = 0; i < 2000; i++) {
    if (i === 900) Object.prototype.zz = 3;
    if (i === 1300) delete Object.prototype.zz;
    const r = String(q.zz) + ("zz" in q);
    if (seen2[seen2.length - 1] !== r) seen2.push(r);
  }
  p("absent2", seen2.join(","));
}

function setProtoOnInstance() {
  class X { who() { return "X"; } }
  class Y { who() { return "Y"; } }
  const objs = [new X(), new X(), new X()];
  const counts = { X: 0, Y: 0, none: 0 };
  for (let i = 0; i < 3000; i++) {
    if (i === 1000) Object.setPrototypeOf(objs[1], Y.prototype);
    if (i === 2000) Object.setPrototypeOf(objs[2], null);
    const o = objs[i % 3];
    counts[typeof o.who === "function" ? o.who() : "none"]++;
  }
  p("setproto-inst", counts.X, counts.Y, counts.none);
}

function setProtoOnPrototype() {
  class A { g() { return "A"; } }
  class B extends A {}
  class Z { g() { return "Z"; } h() { return "h"; } }
  const b = new B();
  const seen = [];
  for (let i = 0; i < 3000; i++) {
    if (i === 1000) Object.setPrototypeOf(B.prototype, Z.prototype);
    if (i === 2000) Object.setPrototypeOf(B.prototype, Object.prototype);
    let r;
    try { r = b.g() + (b.h ? b.h() : "-"); } catch (e) { r = "err"; }
    if (seen[seen.length - 1] !== r) seen.push(r);
  }
  p("setproto-proto", seen.join(","));
  const m = new B();
  let hits = 0;
  for (let i = 0; i < 2000; i++) {
    if (i === 1000) Object.setPrototypeOf(B.prototype, A.prototype);
    if ("g" in m) hits++;
    if (m instanceof A) hits += 10;
  }
  p("setproto-in", hits);
}

function gettersLater() {
  class P { get x() { return 1; } }
  P.prototype.val = 5;
  const o = new P();
  let s = 0;
  for (let i = 0; i < 3000; i++) {
    if (i === 1000) Object.defineProperty(P.prototype, "val", { get() { return 50; }, configurable: true });
    if (i === 2000) Object.defineProperty(P.prototype, "val", { value: 500, writable: true, configurable: true });
    s += o.val + o.x;
  }
  p("getters", s);
}

function attributes() {
  class W {}
  W.prototype.ro = 1;
  const w = new W();
  let s = 0;
  for (let i = 0; i < 2000; i++) {
    if (i === 1000) Object.defineProperty(W.prototype, "ro", { writable: false, value: 7 });
    s += w.ro;
    const t = new W();
    try { t.ro = 9; } catch (e) { s += 1000; }
    s += t.ro;
  }
  p("attrs", s);
  const frozen = { a: 1, b: 2 };
  const kid = Object.create(frozen);
  let f = 0;
  for (let i = 0; i < 2000; i++) {
    if (i === 1000) Object.freeze(frozen);
    f += kid.a + kid.b;
  }
  p("freeze", f, Object.isFrozen(frozen));
}

function polyfills() {
  const arr = [1, 2, 3];
  const str = "abc";
  let s = 0;
  for (let i = 0; i < 3000; i++) {
    if (i === 1000) Array.prototype.sum = function () { return this.reduce((a, b) => a + b, 0); };
    if (i === 1500) String.prototype.twice = function () { return this + this; };
    if (i === 2000) Object.prototype.tag = "T";
    s += (arr.sum ? arr.sum() : 0) + (str.twice ? str.twice().length : 0) + (arr.tag ? 1 : 0) + (str.tag ? 1 : 0);
  }
  delete Array.prototype.sum;
  delete String.prototype.twice;
  delete Object.prototype.tag;
  p("polyfill", s, [].sum, "".twice, ({}).tag);
  const orig = Array.prototype.indexOf;
  let t = 0;
  for (let i = 0; i < 2000; i++) {
    if (i === 1000) Array.prototype.indexOf = function () { return 42; };
    t += arr.indexOf(2);
  }
  Array.prototype.indexOf = orig;
  p("patch-builtin", t, arr.indexOf(3));
}

function symbols() {
  const s1 = Symbol("s1");
  class S { [s1]() { return 1; } }
  class T extends S {}
  const o = new T();
  let s = 0;
  for (let i = 0; i < 3000; i++) {
    if (i === 1000) S.prototype[s1] = () => 2;
    if (i === 2000) T.prototype[s1] = () => 3;
    s += o[s1]();
  }
  p("symbol", s);
  class It { *[Symbol.iterator]() { yield 1; yield 2; } }
  const it = new It();
  let n = 0;
  for (let i = 0; i < 1500; i++) {
    if (i === 700) It.prototype[Symbol.iterator] = function* () { yield 10; };
    for (const v of it) n += v;
  }
  p("symiter", n);
  const arr = [1, 2];
  const saved = Array.prototype[Symbol.iterator];
  let m = 0;
  for (let i = 0; i < 1000; i++) {
    if (i === 500) Array.prototype[Symbol.iterator] = function* () { yield 100; };
    for (const v of arr) m += v;
    m += [...arr].length;
  }
  Array.prototype[Symbol.iterator] = saved;
  p("arriter", m, [...arr].join());
}

function instanceofChanges() {
  class A {}
  class B extends A {}
  class Q {}
  const b = new B();
  let s = 0;
  for (let i = 0; i < 3000; i++) {
    if (i === 1000) Object.defineProperty(A, Symbol.hasInstance, { value: () => false, configurable: true });
    if (i === 1500) delete A[Symbol.hasInstance];
    if (i === 2000) Object.setPrototypeOf(B.prototype, Q.prototype);
    if (b instanceof A) s += 1;
    if (b instanceof Q) s += 10;
    if (b instanceof B) s += 100;
  }
  p("instanceof", s);
  function F() {}
  const f1 = new F();
  let t = 0;
  for (let i = 0; i < 2000; i++) {
    if (i === 1000) F.prototype = {};
    if (f1 instanceof F) t++;
    if (new F() instanceof F) t += 2;
  }
  p("instanceof2", t);
}

function dictReceivers() {
  class A { m() { return "proto"; } }
  function call(o) { return o.m(); }
  const e = new A();
  let r = "";
  for (let i = 0; i < 2000; i++) r = call(e);
  const d = new A();
  d.m = function () { return "own"; };
  d.x = 1;
  delete d.x;
  p("dict", r, call(d), call(e));
  function miss(o) { return o.q; }
  for (let i = 0; i < 2000; i++) miss(e);
  const d2 = new A();
  d2.q = 5;
  d2.y = 1;
  delete d2.y;
  p("dict-miss", miss(d2), miss(e));
}

function manyProtos() {
  function make(k) {
    const proto = { get() { return k; } };
    return Object.create(proto);
  }
  let s = 0;
  const objs = [];
  for (let i = 0; i < 50; i++) objs.push(make(i));
  for (let i = 0; i < 5000; i++) s += objs[i % 50].get();
  p("factory", s);
}

function deepChains() {
  class L0 { a() { return 1; } }
  class L1 extends L0 { b() { return 2; } }
  class L2 extends L1 { c() { return 3; } }
  class L3 extends L2 {}
  const os = [new L3(), new L2(), new L1(), new L3()];
  let s = 0;
  for (let i = 0; i < 6000; i++) {
    const o = os[i & 3];
    s += o.a() + (o.b ? o.b() : 0) + (o.c ? o.c() : 0);
    if (i === 3000) L1.prototype.a = function () { return 7; };
    if (i === 4000) L0.prototype.d = 1;
    if (i === 5000) delete L2.prototype.c;
  }
  p("deep", s);
}

function regexpProtector() {
  const re = /b+/g;
  let s = "";
  for (let i = 0; i < 1000; i++) {
    if (i === 500) RegExp.prototype.helper = function () { return 1; };
    s = "abbbcbb".replace(re, "x");
  }
  p("re1", s, typeof RegExp.prototype.helper);
  const origExec = RegExp.prototype.exec;
  let n = 0;
  for (let i = 0; i < 600; i++) {
    if (i === 300) RegExp.prototype.exec = function (str) { n++; return origExec.call(this, str); };
    "aXbX".replace(/X/g, "y");
  }
  RegExp.prototype.exec = origExec;
  p("re2", n > 0, "aXb".replace(/X/g, "z"));
}

function hofPatch() {
  const a = [1, 2, 3];
  let s = 0;
  const origMap = Array.prototype.map;
  for (let i = 0; i < 3000; i++) {
    if (i === 1000) Array.prototype.map = function (f) { return [99]; };
    if (i === 2000) Array.prototype.map = origMap;
    s += a.map((x) => x * 2)[0];
    s += a.filter((x) => x > 1).length;
  }
  class MyArr extends Array {}
  let t = 0;
  for (let i = 0; i < 1000; i++) {
    if (i === 500) Object.defineProperty(Array.prototype, "constructor", { value: MyArr, writable: true, configurable: true });
    t += a.map((x) => x) instanceof MyArr ? 1 : 0;
  }
  Object.defineProperty(Array.prototype, "constructor", { value: Array, writable: true, configurable: true });
  p("hof", s, t, a.map((x) => x) instanceof MyArr);
}

function promiseResolveThen() {
  const seen = [];
  const orig = Promise.prototype.then;
  let n = 0;
  const run = async () => {
    for (let i = 0; i < 6; i++) {
      if (i === 3) Promise.prototype.then = function (a, b) { n++; return orig.call(this, a, b); };
      const v = await new Promise((res) => res(Promise.resolve(i)));
      seen.push(v);
    }
    Promise.prototype.then = orig;
    const q = Promise.resolve(7);
    q.then = function (a) { n += 100; return orig.call(this, a); };
    seen.push(await new Promise((res) => res(q)));
    Promise.prototype.constructor = function Fake() {};
    const r = Promise.resolve(Promise.resolve(1));
    seen.push(r instanceof Promise);
    Promise.prototype.constructor = Promise;
  };
  return run().then(() => p("resolve-then", seen.join(), n));
}

function promiseThen() {
  const log = [];
  const orig = Promise.prototype.then;
  let calls = 0;
  async function go() {
    for (let i = 0; i < 5; i++) await Promise.resolve(i);
    Promise.prototype.then = function (a, b) { calls++; return orig.call(this, a, b); };
    for (let i = 0; i < 5; i++) await Promise.resolve(i);
    Promise.prototype.then = orig;
    log.push("done");
  }
  return go().then(() => p("then", calls > 0, log.join()));
}

function polyChains() {
  class A { get k() { return this._k; } set k(v) { this._k = v * 2; } }
  A.prototype.m = 1;
  class B extends A {}
  class C extends B {}
  const mk = (K, n) => { const o = new K(); for (let j = 0; j < n; j++) o["f" + j] = j; return o; };
  const objs = [mk(A, 1), mk(B, 2), mk(C, 3), mk(A, 4), mk(B, 5), mk(C, 6), { m: 7, f0: 0 }];
  const other = { m: 50 };
  let s = 0;
  const log = [];
  for (let i = 0; i < 70000; i++) {
    if (i === 10000) A.prototype.m = 2;
    if (i === 20000) B.prototype.m = 3;
    if (i === 30000) delete B.prototype.m;
    if (i === 40000) Object.setPrototypeOf(C.prototype, other);
    if (i === 50000) Object.defineProperty(A.prototype, "m", { get() { return 4; }, configurable: true });
    if (i === 60000) Object.defineProperty(A.prototype, "k", { set(v) { this._k = v + 1; }, get() { return -this._k; }, configurable: true });
    const o = objs[i % 7];
    s += o.m;
    o.k = i & 7;
    s += o.k | 0;
    if (i % 10000 === 9999) log.push(s);
  }
  p("polychains", log.join());
}

replaceMidLoop();
replaceInsideCall();
shadowing();
absentThenAdded();
setProtoOnInstance();
setProtoOnPrototype();
gettersLater();
attributes();
polyfills();
symbols();
instanceofChanges();
dictReceivers();
manyProtos();
deepChains();
regexpProtector();
hofPatch();
polyChains();
promiseThen().then(promiseResolveThen).then(() => console.log(out.join("\n")));
