const out = [];
function log(...a) { out.push(a.join(" ")); }

class A { base() { return 1; } }
class B extends A { mid() { return 2; } }
class C extends B { leaf() { return 3; } }
class D extends C {}

class Rect {
  constructor(w, h) { this.w = w; this.h = h; }
  get area() { return this.w * this.h; }
}
class Square extends Rect { constructor(s) { super(s, s); this.tag = 1; } }

function readX(objs, iters) { let s = 0; const n = objs.length; for (let i = 0; i < iters; i++) s += objs[i % n].x; return s; }
function readY(objs, iters) { let s = 0; const n = objs.length; for (let i = 0; i < iters; i++) { const v = objs[i % n].y; s += v === undefined ? 1 : v; } return s; }
function writeX(objs, iters, v) { const n = objs.length; for (let i = 0; i < iters; i++) objs[i % n].x = v; }
function areas(rs, iters) { let s = 0; for (let i = 0; i < iters; i++) s += rs[i & 3].area; return s; }
function bases(os, iters) { let s = 0; for (let i = 0; i < iters; i++) s += os[i & 3].base(); return s; }
function ins(os, iters) { let s = 0; const n = os.length; for (let i = 0; i < iters; i++) { const o = os[i % n]; if ("x" in o) s++; if ("toString" in o) s += 2; if ("zz" in o) s += 4; } return s; }
function inst(os, ctor, iters) { let s = 0; const n = os.length; for (let i = 0; i < iters; i++) if (os[i % n] instanceof ctor) s++; return s; }

function shapes(n) {
  const r = [];
  for (let k = 0; k < n; k++) { const o = {}; for (let j = 0; j < k % 5; j++) o["p" + j] = j; o["s" + k] = k; o.x = k + 1; r.push(o); }
  return r;
}

for (let round = 0; round < 4; round++) {
  const objs = shapes(4);
  log("read", readX(objs, 2000));
  writeX(objs, 2000, round);
  log("write", readX(objs, 100));
  writeX(objs, 10, "str" + round);
  log("write-str", objs.map(o => o.x).join(","));

  const p = Object.getPrototypeOf(objs[0]);
  log("miss", readY(objs, 1000));
  Object.prototype.y = 5;
  log("miss-then-proto", readY(objs, 1000));
  delete Object.prototype.y;
  log("miss-again", readY(objs, 1000));

  const rs = [new Rect(2, 3), new Square(4), new Rect(5, 1), new Square(2)];
  log("getter", areas(rs, 2000));
  Object.defineProperty(Rect.prototype, "area", { get() { return this.w + this.h; }, configurable: true });
  log("getter-redef", areas(rs, 2000));
  Object.defineProperty(Square.prototype, "area", { get() { return 1000; }, configurable: true });
  log("getter-shadow", areas(rs, 2000));
  delete Square.prototype.area;
  Object.defineProperty(Rect.prototype, "area", { get() { return this.w * this.h; }, configurable: true });
  Object.defineProperty(Rect.prototype, "boom", { get() { throw new Error("boom" + this.w); }, configurable: true });
  try { let s = 0; for (let i = 0; i < 100; i++) s += rs[i & 3].boom; log("nothrow", s); } catch (e) { log("throw", e.message); }
  Object.defineProperty(Rect.prototype, "deepget", { get() { return this.deepget; }, configurable: true });
  try { rs[0].deepget; log("no-overflow"); } catch (e) { log("overflow", e instanceof RangeError); }
  delete Rect.prototype.boom; delete Rect.prototype.deepget;

  const os = [new D(), new C(), new B(), new D()];
  log("deep", bases(os, 2000));
  C.prototype.base = function () { return 10; };
  log("deep-shadow", bases(os, 2000));
  delete C.prototype.base;
  A.prototype.base = function () { return 100; };
  log("deep-root", bases(os, 2000));
  A.prototype.base = function () { return 1; };

  const io = shapes(6);
  log("in", ins(io, 1200));
  Object.prototype.zz = 1;
  log("in-proto", ins(io, 1200));
  delete Object.prototype.zz;
  delete io[2].x;
  log("in-del", ins(io, 1200));

  const mixed = [new D(), new Rect(1, 1), new B(), {}, new Square(3), Object.create(null), 5, "s", null];
  log("inst", inst(mixed, A, 900), inst(mixed, Rect, 900), inst(mixed, Object, 900));
  const savedProto = C.prototype;
  C.prototype = {};
  log("inst-reassign", inst(mixed, C, 900), inst([new C()], C, 10));
  C.prototype = savedProto;
  const sq = new Square(1);
  Object.setPrototypeOf(sq, A.prototype);
  log("inst-setproto", inst([sq], Rect, 10), inst([sq], A, 10));
  class Even { static [Symbol.hasInstance](x) { return typeof x === "number" && x % 2 === 0; } }
  log("inst-hasinstance", inst([1, 2, 3, 4], Even, 400));
  const px = new Proxy(new D(), {});
  const pp = Object.create(new Proxy(B.prototype, {}));
  log("inst-proxy", inst([px, pp], A, 10), inst([px, pp], C, 10));
  const Bound = Rect.bind(null);
  log("inst-bound", inst([new Rect(1, 2), {}], Bound, 10), inst([[], {}, new Map()], Array, 9), inst([new Map(), {}], Map, 10));
  let chain = {};
  for (let i = 0; i < 200; i++) chain = Object.create(chain);
  log("inst-deepchain", inst([chain], Object, 10));
  try { inst([{}], {}, 1); } catch (e) { log("inst-bad", e instanceof TypeError); }
}

console.log(out.join("\n"));
