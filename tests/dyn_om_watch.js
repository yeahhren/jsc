"use strict";

class Base {
  hello() {
    return 1;
  }
  get g() {
    return this.k * 2;
  }
  set s(v) {
    this.k = v;
  }
}
class Mid extends Base {}
class Leaf extends Mid {
  constructor(k) {
    super();
    this.k = k;
  }
}

function callHello(list) {
  let s = 0;
  for (const o of list) s += o.hello();
  return s;
}
function readG(list) {
  let s = 0;
  for (const o of list) s += o.g;
  return s;
}
function writeS(list, v) {
  for (const o of list) o.s = v;
}
function hasIt(list, k) {
  let n = 0;
  for (const o of list) if (k in o) n++;
  return n;
}
function absent(list) {
  let n = 0;
  for (const o of list) if (o.missing === undefined) n++;
  return n;
}
function inst(list, C) {
  let n = 0;
  for (const o of list) if (o instanceof C) n++;
  return n;
}

const L = [];
for (let i = 0; i < 40; i++) L.push(new Leaf(i));
let t = 0;
for (let r = 0; r < 3000; r++) {
  t += callHello(L) + readG(L) + hasIt(L, "hello") + absent(L) + inst(L, Base);
  writeS(L, r & 7);
}
console.log("warm", t, readG(L));

Mid.prototype.hello = function () {
  return 10;
};
console.log("shadow", callHello(L), hasIt(L, "hello"));
delete Mid.prototype.hello;
console.log("unshadow", callHello(L));
Base.prototype.hello = function () {
  return 100;
};
console.log("replace", callHello(L));

Object.defineProperty(Base.prototype, "g", { get() { return -this.k; }, configurable: true });
console.log("getter-swap", readG(L));
Object.defineProperty(Base.prototype, "g", { value: 7, writable: true, configurable: true });
console.log("getter-to-data", readG(L));
Object.defineProperty(Base.prototype, "s", { set(v) { this.k = v * 3; }, configurable: true });
writeS(L, 2);
console.log("setter-swap", L[0].k, L[39].k);

Object.prototype.missing = 5;
console.log("absent-broken", absent(L));
delete Object.prototype.missing;
console.log("absent-restored", absent(L));
Mid.prototype.missing = null;
console.log("absent-mid", absent(L));
delete Mid.prototype.missing;

class Other {
  hello() {
    return 1000;
  }
}
Object.setPrototypeOf(L[5], Other.prototype);
console.log("setproto", callHello(L), inst(L, Base), inst(L, Other), hasIt(L, "s"));
Object.setPrototypeOf(Mid.prototype, Other.prototype);
console.log("setproto-mid", callHello(L), inst(L, Base), inst(L, Other), readG(L));
Object.setPrototypeOf(Mid.prototype, Base.prototype);
console.log("setproto-back", callHello(L), inst(L, Base), inst(L, Other));

Object.defineProperty(Base, Symbol.hasInstance, { value: (o) => o && o.k === 3, configurable: true });
console.log("hasinstance", inst(L, Base));
delete Base[Symbol.hasInstance];
console.log("hasinstance2", inst(L, Base));

function mk(i) {
  const o = {};
  o["f" + (i % 40)] = i;
  o.v = i;
  return o;
}
const many = [];
for (let i = 0; i < 400; i++) many.push(mk(i));
function megaRead(list) {
  let s = 0;
  for (const o of list) s += o.v;
  return s;
}
function megaWrite(list) {
  for (const o of list) o.v = o.v + 1;
}
function megaHas(list) {
  let n = 0;
  for (const o of list) if ("f3" in o) n++;
  return n;
}
let ms = 0;
for (let r = 0; r < 500; r++) {
  megaWrite(many);
  ms += megaRead(many) + megaHas(many);
}
console.log("mega", ms);
Object.defineProperty(many[7], "v", { get() { return 1; }, set(x) {}, configurable: true });
Object.freeze(many[9]);
let me = 0;
for (let r = 0; r < 100; r++) {
  try {
    megaWrite(many);
  } catch (e) {
    me++;
  }
  ms += megaRead(many);
}
console.log("mega2", ms, me, many[7].v, many[9].v);
delete many[11].v;
Object.prototype.v = 0.5;
console.log("mega3", megaRead(many));
delete Object.prototype.v;
console.log("mega4", megaRead(many.slice(0, 20)));

function keysOf(o) {
  const ks = [];
  for (const k in o) ks.push(k);
  return ks.join(",");
}
const fo = { a: 1, b: 2, c: 3 };
let kk = "";
for (let i = 0; i < 2000; i++) kk = keysOf(fo);
console.log("forin", kk);
fo.d = 4;
console.log("forin-add", keysOf(fo));
delete fo.b;
console.log("forin-del", keysOf(fo));
Object.defineProperty(fo, "a", { enumerable: false });
console.log("forin-hide", keysOf(fo));
const child = Object.create(fo);
child.x = 1;
for (let i = 0; i < 2000; i++) kk = keysOf(child);
console.log("forin-proto", kk);
fo.e = 5;
console.log("forin-proto-add", keysOf(child));
Object.setPrototypeOf(child, { z: 1 });
console.log("forin-proto-set", keysOf(child));
child[0] = "idx";
console.log("forin-idx", keysOf(child));
function forinMut(o) {
  const seen = [];
  for (const k in o) {
    seen.push(k);
    if (k === "a") delete o.c;
    if (k === "b") o.z = 1;
  }
  return seen.join(",");
}
let fm = "";
for (let i = 0; i < 500; i++) fm = forinMut({ a: 1, b: 2, c: 3, d: 4 });
console.log("forin-mut", fm);

const acc = {
  _v: 1,
  get v() {
    return this._v;
  },
  set v(x) {
    this._v = x * 2;
  },
};
const accs = [acc, Object.create(acc), { v: 3 }, Object.create(Object.create(acc))];
let as = 0;
for (let r = 0; r < 5000; r++) {
  for (const o of accs) {
    o.v = r & 3;
    as += o.v;
  }
}
console.log("accessors", as, accs[1]._v, Object.keys(accs[1]).join(","));
Object.defineProperty(acc, "v", { get() { return 42; }, configurable: true });
let as2 = 0;
for (const o of accs) {
  o.v = 1;
  as2 += o.v;
}
console.log("accessors2", as2, Object.keys(accs[1]).join(","));
