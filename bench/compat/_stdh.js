"use strict";
const clock = typeof performance !== "undefined" && performance.now ? () => performance.now() : () => Date.now();

function run(name, fn) {
  let n = 64;
  for (;;) {
    const a = clock();
    fn(n);
    const d = clock() - a;
    if (d >= 40) break;
    n *= d < 5 ? 8 : 2;
  }
  let total = 0;
  let iters = 0;
  const start = clock();
  while (clock() - start < 1000) {
    const a = clock();
    fn(n);
    total += clock() - a;
    iters += n;
  }
  const ns = (total * 1e6) / iters;
  console.log(JSON.stringify({ name, ops_per_sec: Math.round(1e9 / ns), ns_per_op: Math.round(ns * 100) / 100 }));
}

module.exports = { run };
