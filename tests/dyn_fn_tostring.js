function plain(a, b = 2, ...rest) { return a + b + rest.length; }
const arrow = (x) => x * 2;
const arrowBody = x => { return x; };
const asyncArrow = async (y) => { await y; };
async function af() { await 1; }
function* gen() { yield 1; }
async function* agen() { yield 1; }
class A {
  #p = 1;
  static count = 0;
  constructor(x) { this.x = x; }
  m() { return this.#p; }
  get g() { return 2; }
  set g(v) {}
  static s() {}
  async am() {}
  *gm() {}
  async *agm() {}
  ['comp' + 1]() {}
  static { A.count = 1; }
}
class B extends A {}
class C {}
const o = {
  meth() { return 3; },
  get acc() { return 4; },
  set acc(v) {},
  async *ag() {},
  f: function () {},
  n: function named() {},
  'quoted key'() {},
  [Symbol.iterator]() {},
};
const fe = function () { /* comment ü — ✓ */ return 1; };
function outer() {
  function innerDecl(q) { return q; }
  const innerArrow = () => innerDecl(1);
  return [innerDecl, innerArrow];
}
const [innerDecl, innerArrow] = outer();
const fns = [
  plain, arrow, arrowBody, asyncArrow, af, gen, agen, A, B, C,
  A.prototype.m,
  Object.getOwnPropertyDescriptor(A.prototype, 'g').get,
  Object.getOwnPropertyDescriptor(A.prototype, 'g').set,
  A.s, A.prototype.am, A.prototype.gm, A.prototype.agm, A.prototype.comp1,
  o.meth,
  Object.getOwnPropertyDescriptor(o, 'acc').get,
  Object.getOwnPropertyDescriptor(o, 'acc').set,
  o.ag, o.f, o.n, o['quoted key'], o[Symbol.iterator],
  fe, outer, innerDecl, innerArrow,
  function () {}, () => {}, class { x = 1; },
];
for (const f of fns) console.log(f.toString());
console.log(String(plain));
console.log('' + arrow);
console.log(`${gen}`);
console.log(Function.prototype.toString.call(B));
console.log(plain.bind(null).toString());
console.log(Math.max.toString());
console.log(Object.getOwnPropertyDescriptor(Map.prototype, 'size').get.toString());
console.log(new Function('a', 'b', 'return a + b').toString());
console.log(fns.map(f => f.toString().length).reduce((a, b) => a + b, 0));
try { Function.prototype.toString.call({}); } catch (e) { console.log(e.constructor.name); }
