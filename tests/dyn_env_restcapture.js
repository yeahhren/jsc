class Semaphore {
  #permits;
  #queue = [];
  constructor(permits = 1) { this.#permits = permits; }
  get available() { return this.#permits; }
  acquire() {
    if (this.#permits > 0) { this.#permits--; return Promise.resolve(this.#releaser()); }
    return new Promise((resolve) => this.#queue.push(resolve)).then(() => this.#releaser());
  }
  #releaser() { let done = false; return () => { if (done) return; done = true; this.#release(); }; }
  #release() { const next = this.#queue.shift(); if (next) next(); else this.#permits++; }
  async run(fn) { const release = await this.acquire(); try { return await fn(); } finally { release(); } }
}
function limit(c) { const sem = new Semaphore(c); const run = (fn, ...args) => sem.run(() => fn(...args)); return run; }
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function restArrow(...xs) { return () => xs.join("+"); }
function restDefault(a = 1, ...xs) { return () => a + ":" + xs.length; }
function restLater(...xs) { const f = () => xs.length; xs.push(9); return f; }
function restLoop(...xs) { const fs = []; for (let i = 0; i < xs.length; i++) fs.push(() => xs[i] * i); return fs.map((f) => f()).join(","); }
const arrowRest = (...xs) => () => xs.reduce((a, b) => a + b, 0);
function restHot(...xs) { return () => xs[0] + xs.length; }

console.log("sync", restArrow(1, 2, 3)(), restArrow()(), restDefault(undefined, 4, 5)(), restLater(1)(), restLoop(3, 4, 5), arrowRest(1, 2, 3)());
let hot = 0;
for (let i = 0; i < 20000; i++) hot += restHot(i, 1, 2)();
console.log("hot", hot);

(async () => {
  try {
    const lim = limit(2); let active = 0, peak = 0; const order = [];
    await Promise.all([1, 2, 3, 4, 5].map((n) => lim(async () => { active++; peak = Math.max(peak, active); await sleep(5); active--; order.push(n); })));
    console.log("ok", peak, order.length);
    const lim2 = limit(1);
    const r = await Promise.all([[1, 2], [3], []].map((a) => lim2(async (...xs) => { await null; return xs.length; }, ...a)));
    console.log("args", r.join(","));
  } catch (e) { console.log("ERR", e.stack); }
})();
