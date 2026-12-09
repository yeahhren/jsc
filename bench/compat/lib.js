'use strict';

const only = process.env.BENCH_ONLY || '';
const targetNs = (Number(process.env.BENCH_MS) || 1200) * 1e6;
const cases = [];
let sink;

function add(name, fn) {
  cases.push({
    name,
    batch(n) {
      let s;
      for (let i = 0; i < n; i++) s = fn(i);
      sink = s;
    },
  });
}

function addAsync(name, fn) {
  cases.push({
    name,
    async batch(n) {
      let s;
      for (let i = 0; i < n; i++) s = await fn(i);
      sink = s;
    },
  });
}

function addBatch(name, batch) {
  cases.push({ name, batch });
}

async function time(batch, n) {
  const t0 = process.hrtime.bigint();
  const r = batch(n);
  if (r && typeof r.then === 'function') await r;
  return Number(process.hrtime.bigint() - t0);
}

async function measure(c) {
  let n = 1;
  let t;
  for (;;) {
    t = await time(c.batch, n);
    if (t >= 2e7 || n >= 1 << 26) break;
    n = Math.ceil(n * Math.min(16, Math.max(2, 3e7 / Math.max(t, 1))));
  }
  n = Math.max(1, Math.round((n * 4e7) / Math.max(t, 1)));
  await time(c.batch, n);
  await time(c.batch, n);
  const samples = [];
  let total = 0;
  while ((total < targetNs || samples.length < 3) && samples.length < 400) {
    const ns = await time(c.batch, n);
    samples.push(ns);
    total += ns;
  }
  samples.sort((a, b) => a - b);
  const keep = samples.slice(0, Math.max(1, Math.ceil(samples.length * 0.75)));
  let ns = 0;
  for (const s of keep) ns += s;
  return { ops: keep.length * n, ns };
}

function emit(obj) {
  process.stdout.write(JSON.stringify(obj) + '\n');
}

async function run(cleanup) {
  let failed = false;
  for (const c of cases) {
    if (only && c.name !== only) continue;
    try {
      const { ops, ns } = await measure(c);
      emit({
        name: c.name,
        ops_per_sec: Math.round((ops / ns) * 1e9 * 100) / 100,
        ns_per_op: Math.round((ns / ops) * 100) / 100,
      });
    } catch (e) {
      failed = true;
      emit({ name: c.name, error: String((e && e.stack && String(e.stack).split('\n')[0]) || (e && e.message) || e) });
    }
  }
  if (cleanup) {
    try {
      await cleanup();
    } catch (e) {}
  }
  process.stdout.write('', () => process.exit(failed ? 1 : 0));
}

function makeText(bytes) {
  const words = ['alpha', 'bravo', 'charlie', 'delta', 'echo', 'foxtrot', 'golf', 'hotel', 'india', 'juliet', 'kilo', 'lima', 'mike', 'november', 'oscar', 'papa'];
  let seed = 12345;
  const parts = [];
  let len = 0;
  while (len < bytes) {
    seed = (seed * 1103515245 + 12345) & 0x7fffffff;
    const w = words[seed % words.length] + ((seed >> 8) % 7 === 0 ? '\n' : ' ');
    parts.push(w);
    len += w.length;
  }
  return parts.join('').slice(0, bytes);
}

function makeObject() {
  const items = [];
  for (let i = 0; i < 40; i++) {
    items.push({
      id: i,
      uuid: 'f47ac10b-58cc-4372-a567-0e02b2c3d' + String(100 + i),
      name: 'item number ' + i,
      active: i % 2 === 0,
      score: i * 1.5 + 0.25,
      tags: ['red', 'green', 'blue', 'tag' + i],
      owner: { first: 'First' + i, last: 'Last' + i, email: 'user' + i + '@example.com', age: 20 + (i % 50) },
      history: [i, i + 1, i + 2, i + 3, i + 4],
      note: null,
    });
  }
  return { version: 3, generated: '2024-01-01T00:00:00.000Z', items, meta: { total: 40, ok: true } };
}

module.exports = { add, addAsync, addBatch, run, makeText, makeObject };
