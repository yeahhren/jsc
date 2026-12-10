function keys(o) {
  return Object.keys(o).join(",");
}

function make(i) {
  const o = {};
  o.a = i;
  o.b = i * 2;
  if (i % 3 === 0) o.c = "c" + i;
  if (i % 5 === 0) o.d = [i];
  o.e = i % 7;
  return o;
}

let acc = 0;
let ks = new Map();
for (let i = 0; i < 2000; i++) {
  const o = make(i);
  acc += o.a + o.b + o.e + (o.c ? o.c.length : 0) + (o.d ? o.d[0] : 0);
  const k = keys(o);
  ks.set(k, (ks.get(k) || 0) + 1);
}
console.log("make", acc, [...ks.entries()].map((e) => e.join("=")).join(" "));

function delLast(i) {
  const o = { x: i, y: i + 1, z: i + 2 };
  delete o.z;
  o.w = 5;
  delete o.w;
  o.z = 9;
  return o;
}
let s = 0;
for (let i = 0; i < 500; i++) {
  const o = delLast(i);
  s += o.x + o.y + o.z;
  if (i === 499) console.log("dellast", keys(o), JSON.stringify(o));
}
console.log("dellast sum", s);

function delMid(i) {
  const o = { x: i, y: i + 1, z: i + 2, q: 4 };
  delete o.y;
  o.y = 7;
  o.k = 1;
  return o;
}
s = 0;
for (let i = 0; i < 500; i++) {
  const o = delMid(i);
  s += o.x + o.y + o.z + o.k + o.q;
  if (i === 0) console.log("delmid", keys(o), JSON.stringify(o));
}
console.log("delmid sum", s);

const all = {};
for (let i = 0; i < 300; i++) all["k" + i] = i;
let t = 0;
for (let i = 0; i < 300; i += 7) t += all["k" + i];
for (let i = 0; i < 300; i += 2) delete all["k" + i];
console.log("big", t, Object.keys(all).length, Object.keys(all).slice(0, 5).join(","), Object.keys(all).slice(-3).join(","));
for (let i = 0; i < 300; i += 4) all["k" + i] = -i;
console.log("big2", Object.keys(all).length, Object.keys(all).slice(-4).join(","), all.k296, all.k1, all.k2);

const map = {};
for (let r = 0; r < 20; r++) {
  for (let i = 0; i < 50; i++) map["m" + ((i * 7 + r) % 61)] = r * i;
  for (let i = 0; i < 25; i++) delete map["m" + ((i * 5 + r) % 61)];
}
console.log("churn", Object.keys(map).length, Object.keys(map).join(","));
let ms = 0;
for (const k in map) ms += map[k];
console.log("churn sum", ms);

function shapeSame(n) {
  const out = [];
  for (let i = 0; i < n; i++) out.push(i % 2 ? { p: i, q: "x" } : { p: i, q: "y", r: null });
  return out;
}
const arr = shapeSame(100);
let pq = 0;
for (const o of arr) pq += o.p + o.q.length + (o.r === null ? 1 : 0);
console.log("lits", pq, keys(arr[0]), keys(arr[1]));

const proto = { inherited: 1 };
function F() {
  this.a = 1;
  this.b = 2;
}
F.prototype = proto;
const f1 = new F();
const f2 = new F();
proto.extra = 3;
f2.c = 4;
console.log("proto", f1.inherited, f1.extra, f2.extra, f2.c, keys(f1), keys(f2));
Object.setPrototypeOf(f1, { other: 9 });
console.log("setproto", f1.inherited, f1.other, f2.inherited);
