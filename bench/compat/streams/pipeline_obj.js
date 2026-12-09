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
const { Readable, Transform, Writable, pipeline } = require("stream");
function run(n) {
  return new Promise((resolve, reject) => {
    let i = 0;
    const src = new Readable({ objectMode: true, read() { this.push(i < n ? i++ : null); } });
    const tr = new Transform({ objectMode: true, transform(c, e, cb) { cb(null, c + 1); } });
    let s = 0;
    const dst = new Writable({ objectMode: true, write(c, e, cb) { s += c; cb(); } });
    pipeline(src, tr, dst, (err) => err ? reject(err) : resolve());
  });
}
async_("streams.pipeline_readable_transform_writable_obj", 20000, run);
