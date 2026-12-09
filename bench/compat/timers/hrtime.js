"use strict";
const NOW = () => Number(process.hrtime.bigint());
const BUDGET = 1.2e9;
function report(name, ops, ns) {
  const ops_per_sec = ops / (ns / 1e9);
  console.log(JSON.stringify({ name, ops_per_sec: Math.round(ops_per_sec), ns_per_op: +(ns / ops).toFixed(2) }));
}
function sync(name, batch, fn) {
  fn(batch);
  let ops = 0;
  const t0 = NOW();
  let el = 0;
  do { fn(batch); ops += batch; el = NOW() - t0; } while (el < BUDGET);
  report(name, ops, el);
}
async function async_(name, batch, fn) {
  await fn(batch);
  let ops = 0;
  const t0 = NOW();
  let el = 0;
  do { await fn(batch); ops += batch; el = NOW() - t0; } while (el < BUDGET);
  report(name, ops, el);
}
let s = 0;
sync("timers.performance_now", 100000, (b) => { for (let i = 0; i < b; i++) s += performance.now(); });
sync("timers.hrtime_bigint", 100000, (b) => { for (let i = 0; i < b; i++) s += Number(process.hrtime.bigint() & 1n); });
sync("timers.hrtime_array", 100000, (b) => { for (let i = 0; i < b; i++) s += process.hrtime()[1]; });
if (s < 0) console.log(s);
