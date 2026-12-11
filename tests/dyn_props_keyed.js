function rw(objs, keys, iters, hook) {
  let s = 0;
  for (let i = 0; i < iters; i++) {
    if (hook) hook(i);
    const t = objs[i % objs.length];
    const k = keys[i & 3];
    const v = t[k];
    s += typeof v === "number" ? v : v === undefined ? 1000 : 7;
    t[k] = (typeof v === "number" ? v : 0) + 1;
  }
  return s;
}

const mk = () => [{ alpha: 1, beta: 2, gamma: 3, delta: 4 }, { gamma: 30, alpha: 10, zeta: 7, beta: 20, delta: 40 }, { delta: 0, alpha: 0, beta: 0, gamma: 0, q: 1 }];
const keys = ["alpha", "beta", "gamma", "delta"];

let o = mk();
console.log(rw(o, keys, 6000), JSON.stringify(o));

o = mk();
console.log(rw(o, keys, 6000, (i) => {
  if (i === 2000) Object.defineProperty(o[0], "beta", { writable: false });
  if (i === 3000) Object.defineProperty(o[1], "gamma", { get() { return "g"; }, set(v) { this.gset = v; }, configurable: true });
  if (i === 4000) delete o[2].alpha;
  if (i === 4500) o[2].alpha = 5;
  if (i === 5000) Object.freeze(o[1]);
}), JSON.stringify(o));

o = mk();
const runtimeKeys = ["al" + "pha", ["b", "e", "t", "a"].join(""), "gam".concat("ma"), String.fromCharCode(100, 101, 108, 116, 97)];
console.log(rw(o, runtimeKeys, 6000), JSON.stringify(o));

const proto = { alpha: 100, beta: 200 };
const kids = [Object.create(proto), Object.create(proto)];
kids[0].gamma = 1;
kids[1].delta = 2;
console.log(rw(kids, keys, 4000), JSON.stringify(kids), JSON.stringify(proto));

const arrs = [[1, 2, 3], [4, 5]];
arrs[0].alpha = 1;
arrs[1].beta = 2;
let al = 0;
for (let i = 0; i < 3000; i++) {
  const a = arrs[i & 1];
  al += a["length"] + (a[keys[i & 1]] || 0);
  a[keys[i & 1]] = i;
}
console.log(al, arrs[0].length, arrs[1].length, arrs[0].alpha, arrs[1].beta);

const strictSet = (function () {
  "use strict";
  return function (t, k, v) { t[k] = v; };
})();
const frozen = Object.freeze({ alpha: 1, beta: 2 });
const live = { alpha: 1, beta: 2 };
let errs = 0;
for (let i = 0; i < 2000; i++) {
  try {
    strictSet(i & 1 ? frozen : live, keys[i & 1], i);
  } catch (e) {
    if (e instanceof TypeError) errs++;
  }
}
console.log(errs, JSON.stringify(frozen), JSON.stringify(live));

const watched = { alpha: 1, beta: 2, gamma: 3, delta: 4 };
let wv = [];
for (let i = 0; i < 3000; i++) {
  if (i === 1500) Object.defineProperty(watched, "alpha", { set(v) { wv.push("set" + v); }, get() { return -1; }, configurable: true });
  const k = keys[i & 3];
  watched[k] = watched[k] + 1;
}
console.log(wv.length, wv[0], JSON.stringify(watched));

const mixed = [{ a: 1, b: 2 }, { b: 3, a: 4 }, Object.create(null), new Proxy({ a: 9, b: 9 }, { get: (t, k) => (k === "a" ? 50 : t[k]), set(t, k, v) { t[k] = v * 2; return true; } })];
mixed[2].a = 6;
mixed[2].b = 7;
let mx = 0;
for (let i = 0; i < 4000; i++) {
  const t = mixed[i & 3];
  const k = i & 4 ? "a" : "b";
  mx += t[k];
  t[k] = (t[k] % 1000) + 1;
}
console.log(mx, JSON.stringify(mixed.slice(0, 3)));
