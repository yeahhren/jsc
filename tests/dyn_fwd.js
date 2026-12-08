function alias(a, b, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const t = a.x + b.x;
    a.x = t * 0.5 + 1;
    s += b.x + a.x;
    b.x = s * 0.25;
    s += a.x;
  }
  return s;
}
const o = { x: 1 };
const q = { x: 2 };
let r1 = 0;
for (let i = 0; i < 300; i++) r1 += alias(o, o, 5) + alias(o, q, 5);
console.log(r1.toFixed(6), o.x.toFixed(6), q.x.toFixed(6));

function frozen(p, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    p.x += 1;
    s += p.x;
  }
  return s;
}
const f = Object.freeze({ x: 3 });
let r2 = 0;
for (let i = 0; i < 300; i++) r2 += frozen({ x: i }, 4);
for (let i = 0; i < 5; i++) r2 += frozen(f, 4);
console.log(r2, f.x);

function mixed(p, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    s += typeof p.x === "number" ? p.x : 7;
    p.x = i % 2 ? "s" : i;
    s += typeof p.x === "string" ? 100 : p.x;
  }
  return s;
}
let r3 = 0;
for (let i = 0; i < 300; i++) r3 += mixed({ x: 1 }, 6);
console.log(r3);

function mathy(v, n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += Math.sqrt(v + i) + Math.abs(i - 3);
  return s;
}
let r4 = 0;
for (let i = 0; i < 400; i++) r4 += mathy(i, 8);
const orig = Math.sqrt;
Math.sqrt = (x) => -x;
for (let i = 0; i < 10; i++) r4 += mathy(i, 8);
Math.sqrt = orig;
for (let i = 0; i < 10; i++) r4 += mathy(i, 8);
console.log(r4.toFixed(6));

function tdz(flag) {
  let s = 0;
  for (let i = 0; i < 3; i++) {
    if (flag && i == 2) s += y;
    let y = i + 1;
    s += y;
  }
  return s;
}
let r5 = 0;
for (let i = 0; i < 400; i++) r5 += tdz(false);
let err = "none";
try { tdz(true); } catch (e) { err = e.constructor.name; }
console.log(r5, err);

function getter(p, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    s += p.x;
    s += p.y;
    s += p.x;
  }
  return s;
}
let cnt = 0;
const g = { x: 1, get y() { cnt++; this.x += 1; return 10; } };
const h = { x: 1, y: 10 };
let r6 = 0;
for (let i = 0; i < 400; i++) r6 += getter(h, 3);
r6 += getter(g, 3);
console.log(r6, cnt, g.x);
