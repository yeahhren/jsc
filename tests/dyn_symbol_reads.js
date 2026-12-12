const A = Symbol.for("a.kind");
const B = Symbol("b.kind");
let late = Symbol("late");
function kindOf(o) { return o.$$typeof === A ? 1 : o.$$typeof === B ? 2 : o.$$typeof === late ? 3 : 0; }
function make(i) { return { $$typeof: i % 3 === 0 ? A : i % 3 === 1 ? B : late, v: i }; }
function sym() { return A; }
let acc = 0;
const objs = [];
for (let i = 0; i < 3000; i++) objs.push(make(i));
for (let r = 0; r < 200; r++) {
  for (let i = 0; i < objs.length; i++) acc += kindOf(objs[i]);
  if (sym() !== A) throw new Error("closure symbol read");
}
late = Symbol("late2");
let after = 0;
for (let i = 0; i < objs.length; i++) after += kindOf(objs[i]);
const g = { get $$typeof() { return B; } };
let viaGetter = 0;
for (let i = 0; i < 500; i++) viaGetter += kindOf(g);
const multi = [];
for (let i = 0; i < 1000; i++) multi.push(i, String(i), A);
let tdz = "ok";
try { (function () { readT(); let t = 1; function readT() { return t; } })(); tdz = "no"; } catch (e) { tdz = e instanceof ReferenceError ? "ok" : "bad"; }
console.log(acc, after, viaGetter, multi.length, multi[2] === A, multi[2998], tdz, typeof sym(), sym().toString());
