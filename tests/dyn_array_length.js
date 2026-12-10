"use strict";
const out = [];
const show = (a) => JSON.stringify(a) + " " + a.length + " " + Object.keys(a).join(",");
const log = (...a) => out.push(a.map(String).join(" "));
const kinds = {
  int: () => [1, 2, 3, 4, 5],
  dbl: () => [1.5, NaN, -0, 2.5],
  bool: () => [true, false, true],
  val: () => ["a", { b: 1 }, null, "z"],
  holey: () => [1, , 3, , 5],
  trailing: () => { const a = [1, 2]; a.length = 6; return a; },
  empty: () => [],
};
for (const [k, mk] of Object.entries(kinds)) {
  for (const n of [0, 1, 2, 3, 4, 7, -0, 2.0, "3", { valueOf: () => 1 }]) {
    const a = mk();
    a.length = n;
    log(k, typeof n === "object" ? "obj" : JSON.stringify(n), show(a));
  }
}
for (const bad of [-1, 1.5, 2 ** 32, NaN, "x", Infinity]) {
  const a = [1, 2, 3];
  try { a.length = bad; log("bad", bad, "no throw", show(a)); } catch (e) { log("bad", bad, e.constructor.name, show(a)); }
}
const fz = Object.freeze([1, 2, 3]);
try { fz.length = 0; log("frozen", "no throw"); } catch (e) { log("frozen", e.constructor.name, show(fz)); }
const ro = [1, 2, 3];
Object.defineProperty(ro, "length", { writable: false });
try { ro.length = 1; log("ro", "no throw"); } catch (e) { log("ro", e.constructor.name, show(ro)); }
log("ro-sloppy", Reflect.set(ro, "length", 0), show(ro));
const sealed = Object.seal([1, 2, 3]);
try { sealed.length = 1; log("sealed", "no throw", show(sealed)); } catch (e) { log("sealed", e.constructor.name, show(sealed)); }
const nc = [1, 2, 3, 4];
Object.defineProperty(nc, 2, { value: 9, configurable: false });
try { nc.length = 0; log("nonconfig", "no throw"); } catch (e) { log("nonconfig", e.constructor.name, show(nc)); }
const sp = [1, 2];
sp[100000] = 3;
sp.length = 50;
log("sparse", sp.length, sp[1], sp[100000], Object.keys(sp).join(","));
const acc = [1, 2, 3];
Object.defineProperty(acc, 1, { get() { return 7; }, configurable: true });
acc.length = 1;
log("accessor", show(acc));
class Sub extends Array {}
const s = Sub.from([1, 2, 3]);
s.length = 1;
log("sub", s instanceof Sub, show(s));
const ne = Object.preventExtensions([1, 2, 3]);
ne.length = 1;
log("nonext", show(ne));
try { ne.length = 5; log("nonext-grow", show(ne)); } catch (e) { log("nonext-grow", e.constructor.name); }
Array.prototype[1] = "P";
const pa = [0, 1, 2];
pa.length = 1;
log("proto", pa[1], pa.length, show(pa));
delete Array.prototype[1];
const named = [1, 2, 3];
named.foo = "bar";
named.length = 1;
log("named", show(named), named.foo);
log("reflect", Reflect.set([1, 2], "length", 0), Reflect.defineProperty([1, 2, 3], "length", { value: 1 }));
const dp = [1, 2, 3, 4];
Object.defineProperty(dp, "length", { value: 2, writable: false });
log("define", show(dp), Object.getOwnPropertyDescriptor(dp, "length").writable);
const poly = [[1, 2, 3], { length: 5 }, [4, 5], new Sub(1, 2, 3)];
for (let r = 0; r < 300; r++) {
  for (const p of poly) {
    p.length = r % 3;
    if (Array.isArray(p)) p.push(r, r + 1);
  }
}
log("poly", poly.map((p) => JSON.stringify(p)).join(" "));
const objs = [];
let total = 0;
for (let r = 0; r < 20000; r++) {
  for (let i = 0; i < 8; i++) objs.push({ r, i, s: "v" + i });
  total += objs.length;
  objs.length = r % 5;
  total += objs.length;
}
log("hot", total, objs.length, objs.map((o) => o.i).join(","));
const nums = [];
for (let r = 0; r < 20000; r++) {
  nums.push(r, r * 0.5, r);
  nums.length = 1;
}
log("nums", show(nums));
const grow = [1, 2];
grow.length = 4;
grow.push(9);
log("grow", show(grow), 2 in grow);
console.log(out.join("\n"));
