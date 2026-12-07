function make(i) { return { x: i, y: i * 2, z: i * 3 }; }
function run(n) {
  let s = 0;
  for (let i = 0; i < n; i++) { const o = make(i); s += o.x + o.y + o.z; }
  return s;
}
const t = Date.now();
const r = run(10000000);
console.log("objects", r, Date.now() - t);
