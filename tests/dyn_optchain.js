const out = [];
function get(o) { return o?.a?.b; }
function getc(o, k) { return o?.[k]?.[0]; }
function call(o) { return o.f?.(2); }
function callm(o) { return o?.m(3); }
function callopt(o) { return o?.g?.(4) ?? "none"; }
function callthis(o) { return o.h?.(); }
function del(o) { return delete o?.a; }
function deep(o) { return o?.a.b.c; }
function paren(o) { return (o?.a)?.b; }
function priv(x) { return x?.read(); }
class P {
  #v = 7;
  read() { return this.#v; }
  static peek(p) { return p?.#v; }
}
function spreadcall(o, args) { return o?.f?.(...args); }
function inLoop(list) {
  let s = 0;
  for (let i = 0; i < list.length; i++) s += list[i]?.n ?? 1;
  return s;
}
const objs = [
  { a: { b: 1 }, f: (x) => x * 10, m(x) { return x + 1; }, g(x) { return x * 3; }, h() { return this === objs[0]; } },
  { a: null },
  null,
  undefined,
  { a: { b: { c: 5 } } },
  { a: {} },
];
for (let rep = 0; rep < 2000; rep++) {
  for (let i = 0; i < objs.length; i++) {
    const o = objs[i];
    const r = [get(o), getc({ k: [i] }, "k"), getc(o, "a"), callopt(o), paren(o), priv(i % 2 ? new P() : null), P.peek(i % 3 ? new P() : undefined), spreadcall(o, [i, 1])];
    if (o) r.push(call(o), callthis(o));
    if (o && o.m) r.push(callm(o));
    if (i === 4) r.push(deep(o));
    if (rep === 0) out.push(JSON.stringify(r));
  }
}
let thrown = 0;
for (let i = 0; i < 1000; i++) {
  try { deep({ a: {} }); } catch (e) { thrown += e instanceof TypeError ? 1 : 0; }
  try { callm({}); } catch (e) { thrown += e instanceof TypeError ? 1 : 0; }
}
const d1 = { a: 1 };
out.push(del(d1), JSON.stringify(d1), del(null), del(undefined));
out.push(inLoop([{ n: 2 }, null, { n: 3 }, undefined, {}]), thrown);
let side = 0;
const tick = () => { side++; return null; };
for (let i = 0; i < 500; i++) tick()?.x.y.z(side++);
out.push(side);
console.log(out.join("\n"));

