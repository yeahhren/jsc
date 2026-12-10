"use strict";

function desc(o, k) {
  const d = Object.getOwnPropertyDescriptor(o, k);
  if (!d) return "none";
  return ("value" in d ? "v=" + String(d.value) : "acc") + (d.writable ? "w" : "") + (d.enumerable ? "e" : "") + (d.configurable ? "c" : "");
}

function rd(o) {
  return o.a + "|" + o.b + "|" + o.c;
}

const objs = [];
for (let i = 0; i < 6; i++) objs.push({ a: i, b: i + 1, c: i + 2 });
Object.defineProperty(objs[1], "b", { writable: false });
Object.defineProperty(objs[2], "b", { get() { return "G"; }, configurable: true });
Object.defineProperty(objs[3], "b", { enumerable: false });
Object.freeze(objs[4]);
Object.seal(objs[5]);
let out = [];
for (let r = 0; r < 3; r++) {
  for (const o of objs) {
    out.push(rd(o));
    try {
      o.b = 100 + r;
    } catch (e) {
      out.push(e.constructor.name);
    }
    try {
      o.z = r;
    } catch (e) {
      out.push("z:" + e.constructor.name);
    }
  }
}
console.log(out.join(" "));
for (const o of objs) console.log(Object.keys(o).join(","), desc(o, "b"), desc(o, "z"), Object.isFrozen(o), Object.isSealed(o), Object.isExtensible(o));

const p = { x: 1, y: 2 };
Object.preventExtensions(p);
try {
  p.q = 1;
} catch (e) {
  console.log("pe", e.constructor.name);
}
delete p.y;
console.log("pe2", Object.keys(p).join(","), Object.isExtensible(p));
try {
  p.y = 3;
} catch (e) {
  console.log("pe3", e.constructor.name);
}

function acc(i) {
  const o = { a: i, b: i };
  Object.defineProperty(o, "b", { get() { return -i; }, enumerable: true, configurable: true });
  return o;
}
let s = 0;
for (let i = 0; i < 200; i++) {
  const o = acc(i);
  s += o.a + o.b;
}
console.log("acc", s);

const q = { a: 1, b: 2, c: 3 };
Object.defineProperty(q, "b", { get() { return 20; }, configurable: true });
Object.defineProperty(q, "b", { value: 200, writable: true, enumerable: true, configurable: true });
console.log("flip", rd(q), Object.keys(q).join(","), desc(q, "b"));

const sym = Symbol("s");
const ws = { a: 1, [sym]: 2, b: 3 };
const sp = { ...ws };
console.log("spread", Object.keys(sp).join(","), sp[sym], Object.getOwnPropertySymbols(sp).length);
const hidden = Object.create(null, { v: { value: 1, enumerable: false }, w: { value: 2, enumerable: true } });
console.log("spread2", JSON.stringify({ ...hidden }), JSON.stringify(Object.assign({}, hidden)));
const g = { get k() { return 5; }, m: 1 };
const sg = { ...g };
console.log("spread3", desc(sg, "k"), sg.m);
const base = { a: 1, b: 2 };
const sb = { ...base };
sb.c = 3;
delete sb.a;
console.log("spread4", JSON.stringify(base), JSON.stringify(sb));
const ro = Object.freeze({ r: 1, s: 2 });
const sr = { ...ro };
sr.r = 9;
console.log("spread5", sr.r, desc(sr, "r"), ro.r);
const pre = { z: 0, ...base, a: 5 };
console.log("spread6", JSON.stringify(pre));
const { a: aa, ...rest } = { a: 1, b: 2, c: 3 };
console.log("rest", aa, JSON.stringify(rest));

const dj = [];
for (let i = 0; i < 50; i++) dj.push(JSON.parse('{"id":' + i + ',"name":"n' + i + '","tags":[1,2],"x":{"y":' + i + "}}"));
let js = 0;
for (const o of dj) js += o.id + o.name.length + o.tags.length + o.x.y;
console.log("json", js, Object.keys(dj[7]).join(","));
const dup = JSON.parse('{"a":1,"b":2,"a":3}');
console.log("dup", JSON.stringify(dup), Object.keys(dup).join(","));
const numk = JSON.parse('{"2":1,"b":2,"1":3}');
console.log("numk", JSON.stringify(numk));
