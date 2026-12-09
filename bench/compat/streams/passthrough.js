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
const { PassThrough, Writable } = require("stream");
function run(n) {
  return new Promise((resolve) => {
    const pt = new PassThrough({ objectMode: true });
    let c = 0;
    const dst = new Writable({ objectMode: true, write(x, e, cb) { if (++c === n) resolve(); cb(); } });
    pt.pipe(dst);
    for (let i = 0; i < n; i++) pt.write(i);
  });
}
async_("streams.passthrough_pipe_obj", 20000, run);
