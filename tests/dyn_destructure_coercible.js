function f({ a, b = 2 }) { return a + b; }
function g([x, y] = [1, 2]) { return x * y; }
function h(o) { const { p, q: { r } = { r: 7 } } = o; return p + r; }
function k(o) { let s = 0; for (const { v } of o) s += v; return s; }
let total = 0;
const errs = [];
for (let i = 0; i < 5000; i++) {
  total += f({ a: i });
  total += f({ a: 1, b: i });
  total += f(i % 2 ? "str" : 5) === undefined ? 0 : 1;
  total += g();
  total += h({ p: i, q: i % 3 ? undefined : { r: 1 } });
  total += k([{ v: 1 }, { v: i }]);
  if (i % 1000 === 0) {
    try { f(null); } catch (e) { errs.push(e.constructor.name + ": " + e.message); }
    try { f(); } catch (e) { errs.push(e.constructor.name + ": " + e.message); }
    try { h({ p: 1, q: null }); } catch (e) { errs.push(e.constructor.name + ": " + e.message); }
    try { k([{ v: 1 }, null]); } catch (e) { errs.push(e.constructor.name + ": " + e.message); }
  }
}
console.log(total);
console.log(errs.length, errs.slice(0, 4).map((s) => s.split(":")[0]).join(","));
