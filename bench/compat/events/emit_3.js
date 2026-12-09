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
const EventEmitter = require("events");
const ee = new EventEmitter();
let n = 0;
ee.on("x", function (a, b) { n += a; });
ee.on("x", function (a, b) { n += b; });
ee.on("x", function (a, b) { n -= 1; });
sync("events.emit_3listeners_2args", 10000, (b) => { for (let i = 0; i < b; i++) ee.emit("x", 1, 2); });
if (n < 0) console.log(n);
