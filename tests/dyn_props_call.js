const hop = Object.prototype.hasOwnProperty;
const small = { a: 1, b: undefined };
const arr = [1, 2, 3];
const fn = function named() {};
const sym = Symbol("q");
small[sym] = 1;

function viaCall(o, k) { return hop.call(o, k); }
function viaApply(o, k) { return hop.apply(o, [k]); }
function viaMethod(o, k) { return o.hasOwnProperty(k); }

let out = [];
for (let i = 0; i < 3000; i++) {
  const r = [
    viaCall(small, "a"), viaCall(small, "b"), viaCall(small, "c"), viaCall(small, "toString"), viaCall(small, sym),
    viaCall(arr, 0), viaCall(arr, "1"), viaCall(arr, 5), viaCall(arr, "length"), viaCall(fn, "prototype"), viaCall(fn, "name"),
    viaCall("str", 1), viaCall("str", "length"), viaCall(new String("ab"), 0), viaCall(42, "x"),
    viaApply(small, "a"), viaApply(arr, "push"), viaMethod(small, "b"), viaMethod(arr, 2), viaMethod(fn, "length"),
  ];
  if (i % 1000 === 0) out.push(r.join(""));
}
console.log(out.join("|"));

for (const bad of [null, undefined]) {
  try {
    viaCall(bad, "x");
    console.log("no throw");
  } catch (e) {
    console.log(e instanceof TypeError);
  }
}

const keyObj = { toString() { return "a"; } };
console.log(viaCall(small, keyObj), viaCall(small, { toString() { return "zz"; } }));

function add(x, y) { return this.base + x + y; }
const bound = add.bind({ base: 100 }, 1);
class K { constructor() { this.v = 1; } m() { return 2; } }
const targets = [
  () => add.call({ base: 1 }, 2, 3),
  () => add.call({ base: 1 }),
  () => Math.max.call(null, 3, 9, 4),
  () => [].push.call(arr.slice(), 9),
  () => "abc".charCodeAt.call("xyz", 1),
  () => bound.call({ base: 5 }, 10),
  () => Function.prototype.call.call(add, { base: 2 }, 3, 4),
  () => add.call.call(add, { base: 3 }, 1, 1),
  () => Array.prototype.slice.call({ length: 2, 0: "x", 1: "y" }).join(""),
  () => String.prototype.toUpperCase.call("lo"),
  () => Object.prototype.toString.call([]),
  () => (function () { "use strict"; return this; }).call(undefined),
  () => typeof (function () { return this; }).call(7),
];
let tr = [];
for (let i = 0; i < 2000; i++) {
  const vals = targets.map((t) => t());
  if (i % 500 === 0) tr.push(vals.map(String).join(","));
}
console.log(tr.join("|"));

for (const t of [() => K.call({}), () => Function.prototype.call.call(5), () => add.call.call({}), () => "x".charCodeAt.call(null, 0)]) {
  try {
    t();
    console.log("no throw");
  } catch (e) {
    console.log(e.constructor.name);
  }
}

let thrower = 0;
function boom() { throw new Error("boom" + this.n); }
for (let i = 0; i < 1000; i++) {
  try {
    boom.call({ n: i });
  } catch (e) {
    if (e.message === "boom" + i) thrower++;
  }
}
console.log(thrower);

const patched = { x: 1 };
let pc = [];
for (let i = 0; i < 1500; i++) {
  if (i === 500) patched.hasOwnProperty = () => "own-override";
  if (i === 1000) delete patched.hasOwnProperty;
  if (i % 250 === 0) pc.push(patched.hasOwnProperty("x"));
}
console.log(pc.join(","));

const origCall = Function.prototype.call;
let pcall = [];
for (let i = 0; i < 1200; i++) {
  if (i === 400) Function.prototype.call = function (t, ...a) { return "patched:" + a.length; };
  if (i === 800) Function.prototype.call = origCall;
  if (i % 200 === 0) pcall.push(add.call({ base: 0 }, 1, 2));
}
console.log(pcall.join(","));
