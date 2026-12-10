const ops = [(x) => x + 1, (x) => x * 2];
function pipe(x) { return ops.reduce((a, f) => f(a), x); }
function sumFrom(x, list) { return list.reduce((a, v) => a + v, x); }
function concatFrom(s) { return ["a", "b"].reduce((a, v) => a + v, s); }
function nested(x) {
  let t = 0;
  for (let i = 0; i < 3; i++) {
    const base = x + i;
    t += [1, 2, 3].reduce((a, v) => a * v, base);
  }
  return t;
}
function objAcc(seed) { return [["k", 1], ["j", 2]].reduce((o, [k, v]) => { o[k] = v + seed.n; return o; }, seed); }
function counts(words, init) { return words.reduce((m, w) => { m[w] = (m[w] || 0) + 1; return m; }, init); }
function noInit(list) { return list.reduce((a, v) => a + v); }
function constInit(list) { return list.reduce((a, v) => a + v, 100); }
let acc = 0;
const out = [];
for (let i = 0; i < 4000; i++) {
  const r = [pipe(i), sumFrom(i, [1, 2, 3]), concatFrom("x" + (i % 3)), nested(i), JSON.stringify(objAcc({ n: i % 5 })), JSON.stringify(counts(["a", "b", "a"], { z: i % 2 })), noInit([i, 1, 2]), constInit([i])];
  acc += JSON.stringify(r).length + r[0] + r[3];
  if (i < 4) out.push(JSON.stringify(r));
}
console.log(out.join("\n"));
console.log(acc);
