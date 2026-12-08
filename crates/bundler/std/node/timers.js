"use strict";
const t = { setTimeout, clearTimeout, setInterval, clearInterval, setImmediate, clearImmediate };
const promises = {
  setTimeout: (ms, value, opts) => new Promise((resolve, reject) => {
    const signal = opts && opts.signal;
    if (signal && signal.aborted) return reject(Object.assign(new Error("The operation was aborted"), { name: "AbortError", code: "ABORT_ERR" }));
    const h = setTimeout(() => resolve(value), ms);
    if (opts && opts.ref === false && h.unref) h.unref();
    if (signal) signal.addEventListener("abort", () => { clearTimeout(h); reject(Object.assign(new Error("The operation was aborted"), { name: "AbortError", code: "ABORT_ERR" })); }, { once: true });
  }),
  setImmediate: (value) => new Promise((resolve) => setImmediate(() => resolve(value))),
  async *setInterval(ms, value) { for (;;) { await promises.setTimeout(ms); yield value; } },
  scheduler: { wait: (ms) => promises.setTimeout(ms), yield: () => promises.setImmediate() },
};
module.exports = { ...t, promises };
