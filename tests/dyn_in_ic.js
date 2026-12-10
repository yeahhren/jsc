function cnt(f, xs, n) {
  let c = 0;
  for (let i = 0; i < n; i++) if (f(xs[i % xs.length])) c++;
  return c;
}

function hasX(o) { return "x" in o; }
function hasY(o) { return "y" in o; }
function hasLen(o) { return "length" in o; }
function hasK(k, o) { return k in o; }

const out = [];

{
  const own = { x: 1 };
  const absent = { z: 1 };
  out.push("own " + cnt(hasX, [own], 5000) + " " + cnt(hasX, [absent], 5000));
}

{
  const base = { x: 1 };
  const mid = Object.create(base);
  const a = Object.create(mid);
  const b = Object.create(Object.create(Object.create(mid)));
  out.push("proto " + cnt(hasX, [a], 5000) + " " + cnt(hasX, [b], 5000));
  delete base.x;
  out.push("proto-del " + cnt(hasX, [a], 5000) + " " + cnt(hasX, [b], 5000));
  mid.x = undefined;
  out.push("proto-readd " + cnt(hasX, [a], 5000) + " " + cnt(hasX, [b], 5000));
  Object.setPrototypeOf(mid, null);
  delete mid.x;
  out.push("proto-cut " + cnt(hasX, [a], 5000));
  Object.setPrototypeOf(mid, { x: 0 });
  out.push("proto-swap " + cnt(hasX, [a], 5000));
}

{
  const p = {};
  const objs = [];
  for (let i = 0; i < 4; i++) objs.push(Object.create(p));
  let s = 0;
  for (let r = 0; r < 6; r++) {
    s += cnt(hasY, objs, 3000);
    if (r === 2) Object.prototype.y = 7;
    if (r === 4) delete Object.prototype.y;
  }
  out.push("objproto " + s);
}

{
  const p = { get x() { throw new Error("getter ran"); } };
  const o = Object.create(p);
  out.push("accessor " + cnt(hasX, [o], 5000));
  const q = {};
  Object.defineProperty(q, "x", { get() { throw new Error("own getter ran"); }, enumerable: false });
  out.push("own-accessor " + cnt(hasX, [q], 5000));
}

{
  const d = { a: 1, b: 2, x: 3 };
  delete d.a;
  const d2 = { a: 1, b: 2 };
  delete d2.a;
  out.push("dict " + cnt(hasX, [d, d2], 6000));
  delete d.x;
  out.push("dict-del " + cnt(hasX, [d, d2], 6000));
}

{
  const vals = [[], [1, 2], function () {}, new Uint8Array(4), new String("abc"), { length: 0 }, {}, Object.create(null), new Error("e")];
  let r = [];
  for (const v of vals) r.push(cnt(hasLen, [v], 2000));
  out.push("length " + r.join(","));
  r = [];
  for (const v of vals) r.push(cnt(hasX, [v], 2000));
  out.push("exotic-x " + r.join(","));
}

{
  let traps = 0;
  const px = new Proxy({}, { has(t, k) { traps++; return k === "x"; } });
  const plain = { x: 1 };
  out.push("proxy " + cnt(hasX, [plain, px], 4000) + " traps=" + traps);
}

{
  const arr = [1, , 3];
  let c = 0;
  for (let i = 0; i < 3000; i++) {
    if ("0" in arr) c++;
    if ("1" in arr) c += 10;
    if (2 in arr) c += 100;
    if ((i % 3) in arr) c += 1000;
  }
  out.push("index " + c);
}

{
  const s1 = Symbol("s1");
  const o = { [s1]: 1, x: 2 };
  const keys = ["x", "y", s1, "x", "z", "toString", "constructor"];
  let c = 0;
  for (let i = 0; i < 7000; i++) if (hasK(keys[i % keys.length], o)) c++;
  out.push("dynamic " + c);
  let d = 0;
  for (let i = 0; i < 7000; i++) {
    const k = "x" + (i % 2 ? "" : "y").slice(0, 0);
    if (hasK(k, o)) d++;
    if (hasK("q" + (i & 1), o)) d += 100;
  }
  out.push("built-keys " + d);
  const o2 = { x: 1 };
  let e = 0;
  for (let r = 0; r < 4; r++) {
    for (let i = 0; i < 2000; i++) if (hasK("x", o2)) e++;
    if (r === 1) delete o2.x;
  }
  out.push("dyn-del " + e);
}

{
  const shapes = [];
  for (let i = 0; i < 24; i++) {
    const o = {};
    o["k" + i] = i;
    if (i % 3 === 0) o.x = 1;
    shapes.push(o);
  }
  out.push("mega " + cnt(hasX, shapes, 24000));
  shapes.forEach((o, i) => { if (i % 2) Object.setPrototypeOf(o, { x: 1 }); });
  out.push("mega-proto " + cnt(hasX, shapes, 24000));
  Object.prototype.x = 1;
  out.push("mega-objproto " + cnt(hasX, shapes, 24000));
  delete Object.prototype.x;
  out.push("mega-objproto-del " + cnt(hasX, shapes, 24000));
}

{
  class A { constructor() { this.a = 1; } m() {} }
  class B extends A { constructor() { super(); this.b = 2; } n() {} }
  const xs = [new A(), new B()];
  const f = (o) => ("m" in o ? 1 : 0) + ("n" in o ? 2 : 0) + ("b" in o ? 4 : 0) + ("zz" in o ? 8 : 0);
  let s = 0;
  for (let i = 0; i < 6000; i++) s += f(xs[i & 1]);
  B.prototype.zz = 1;
  for (let i = 0; i < 6000; i++) s += f(xs[i & 1]);
  delete A.prototype.m;
  for (let i = 0; i < 6000; i++) s += f(xs[i & 1]);
  out.push("classes " + s);
}

{
  const bad = [1, "str", null, undefined, true];
  const r = [];
  for (const v of bad) {
    try { hasX(v); r.push("no"); } catch (e) { r.push(e instanceof TypeError ? "TE" : "other"); }
    try { hasK("x", v); r.push("no"); } catch (e) { r.push(e instanceof TypeError ? "TE" : "other"); }
  }
  let caught = 0;
  for (let i = 0; i < 3000; i++) {
    try { hasX(i % 100 === 99 ? 5 : { x: 1 }); } catch (e) { caught++; }
  }
  out.push("errors " + r.join(",") + " " + caught);
}

{
  const frozen = Object.freeze({ x: 1 });
  const sealed = Object.seal({ y: 1 });
  const nul = Object.create(null);
  nul.x = 1;
  out.push("misc " + cnt(hasX, [frozen, sealed, nul], 6000) + " " + ("x" in Object) + " " + ("call" in Object) + " " + ("prototype" in function () {}) + " " + ("prototype" in (() => 1)));
}

console.log(out.join("\n"));
