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
const { Writable } = require("stream");
let s = 0;
const w = new Writable({ objectMode: true, write(c, e, cb) { s += c; cb(); } });
sync("streams.writable_write_sync", 20000, (b) => { for (let i = 0; i < b; i++) w.write(i); });
if (s < 0) console.log(s);
