const out = [];
const log = (...a) => out.push(a.map(x => typeof x === "string" ? x : JSON.stringify(x)).join(" "));
const dump = m => JSON.stringify([...m]);

log(dump(new Map([[1, "a"], [1.0, "b"], [-0, "z"], [0, "y"], [NaN, 1], [0 / 0, 2], ["1", "s"]])));
const holes = [[1, 2], [3], , [4, , 6]];
try { new Map(holes); } catch (e) { log("holes", e.constructor.name); }
log(dump(new Map([[1, 2], [3], [4, , 6]])));
Array.prototype[1] = "proto";
log(dump(new Map([[7], [8, 9]])));
delete Array.prototype[1];
const sparse = [];
sparse[100000] = 1;
sparse[0] = "k";
log(dump(new Map([sparse])));
const withGetter = [0, 0];
Object.defineProperty(withGetter, 1, { get() { log("getter"); return "g"; } });
log(dump(new Map([withGetter])));
log(dump(new Map([{ 0: "o", 1: "p", length: 2 }, new String("xy")])));
try { new Map([1]); } catch (e) { log(e.constructor.name); }

class LogMap extends Map {
  set(k, v) { log("LogMap.set", k); return super.set(k, v); }
}
log(dump(new LogMap([[1, 2], [3, 4]])));
const savedSet = Map.prototype.set;
Map.prototype.set = function (k, v) { log("patched set", k); return savedSet.call(this, k, v); };
log(dump(new Map([["p", 1]])));
Map.prototype.set = savedSet;

const src = new Map([[1, "one"], [2, "two"], [3, "three"], [{ o: 1 }, "obj"]]);
src.delete(2);
const copy = new Map(src);
src.set(4, "four");
log(dump(copy), copy.size, dump(src));
copy.set(5, "five");
log(copy.has(5), src.has(5), copy.get(1), [...copy.keys()].length);
const own = new Map([[1, 1]]);
own[Symbol.iterator] = function* () { yield ["own", 1]; };
log(dump(new Map(own)));
const savedEntries = Map.prototype[Symbol.iterator];
Map.prototype[Symbol.iterator] = function* () { yield ["patched-iter", 1]; };
log(dump(new Map(src)));
Map.prototype[Symbol.iterator] = savedEntries;
const mip = Object.getPrototypeOf(new Map().entries());
const savedNext = mip.next;
mip.next = function () { const r = savedNext.call(this); if (!r.done) log("next", r.value[0]); return r; };
log(dump(new Map(new Map([["n", 1]]))));
mip.next = savedNext;
class SubMap extends Map {}
const sub = new SubMap([[9, 9]]);
log(dump(new Map(sub)), new Map(sub) instanceof SubMap);

log(JSON.stringify([...new Set([1, 1.0, -0, 0, NaN, NaN, "1", 2, 2])]));
const ss = new Set([3, 1, 2]);
ss.delete(1);
const sc = new Set(ss);
ss.add(9);
log(JSON.stringify([...sc]), sc.size, sc.has(9));
class LogSet extends Set {
  add(v) { log("LogSet.add", v); return super.add(v); }
}
log(JSON.stringify([...new LogSet([5, 6])]));
const sip = Object.getPrototypeOf(new Set().values());
const savedSNext = sip.next;
sip.next = function () { const r = savedSNext.call(this); if (!r.done) log("snext", r.value); return r; };
log(JSON.stringify([...new Set(new Set(["q"]))]));
sip.next = savedSNext;
log(JSON.stringify([...new Set("hello")]), JSON.stringify([...new Set(new Map([[1, 2]]))]));

const big = new Map();
for (let i = 0; i < 20000; i++) big.set(i, { i });
let junk = [];
for (let r = 0; r < 30; r++) {
  for (let i = 0; i < 20000; i += 3) big.set(i, { i: i + r, pad: [r, i] });
  for (let j = 0; j < 2000; j++) junk.push({ j, s: "x" + j });
  if (junk.length > 20000) junk = [];
  big.set(20000 + r, { i: -r });
}
let sum = 0;
for (const [k, v] of big) sum += v.i + (v.pad ? v.pad[0] : 0);
const bigSet = new Set();
for (let i = 0; i < 30000; i++) bigSet.add({ i });
for (let r = 0; r < 20; r++) { for (let j = 0; j < 3000; j++) junk.push([j]); bigSet.add({ i: -1 - r }); }
let s2 = 0;
for (const v of bigSet) s2 += v.i;
const bigCopy = new Map(big);
for (let j = 0; j < 30000; j++) junk.push({ j });
let s3 = 0;
for (const v of bigCopy.values()) s3 += v.i;
log("big", big.size, sum, bigSet.size, s2, bigCopy.size, s3);

const del = new Map();
for (let i = 0; i < 100; i++) del.set("k" + i, i);
const it = del.entries();
it.next();
for (let i = 0; i < 90; i++) del.delete("k" + i);
for (let i = 0; i < 50; i++) del.set("n" + i, { i });
for (let j = 0; j < 20000; j++) junk.push({ j });
let walked = 0;
for (const [k, v] of it) walked += typeof v === "object" ? v.i : v;
log("del", del.size, walked);

console.log(out.join("\n"));
