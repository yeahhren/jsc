function run(n) {
  const a = [];
  for (let i = 0; i < n; i++) a.push(i * 2);
  let s = 0;
  for (let i = 0; i < a.length; i++) s += a[i];
  return s + a.map(x => x + 1).filter(x => x % 3 === 0).reduce((p, c) => p + c, 0);
}
const t = Date.now();
const r = run(3000000);
console.log("arrays", r, Date.now() - t);
