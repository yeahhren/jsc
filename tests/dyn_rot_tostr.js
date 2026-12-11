function post(s) {
  const a = s.n++;
  const b = s.n--;
  const c = s.m++;
  s.k--;
  return a + ":" + b + ":" + c + ":" + s.n + ":" + s.m + ":" + s.k;
}
function postElem(o, k) {
  const a = o[k]++;
  const b = o[k + "x"]--;
  return a + "|" + b + "|" + o[k] + "|" + o[k + "x"];
}
class P {
  #v = 1;
  bump() { const old = this.#v++; return old * 10 + this.#v; }
}
function logical(o, k, v) {
  o[k] ??= v;
  o[k + "_and"] &&= v;
  o[k + "_or"] ||= v;
  return [o[k], o[k + "_and"], o[k + "_or"]].join("/");
}
const log = [];
const acc = {
  _x: 5,
  get x() { log.push("get"); return this._x; },
  set x(v) { log.push("set" + v); this._x = v; },
};
function accPost(o) { return o.x++; }
function tpl(a, b, c) { return `<${a}|${b}|${c}>`; }
const weird = { toString() { return "W"; }, valueOf() { return 99; } };
const prim = { [Symbol.toPrimitive](h) { return "hint:" + h; } };
const thrower = { toString() { throw new Error("boom"); } };
let out = [];
let sum = 0;
for (let i = 0; i < 3000; i++) {
  const s = { n: i, m: "7", k: 2n };
  const r = post(s);
  if (i % 997 === 0) out.push(r);
  const o = { a: i, ax: "3" };
  const r2 = postElem(o, "a");
  if (i % 991 === 0) out.push(r2);
  const p = new P();
  sum += p.bump();
  const q = { z: i % 3 === 0 ? null : 1, z_and: i % 2, z_or: i % 2 };
  const r3 = logical(q, "z", "v" + (i % 5));
  if (i % 499 === 0) out.push(r3);
  const t = tpl(i, i % 2 ? weird : prim, i % 3 ? -0 : i % 5 ? null : undefined);
  if (i % 773 === 0) out.push(t);
  sum += t.length;
}
for (let i = 0; i < 2000; i++) {
  try { tpl(1, thrower, 2); } catch (e) { if (i === 0) out.push(e.message); }
  try { tpl(Symbol("s"), 1, 2); } catch (e) { if (i === 0) out.push(e.constructor.name); }
  const big = `${10n ** 20n}:${1.5}:${[1, [2, 3]]}:${{}}:${true}`;
  if (i === 0) out.push(big);
}
out.push(accPost(acc), acc._x, log.join(","));
console.log(out.join("\n"));
console.log(sum);
