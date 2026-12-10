"use strict";
class Vec { constructor(x, y) { this.x = x; this.y = y; } dot(o) { return this.x * o.x + this.y * o.y; } len2() { return this.dot(this); } scale(k) { return new Vec(this.x * k, this.y * k); } }
function sumDots(n) { const a = new Vec(1, 2); let s = 0; for (let i = 0; i < n; i++) { const b = new Vec(i, i + 1); s += a.dot(b) + b.len2(); } return s; }
console.log("dots", sumDots(20000));

class Acc { constructor() { this.t = 0; } add(v) { this.t += v; return this; } get total() { return this.t; } }
function runAcc(n) { const a = new Acc(); for (let i = 0; i < n; i++) a.add(i).add(1); return a.total; }
console.log("acc", runAcc(30000));

class Shape { constructor(k) { this.k = k; } area() { return this.k; } }
function areas(n) { let s = 0; const sh = new Shape(3); for (let i = 0; i < n; i++) s += sh.area(); return s; }
console.log("areas1", areas(5000));
const keys = ["area"];
function patch(o, k) { o[k] = function () { return 100; }; }
const victim = new Shape(4);
patch(victim, keys[0]);
console.log("victim", victim.area());
function areas2(n) { let s = 0; const sh = new Shape(3); for (let i = 0; i < n; i++) { s += sh.area(); if (i === n - 2) patch(sh, "area"); } return s; }
console.log("areas2", areas2(5000));

class Node2 { constructor(v) { this.v = v; } get2() { return this.v * 2; } }
function viaProto(n) { let s = 0; for (let i = 0; i < n; i++) { const o = new Node2(i); s += o.get2(); } return s; }
console.log("proto1", viaProto(3000));
Object.getPrototypeOf(new Node2(0)).get2 = function () { return -1; };
console.log("proto2", viaProto(3000));

class Base { constructor() { this.b = 1; } who() { return "base"; } call() { return this.who(); } }
class Derived extends Base { who() { return "derived"; } }
function whoAll(n) { let s = ""; for (let i = 0; i < n; i++) { const o = i % 2 ? new Derived() : new Base(); s = o.call(); } return s + new Base().call(); }
console.log("who", whoAll(1001));

class Lone { constructor(n) { this.n = n; } inc() { return this.n + 1; } }
function lone(n) { let s = 0; for (let i = 0; i < n; i++) { const l = new Lone(i); s += l.inc(); } return s; }
console.log("lone1", lone(4000));
const other = { inc() { return 0; } };
Object.setPrototypeOf(other, null);
const wrapped = new Lone(5);
Object.defineProperty(wrapped, "inc", { value: () => 42 });
console.log("lone2", wrapped.inc(), lone(10));

class Money { constructor(c) { this.c = c; } toJSON(k) { return "$" + this.c + (typeof k); } toString() { return "M" + this.c; } valueOf() { return this.c; } }
const ms = [new Money(1), new Money(2)];
console.log("json", JSON.stringify(ms), String(ms[0]), ms[0] + ms[1]);

class Th { constructor(v) { this.v = v; } then(res) { res(this.v * 3); } }
(async () => { const r = await new Th(7); console.log("then", r); })();

class Fluent { constructor() { this.parts = []; } a(x) { this.parts.push(x); return this; } b(y) { this.parts.push(y * 2); return this; } done() { return this.parts.join(","); } }
function fluent(n) { let out = ""; for (let i = 0; i < n; i++) out = new Fluent().a(i).b(i).a("z").done(); return out; }
console.log("fluent", fluent(2000));

class Rf { m() { return 1; } }
function rf(n) { const r = new Rf(); let s = 0; for (let i = 0; i < n; i++) s += r.m(); return s; }
console.log("rf1", rf(3000));
const rr = new Rf();
Reflect.set(rr, "m", () => 9);
console.log("rf2", rr.m(), rf(5));

class Cn { m() { return "orig"; } }
function cn() { return new Cn().m(); }
console.log("cn1", cn());
new Cn().constructor.prototype.m = function () { return "patched"; };
console.log("cn2", cn());
