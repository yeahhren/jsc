function collatz(n) { let steps = 0; while (n !== 1) { n = n % 2 === 0 ? n / 2 : 3 * n + 1; steps++; } return steps; }
const t = Date.now();
let m = 0;
for (let i = 1; i < 1500000; i++) { const c = collatz(i); if (c > m) m = c; }
console.log("collatz", m, Date.now() - t);
