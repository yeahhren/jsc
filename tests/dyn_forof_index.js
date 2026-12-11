const out = [];
const log = (...a) => out.push(a.map(x => typeof x === "string" ? x : JSON.stringify(x)).join(" "));

function collect(a) {
  let r = "";
  for (const x of a) r += (Object.is(x, -0) ? "-0" : x === undefined ? "u" : typeof x === "object" && x !== null ? JSON.stringify(x) : String(x)) + "|";
  return r;
}

function sum(a) {
  let s = 0;
  for (const x of a) s += x;
  return s;
}

const ints = Array.from({ length: 1000 }, (_, i) => i);
const dbls = ints.map(i => i + 0.5);
const strs = ["a", "b", "c"];
const objs = [{ k: 1 }, { k: 2 }];
const bools = [true, false, true];
const mixed = [1, "two", 3.5, null, undefined, { x: 1 }, [2], -0, NaN];
let total = 0;
for (let r = 0; r < 300; r++) total += sum(ints) + sum(dbls);
log("sums", total, collect(strs), collect(objs), collect(bools), collect(mixed), collect([-0]));

const holes = [1, , 3, , 5];
log("holes", collect(holes));
Object.defineProperty(Array.prototype, 1, { get() { return "proto1"; }, configurable: true });
log("proto getter", collect(holes), collect([9, , 9]));
delete Array.prototype[1];
const longer = [1, 2];
longer.length = 5;
log("longer", collect(longer));
const sparse = [];
sparse[3] = "s";
sparse[10] = "t";
log("sparse", collect(sparse));

const grow = [1, 2, 3];
const seen = [];
for (const x of grow) {
  seen.push(x);
  if (x < 6) grow.push(x + 3);
}
log("grow", seen);
const shrink = [1, 2, 3, 4, 5, 6];
const seen2 = [];
for (const x of shrink) {
  seen2.push(x);
  if (x === 2) shrink.length = 3;
  if (x === 3) shrink.pop();
}
log("shrink", seen2);
const swap = [1, 2, 3, 4];
const seen3 = [];
for (const x of swap) {
  seen3.push(x);
  if (x === 1) { swap[1] = "two"; swap[2] = 3.25; swap.splice(3, 1, true, false); }
}
log("swap", seen3);
const kinds = [1, 2, 3];
const seen4 = [];
for (const x of kinds) {
  seen4.push(x);
  if (x === 1) kinds[2] = "str";
}
log("kinds", seen4);

let breaks = 0;
for (const x of ints) { if (x === 5) break; breaks += x; }
log("break", breaks);
function early(a) { for (const x of a) if (x === 3) return x * 10; return -1; }
log("return", early(ints), early([]));
try { for (const x of ints) if (x === 7) throw new Error("boom" + x); } catch (e) { log("throw", e.message); }

const aip = Object.getPrototypeOf([][Symbol.iterator]());
aip.return = function () { log("return called"); return {}; };
for (const x of [1, 2, 3]) if (x === 2) break;
try { for (const x of [1, 2]) throw 1; } catch (e) { log("caught", e); }
for (const x of [1, 2]) {}
delete aip.return;
for (const x of [1, 2, 3]) {
  if (x === 1) aip.return = function () { log("late return"); return {}; };
  if (x === 2) break;
}
delete aip.return;
Object.prototype.return = function () { log("object return"); return {}; };
for (const x of [1]) break;
delete Object.prototype.return;

const savedNext = aip.next;
const seen5 = [];
for (const x of [1, 2, 3]) {
  seen5.push(x);
  if (x === 1) aip.next = function () { return { done: true }; };
}
aip.next = savedNext;
log("next patched mid-loop", seen5);
aip.next = function () { const r = savedNext.call(this); if (!r.done) r.value = r.value * 100; return r; };
log("next patched", collect([1, 2]));
aip.next = savedNext;
const savedIter = Array.prototype[Symbol.iterator];
Array.prototype[Symbol.iterator] = function* () { yield "patched"; };
log("iter patched", collect([1, 2]));
Array.prototype[Symbol.iterator] = savedIter;
const own = [1, 2];
own[Symbol.iterator] = function* () { yield "own"; };
log("own", collect(own), collect([1, 2]));
class Sub extends Array {}
const sub = Sub.from([4, 5]);
log("sub", collect(sub));
Sub.prototype[Symbol.iterator] = function* () { yield "sub"; };
log("sub patched", collect(sub));
log("typed", collect(new Int32Array([7, 8])), collect("hé"), collect(new Set([1, 1, 2])));
log("args", (function () { return collect(arguments); })(3, 4));

function* gen(a) { for (const x of a) yield x * 2; }
log("gen", [...gen([1, 2, 3])]);
const g = gen(ints);
g.next();
g.next();
log("gen return", g.return(99), g.next());

function nested(a) {
  let s = 0;
  for (const x of a) for (const y of a) s += x * y;
  return s;
}
log("nested", nested([1, 2, 3]));
let pairs = 0;
for (const [k, v] of [[1, 2], [3, 4]]) pairs += k * v;
log("pairs", pairs);
const keys = [];
for (const [i, v] of ["a", "b"].entries()) keys.push(i + v);
log("entries", keys);
let big = 0;
const huge = new Array(70000).fill(1);
for (let r = 0; r < 30; r++) for (const x of huge) big += x;
log("huge", big);

function drain(it) {
  let r, acc = "";
  while (!(r = it.next()).done) acc += String(r.value) + ",";
  return acc + JSON.stringify(r) + JSON.stringify(it.next()) + Object.keys(r).join("/");
}
let manual = 0;
for (let rep = 0; rep < 200; rep++) {
  const it = ints[Symbol.iterator]();
  for (let r = it.next(); !r.done; r = it.next()) manual += r.value;
}
const results = [];
const it2 = [5, 6].values();
results.push(it2.next(), it2.next(), it2.next());
log("manual", manual, drain([1, , "x"].values()), drain([1, 2].keys()), drain(["a"].entries()), drain(new Uint8Array([3]).values()), results[0] === results[1], JSON.stringify(results));
Array.prototype[1] = "hole";
log("manual hole", drain([0, , 2].values()));
delete Array.prototype[1];
const growing = [1];
const it3 = growing.values();
log(JSON.stringify(it3.next()), JSON.stringify(it3.next()));
growing.push(2);
log("after exhausted", JSON.stringify(it3.next()));
try { it3.next.call({}); } catch (e) { log(e.constructor.name); }

console.log(out.join("\n"));
