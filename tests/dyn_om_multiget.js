"use strict";

function mk(k) {
  const o = {};
  for (let j = 0; j < k % 4; j++) o["p" + j] = j;
  o.x = k + 1;
  o.y = "s" + k;
  return o;
}
function readX(objs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += objs[i % objs.length].x;
  return s;
}
function readY(objs, n) {
  let s = "";
  for (let i = 0; i < n; i++) s = objs[i % objs.length].y;
  return s;
}
function readAny(objs) {
  const out = [];
  for (const o of objs) out.push(o.x);
  return out.join(",");
}

const four = [mk(0), mk(1), mk(2), mk(3)];
let t = 0;
for (let r = 0; r < 300; r++) t += readX(four, 1000);
console.log("poly4", t, readY(four, 4001));

const same = [mk(0), mk(4), mk(8)];
for (let r = 0; r < 300; r++) t += readX(same, 999);
console.log("sameoff", t);

const more = four.concat([mk(5), { x: 100 }, { q: 1, x: 200 }]);
for (let r = 0; r < 300; r++) t += readX(more, 700);
console.log("grow", t, readAny(more));

const mixed = four.concat([{ x: "str" }, { x: null }, { x: undefined }, { x: { v: 1 } }]);
let m = "";
for (let r = 0; r < 200; r++) m = readAny(mixed);
console.log("mixed", m);

const d = mk(1);
delete d.p0;
const f = function () {};
f.x = 9;
const arr = [1, 2];
arr.x = 7;
const acc = mk(2);
Object.defineProperty(acc, "x", { get() { return -5; } });
const odd = four.concat([d, f, arr, acc, Object.create(four[0])]);
let o2 = "";
for (let r = 0; r < 300; r++) o2 = readAny(odd);
console.log("odd", o2);

for (let r = 0; r < 300; r++) t += readX(four, 1000);
four[2].x = 1000;
Object.freeze(four[3]);
for (let r = 0; r < 300; r++) t += readX(four, 1000);
console.log("after", t, readAny(four));

class P {
  constructor(a) {
    this.a = a;
  }
}
class Q {
  constructor(a) {
    this.z = 0;
    this.a = a;
  }
}
const pq = [];
for (let i = 0; i < 16; i++) pq.push(i & 1 ? new P(i) : new Q(i));
function sumA(list) {
  let s = 0;
  for (const o of list) s += o.a;
  return s;
}
let sa = 0;
for (let r = 0; r < 20000; r++) sa += sumA(pq);
pq.push({ a: 0.5 });
for (let r = 0; r < 2000; r++) sa += sumA(pq);
console.log("classes", sa);
