"use strict";

function desc(o, k) {
  const d = Object.getOwnPropertyDescriptor(o, k);
  if (!d) return "none";
  return ("value" in d ? "v=" + String(d.value) : "acc") + (d.writable ? "w" : "") + (d.enumerable ? "e" : "") + (d.configurable ? "c" : "");
}

function setB(o, v) {
  try {
    o.b = v;
    return "ok";
  } catch (e) {
    return e.constructor.name;
  }
}

function getB(o) {
  return o.b;
}

function addZ(o, v) {
  try {
    o.z = v;
    return "ok";
  } catch (e) {
    return e.constructor.name;
  }
}

function warm(n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const o = { a: i, b: i, c: i };
    setB(o, i * 2);
    s += getB(o);
  }
  return s;
}

console.log("warm", warm(30000));

const victims = [];
for (let k = 0; k < 8; k++) victims.push({ a: k, b: k, c: k });
Object.defineProperty(victims[0], "b", { writable: false });
Object.defineProperty(victims[1], "b", { get() { return "G" + this.a; }, set(v) { this.c = v; }, configurable: true });
Object.defineProperty(victims[2], "b", { enumerable: false });
Object.freeze(victims[3]);
Object.seal(victims[4]);
Object.preventExtensions(victims[5]);
Object.defineProperty(victims[6], "b", { configurable: false });
Object.defineProperty(victims[7], "b", { value: 77, writable: false, configurable: true });
for (let r = 0; r < 3; r++) {
  const row = [];
  for (const o of victims) row.push(setB(o, 50 + r) + ":" + getB(o) + ":" + addZ(o, r));
  console.log("row", r, row.join(" "));
}
for (const o of victims) console.log(Object.keys(o).join(","), desc(o, "b"), desc(o, "z"), Object.isFrozen(o), Object.isSealed(o), Object.isExtensible(o));

function sum(arr) {
  let s = 0;
  for (let i = 0; i < arr.length; i++) s += arr[i].x;
  return s;
}
function bump(arr) {
  for (let i = 0; i < arr.length; i++) {
    try {
      arr[i].x = arr[i].x + 1;
    } catch (e) {}
  }
}
const pts = [];
for (let i = 0; i < 64; i++) pts.push({ x: i, y: -i });
for (let r = 0; r < 2000; r++) bump(pts);
console.log("pts", sum(pts));
Object.freeze(pts[3]);
Object.defineProperty(pts[5], "x", { writable: false });
Object.defineProperty(pts[7], "x", { get() { return 1000; }, configurable: true });
for (let r = 0; r < 2000; r++) bump(pts);
console.log("pts2", sum(pts), pts[3].x, pts[5].x, pts[7].x, desc(pts[7], "x"));
Object.defineProperty(pts[7], "x", { value: 5, writable: true, enumerable: true, configurable: true });
for (let r = 0; r < 10; r++) bump(pts);
console.log("pts3", sum(pts), desc(pts[7], "x"), Object.keys(pts[7]).join(","));

const frozenShapes = [];
for (let i = 0; i < 100; i++) frozenShapes.push(Object.freeze({ p: i, q: i * 2 }));
let fs = 0;
for (let r = 0; r < 200; r++) for (const o of frozenShapes) fs += o.p + o.q;
console.log("frozen", fs, Object.isFrozen(frozenShapes[50]), desc(frozenShapes[50], "q"));
let thrown = 0;
for (const o of frozenShapes) {
  try {
    o.p = 1;
  } catch (e) {
    thrown++;
  }
  try {
    o.n = 1;
  } catch (e) {
    thrown++;
  }
}
console.log("frozen2", thrown);

const sealed = { a: 1, b: 2 };
Object.seal(sealed);
for (let i = 0; i < 1000; i++) sealed.a = i;
let delr = "del";
try {
  delete sealed.a;
} catch (e) {
  delr = e.constructor.name;
}
console.log("sealed", sealed.a, delr, desc(sealed, "a"));

const arr = [1, 2, 3];
for (let i = 0; i < 1000; i++) arr.push(i);
Object.freeze(arr);
let pushErr = "";
try {
  arr.push(5);
} catch (e) {
  pushErr = e.constructor.name;
}
try {
  arr.length = 0;
} catch (e) {
  pushErr += "/" + e.constructor.name;
}
try {
  arr[0] = 9;
} catch (e) {
  pushErr += "/" + e.constructor.name;
}
console.log("frozen-array", arr.length, arr[0], pushErr, desc(arr, "length"));
const ro = [1, 2];
Object.defineProperty(ro, "length", { writable: false });
try {
  ro.push(3);
} catch (e) {
  console.log("ro-len", e.constructor.name, ro.length);
}

class P {
  constructor(v) {
    this.v = v;
    this.w = v;
  }
}
const ps = [];
for (let i = 0; i < 50; i++) ps.push(new P(i));
function rw(list) {
  let s = 0;
  for (const p of list) {
    try {
      p.v = p.v + 1;
    } catch (e) {
      s += 1000;
    }
    s += p.v + p.w;
  }
  return s;
}
for (let i = 0; i < 1000; i++) rw(ps);
Object.defineProperty(ps[10], "v", { writable: false });
Object.defineProperty(ps[11], "w", { get() { return -1; } });
for (let i = 0; i < 1000; i++) rw(ps);
console.log("class", rw(ps), ps[10].v, ps[11].w, desc(ps[10], "v"), desc(ps[11], "w"));

const lit = { k1: 1, k2: 2, k3: 3 };
Object.defineProperty(lit, "k2", { enumerable: false });
const out = [];
for (const k in lit) out.push(k);
console.log("enum", out.join(","), Object.keys(lit).join(","), JSON.stringify(lit), Object.values(lit).join(","));
Object.defineProperty(lit, "k2", { enumerable: true });
const out2 = [];
for (const k in lit) out2.push(k);
console.log("enum2", out2.join(","), JSON.stringify(lit), Object.entries(lit).join(";"));

function delLast(n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const o = { a: 1, b: 2 };
    Object.defineProperty(o, "b", { writable: false });
    delete o.b;
    o.b = 5;
    s += o.b + Object.keys(o).length;
  }
  return s;
}
console.log("dellast", delLast(5000));
