function counter() { let c = 0; return () => ++c; }
function run(n) {
  const f = counter();
  let s = 0;
  for (let i = 0; i < n; i++) s += f();
  return s;
}
const t = Date.now();
const r = run(30000000);
console.log("closures", r, Date.now() - t);
