const out = [];

function strLoop(s) {
  let n = 0, cp = 0;
  for (const ch of s) { n++; cp += ch.codePointAt(0); }
  return n + ":" + cp;
}

function spreadSum(...xs) {
  let t = 0;
  for (const x of xs) t += typeof x === "number" ? x : x.length;
  return t;
}

function mapOf(entries) {
  const m = new Map(entries);
  let s = 0;
  for (const [k, v] of m) s += (typeof k === "number" ? k : k.length) * 3 + v;
  return m.size + "/" + s;
}

function setOf(items) {
  const st = new Set(items);
  let s = 0;
  for (const v of st) s += typeof v === "number" ? v : v.length;
  return st.size + "/" + s;
}

const text = "ab\u{1F600}c\u{10FFFF}\uD800x";
const arr = [1, 2, 3, 4, 5];
const ents = [[1, 10], [2, 20], [1, 11], ["k", 5]];

function round(tag) {
  let a = "", b = 0, c = "", d = "", e = 0;
  for (let i = 0; i < 400; i++) {
    a = strLoop(text);
    b += spreadSum(...arr) + spreadSum(..."xyz") + [...text].length;
    c = mapOf(ents);
    d = setOf(text) + "," + setOf(arr) + "," + setOf("aabbc");
    e += Array.from(text).length + [..."pq"].length;
  }
  out.push(tag + " " + a + " " + b + " " + c + " " + d + " " + e);
}

round("base");

const strIter = String.prototype[Symbol.iterator];
String.prototype[Symbol.iterator] = function* () { yield "Z"; yield "ZZ"; };
round("str-iter");
String.prototype[Symbol.iterator] = strIter;
round("str-iter-restored");

const sip = Object.getPrototypeOf(""[Symbol.iterator]());
const sNext = sip.next;
let sCalls = 0;
sip.next = function () { sCalls++; return sNext.call(this); };
round("str-next");
sip.next = sNext;
out.push("str-next-calls " + (sCalls > 0));

const aip = Object.getPrototypeOf([][Symbol.iterator]());
const aNext = aip.next;
let aCalls = 0;
aip.next = function () { aCalls++; return aNext.call(this); };
round("arr-next");
aip.next = aNext;
out.push("arr-next-calls " + (aCalls > 0));

const mset = Map.prototype.set;
let mCalls = 0;
Map.prototype.set = function (k, v) { mCalls++; return mset.call(this, k, v + 1000); };
round("map-set");
Map.prototype.set = mset;
out.push("map-set-calls " + mCalls);

const sadd = Set.prototype.add;
let addCalls = 0;
Set.prototype.add = function (v) { addCalls++; return sadd.call(this, typeof v === "number" ? v * 2 : v); };
round("set-add");
Set.prototype.add = sadd;
out.push("set-add-calls " + addCalls);

class M2 extends Map { set(k, v) { return super.set(k, v * 2); } }
class S2 extends Set { add(v) { return super.add(typeof v === "string" ? v + v : v); } }
out.push("subclass " + [...new M2(ents)].join(";") + " " + [...new S2("abc")].join(","));

try { new Map([1, 2]); out.push("no"); } catch (e) { out.push("map-bad " + (e instanceof TypeError)); }
const closed = [];
const it = { [Symbol.iterator]() { let i = 0; return { next() { i++; return i < 3 ? { value: i === 2 ? 5 : [i, i], done: false } : { done: true }; }, return() { closed.push("closed"); return {}; } }; } };
try { new Map(it); } catch (e) { out.push("map-close " + closed.join() + " " + (e instanceof TypeError)); }

const ppc = Promise.prototype.constructor;
let order = [];
async function chain(n) { let s = 0; for (let i = 0; i < n; i++) s += await i; return s; }
chain(50).then((v) => {
  order.push("a" + v);
  class P2 extends Promise {}
  Promise.prototype.constructor = P2;
  return chain(20);
}).then((v) => {
  order.push("b" + v);
  Promise.prototype.constructor = ppc;
  return chain(10);
}).then((v) => {
  order.push("c" + v);
  out.push("promise " + order.join(","));
  console.log(out.join("\n"));
});
