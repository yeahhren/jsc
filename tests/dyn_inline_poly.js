class A { constructor(v) { this.v = v; } get w() { return this.v + 1; } area() { return this.v * 2; } }
class B { constructor(v) { this.q = 0; this.v = v; } get w() { return this.v + 2; } area() { return this.v * 3; } }
class C extends A { constructor(v) { super(v); this.extra = 1; } }
class D extends A { get w() { return -this.v; } }
const plain = { v: 7, get w() { return 100; }, area() { return 0; } };

const objs = [];
for (let i = 0; i < 4000; i++) {
  const k = i % 5;
  objs.push(k === 0 ? new A(i) : k === 1 ? new B(i) : k === 2 ? new C(i) : k === 3 ? new D(i) : plain);
}
function walk(arr) {
  let a = 0, b = 0;
  for (let i = 0; i < arr.length; i++) {
    a += arr[i].w;
    b += arr[i].area();
  }
  return a + "/" + b;
}
for (let r = 0; r < 5; r++) walk(objs);
console.log("poly", walk(objs));

function mono(arr) {
  let s = 0;
  for (let i = 0; i < arr.length; i++) s += arr[i].w;
  return s;
}
const as = [];
for (let i = 0; i < 3000; i++) as.push(new A(i));
console.log("mono", mono(as));
as.push(new B(1), plain, new D(5));
console.log("mono-then-poly", mono(as));

const prims = [1, "ab", true, 2.5];
Object.defineProperty(Number.prototype, "w", { get() { return 1000; }, configurable: true });
Object.defineProperty(String.prototype, "w", { get() { return this.length; }, configurable: true });
function primWalk() {
  let s = 0;
  for (let i = 0; i < 4000; i++) {
    const p = prims[i % 4];
    const w = p.w;
    s += typeof w === "number" ? w : 0;
  }
  return s;
}
console.log("prims", primWalk());

function setWalk(arr) {
  for (let i = 0; i < arr.length; i++) arr[i].w = i;
  let s = 0;
  for (let i = 0; i < arr.length; i++) s += arr[i].v;
  return s;
}
class S { constructor() { this.v = 0; } set w(x) { this.v = x * 2; } get w() { return this.v; } }
class T { constructor() { this.v = 0; } set w(x) { this.v = x + 1; } get w() { return this.v; } }
const st = [];
for (let i = 0; i < 3000; i++) st.push(i % 2 ? new S() : new T());
console.log("setters", setWalk(st));
const frozen = Object.freeze(new A(1));
function sloppySet(o) { o.v = 5; return o.v; }
let fs = 0;
for (let i = 0; i < 3000; i++) fs += sloppySet(i % 2 ? frozen : new A(0));
console.log("frozen", fs);
