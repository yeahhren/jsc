function keysOf(o) {
  const out = [];
  for (const k in o) out.push(k);
  return out.join(",");
}
console.log(keysOf({ a: 1, b: 2, c: 3 }));
console.log(keysOf({ 2: "x", b: 1, 1: "y", a: 2, [Symbol("s")]: 3 }));
console.log(keysOf([10, 20, , 40]));
console.log(keysOf("hey"));
console.log(keysOf(null), keysOf(undefined), keysOf(5), keysOf(true));

function Base() { this.own = 1; }
Base.prototype.inherited = 2;
Base.prototype.shadow = 3;
const d = new Base();
d.shadow = 4;
console.log(keysOf(d));
const proto = { p1: 1, p2: 2 };
const child = Object.create(proto);
child.c1 = 1;
child.p1 = "shadowed";
console.log(keysOf(child));
Object.defineProperty(child, "hidden", { value: 1, enumerable: false });
console.log(keysOf(child));
const nonEnumShadow = Object.create({ x: 1, y: 2 });
Object.defineProperty(nonEnumShadow, "x", { value: 0, enumerable: false });
console.log(keysOf(nonEnumShadow));

class K { constructor() { this.f = 1; } m() {} }
console.log(keysOf(new K()));

function deleting() {
  const o = { a: 1, b: 2, c: 3, d: 4 };
  const seen = [];
  for (const k in o) {
    seen.push(k);
    if (k === "a") delete o.c;
  }
  return seen.join(",");
}
console.log(deleting());

function adding() {
  const o = { a: 1, b: 2 };
  const seen = [];
  for (const k in o) {
    seen.push(k);
    if (seen.length < 4) o["n" + seen.length] = 1;
  }
  return seen.join(",") + " / " + Object.keys(o).join(",");
}
console.log(adding());

function deleteThenProto() {
  const o = Object.create({ b: "proto" });
  o.a = 1;
  o.b = 2;
  const seen = [];
  for (const k in o) {
    seen.push(k);
    if (k === "a") delete o.b;
  }
  return seen.join(",");
}
console.log(deleteThenProto());

function sum(objs, n) {
  let s = 0;
  for (let r = 0; r < n; r++) {
    const o = objs[r % objs.length];
    for (const k in o) s += o[k];
  }
  return s;
}
const objs = [];
for (let i = 0; i < 8; i++) objs.push({ x: i, y: i * 2, z: 3 });
objs.push({ y: 1, x: 2 });
objs.push({ q: 7 });
console.log(sum(objs, 50000));

function breaks(o) {
  let s = "";
  for (const k in o) {
    if (k === "c") break;
    if (k === "a") continue;
    s += k;
  }
  return s;
}
console.log(breaks({ a: 1, b: 2, c: 3, d: 4 }));

function nestedForIn(o) {
  const r = [];
  for (const a in o) for (const b in o) r.push(a + b);
  return r.join(" ");
}
console.log(nestedForIn({ x: 1, y: 2 }));

function forInVar(o) {
  var k;
  for (k in o) {}
  return k;
}
console.log(forInVar({ a: 1, z: 2 }));

function forInThrow(o) {
  try {
    for (const k in o) {
      if (o[k] === 2) throw new Error("at " + k);
    }
  } catch (e) {
    return e.message;
  }
  return "none";
}
console.log(forInThrow({ a: 1, b: 2, c: 3 }));

const proxy = new Proxy({ a: 1, b: 2 }, {
  ownKeys(t) { console.log("ownKeys"); return Reflect.ownKeys(t); },
  getOwnPropertyDescriptor(t, k) { console.log("gopd", k); return Reflect.getOwnPropertyDescriptor(t, k); },
});
console.log(keysOf(proxy));

function shapes() {
  const out = [];
  for (let i = 0; i < 6; i++) {
    const o = { a: i };
    if (i % 2) o.b = i;
    if (i % 3 === 0) Object.defineProperty(o, "a", { enumerable: false });
    out.push(keysOf(o));
  }
  return out.join("|");
}
console.log(shapes());

const big = {};
for (let i = 0; i < 200; i++) big["k" + i] = i;
let bs = 0;
for (const k in big) bs += big[k];
console.log(bs, Object.keys(big).length);

const getterObj = { a: 1, get b() { return 10; }, c: 3 };
console.log(Object.keys(getterObj).join(), Object.values(getterObj).join(), JSON.stringify(Object.entries(getterObj)));
const mutating = { a: 1, get b() { delete this.c; return 2; }, c: 3 };
console.log(JSON.stringify(Object.entries(mutating)));
console.log(Object.keys([1, 2, 3]).join(), Object.values("ab").join(), JSON.stringify(Object.entries({ 1: "a", z: "b", 0: "c" })));
const withSym = { a: 1, [Symbol.iterator]: 2, b: 3 };
console.log(Object.keys(withSym).join(), Object.values(withSym).join());
const hiddenProps = Object.defineProperties({}, { a: { value: 1, enumerable: true }, b: { value: 2, enumerable: false } });
console.log(Object.keys(hiddenProps).join(), Object.values(hiddenProps).join());
let ks = 0;
for (let r = 0; r < 20000; r++) {
  const o = objs[r % objs.length];
  ks += Object.keys(o).length + Object.values(o)[0] + Object.entries(o).length;
}
console.log(ks);

function hinted() {
  const out = [];
  const a = { x: 1, y: 2, z: 3 };
  const b = { x: 10, y: 20, z: 30 };
  const c = { y: 100, x: 200, z: 300 };
  for (const k in a) out.push(a[k], b[k], c[k]);
  for (const k in a) {
    a[k] = a[k] * 2;
    out.push(a[k]);
  }
  for (const k in a) {
    if (k === "x") delete a.y;
    out.push(k, a[k]);
  }
  const d = { p: 1, q: 2 };
  for (const k in d) {
    if (k === "p") Object.defineProperty(d, "q", { get() { return 42; }, enumerable: true });
    out.push(d[k]);
  }
  const e = { m: 1, n: 2 };
  for (const k in e) {
    const s = k + "";
    out.push(e[s], e[k.slice(0)]);
    e.m = "w";
  }
  const proto = { t: 5 };
  const f = Object.create(proto);
  f.u = 6;
  for (const k in f) out.push(k, f[k]);
  let last;
  for (const k in { g: 1 }) last = k;
  out.push({ g: 7 }[last], { h: 8, g: 9 }[last]);
  return out.join();
}
for (let i = 0; i < 4; i++) console.log(hinted());
