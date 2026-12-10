"use strict";

const header = "ts,ip,method,path,status,bytes".split(",");
const cells = "t0,10.0.0.1,GET,/x,200,5".split(",");
let acc = 0;
let last;
for (let r = 0; r < 3000; r++) {
  const rec = {};
  for (let i = 0; i < header.length; i++) rec[header[i]] = cells[i] + (r % 3);
  rec.status = +rec.status;
  acc += rec.status + rec.path.length;
  last = rec;
}
console.log("records", acc, Object.keys(last).join(","), JSON.stringify(last));

const proto = {};
let hits = 0;
Object.defineProperty(proto, "watched", { set(v) { hits += v; }, get() { return "g"; }, configurable: true });
Object.defineProperty(proto, "ro", { value: 1, writable: false, configurable: true });
const keys = ["a", "watched", "b", "ro", "c"];
let errs = 0;
for (let r = 0; r < 200; r++) {
  const o = Object.create(proto);
  for (const k of keys) {
    try {
      o[k] = r;
    } catch (e) {
      errs++;
    }
  }
  if (r === 199) console.log("proto", Object.keys(o).join(","), o.watched, o.ro, hits, errs);
}
delete proto.watched;
const late = Object.create(proto);
late[keys[1]] = 5;
console.log("late", Object.keys(late).join(","), late.watched, hits);

const fz = Object.freeze({ a: 1 });
try {
  fz[keys[0]] = 2;
} catch (e) {
  console.log("frozen", e.constructor.name, fz.a);
}

const dict = { a: 1, b: 2, c: 3, d: 4 };
delete dict.b;
const dk = ["a", "c", "d", "e", "f"];
let ds = 0;
for (let r = 0; r < 500; r++) {
  for (const k of dk) {
    dict[k] = (dict[k] || 0) + 1;
    ds += dict[k];
  }
  if (r % 50 === 0) delete dict[dk[r % 5]];
}
console.log("dict", ds, Object.keys(dict).join(","), JSON.stringify(dict));

const dp = Object.create({ set z(v) { this.zz = v * 2; } });
dp.q = 1;
dp.w = 2;
delete dp.q;
const zk = "z";
dp[zk] = 21;
console.log("dictproto", Object.keys(dp).join(","), dp.zz, dp.z);

const nk = {};
for (let i = 0; i < 20; i++) nk[String(i % 7)] = i;
nk["01"] = 1;
console.log("numkeys", Object.keys(nk).join(","), nk[3], nk["01"]);

const ns = Object.preventExtensions({ a: 1, b: 2, c: 3 });
delete ns.b;
try {
  ns[dk[4]] = 1;
} catch (e) {
  console.log("nonext", e.constructor.name, Object.keys(ns).join(","));
}
const gk = { get x() { return 7; } };
const read = ["x", "y"].map((k) => gk[k]);
console.log("getter", read.join(","));
