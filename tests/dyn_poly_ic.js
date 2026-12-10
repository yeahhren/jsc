function mk(n) {
  const out = [];
  for (let k = 0; k < n; k++) {
    const o = {};
    for (let j = 0; j < k % 4; j++) o["p" + j] = j;
    o["s" + k] = k;
    o.x = k + 1;
    out.push(o);
  }
  return out;
}

function readX(o) { return o.x; }
function writeX(o, v) { o.x = v; }
function addY(o, v) { o.y = v; }
function readM(o) { return o.m; }
function hasX(o) { return "x" in o; }
function hasM(o) { return "m" in o; }
function keyGet(o, k) { return o[k]; }
function keySet(o, k, v) { o[k] = v; }

function sum(objs, f, iters) {
  let s = 0;
  for (let i = 0; i < iters; i++) {
    const r = f(objs[i % objs.length]);
    s += typeof r === "number" ? r : (r === undefined ? 1000 : (r ? 1 : 0));
  }
  return s;
}

for (const n of [1, 2, 4, 8, 20]) {
  const objs = mk(n);
  console.log("read", n, sum(objs, readX, 5000));
  for (let i = 0; i < 5000; i++) writeX(objs[i % n], i);
  console.log("write", n, sum(objs, readX, n));
  console.log("has", n, sum(objs, hasX, 3000), sum(objs, hasM, 3000));
}

{
  const objs = [];
  for (let i = 0; i < 6000; i++) {
    const o = i % 3 === 0 ? {} : i % 3 === 1 ? { a: 1 } : { b: 2, c: 3 };
    addY(o, i);
    objs.push(o);
  }
  let s = 0;
  for (const o of objs) s += o.y;
  console.log("add", s);
  const frozen = Object.freeze({ a: 1 });
  const sealed = Object.preventExtensions({ b: 1 });
  addY(frozen, 5);
  addY(sealed, 5);
  writeX(frozen, 9);
  console.log("frozen", frozen.y, sealed.y, frozen.x);
}

{
  class P { get m() { return 7; } }
  class Q { constructor() { this.m = 3; } }
  const base = { m: 11 };
  const objs = [new P(), new Q(), Object.create(base), { m: 5 }, Object.create(Object.create(base))];
  console.log("mixed m", sum(objs, readM, 4000));
  base.m = 12;
  console.log("proto mutated", sum(objs, readM, 4000));
  Object.defineProperty(base, "m", { get() { return 20; }, configurable: true });
  console.log("proto accessor", sum(objs, readM, 4000));
  Object.defineProperty(P.prototype, "m", { value: 1, writable: true, configurable: true });
  console.log("getter to data", sum(objs, readM, 4000));
  delete base.m;
  console.log("proto delete", sum(objs, readM, 4000));
  Object.setPrototypeOf(objs[2], { m: 100 });
  console.log("setproto", sum(objs, readM, 4000));
  Object.prototype.m = -1;
  console.log("objproto", sum(objs, readM, 4000), sum([{}, { z: 1 }], readM, 100), sum([{}, { z: 1 }], hasM, 100));
  delete Object.prototype.m;
  console.log("objproto deleted", sum([{}, { z: 1 }], readM, 100), sum([{}, { z: 1 }], hasM, 100));
}

{
  const objs = mk(6);
  console.log("pre delete", sum(objs, readX, 3000));
  delete objs[2].x;
  delete objs[4].s4;
  console.log("post delete", sum(objs, readX, 3000), sum(objs, hasX, 3000));
  Object.defineProperty(objs[1], "x", { get() { return 50; } });
  console.log("own accessor", sum(objs, readX, 3000));
  for (let i = 0; i < 3000; i++) writeX(objs[i % 6], i);
  console.log("write after accessor", sum(objs, readX, 6));
}

{
  const proto = { x: 9 };
  const e = Object.create(proto);
  const f = Object.create(proto);
  console.log("empty proto read", sum([e, f], readX, 2000));
  f.x = 1;
  f.q = 2;
  delete f.q;
  console.log("dict own", sum([e, f], readX, 2000));
}

{
  let log = 0;
  class S { set v(x) { log += x; } get v() { return log; } }
  class T extends S {}
  const objs = [new S(), new T(), { v: 0 }];
  function setV(o, x) { o.v = x; }
  for (let i = 0; i < 3000; i++) setV(objs[i % 3], i);
  console.log("setter", log, objs[2].v);
}

{
  class A { base() { return 1; } }
  class B extends A { mid() { return 2; } }
  class C extends B {}
  class D extends C {}
  const os = [new D(), new C(), new B(), new D()];
  function callBase(o) { return o.base(); }
  console.log("deep", sum(os, callBase, 4000));
  C.prototype.base = function () { return 10; };
  console.log("deep shadow", sum(os, callBase, 4000));
  delete C.prototype.base;
  A.prototype.base = function () { return 5; };
  console.log("deep replace", sum(os, callBase, 4000));
}

{
  const a = { alpha: 1, beta: 2 };
  const b = { beta: 20, alpha: 10, gamma: 30 };
  const keys = ["alpha", "beta", "gamma", "delta", "0", "1.5", "length"];
  let s = 0;
  for (let i = 0; i < 7000; i++) {
    const t = i & 1 ? a : b;
    const k = keys[i % keys.length];
    const v = keyGet(t, k);
    s += v === undefined ? 1 : v;
    keySet(t, k, (typeof v === "number" ? v : 0) + 1);
  }
  console.log("keyed", s, JSON.stringify(a), JSON.stringify(b));
  const frozen = Object.freeze({ alpha: 1 });
  for (let i = 0; i < 100; i++) keySet(frozen, "alpha", i);
  console.log("keyed frozen", frozen.alpha);
  "use strict";
  let threw = 0;
  (function () { "use strict"; for (let i = 0; i < 50; i++) { try { keySet(frozen, "alpha", i); } catch (e) { threw++; } try { (function (o) { "use strict"; o.alpha = i; })(frozen); } catch (e) { threw++; } } })();
  console.log("strict throws", threw);
  const arr = [1, 2, 3];
  console.log("keyed arr", keyGet(arr, "length"), keyGet("abc", "length"), keyGet("abc", "1"));
}

{
  class A {}
  class B extends A {}
  class C {}
  const os = [new A(), new B(), new C(), {}, Object.create(null)];
  function io(o, K) { return o instanceof K; }
  let s = 0;
  for (let i = 0; i < 5000; i++) s += io(os[i % 5], A) + 2 * io(os[i % 5], B) + 4 * io(os[i % 5], Object);
  console.log("instanceof", s);
  Object.setPrototypeOf(os[2], A.prototype);
  s = 0;
  for (let i = 0; i < 5000; i++) s += io(os[i % 5], A);
  console.log("instanceof setproto", s);
  class Even { static [Symbol.hasInstance](x) { return typeof x === "number" && x % 2 === 0; } }
  s = 0;
  for (let i = 0; i < 1000; i++) s += io(i, Even) + io(os[i % 5], A);
  console.log("hasInstance", s);
  const BA = A.bind(null);
  s = 0;
  for (let i = 0; i < 1000; i++) s += io(os[i % 5], BA);
  console.log("bound", s);
  A.prototype = B.prototype;
  s = 0;
  for (let i = 0; i < 1000; i++) s += io(os[i % 5], A);
  console.log("proto reassigned", s);
  let err = "";
  try { io({}, { prototype: 1 }); } catch (e) { err = e.constructor.name; }
  console.log("non-callable", err);
}

{
  const ps = [];
  const handler = { get(t, k) { return k === "x" ? 77 : t[k]; }, has(t, k) { return k === "x"; } };
  const objs = [{ x: 1 }, new Proxy({ x: 2 }, handler), { y: 1, x: 3 }];
  console.log("proxy", sum(objs, readX, 3000), sum(objs, hasX, 3000));
  const ta = new Uint8Array(4);
  const lens = [ta, [1, 2], { length: 3 }, new Float64Array(2)];
  function len(o) { return o.length; }
  console.log("length", sum(lens, len, 4000));
}

{
  const base = { m: 11 };
  const o = Object.create(base);
  function r(x) { return x.m; }
  let s = 0;
  for (let i = 0; i < 10000; i++) s += r(o);
  Object.defineProperty(base, "m", { get() { return 20; }, configurable: true });
  for (let i = 0; i < 10000; i++) s += r(o);
  const p = { m: 1 };
  function q(x) { return x.m; }
  let t = 0;
  for (let i = 0; i < 10000; i++) t += q(p);
  Object.defineProperty(p, "m", { get() { return 2; }, configurable: true });
  for (let i = 0; i < 10000; i++) t += q(p);
  Object.defineProperty(p, "m", { value: 3, writable: true, configurable: true });
  for (let i = 0; i < 10000; i++) t += q(p);
  console.log("mono accessor flip", s, t);
}
