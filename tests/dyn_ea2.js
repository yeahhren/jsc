function a(n) { let sx = 0, sy = 0; for (let i = 0; i < n; i++) { const p = { x: i, y: i + 1 }; p.x += 2; p.y++; p.y *= 2; sx += p.x; sy += p.y; } return sx + sy; }
console.log(a(1000));
function b(n) { let s = 0; for (let i = 0; i < n; i++) { const p = { x: i, y: 1 }; const q = p.y++; const r = ++p.x; s += q + r + p.x + p.y; } return s; }
console.log(b(1000));
class P { constructor(x, v) { this.x = x; this.v = v; } step(dt) { this.x += this.v * dt; this.v *= 0.9; return this; } energy() { return this.v * this.v; } }
function c(n) { const p = new P(1, 2); let e = 0; for (let i = 0; i < n; i++) { p.step(0.1).step(0.2); e += p.energy(); } return e + p.x; }
console.log(c(500));
class Q { constructor(a) { this.a = a; if (a > 5) this.big = true; } get() { return this.big ? 1 : 0; } }
function d(n) { let s = 0; for (let i = 0; i < n; i++) { const q = new Q(i % 10); s += q.get(); } return s; }
console.log(d(1000));
function e(n) { let s = 0; for (let i = 0; i < n; i++) { const p = { a: i }; const q = p; q.a += 1; s += p.a; } return s; }
console.log(e(1000));
function f2(n) { let s = ''; for (let i = 0; i < n; i++) { const p = { a: 'x' + i, b: i }; s = p.a + p.b; } return s; }
console.log(f2(50));
function g(n) { let s = 0; for (let i = 0; i < n; i++) { const p = { a: i }; try { if (i === 3) throw new Error('x'); s += p.a; } catch (e) { s -= 1; } } return s; }
console.log(g(10));
function h(n) { let s = 0; for (let i = 0; i < n; i++) { const p = { a: i, b: undefined }; s += (p.b === undefined ? 1 : 0) + (p.c === undefined ? 2 : 0); } return s; }
console.log(h(10));
function k(n) { let s = 0; for (let i = 0; i < n; i++) { const p = { a: i }; s += typeof p + (p instanceof Object); } return s; }
console.log(k(5));
