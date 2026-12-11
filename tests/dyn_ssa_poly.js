function mk(k) {
  const o = {};
  for (let j = 0; j < k % 6; j++) o["p" + j] = j;
  o["s" + k] = k;
  o.x = k + 1;
  return o;
}

function readX(objs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += objs[i % objs.length].x;
  return s;
}

function writeX(objs, n) {
  for (let i = 0; i < n; i++) objs[i % objs.length].x = i;
  let s = 0;
  for (const o of objs) s += o.x;
  return s;
}

function hasX(objs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const o = objs[i % objs.length];
    if ("x" in o) s += 1;
    if ("toString" in o) s += 2;
    if ("nope" in o) s += 100;
  }
  return s;
}

const small = [mk(0), mk(1), mk(2)];
const wide = [];
for (let k = 0; k < 30; k++) wide.push(mk(k));

for (let r = 0; r < 4; r++) {
  console.log("read", r, readX(small, 30000), readX(wide, 30000));
  console.log("has", r, hasX(small, 30000), hasX(wide, 30000));
}

const late = small.slice();
late.push({ x: 5, y: 6 });
late.push(Object.create({ x: 77 }));
console.log("late read", readX(late, 50000));

const g = { get x() { return 9; } };
console.log("getter read", readX([small[0], small[1], g], 30000));

const frozen = Object.freeze(mk(1));
const wobjs = [mk(0), mk(1), mk(2)];
console.log("write", writeX(wobjs, 30000));
"use strict";
const mixed = [mk(0), frozen, mk(2)];
console.log("frozen write", writeX(mixed, 30000), frozen.x);

const del = [mk(0), mk(1), mk(2)];
readX(del, 30000);
delete del[1].x;
console.log("deleted", readX(del, 30000));

const proto = { x: 3 };
const kids = [Object.create(proto), Object.create(proto), mk(1)];
console.log("proto", readX(kids, 30000));
proto.x = 4;
console.log("proto changed", readX(kids, 30000));
Object.setPrototypeOf(kids[0], { x: 10 });
console.log("proto swapped", readX(kids, 30000));
console.log("has proto", hasX(kids, 30000));
delete proto.x;
console.log("has proto deleted", hasX(kids, 30000), readX([kids[1], kids[2]], 30000));

console.log("prims", readX([1, "ab", true, mk(3)], 20000));

function sq(n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += Math.sqrt(i) + Math.max(i, 3) + Math.abs(-i);
  return s;
}
console.log("sqrt", sq(50000));
const realSqrt = Math.sqrt;
Math.sqrt = (x) => x * 2;
console.log("sqrt patched", sq(50000));
Math.sqrt = realSqrt;
console.log("sqrt restored", sq(50000));
