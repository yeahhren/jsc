function getX(o) {
  return o.x;
}
function setY(o, v) {
  o.y = v;
}
function has(o) {
  return "y" in o;
}

const shapes = [];
for (let i = 0; i < 40; i++) {
  const o = {};
  o["p" + (i % 13)] = i;
  o.x = i;
  shapes.push(o);
}
let s = 0;
for (let r = 0; r < 50; r++) {
  for (const o of shapes) {
    s += getX(o);
    setY(o, r);
    s += has(o) ? 1 : 0;
  }
}
console.log("poly", s, Object.keys(shapes[5]).join(","));

const d = { x: 1, a: 2, b: 3, c: 4 };
delete d.a;
let t = 0;
for (let i = 0; i < 1000; i++) {
  t += getX(d);
  setY(d, i);
}
d.a = 10;
delete d.b;
for (let i = 0; i < 1000; i++) t += getX(d) + d.y;
console.log("dict", t, Object.keys(d).join(","), JSON.stringify(d));

const fan = [];
for (let i = 0; i < 600; i++) {
  const o = { base: 1 };
  o["f" + i] = i;
  o.x = i;
  fan.push(o);
}
let fs = 0;
for (let r = 0; r < 3; r++) for (const o of fan) fs += getX(o) + o.base;
for (const o of fan) setY(o, 1);
for (const o of fan) fs += o.y;
console.log("fan", fs, Object.keys(fan[599]).join(","));

const deep = {};
for (let i = 0; i < 200; i++) deep["d" + i] = i;
deep.x = -1;
let ds = 0;
for (let i = 0; i < 100; i++) ds += getX(deep);
for (let i = 0; i < 200; i += 3) delete deep["d" + i];
for (let i = 0; i < 100; i++) ds += getX(deep);
console.log("deep", ds, Object.keys(deep).length, Object.keys(deep).slice(0, 4).join(","));

function Pt(x, y) {
  this.x = x;
  this.y = y;
}
Pt.prototype.len = function () {
  return this.x * this.x + this.y * this.y;
};
let ps = 0;
const pts = [];
for (let i = 0; i < 300; i++) pts.push(new Pt(i, i + 1));
for (const p of pts) ps += p.len();
Pt.prototype.len = function () {
  return this.x + this.y;
};
for (const p of pts) ps += p.len();
delete Pt.prototype.len;
Object.prototype.len = function () {
  return 1;
};
for (const p of pts) ps += p.len();
delete Object.prototype.len;
console.log("proto", ps, typeof pts[0].len);

const fi = { a: 1, b: 2, c: 3, d: 4 };
const seen = [];
for (const k in fi) {
  seen.push(k);
  if (k === "b") delete fi.c;
  if (k === "a") fi.e = 5;
}
console.log("forin", seen.join(","), Object.keys(fi).join(","));

const fl = { q: 1, w: 2, e: 3 };
delete fl.w;
fl.w = 7;
const copies = [];
for (let i = 0; i < 100; i++) copies.push({ ...fl, n: i });
let cs = 0;
for (const c of copies) cs += c.q + c.w + c.e + c.n;
console.log("copies", cs, Object.keys(copies[3]).join(","));

const arr = [1, 2, 3];
arr.extra = 1;
delete arr.extra;
arr.push(4);
console.log("arr", arr.length, arr.join(","), Object.keys(arr).join(","));

const re = /a(b)?/g;
re.custom = 1;
const m = re.exec("xab");
delete m.groups;
console.log("re", m.index, m[1], Object.keys(m).join(","), re.custom);

const big = {};
for (let i = 0; i < 140; i++) big["b" + i] = i;
let bs = 0;
for (const k in big) bs += big[k];
console.log("big", bs, Object.keys(big).length, big.b139, big.b0);
