function sum(a) {
  let s = 0;
  for (let i = 0; i < a.length; i++) s += a[i];
  return s;
}

const nums = [];
for (let i = 0; i < 20000; i++) nums.push(i);
for (let r = 0; r < 5; r++) console.log("sum", sum(nums));
const mixed = nums.slice();
mixed[15000] = "x";
console.log("sum str", sum(mixed).length);
const holes = nums.slice();
delete holes[100];
console.log("sum hole", sum(holes));
const dbl = nums.map((x) => x + 0.5);
console.log("sum dbl", sum(dbl));

function grow(n) {
  let x = 1;
  for (let i = 0; i < n; i++) x = (x * 3 + i) | 0;
  let y = 2147483600;
  for (let i = 0; i < n; i++) y = y + 1;
  return [x, y];
}
for (let r = 0; r < 4; r++) console.log("grow", grow(30000).join(" "));

function negz(n) {
  let out = 0;
  for (let i = 0; i < n; i++) {
    const z = (i % 7 === 3) ? -0 : 0;
    const q = z * -1;
    out += 1 / (q - 0) > 0 ? 1 : 0;
  }
  return out;
}
console.log("negz", negz(40000), Object.is(-0 * 1, -0));

function field(objs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const o = objs[i % objs.length];
    s += o.v * 2;
  }
  return s;
}
const fs = [{ v: 1 }, { v: 2 }, { v: 3 }];
for (let r = 0; r < 3; r++) console.log("field", field(fs, 30000));
fs[1].v = "7";
console.log("field str", field(fs, 30000));
fs[2] = { w: 0, v: 4 };
console.log("field shape", field(fs, 30000));
fs[0] = { get v() { return 10; } };
console.log("field getter", field(fs, 30000));

function typeflip(n) {
  let acc = 0;
  let v = 1;
  for (let i = 0; i < n; i++) {
    if (i === n >> 1) v = "s";
    acc = acc + v;
    if (typeof acc === "string") acc = acc.length;
  }
  return acc;
}
console.log("typeflip", typeflip(60000));

function divs(n) {
  let s = 0;
  for (let i = 1; i < n; i++) s += (i % 5) / (i % 3) + Math.sqrt(i) % 2;
  return s;
}
console.log("divs", divs(50000));
