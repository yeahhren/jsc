"use strict";
function churn(n) {
  let keep = null;
  for (let k = 0; k < n; k++) keep = { k, a: [k, k + 1] };
  return keep.k;
}
const syms = [];
const tags = new Map();
for (let i = 0; i < 2000; i++) {
  const s = Symbol("s" + i);
  syms.push(s);
  tags.set(s, i);
  if (i % 200 === 0) churn(20000);
}
let ok = 0;
for (let i = 0; i < syms.length; i++) if (syms[i].description === "s" + i && tags.get(syms[i]) === i) ok++;
console.log("symbols", ok);

const holder = {};
const keys = [];
for (let i = 0; i < 300; i++) {
  const k = Symbol("k" + i);
  keys.push(k);
  holder[k] = i * 3;
  churn(3000);
}
let sum = 0;
for (const k of keys) sum += holder[k];
console.log("symbol keys", sum, Object.getOwnPropertySymbols(holder).length);

const dict = Object.create(null);
for (let i = 0; i < 400; i++) dict[Symbol.for("reg" + (i % 50))] = i;
for (let i = 0; i < 400; i++) { const s = Symbol("tmp" + i); dict[s] = i; delete dict[s]; }
churn(100000);
let regs = 0;
for (let i = 0; i < 50; i++) regs += dict[Symbol.for("reg" + i)];
console.log("registered", regs, Symbol.keyFor(Symbol.for("reg7")));

let acc = 0n;
const bigs = [];
for (let i = 0; i < 3000; i++) {
  const b = (BigInt(i) << 70n) + 12345678901234567890n;
  if (i % 3 === 0) bigs.push(b);
  acc += b % 1000003n;
  if (i % 300 === 0) churn(20000);
}
let check = 0n;
for (let i = 0; i < bigs.length; i++) check ^= bigs[i] >> 3n;
console.log("bigints", acc, check, bigs.length);

const wrapped = [];
for (let i = 0; i < 500; i++) {
  wrapped.push(Object(BigInt(i) * 99999999999999999n), Object(Symbol("w" + i)));
  if (i % 50 === 0) churn(20000);
}
let wsum = 0n;
let wdesc = 0;
for (let i = 0; i < wrapped.length; i += 2) {
  wsum += wrapped[i].valueOf();
  if (wrapped[i + 1].description === "w" + i / 2) wdesc++;
}
console.log("wrapped", wsum, wdesc);

const refs = [];
for (let i = 0; i < 200; i++) refs.push(new WeakRef(Symbol("r" + i)));
churn(100000);
let alive = 0;
for (let i = 0; i < refs.length; i++) { const s = refs[i].deref(); if (s === undefined || s.description === "r" + i) alive++; }
console.log("weakrefs", alive);

const wm = new WeakMap();
const wk = [];
for (let i = 0; i < 300; i++) { const s = Symbol("m" + i); wk.push(s); wm.set(s, { i, big: BigInt(i) ** 5n }); }
churn(100000);
let wmsum = 0n;
for (const s of wk) wmsum += wm.get(s).big;
console.log("weakmap", wmsum);

class P {
  #x;
  #y = 7n;
  constructor(x) { this.#x = x; }
  get v() { return this.#x + this.#y; }
}
let psum = 0n;
for (let i = 0; i < 2000; i++) { psum += new P(BigInt(i)).v; if (i % 500 === 0) churn(20000); }
console.log("private", psum);

const it = { *[Symbol.iterator]() { for (let i = 0; i < 5; i++) yield BigInt(i) ** 40n; } };
let isum = 0n;
for (let r = 0; r < 200; r++) { for (const x of it) isum += x; churn(2000); }
console.log("iter", isum);
