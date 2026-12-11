class P {
  constructor(x) { this._x = x; }
  get x() { return this._x * 2; }
  set x(v) { this._x = v + 1; }
}

function readAll(arr) {
  let s = 0;
  for (let i = 0; i < arr.length; i++) s += arr[i].x;
  return s;
}

function writeAll(arr, v) {
  let last;
  for (let i = 0; i < arr.length; i++) last = (arr[i].x = v + i);
  return last;
}

const ps = [];
for (let i = 0; i < 50; i++) ps.push(new P(i));
let t = 0;
for (let r = 0; r < 400; r++) t += readAll(ps);
console.log("read", t);
console.log("write", writeAll(ps, 3), ps[0]._x, ps[49]._x);

let log = [];
class Q {
  constructor(n) { this.n = n; }
  get v() { log.push("g" + this.n); return this.n; }
  set v(z) { log.push("s" + z); }
}
function order(a, b) {
  return a.v + b.v * 10;
}
const qa = new Q(1), qb = new Q(2);
let acc = 0;
for (let i = 0; i < 3000; i++) { log.length = 0; acc += order(qa, qb); }
console.log("order", acc, log.join(","));

function swapMid(arr) {
  let out = [];
  for (let i = 0; i < arr.length; i++) {
    if (i === 1500) {
      Object.defineProperty(P.prototype, "x", { get() { return -1; }, set(v) { this._x = v * 100; }, configurable: true });
    }
    if (i === 2500) {
      Object.setPrototypeOf(arr[i], { get x() { return "proto2"; } });
    }
    if (i === 2600) {
      Object.defineProperty(arr[i], "x", { value: "own", writable: true });
    }
    out.push(arr[i].x);
  }
  return out;
}
const many = [];
for (let i = 0; i < 3000; i++) many.push(new P(i));
const sm = swapMid(many);
console.log("swap", sm[0], sm[1499], sm[1500], sm[2499], sm[2500], sm[2600], sm[2999]);

function setMid(arr) {
  for (let i = 0; i < arr.length; i++) {
    if (i === 1000) {
      Object.defineProperty(P.prototype, "x", { get() { return this._x; }, set(v) { this._x = "set:" + v; }, configurable: true });
    }
    arr[i].x = i;
  }
}
const sa = [];
for (let i = 0; i < 2000; i++) sa.push(new P(0));
setMid(sa);
console.log("setmid", sa[0]._x, sa[999]._x, sa[1000]._x, sa[1999]._x);

let counter = 0;
const holder = {
  get c() { counter++; return counter; },
};
function sloppyRead(o) { return o.c; }
let cs = 0;
for (let i = 0; i < 5000; i++) cs += sloppyRead(holder);
console.log("closure", cs, counter);

class Base {
  get kind() { return "base:" + this.name; }
}
class Derived extends Base {
  constructor(n) { super(); this.name = n; }
}
function kinds(arr) {
  let s = "";
  for (let i = 0; i < arr.length; i++) s = arr[i].kind;
  return s;
}
const ds = [];
for (let i = 0; i < 4000; i++) ds.push(new Derived("d" + i));
console.log("inherit", kinds(ds));
Object.defineProperty(Base.prototype, "kind", { get() { return "patched:" + this.name; }, configurable: true });
console.log("inherit2", kinds(ds));

function getterThis(arr) {
  let r = 0;
  for (let i = 0; i < arr.length; i++) r += arr[i].me === arr[i] ? 1 : 0;
  return r;
}
class M { get me() { return this; } }
const ms = [];
for (let i = 0; i < 3000; i++) ms.push(new M());
console.log("this", getterThis(ms));

class Thrower {
  constructor(k) { this.k = k; }
  get v() { if (this.k === 2900) throw new Error("bad " + this.k); return this.k; }
}
function tryRead(arr) {
  let s = 0;
  try {
    for (let i = 0; i < arr.length; i++) s += arr[i].v;
  } catch (e) {
    return "caught " + e.message + " " + s;
  }
  return s;
}
const ts = [];
for (let i = 0; i < 3000; i++) ts.push(new Thrower(i));
console.log(tryRead(ts));
