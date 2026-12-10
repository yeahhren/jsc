function shapes(n) {
  const out = [];
  for (let k = 0; k < n; k++) {
    const o = {};
    for (let j = 0; j < k % 5; j++) o["p" + j] = j;
    o["s" + k] = k;
    o.x = k + 1;
    out.push(o);
  }
  return out;
}

function readX(objs, iters) {
  let s = 0;
  const n = objs.length;
  for (let i = 0; i < iters; i++) {
    s += objs[i % n].x;
  }
  return s;
}

function writeX(objs, iters) {
  const n = objs.length;
  for (let i = 0; i < iters; i++) {
    objs[i % n].x = i;
  }
  let s = 0;
  for (let i = 0; i < n; i++) s += objs[i].x;
  return s;
}

class Rect {
  constructor(w, h) { this.w = w; this.h = h; }
  get area() { return this.w * this.h; }
}
class Square extends Rect {
  constructor(s) { super(s, s); this.tag = 1; }
}

function getters(iters) {
  const rs = [new Rect(2, 3), new Square(4), new Rect(5, 1), new Square(2)];
  let s = 0;
  for (let i = 0; i < iters; i++) s += rs[i & 3].area;
  return s;
}

class A { base() { return 1; } }
class B extends A { mid() { return 2; } }
class C extends B { leaf() { return 3; } }
class D extends C { }

function deepProto(iters) {
  const os = [new D(), new C(), new B(), new D()];
  let s = 0;
  for (let i = 0; i < iters; i++) s += os[i & 3].base();
  return s;
}

function inChecks(objs, iters) {
  const n = objs.length;
  let s = 0;
  for (let i = 0; i < iters; i++) {
    const o = objs[i % n];
    if ("x" in o) s++;
    if ("s3" in o) s += 2;
    if ("toString" in o) s += 3;
  }
  return s;
}

function keyed(iters) {
  const o = { alpha: 1, beta: 2, gamma: 3, delta: 4, eps: 5 };
  const p = { gamma: 30, alpha: 10, zeta: 7, beta: 20, delta: 40 };
  const keys = ["alpha", "beta", "gamma", "delta"];
  let s = 0;
  for (let i = 0; i < iters; i++) {
    const t = (i & 1) ? o : p;
    const k = keys[i & 3];
    s += t[k];
    t[k] = t[k] + 1;
  }
  return s;
}

function instOf(iters) {
  const os = [new D(), new Rect(1, 1), new B(), {}, new Square(3)];
  let s = 0;
  for (let i = 0; i < iters; i++) {
    const o = os[i % 5];
    if (o instanceof A) s++;
    if (o instanceof Rect) s += 2;
  }
  return s;
}

function bench(name, f) {
  const t = Date.now();
  const r = f();
  console.log(name, r, Date.now() - t);
}

const N = 20000000;
bench("poly2", () => readX(shapes(2), N));
bench("poly4", () => readX(shapes(4), N));
bench("poly8", () => readX(shapes(8), N));
bench("poly20", () => readX(shapes(20), N));
bench("write4", () => writeX(shapes(4), N));
bench("getter", () => getters(N));
bench("deep", () => deepProto(N));
bench("in", () => inChecks(shapes(6), N / 4));
bench("keyed", () => keyed(N / 4));
bench("instanceof", () => instOf(N / 4));
