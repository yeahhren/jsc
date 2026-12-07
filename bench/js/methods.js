class Vec {
  constructor(x, y) { this.x = x; this.y = y; }
  add(o) { return new Vec(this.x + o.x, this.y + o.y); }
  dot(o) { return this.x * o.x + this.y * o.y; }
}
function run(n) {
  let v = new Vec(0, 0);
  const d = new Vec(1, 2);
  let s = 0;
  for (let i = 0; i < n; i++) { v = v.add(d); s += v.dot(d); }
  return s;
}
const t = Date.now();
const r = run(5000000);
console.log("methods", r, Date.now() - t);
