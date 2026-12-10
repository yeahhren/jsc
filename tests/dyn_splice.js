const out = [];
const show = (a) => JSON.stringify(a) + " " + a.length + " " + Object.keys(a).join(",") + " " + (0 in a) + "/" + (a.length - 1 in a);
const run = (name, mk, ...args) => {
  const a = mk();
  let r;
  try {
    r = a.splice(...args);
    out.push(name + " r=" + show(r) + " a=" + show(a));
  } catch (e) {
    out.push(name + " threw " + e.constructor.name + " a=" + show(a));
  }
};
const makers = {
  int: () => [1, 2, 3, 4, 5],
  dbl: () => [1.5, NaN, -0, 2.5, 3.5],
  bool: () => [true, false, true, false],
  val: () => ["a", { b: 1 }, null, undefined, 2n === 2n],
  holey: () => [1, , 3, , 5],
  holeyDbl: () => [1.5, , 2.5, , 3.5],
  trailing: () => { const a = [1, 2]; a.length = 6; return a; },
  empty: () => [],
  sized: () => new Array(4),
};
const argsets = [
  [],
  [0],
  [2],
  [-2],
  [1, 2],
  [1, 0, "x"],
  [1, 0, 9, 8, 7],
  [1, 3, 7],
  [0, 100],
  [100, 1, "z"],
  [-100, 2],
  [2, -1, "q"],
  [1, 1, 1.5],
  [1, 2, true, false],
  [0, 0, NaN, -0],
  [3, 1, undefined],
  ["1", "2", "s"],
  [1.7, 1.2],
  [NaN, 1],
  [Infinity, 0, 4],
  [2, Infinity],
  [undefined, undefined],
];
for (const [k, mk] of Object.entries(makers)) for (const args of argsets) run(k + JSON.stringify(args), mk, ...args);
run("frozen", () => Object.freeze([1, 2, 3]), 1, 1);
run("frozen0", () => Object.freeze([1, 2, 3]), 1, 0);
run("sealed", () => Object.seal([1, 2, 3]), 1, 1, "x");
run("sealed-same", () => Object.seal([1, 2, 3]), 1, 1);
run("nonext", () => Object.preventExtensions([1, 2, 3]), 1, 0, "x");
run("nonext-del", () => Object.preventExtensions([1, 2, 3]), 0, 1);
run("ro-length", () => { const a = [1, 2, 3]; Object.defineProperty(a, "length", { writable: false }); return a; }, 1, 1);
run("ro-elem", () => { const a = [1, 2, 3]; Object.defineProperty(a, 2, { value: 3, writable: false }); return a; }, 0, 1);
run("accessor", () => { const a = [1, 2, 3, 4]; Object.defineProperty(a, 2, { get() { return "G"; }, configurable: true }); return a; }, 0, 1, "n");
run("sparse", () => { const a = [1, 2]; a[50000] = 3; return a; }, 1, 1, "s");
Array.prototype[3] = "P";
run("proto-holes", () => [0, 1, 2, , 4], 1, 1);
run("proto-short", () => [0, 1, 2], 0, 0, "x");
delete Array.prototype[3];
class MyArr extends Array {}
const ma = MyArr.from([1, 2, 3, 4]);
const mr = ma.splice(1, 2);
out.push("species " + (mr instanceof MyArr) + " " + show(mr) + " " + show(ma));
const sp = [1, 2, 3, 4];
sp.constructor = { [Symbol.species]: function (n) { return { length: 0, n }; } };
const sr = sp.splice(1, 2, "z");
out.push("custom-species " + JSON.stringify(sr) + " " + show(sp));
const sp2 = [1, 2, 3, 4];
sp2.constructor = { [Symbol.species]: function () { return sp2; } };
try { out.push("self-species " + JSON.stringify(sp2.splice(1, 2))); } catch (e) { out.push("self-species threw " + e.constructor.name); }
out.push("self-species-a " + show(sp2));
const like = { length: 4, 0: "a", 1: "b", 3: "d" };
const lr = Array.prototype.splice.call(like, 1, 2, "X", "Y", "Z");
out.push("like " + JSON.stringify(lr) + " " + JSON.stringify(like));
const reads = [];
const px = new Proxy([1, 2, 3, 4], { set(t, k, v, r) { reads.push("set:" + String(k)); return Reflect.set(t, k, v, r); }, deleteProperty(t, k) { reads.push("del:" + String(k)); return Reflect.deleteProperty(t, k); } });
const pr = px.splice(1, 1, "a", "b");
out.push("proxy " + JSON.stringify(pr) + " " + JSON.stringify(px) + " " + reads.join("|"));
const startObj = { valueOf() { arr.length = 2; return 1; } };
const arr = [1, 2, 3, 4, 5];
const rr = arr.splice(startObj, 1, "w");
out.push("shrink-in-start " + show(rr) + " " + show(arr));
const big = Array.from({ length: 5000 }, (_, i) => i);
let acc = 0;
for (let i = 0; i < 2000; i++) {
  const r = big.splice(i % 100, 3);
  big.splice(i % 50, 0, r[0], r[1], r[2]);
  acc += big[i % 100] + big.length;
}
out.push("hot " + acc + " " + big.length + " " + big.slice(0, 10).join(","));
const objs = [];
for (let i = 0; i < 300; i++) objs.push({ i });
for (let i = 0; i < 300; i++) {
  const j = objs.indexOf(objs[(i * 7) % objs.length]);
  const [x] = objs.splice(j, 1);
  objs.splice((i * 13) % (objs.length + 1), 0, x);
}
out.push("objs " + objs.length + " " + objs.slice(0, 8).map((o) => o.i).join(","));
const u = [1, 2, 3];
out.push("unshift " + u.unshift(7, 8) + " " + show(u) + " " + u.unshift() + " " + [].unshift(1.5));
const uh = [1, , 3];
uh.unshift("h");
out.push("unshift-holey " + show(uh));
const uf = Object.freeze([1]);
try { uf.unshift(0); } catch (e) { out.push("unshift-frozen " + e.constructor.name + " " + show(uf)); }
const ut = [1];
ut.length = 3;
ut.unshift(0);
out.push("unshift-trailing " + show(ut));
Array.prototype[1] = "Q";
const upa = [0, , 2];
upa.unshift("u");
out.push("unshift-proto " + show(upa) + " " + Object.keys(upa).join(","));
delete Array.prototype[1];
const gc = [];
for (let i = 0; i < 20000; i++) {
  const t = [{ i }, { i: i + 1 }];
  t.splice(1, 0, { i: -i });
  gc.push(t.splice(0, 2));
  if (gc.length > 100) gc.splice(0, 50);
}
out.push("gc " + gc.length + " " + gc[gc.length - 1].map((o) => o.i).join(","));
console.log(out.join("\n"));
