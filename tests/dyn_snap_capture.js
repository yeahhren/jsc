function call(f) { return f(); }
function limit() { const run = (fn, ...args) => call(() => fn(...args)); return run; }
console.log("rest-spread", limit()((a, b) => a + b, 2, 3));
function restLen(fn, ...args) { return call(() => args.length); }
console.log("rest-len", restLen(0, 1, 2));
function restElem(...args) { const g = () => args[1]; return g() + args.length; }
console.log("rest-elem", restElem(4, 5, 6));
function outer() { return function (fn, ...args) { return call(() => fn(...args)); }; }
console.log("rest-fn", outer()((a) => a * 2, 7));
function restMix(a, ...rest) { let s = 0; for (let i = 0; i < rest.length; i++) s += rest[i]; return s + call(() => rest.length + a); }
console.log("rest-mix", restMix(1, 2, 3, 4));
function objCap(n) { const o = { a: n, b: n + 1 }; const f = () => o.a + o.b; return f(); }
console.log("obj", objCap(3));
function objCap2(n) { const o = { a: n }; const f = () => o; return f() === f() && f().a === n; }
console.log("obj-id", objCap2(5));
function arrCap(n) { const a = [n, n + 1, n + 2]; let s = 0; for (let i = 0; i < a.length; i++) s += a[i]; return s + call(() => a.length); }
console.log("arr", arrCap(1));
function numCap(n) { let s = 0; for (let i = 0; i < n; i++) s += i; const k = s * 2; return call(() => k + s); }
console.log("num", numCap(10));
class Sem {
  #q = [];
  #p;
  constructor(p) { this.#p = p; }
  async run(fn) { this.#p--; try { return await fn(); } finally { this.#p++; } }
}
function lim(c) { const sem = new Sem(c); return (fn, ...args) => sem.run(() => fn(...args)); }
let hot = 0;
for (let i = 0; i < 2000; i++) { hot += restLen(0, i, i) + restElem(i, 1, 2) + objCap(i) + arrCap(i) + numCap(3); }
console.log("hot", hot);
(async () => {
  const l = lim(2);
  const r = await Promise.all([1, 2, 3].map((n) => l(async (x, y) => x + y + n, 10, 20)));
  console.log("sem", r.join());
})();
