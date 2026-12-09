'use strict';
const { addBatch, addAsync, run } = require('../lib');

function chain(schedule) {
  return (n) =>
    new Promise((resolve) => {
      let i = 0;
      const step = () => {
        if (++i < n) schedule(step);
        else resolve();
      };
      schedule(step);
    });
}

addBatch('timers.setImmediate_chain', chain(setImmediate));
addBatch('timers.setTimeout0_chain', chain((f) => setTimeout(f, 0)));
addBatch('timers.nextTick_chain', chain((f) => process.nextTick(f)));
addBatch('timers.queueMicrotask_chain', chain(queueMicrotask));
addBatch('timers.promise_then_chain', (n) => {
  let p = Promise.resolve(0);
  for (let i = 0; i < n; i++) p = p.then((v) => v + 1);
  return p;
});
addBatch('timers.await_resolve_loop', async (n) => {
  let s = 0;
  for (let i = 0; i < n; i++) s += await Promise.resolve(i);
  return s;
});
addBatch('timers.promise_all_10', async (n) => {
  const ps = [];
  for (let i = 0; i < 10; i++) ps.push(Promise.resolve(i));
  for (let i = 0; i < n; i++) await Promise.all(ps);
});
addBatch('timers.new_promise_resolve', async (n) => {
  let s = 0;
  for (let i = 0; i < n; i++) s += await new Promise((r) => r(i));
  return s;
});
addBatch('timers.setTimeout_clear', (n) => {
  for (let i = 0; i < n; i++) clearTimeout(setTimeout(noop, 1000));
});
addBatch('timers.setInterval_ticks', (n) =>
  new Promise((resolve) => {
    let i = 0;
    const h = setInterval(() => {
      if (++i >= n) {
        clearInterval(h);
        resolve();
      }
    }, 1);
  })
);
addAsync('timers.timersPromises_setImmediate', () => require('timers/promises').setImmediate(1));

function noop() {}

run();
