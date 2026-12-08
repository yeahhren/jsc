function sq(x) { return x * x; }
function dist2(ax, ay, bx, by) { return sq(ax - bx) + sq(ay - by); }
function clamp(v, lo, hi) { return v < lo ? lo : v > hi ? hi : v; }
function mix(a, b, t) { return a + (b - a) * clamp(t, 0, 1); }
function score(i) { return mix(dist2(i, i + 1, 3, 4), dist2(1, 2, i, 5), (i % 10) / 10); }
function run(n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += score(i);
  return s;
}
const t = Date.now();
const r = run(20000000);
console.log("lto", r, Date.now() - t);
