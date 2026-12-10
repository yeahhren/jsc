function work(tag) {
  const a = [1, 2, 3, 4, 5, 6, 7, 8];
  let s = 0;
  for (let r = 0; r < 500; r++) {
    const m = a.map((x) => x * 2);
    const f = a.filter((x) => x & 1);
    let e = 0;
    a.forEach((x) => { e += x; });
    s += m.length + (m[3] | 0) + f.length + e + a.reduce((p, x) => p + x, 0);
    s += a.some((x) => x > 7) ? 1 : 0;
    s += a.every((x) => x > 0) ? 1 : 0;
    s += a.find((x) => x > 4) | 0;
    s += a.findIndex((x) => x > 4);
  }
  const m = a.map((x) => x);
  const f = a.filter((x) => x > 2);
  console.log(tag, s, m.constructor.name, m.tag, f.constructor.name, f.tag);
}

work("warm");

class Sp {
  constructor(n) { this.tag = "sp" + n; this.length = 0; }
}
const desc = Object.getOwnPropertyDescriptor(Array, Symbol.species);
Object.defineProperty(Array, Symbol.species, { get() { return Sp; }, configurable: true });
work("species");
Object.defineProperty(Array, Symbol.species, desc);
work("species-restored");

class Ctor {
  constructor(n) { this.tag = "ctor" + n; }
}
const ac = Array.prototype.constructor;
Array.prototype.constructor = Ctor;
work("ctor");
Array.prototype.constructor = ac;
work("ctor-restored");

const origForEach = Array.prototype.forEach;
let calls = 0;
Array.prototype.forEach = function (fn) { calls++; return origForEach.call(this, fn); };
work("foreach");
console.log("calls", calls);
Array.prototype.forEach = origForEach;

const origSome = Array.prototype.some;
Array.prototype.some = function () { return false; };
work("some");
Array.prototype.some = origSome;

Object.prototype[3] = 99;
const holes = [1, , 3, , 5];
console.log("holes", holes.map((x) => x).join(","), holes.filter(() => true).length);
delete Object.prototype[3];
work("final");
