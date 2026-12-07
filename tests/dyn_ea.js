class V { constructor(x, y) { this.x = x; this.y = y; } add(o) { return new V(this.x + o.x, this.y + o.y); } dot(o) { return this.x * o.x + this.y * o.y; } }
function run(n) {
  let v = new V(0, 0);
  const d = new V(1, 2);
  let s = 0;
  for (let i = 0; i < n; i++) { v = v.add(d); s += v.dot(d); }
  return s + v.x * 1000 + v.y;
}
console.log(run(1000));
V.prototype.add = function (o) { return new V(this.x + o.x + 1, this.y + o.y); };
console.log(run(1000));
class W { constructor(a) { this.a = a; } get z() { return 5; } inc() { return new W(this.a + 1); } val() { return this.a; } }
function run2(n) { let w = new W(0); for (let i = 0; i < n; i++) w = w.inc(); return w.val(); }
console.log(run2(100));
Object.defineProperty(W.prototype, 'a', { set(v) { this._a = v + 100; }, get() { return this._a; }, configurable: true });
console.log(run2(100));
function lit(n) { let t = 0; for (let i = 0; i < n; i++) { const p = { x: i, y: i * 2 }; t += p.x + p.y; } return t; }
console.log(lit(1000));
function esc(n) { const keep = []; for (let i = 0; i < n; i++) { const p = new V(i, i); keep.push(p); } let s = 0; for (const p of keep) s += p.x; return s; }
console.log(esc(100));
function mix(n) { let v = new V(1, 1); let r = 0; for (let i = 0; i < n; i++) { v = v.add(v); if (i % 7 === 0) r += v.dot(v) % 1000; } return r; }
console.log(mix(30));
function cond(n) { let v = new V(0, 1); for (let i = 0; i < n; i++) { if (i % 2) v = v.add(new V(1, 1)); else v = new V(v.y, v.x); } return v.x * 10 + v.y; }
console.log(cond(51));
function same(n) { const a = new V(1, 2); let s = 0; for (let i = 0; i < n; i++) { const b = a; s += b.x + a.y; } return s; }
console.log(same(10));
