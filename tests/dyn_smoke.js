function fib(n) { return n < 2 ? n : fib(n - 1) + fib(n - 2); }
console.log("fib", fib(20));
const o = { a: 1, b: [1, 2, 3], c: { d: "x" } };
console.log(o);
class A { #p = 1; constructor(x) { this.x = x; } get p() { return this.#p; } static s() { return 's'; } }
class B extends A { constructor() { super(5); this.y = 2; } m() { return super.p + this.x; } }
const b = new B();
console.log(b, b.m(), A.s());
let s = 0;
for (const i of [1, 2, 3]) s += i;
for (const k in { a: 1, b: 2 }) s += k;
console.log(s);
try { null.x } catch (e) { console.log(e.message, e instanceof TypeError) }
function* g() { yield 1; yield 2; return 3; }
console.log([...g()]);
const { a, ...rest } = { a: 1, b: 2, c: 3 };
console.log(a, rest, `t${a}`);
async function f() { await null; console.log("async"); return 7; }
f().then(v => console.log("then", v));
console.log("sync end");
