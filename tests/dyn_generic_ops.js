const out = [];
const log = (...a) => out.push(a.map(String).join(" "));

function seq(a, b) { return a === b; }
function sne(a, b) { return a !== b; }
const ab = "a" + String.fromCharCode(98);
const big1 = BigInt(1), big2 = BigInt("1");
const sym = Symbol("s");
const o1 = {}, o2 = {};
const pairs = [
  ["ab", ab], [ab, "ab"], ["abc", ab], ["", ""], ["x".repeat(3), "xxx"], ["xx", "xy"],
  [NaN, NaN], [0, -0], [1, 1.0], [2 ** 31, 2147483648], [1, "1"], ["1", 1],
  [big1, big2], [big1, 1], [BigInt(2), big1], [sym, sym], [sym, Symbol("s")],
  [o1, o1], [o1, o2], [null, undefined], [undefined, undefined], [null, null], [true, true], [true, 1],
  [false, 0], ["true", true], [o1, "[object Object]"], [NaN, "NaN"], [undefined, "undefined"],
];
for (let r = 0; r < 400; r++) {
  for (let i = 0; i < pairs.length; i++) {
    const [a, b] = pairs[i];
    const x = seq(a, b), y = sne(a, b);
    if (r === 399) log("eq", i, x, y);
    if (x === y) log("bad", i);
  }
}
function eqObjField(arr, m) {
  let n = 0;
  for (const r of arr) if (r.method === m) n++;
  return n;
}
const routes = [];
for (let i = 0; i < 50; i++) routes.push({ method: ["GET", "POST", "PU" + "T"][i % 3] });
for (let r = 0; r < 300; r++) eqObjField(routes, "PUT");
log("routes", eqObjField(routes, "PUT"), eqObjField(routes, "P" + "OST"), eqObjField(routes, "OPTIONS"));

function sumOf(a) { let s = 0; for (const x of a) s += x === undefined ? 1000 : x; return s; }
for (let r = 0; r < 300; r++) sumOf([1, 2, 3]);
log("of", sumOf([1, 2, 3]), sumOf([]), sumOf([1, , 3]));
Array.prototype[1] = 50;
log("hole-proto", sumOf([1, , 3]));
delete Array.prototype[1];
function grow(a) { const seen = []; for (const x of a) { seen.push(x); if (a.length < 6) a.push(x * 10); } return seen.join(","); }
for (let r = 0; r < 300; r++) grow([1, 2]);
log("grow", grow([1, 2]));
function shrink(a) { const seen = []; for (const x of a) { seen.push(x); a.length = Math.min(a.length, 2); } return seen.join(","); }
for (let r = 0; r < 300; r++) shrink([1, 2, 3, 4]);
log("shrink", shrink([1, 2, 3, 4]));
function brk(a) { let n = 0; for (const x of a) { if (x > 2) break; n += x; } return n; }
for (let r = 0; r < 300; r++) brk([1, 2, 3, 4]);
log("brk", brk([1, 2, 3, 4]));
function kinds(a) { const r = []; for (const k of a.keys()) r.push(k); for (const [k, v] of a.entries()) r.push(k + ":" + v); return r.join(","); }
for (let r = 0; r < 300; r++) kinds(["a", "b"]);
log("kinds", kinds(["a", "b"]));
const ta = new Int8Array([5, 6]);
log("ta", sumOf(ta));
const AIP = Object.getPrototypeOf([][Symbol.iterator]());
const origNext = AIP.next;
AIP.next = function () { const r = origNext.call(this); if (!r.done) r.value = r.value * 2; return r; };
log("patched", sumOf([1, 2, 3]));
AIP.next = origNext;
log("restored", sumOf([1, 2, 3]));
const ownIter = [1, 2];
ownIter[Symbol.iterator] = function* () { yield 7; };
log("own", sumOf(ownIter));

class Base { emit(x) { return "base" + x; } get g() { return "g" + this.k; } set s(v) { this.k = v; } }
const insts = [];
for (let k = 0; k < 14; k++) {
  const C = class extends Base {};
  C.prototype["m" + k] = function () { return k; };
  if (k % 4 === 0) C.prototype.emit = function (x) { return "own" + k + x; };
  const o = new C();
  o.k = k;
  insts.push(o);
}
function callEmit(o, i) { return o.emit(i); }
function readG(o) { return o.g; }
function writeS(o, v) { o.s = v; return o.k; }
function readMissing(o) { return o.missing; }
let acc = "";
for (let r = 0; r < 200; r++) {
  for (let i = 0; i < insts.length; i++) {
    const o = insts[i];
    const a = callEmit(o, i), b = readG(o), c = readMissing(o);
    if (r === 199) acc += a + "/" + b + "/" + c + ";";
  }
}
log("poly", acc);
Base.prototype.missing = "now";
log("absent-after", insts.map(readMissing).join(","));
delete Base.prototype.missing;
Object.defineProperty(Object.prototype, "missing", { get() { return "getter" + this.k; }, configurable: true });
log("absent-getter", insts.slice(0, 3).map(readMissing).join(","));
delete Object.prototype.missing;
log("absent-again", insts.slice(0, 3).map(readMissing).join(","));
for (let r = 0; r < 100; r++) for (const o of insts) writeS(o, r);
log("setter", insts.map((o) => writeS(o, o.k + 1)).join(","));
const nul = [];
for (let k = 0; k < 12; k++) { const o = Object.create(null); o["f" + k] = k; nul.push(o); }
for (let r = 0; r < 200; r++) for (const o of nul) readMissing(o);
log("nullproto", nul.map(readMissing).join(","));
Object.setPrototypeOf(nul[0], { missing: "set" });
log("nullproto-set", readMissing(nul[0]), readMissing(nul[1]));
const shapes = [];
for (let k = 0; k < 20; k++) { const o = { x: k }; for (let j = 0; j < k; j++) o["p" + j] = j; shapes.push(o); }
function readX(o) { return o.x; }
function writeX(o, v) { o.x = v; }
for (let r = 0; r < 300; r++) for (const o of shapes) { writeX(o, readX(o) + 1); }
log("mega", shapes.map(readX).join(","));
Object.freeze(shapes[3]);
writeX(shapes[3], 99);
log("frozen", readX(shapes[3]));

function f3(a, b, c) { return [this && this.tag, a, b, c, arguments.length].join("|"); }
const thisObj = { tag: "T" };
for (let r = 0; r < 300; r++) { f3.call(thisObj, r); f3.call(); f3.call(thisObj, 1, 2, 3, 4); }
log("call", f3.call(thisObj), f3.call(thisObj, 1), f3.call(thisObj, 1, 2, 3, 4), f3.call(undefined, "u"));
try { Function.prototype.call.call(5); } catch (e) { log("callerr", e instanceof TypeError); }
const bound = f3.bind(thisObj, "b");
log("bound", bound.call({ tag: "X" }, 2));

function strs(n) { const r = []; for (let i = 0; i < n; i++) r.push("const-" + "str", "k"); return r; }
for (let r = 0; r < 300; r++) strs(3);
const sres = strs(2);
log("strs", sres.join(","), sres[0] === "const-str", sres[1] === "k");
const re = /a/g;
let m, n = 0;
while ((m = re.exec("aaa")) !== null) n += re.lastIndex;
log("lastIndex", n);
const ks = {};
for (let i = 0; i < 300; i++) ks["k" + (i & 7)] = i;
log("dynkeys", Object.keys(ks).join(","), ks.k3);

console.log(out.join("\n"));
