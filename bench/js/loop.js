function loop(n) { let s = 0; for (let i = 0; i < n; i++) { s += i * 2; } return s; }
const t = Date.now();
const r = loop(300000000);
console.log("loop", r, Date.now() - t);
