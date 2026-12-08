function vec(x, y) { return { x: x, y: y }; }
function add(a, b) { return vec(a.x + b.x, a.y + b.y); }
function scale(a, k) { return vec(a.x * k, a.y * k); }
function len2(a) { return a.x * a.x + a.y * a.y; }
function step(p, i) { return add(p, scale(vec(i % 7, i % 3), 0.5)); }
function run(n) {
  let p = vec(0, 0);
  let s = 0;
  for (let i = 0; i < n; i++) {
    p = step(p, i);
    s += len2(p) * 1e-9;
  }
  return s + p.x + p.y;
}
const t = Date.now();
const r = run(10000000);
console.log("lto2", r, Date.now() - t);
