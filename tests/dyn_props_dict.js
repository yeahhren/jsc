const names = [];
for (let i = 0; i < 200; i++) names.push("k" + i);
const big = {};
for (const k of names) big[k] = k.length;

function sumGet(o, keys, n) {
  let s = 0;
  for (let r = 0; r < n; r++) {
    const k = keys[r % keys.length];
    const v = o[k];
    if (v !== undefined) s += typeof v === "number" ? v : 1;
  }
  return s;
}

function countHas(o, keys, n) {
  let a = 0, b = 0, c = 0;
  for (let r = 0; r < n; r++) {
    const k = keys[r % keys.length];
    if (k in o) a++;
    if (o.hasOwnProperty(k)) b++;
    if (Object.prototype.hasOwnProperty.call(o, k)) c++;
  }
  return [a, b, c];
}

const probe = names.concat(["toString", "valueOf", "missing", "constructor", "__proto__"]);
console.log(sumGet(big, probe, 4000), countHas(big, probe, 4000));
console.log(typeof big.toString, big.toString === Object.prototype.toString, big.missing);

delete big.k10;
delete big.k11;
console.log(countHas(big, ["k10", "k11", "k12"], 3000));
big.k10 = "back";
console.log(big.k10, Object.keys(big).slice(-3), Object.keys(big).length);

const protoAcc = { get viaProto() { return this.tag + "!"; } };
const dictWithProto = Object.create(protoAcc);
for (let i = 0; i < 150; i++) dictWithProto["p" + i] = i;
dictWithProto.tag = "self";
let acc = "";
for (let i = 0; i < 2000; i++) {
  if (i === 1000) Object.defineProperty(protoAcc, "viaProto", { get() { return "changed:" + this.tag; }, configurable: true });
  if (i === 1500) dictWithProto.viaProto = "own";
  if (i % 250 === 0) acc += dictWithProto.viaProto + ";";
}
console.log(acc);

const shadow = Object.create({ inherited: 1 });
for (let i = 0; i < 140; i++) shadow["s" + i] = i;
let seen = [];
for (let i = 0; i < 1200; i++) {
  if (i === 400) shadow.inherited = 2;
  if (i === 800) delete shadow.inherited;
  if (i % 200 === 0) seen.push(shadow.inherited, "inherited" in shadow, shadow.hasOwnProperty("inherited"));
}
console.log(seen.join(","));

const nul = Object.create(null);
for (let i = 0; i < 140; i++) nul["n" + i] = i;
let nsum = 0;
for (let i = 0; i < 2000; i++) {
  nsum += nul["n" + (i % 150)] === undefined ? 1000 : nul["n" + (i % 150)];
  if ("toString" in nul) nsum = -1;
}
console.log(nsum, Object.prototype.hasOwnProperty.call(nul, "n3"), Object.prototype.hasOwnProperty.call(nul, "zz"));

const ro = {};
for (let i = 0; i < 140; i++) ro["r" + i] = i;
Object.defineProperty(ro, "fixed", { value: 7, writable: false, enumerable: false, configurable: false });
for (let i = 0; i < 1000; i++) ro.fixed = i;
console.log(ro.fixed, Object.keys(ro).includes("fixed"), "fixed" in ro, ro.hasOwnProperty("fixed"));
Object.defineProperty(ro, "flip", { value: 1, writable: true, configurable: true });
let flips = [];
for (let i = 0; i < 1500; i++) {
  if (i === 500) Object.defineProperty(ro, "flip", { get() { return "acc"; }, configurable: true });
  if (i === 1000) Object.defineProperty(ro, "flip", { value: "data", writable: true, configurable: true });
  if (i % 250 === 0) flips.push(ro.flip, ro["fl" + "ip"]);
}
console.log(flips.join(","));

const sym = Symbol("s");
const withSym = {};
for (let i = 0; i < 140; i++) withSym["y" + i] = i;
withSym[sym] = "symv";
let syms = 0;
for (let i = 0; i < 1000; i++) if (withSym[sym] === "symv" && sym in withSym && withSym.hasOwnProperty(sym)) syms++;
console.log(syms, Object.getOwnPropertySymbols(withSym).length);

const order = {};
for (let i = 0; i < 135; i++) order["o" + i] = i;
order[5] = "five";
order[1] = "one";
order.last = 1;
delete order.o3;
order.o3 = "re";
const ks = Object.keys(order);
console.log(ks.slice(0, 4).join(","), ks.slice(-3).join(","));
const fi = [];
for (const k in order) fi.push(k);
console.log(fi.length, fi[0], fi[2], fi[fi.length - 1]);

const proxied = new Proxy(big, {
  get(t, k, r) { return k === "k1" ? "trapped" : Reflect.get(t, k, r); },
  has(t, k) { return k === "ghost" || Reflect.has(t, k); },
  getOwnPropertyDescriptor(t, k) { return k === "ghost" ? { value: 1, configurable: true, enumerable: true } : Reflect.getOwnPropertyDescriptor(t, k); },
});
let px = [];
for (let i = 0; i < 1000; i++) {
  if (i % 200 === 0) px.push(proxied.k1, proxied.k2, "ghost" in proxied, Object.prototype.hasOwnProperty.call(proxied, "ghost"), proxied.hasOwnProperty("k3"));
}
console.log(px.join(","));

const viaProxyProto = Object.create(new Proxy({}, { get(t, k, r) { return typeof k === "string" ? "pp:" + k : undefined; }, has(t, k) { return k === "yes"; } }));
for (let i = 0; i < 140; i++) viaProxyProto["v" + i] = i;
let vp = [];
for (let i = 0; i < 1000; i++) if (i % 250 === 0) vp.push(viaProxyProto.v1, viaProxyProto.other, "yes" in viaProxyProto, "no" in viaProxyProto);
console.log(vp.join(","));
