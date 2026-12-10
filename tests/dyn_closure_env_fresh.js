function arrowFactory(k) { return (x) => x * 2 + k; }
function freshEach(n) {
  let s = 0;
  let bad = 0;
  for (let i = 0; i < n; i++) {
    const f = arrowFactory(i & 15);
    const r = f(i);
    if (r !== i * 2 + (i & 15)) { if (bad < 5) console.log("bad", i, r, i * 2 + (i & 15)); bad++; }
    s += r;
  }
  return [s, bad];
}
console.log(freshEach(2000000).join(" "));

function counter(start) {
  let n = start;
  return () => { n += 1; return n; };
}
function rotate(m) {
  const fs = [counter(0), counter(1000), counter(2000), counter(3000)];
  let s = 0;
  for (let i = 0; i < m; i++) {
    const f = i % 1000 < 500 ? fs[0] : fs[(i >> 3) & 3];
    s += f();
  }
  return s + ":" + fs.map((f) => f()).join(",");
}
console.log(rotate(400000));

function swapEvery(m) {
  let g = counter(0);
  let s = 0;
  for (let i = 0; i < m; i++) {
    if (i % 777 === 0) g = counter(i);
    s += g();
  }
  return s;
}
console.log(swapEvery(300000));
