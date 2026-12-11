const hop = Object.prototype.hasOwnProperty;
const sym = Symbol("s");
function F() {}
F.prototype.inh = 1;
const inst = new F();
inst.own = 2;
const arr = [1, , 3];
arr.extra = 4;
const nullp = Object.create(null);
nullp.z = 1;
const fn = function named(a, b) {};
fn.custom = 1;
const big = {};
for (let i = 0; i < 300; i++) big["k" + i] = i;
delete big.k7;
function margs(a) { return arguments; }
const cases = [
  [{ a: 1, [sym]: 2, 5: 3 }, ["a", sym, 5, "5", "b", "toString"]],
  [inst, ["own", "inh", "constructor"]],
  [arr, [0, 1, 2, 3, "length", "extra", "-0", "1.0"]],
  [nullp, ["z", "y"]],
  [fn, ["prototype", "name", "length", "custom", "call"]],
  [big, ["k0", "k7", "k299", "k300"]],
  [new String("abc"), [0, 2, 3, "length"]],
  [margs(1, 2), [0, 1, 2, "length", "callee"]],
  [new Uint8Array(3), [0, 2, 3, "length"]],
  [new Proxy({ p: 1 }, {}), ["p", "q"]],
  [new Map(), ["size"]],
  [Math, ["PI", "max", "nope"]],
];
const out = [];
for (let r = 0; r < 200; r++) {
  for (const [o, keys] of cases) {
    let s = "";
    for (const k of keys) s += hop.call(o, k) ? "1" : "0";
    for (const k of keys) s += o !== nullp && typeof o.hasOwnProperty === "function" && o.hasOwnProperty(k) ? "1" : "0";
    if (r === 199) out.push(s);
  }
}
console.log("own", out.join(" "));
console.log("prim", hop.call("abc", 1), hop.call("abc", 3), hop.call("abc", "length"), hop.call(5, "x"), hop.call(true, "valueOf"));

const log = [];
try {
  hop.call(null, { toString() { log.push("key"); return "x"; } });
} catch (e) {
  log.push(e instanceof TypeError);
}
try {
  hop.call(undefined, "x");
} catch (e) {
  log.push(e.constructor.name);
}
console.log("order", log.join(","));

function sum() { let s = 0; for (let i = 0; i < arguments.length; i++) s += arguments[i]; return s + (this && this.base ? this.base : 0); }
const ctx = { base: 100 };
let total = 0;
for (let i = 0; i < 1000; i++) total += sum.call(ctx, i, 1, 2) + sum.call(null) + sum.call(ctx);
console.log("call", total, sum.call(), sum.call(ctx, 1), Math.max.call(null, 3, 9, 4), Array.prototype.slice.call([1, 2, 3], 1).join("|"));
function strictThis() { "use strict"; return this; }
console.log("this", strictThis.call(undefined), strictThis.call(5));
try {
  Function.prototype.call.call({}, 1);
} catch (e) {
  console.log("noncallable", e instanceof TypeError);
}
const bound = sum.bind({ base: 1 }, 10);
console.log("bound", bound.call({ base: 1000 }, 5));
