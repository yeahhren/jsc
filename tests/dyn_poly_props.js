function shapes(k, i) {
  switch (k % 8) {
    case 0: return { x: i, y: 1 };
    case 1: return { y: 2, x: i };
    case 2: return { a: 0, x: i, y: 3 };
    case 3: return { b: 0, c: 0, x: i, y: 4 };
    case 4: return { d: 1, e: 2, f: 3, x: i, y: 5 };
    case 5: return { x: i, g: 1, y: 6 };
    case 6: return { h: "s", y: 7, x: i };
    default: return { i: null, j: undefined, x: i, y: 8 };
  }
}

function readPoly(n, k) {
  const os = [];
  for (let i = 0; i < 32; i++) os.push(shapes(i % k, i));
  let s = 0;
  for (let i = 0; i < n; i++) { const o = os[i & 31]; s += o.x * 2 + o.y; }
  return s;
}

function writePoly(n, k) {
  const os = [];
  for (let i = 0; i < 32; i++) os.push(shapes(i % k, i));
  for (let i = 0; i < n; i++) { const o = os[i & 31]; o.x = i; o.y = o.x - 1; }
  let s = 0;
  for (const o of os) s += o.x + o.y;
  return s;
}

function strVals(n) {
  const os = [{ s: "a" }, { t: 1, s: "bb" }, { u: 1, v: 2, s: "ccc" }];
  let len = 0;
  for (let i = 0; i < n; i++) len += os[i % 3].s.length;
  return len;
}

class Base { kind() { return "base"; } get tag() { return "B" + this.id; } }
class Mid extends Base { constructor(id) { super(); this.id = id; } kind() { return "mid"; } }
class Leaf extends Mid { constructor(id) { super(id); this.leaf = true; } }
class Leaf2 extends Leaf { }
class Other extends Base { constructor(id) { super(); this.id = id; this.pad = 1; } get tag() { return "O" + this.id; } }

function methods(n) {
  const os = [new Mid(1), new Leaf(2), new Leaf2(3), new Other(4), new Base()];
  os[4].id = 5;
  const r = {};
  for (let i = 0; i < n; i++) {
    const o = os[i % 5];
    const key = o.kind() + ":" + o.tag;
    r[key] = (r[key] || 0) + 1;
  }
  return JSON.stringify(r);
}

function protoSwap(n) {
  const pa = { v: 1, get w() { return this.v * 10; } };
  const pb = { v: 2, get w() { return this.v * 100; } };
  const pc = { q: 0, v: 3, get w() { return -this.v; } };
  const os = [Object.create(pa), Object.create(pb), Object.create(pa)];
  let s = 0;
  for (let i = 0; i < n; i++) {
    if (i === n >> 2) Object.setPrototypeOf(os[0], pb);
    if (i === n >> 1) Object.setPrototypeOf(os[2], pc);
    if (i === (n >> 1) + 7) pa.v = 50;
    if (i === (3 * n) >> 2) os[1].v = 7;
    const o = os[i % 3];
    s += o.v + o.w;
  }
  return s;
}

function deletes(n) {
  class A { m() { return 1; } }
  const os = [new A(), new A(), { m() { return 3; } }];
  let s = 0;
  for (let i = 0; i < n; i++) {
    if (i === 100) { os[1].x = 1; delete os[1].x; os[1].m = () => 2; }
    if (i === 200) { delete os[2].m; }
    if (i === 300) { os[2].m = () => 4; }
    if (i === 400) { delete A.prototype.m; }
    const o = os[i % 3];
    try { s += o.m(); } catch (e) { s += 1000; }
  }
  return s;
}

function dictRead(n) {
  class A { m() { return 1; } }
  const a = new A();
  const b = new A();
  b.x = 1;
  delete b.x;
  b.m = function () { return 2; };
  const os = [a, b];
  let s = 0;
  for (let i = 0; i < n; i++) s += os[i & 1].m();
  return s;
}

function getters(n) {
  class G1 { constructor(v) { this._v = v; } get v() { return this._v; } }
  class G2 { constructor(v) { this.pad = 0; this._v = v; } get v() { return this._v + 1; } }
  const g3 = { _v: 9, get v() { return this._v * 2; } };
  const g4 = Object.defineProperty({ _v: 4 }, "v", { get: () => 42 });
  const g5 = Object.defineProperty({}, "v", { get: Math.random === undefined ? null : function () { return arguments.length; } });
  const os = [new G1(1), new G2(2), g3, g4, g5, new G1(3)];
  let s = 0;
  for (let i = 0; i < n; i++) s += os[i % 6].v;
  return s;
}

function getterThrows(n) {
  const o1 = { get v() { if (this.c++ % 7 === 3) throw new RangeError("x"); return 1; }, c: 0 };
  const o2 = { w: 0, get v() { return 2; } };
  let s = 0, e = 0;
  for (let i = 0; i < n; i++) {
    try { s += (i & 1 ? o1 : o2).v; } catch (err) { e += err instanceof RangeError ? 1 : 100; }
  }
  return s + "/" + e;
}

function getterRedefine(n) {
  const o = { get v() { return 1; } };
  const p = { z: 0, get v() { return 2; } };
  let s = 0;
  for (let i = 0; i < n; i++) {
    if (i === n >> 1) Object.defineProperty(o, "v", { get() { return 10; } });
    if (i === (n >> 1) + 3) Object.defineProperty(p, "v", { value: 20 });
    s += (i & 1 ? o : p).v;
  }
  return s;
}

function setters(n) {
  const log = [];
  class S1 { constructor() { this._v = 0; } set v(x) { this._v = x; } get v() { return this._v; } }
  class S2 { constructor() { this.q = 1; this._v = 0; } set v(x) { this._v = x * 2; return 99; } }
  const os = [new S1(), new S2(), { set v(x) { log.push(x); } }];
  let r = 0;
  for (let i = 0; i < n; i++) {
    const o = os[i % 3];
    r += (o.v = i);
  }
  return r + " " + os[0]._v + " " + os[1]._v + " " + log.length + " " + log[log.length - 1];
}

function setterThrows() {
  const o1 = { set v(x) { throw new Error("no " + x); } };
  const o2 = { a: 1, set v(x) { this.a = x; } };
  const r = [];
  for (let i = 0; i < 6; i++) {
    try { (i & 1 ? o1 : o2).v = i; r.push("ok" + o2.a); } catch (e) { r.push(e.message); }
  }
  return r.join(",");
}

function readonly() {
  "use strict";
  const a = { x: 1 };
  const b = Object.freeze({ y: 0, x: 2 });
  const c = Object.defineProperty({ z: 0 }, "x", { value: 3, writable: false });
  const r = [];
  for (let i = 0; i < 9; i++) {
    const o = [a, b, c][i % 3];
    try { o.x = i; r.push(o.x); } catch (e) { r.push(e.constructor.name); }
  }
  return r.join(",");
}

function readonlySloppy() {
  const a = { x: 1 };
  const b = Object.freeze({ y: 0, x: 2 });
  const r = [];
  for (let i = 0; i < 6; i++) {
    const o = i & 1 ? a : b;
    r.push((o.x = i) + ":" + o.x);
  }
  return r.join(",");
}

function absentAndProto(n) {
  const base = { p: 1 };
  const os = [Object.create(base), { p: 2 }, Object.create(Object.create(base)), {}, Object.create(null)];
  let s = 0, u = 0;
  for (let i = 0; i < n; i++) {
    const v = os[i % 5].p;
    if (v === undefined) u++; else s += v;
    if (i === n >> 1) base.p = 5;
  }
  return s + "/" + u;
}

function addProps(n) {
  const out = [];
  for (let i = 0; i < n; i++) {
    const o = i % 3 === 0 ? {} : i % 3 === 1 ? { a: 1 } : { b: 2, c: 3 };
    o.z = i;
    o.w = o.z + 1;
    out.push(o);
  }
  return out.reduce((s, o) => s + o.z + o.w + Object.keys(o).length, 0);
}

function proxies() {
  const target = { x: 1 };
  const px = new Proxy(target, { get: (t, k) => (k === "x" ? 100 : t[k]) });
  const os = [{ x: 2 }, px, { y: 0, x: 3 }, Object.create(px)];
  let s = 0;
  for (let i = 0; i < 40; i++) s += os[i % 4].x;
  return s;
}

console.log(readPoly(200000, 2), readPoly(200000, 4), readPoly(200000, 8));
console.log(writePoly(200000, 3), writePoly(200000, 8));
console.log(strVals(30000));
console.log(methods(50000));
console.log(protoSwap(40000));
console.log(deletes(1000));
console.log(dictRead(10000));
console.log(getters(60000));
console.log(getterThrows(20000));
console.log(getterRedefine(20000));
console.log(setters(30000));
console.log(setterThrows());
console.log(readonly());
console.log(readonlySloppy());
console.log(absentAndProto(50000));
console.log(addProps(30000));
console.log(proxies());
function megaSites(n) {
  const objs = [];
  for (let k = 0; k < 20; k++) {
    const o = {};
    for (let j = 0; j < k; j++) o["p" + j] = j;
    o.v = k;
    objs.push(o);
  }
  class Base { get v() { return -1; } }
  const inst = new Base();
  objs.push(inst, Object.create({ v: 77 }), Object.create(null));
  let s = 0;
  for (let i = 0; i < n; i++) {
    const o = objs[i % objs.length];
    s += o.v === undefined ? 1000 : o.v;
    if (i % 7 === 0 && o !== inst) o.v = (o.v | 0) + 1;
  }
  const proto = { v: 5 };
  const kids = [];
  for (let k = 0; k < 12; k++) { const c = Object.create(proto); c["q" + k] = k; kids.push(c); }
  let t = 0;
  for (let i = 0; i < n; i++) {
    t += kids[i % 12].v === undefined ? 0 : kids[i % 12].v;
    if (i === n >> 1) proto.v = 9;
    if (i === (n >> 1) + 100) delete proto.v;
    if (i === (n >> 1) + 200) Object.setPrototypeOf(proto, { v: 3 });
  }
  const strs = [];
  for (let k = 0; k < 10; k++) { const o = { ["k" + k]: 1 }; o.name = "n" + k; strs.push(o); }
  let u = "";
  for (let i = 0; i < 30; i++) u += strs[i % 10].name;
  return [s, t, u.length].join(" ");
}
console.log(megaSites(60000));
