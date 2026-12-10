function* range(n) { for (let i = 0; i < n; i++) yield i; }
function* pairs(n) { for (let i = 0; i < n; i++) { yield i; yield -i * 0.5; } }
function* take(g, k) { let i = 0; for (const x of g) { if (i++ >= k) return; yield x; } }
const t = Date.now();
let s = 0;
for (const x of range(3000000)) s += x;
for (const x of pairs(1000000)) s += x;
const it = range(1000000);
for (let r = it.next(); !r.done; r = it.next()) s += r.value;
for (const x of take(range(1e9), 500000)) s += x;
console.log("gen_iter", s, Date.now() - t);
