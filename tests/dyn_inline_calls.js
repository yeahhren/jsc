const out = [];
const neg = x => x < 0;
const add = (a, b) => a + b;
const sq = x => x * x;
function twice(x) { return x * 2; }
var late = x => x + 1;
function loop1(n) { let c = 0; for (let i = -5; i < n; i++) { if (neg(i)) c++; c += add(i, 1) + sq(i % 3); } return c; }
out.push(loop1(1000));
function loop2(n) { let s = 0; for (let i = 0; i < n; i++) s += twice(i) + twice(neg(i) ? 1 : 2); return s; }
out.push(loop2(500));
function loop3(n) { let s = 0; for (let i = 0; i < n; i++) { s += late(i); if (i === 5) late = x => x + 100; } return s; }
out.push(loop3(20));
const withThis = () => typeof this;
function loop4(n) { let s = ''; for (let i = 0; i < n; i++) s = withThis(); return s; }
out.push(loop4(3));
const dflt = (x, y = 3) => x + y;
function loop5(n) { let s = 0; for (let i = 0; i < n; i++) s += dflt(i) + dflt(i, 1); return s; }
out.push(loop5(10));
const rec = n => n <= 1 ? 1 : n * rec(n - 1);
function loop6(n) { let s = 0; for (let i = 1; i < n; i++) s += rec(i % 6); return s; }
out.push(loop6(30));
const thrower = x => { if (x === 3) throw new Error('boom'); return x; };
function loop7(n) { let s = 0; try { for (let i = 0; i < n; i++) s += thrower(i); } catch (e) { s = -s; } return s; }
out.push(loop7(10));
const strf = s => s + '!';
function loop8(n) { let s = ''; for (let i = 0; i < n; i++) s = strf(s); return s; }
out.push(loop8(5));
const args2 = function () { return arguments.length; };
function loop9(n) { let s = 0; for (let i = 0; i < n; i++) s += args2(i, i, i); return s; }
out.push(loop9(4));
console.log(out.join('\n'));
