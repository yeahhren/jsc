class A {}
class B extends A {}
class C extends B {}
function F() {}
const bound = A.bind(null);
const objs = [new A(), new B(), new C(), new F(), {}, Object.create(null), [], () => 1, 5, "s", null, undefined];

function check(o, t) { return o instanceof t; }

let lines = [];
for (let i = 0; i < 3000; i++) {
  const row = [];
  for (const o of objs) row.push(+check(o, A), +check(o, B), +check(o, F), +check(o, Object), +check(o, bound), +check(o, Function));
  if (i % 1000 === 0) lines.push(row.join(""));
}
console.log(lines.join("|"));

const Even = { [Symbol.hasInstance](v) { return typeof v === "number" && v % 2 === 0; } };
let ev = 0;
for (let i = 0; i < 2000; i++) if (check(i, Even)) ev++;
console.log(ev);

for (const t of [{}, 5, null, () => 1]) {
  try {
    console.log(check({}, t));
  } catch (e) {
    console.log(e.constructor.name);
  }
}

let mid = [];
const x = new B();
for (let i = 0; i < 1500; i++) {
  if (i === 500) Object.setPrototypeOf(x, F.prototype);
  if (i === 1000) B.prototype = {};
  if (i % 250 === 0) mid.push(+check(x, A), +check(x, B), +check(x, F), +check(new B(), B));
}
console.log(mid.join(""));

let hi = [];
for (let i = 0; i < 1200; i++) {
  if (i === 400) Object.defineProperty(A, Symbol.hasInstance, { value: () => true, configurable: true });
  if (i === 800) delete A[Symbol.hasInstance];
  if (i % 200 === 0) hi.push(+check({}, A), +check(new C(), A));
}
console.log(hi.join(""));

const px = new Proxy(F, { get(t, k, r) { return k === "prototype" ? A.prototype : Reflect.get(t, k, r); } });
const pobj = new Proxy(new C(), {});
let pr = [];
for (let i = 0; i < 1000; i++) if (i % 250 === 0) pr.push(+check(new A(), px), +check(new F(), px), +check(pobj, A), +check(pobj, F));
console.log(pr.join(""));

function G() {}
G.prototype = 7;
try {
  check({}, G);
  console.log("no throw");
} catch (e) {
  console.log(e.constructor.name);
}
