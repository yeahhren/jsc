const out = [];
const texts = ['1', '-0', '1.5', '"s"', 'true', 'null', '[1,2,{"a":[3]}]', '{"x":1,"y":"z","n":null}', ' 42 ', '1e400', '"\\u0041"'];
for (let rep = 0; rep < 400; rep++) {
  const r = [];
  for (let i = 0; i < texts.length; i++) {
    const v = JSON.parse(texts[i]);
    r.push(Object.is(v, -0) ? '-0' : typeof v === 'object' && v !== null ? JSON.stringify(v) : String(v));
  }
  if (rep === 399) out.push(r.join(' '));
}
out.push(String(JSON.parse(5)) + ' ' + String(JSON.parse(true)) + ' ' + JSON.parse('[1]', (k, v) => Array.isArray(v) ? v.length : v * 10));
for (const bad of ['', '{', '[1,]', 'undefined', "'x'"]) {
  try { JSON.parse(bad); out.push('ok?'); } catch (e) { out.push(e.constructor.name); }
}
const vals = [1, -0, NaN, 'a"b', null, undefined, () => 1, Symbol('q'), [undefined, () => 1], { a: undefined, b: 2 }, { toJSON() { return 'tj'; } }, new Date(0), [1, [2, [3]]]];
let sr = [];
for (let rep = 0; rep < 300; rep++) {
  sr = [];
  for (let i = 0; i < vals.length; i++) sr.push(String(JSON.stringify(vals[i])));
}
out.push(sr.join(' '));
let gets = 0;
const g = { get x() { gets++; return gets; } };
for (let i = 0; i < 300; i++) JSON.stringify(g);
out.push(gets + ' ' + JSON.stringify(g));
try { const c = {}; c.c = c; JSON.stringify(c); } catch (e) { out.push(e.constructor.name); }
try { JSON.stringify(10n); } catch (e) { out.push(e.constructor.name); }
out.push(JSON.stringify({ a: 1, b: [1, 2] }, null, 2).length + ' ' + JSON.stringify({ a: 1, b: 2 }, ['a']));
const saved = JSON.parse;
JSON.parse = s => 'patched:' + s;
let p = '';
for (let i = 0; i < 300; i++) p = JSON.parse('1');
out.push(p);
JSON.parse = saved;
for (let i = 0; i < 300; i++) p = JSON.parse('[7]');
out.push(JSON.stringify(p));
const objs = [{ a: 1, b: 'x' }, [5, 6], { 2: 'two', 1: 'one', z: 0 }, Object.create({ inh: 1 }, { own: { value: 1, enumerable: true }, hid: { value: 2 } }), { get g() { return 'got'; } }, new Proxy({ p: 1 }, { ownKeys: () => ['p', 'q'], getOwnPropertyDescriptor: (t, k) => ({ value: k, enumerable: true, configurable: true }) })];
let ol = '';
for (let rep = 0; rep < 300; rep++) {
  ol = '';
  for (let i = 0; i < objs.length; i++) ol += JSON.stringify(Object.keys(objs[i])) + JSON.stringify(Object.values(objs[i])) + JSON.stringify(Object.entries(objs[i])) + ' ';
}
out.push(ol);
out.push(JSON.stringify(Object.keys('ab')) + JSON.stringify(Object.values('ab')) + JSON.stringify(Object.entries(7)));
try { Object.keys(null); } catch (e) { out.push(e.constructor.name); }
const savedKeys = Object.keys;
Object.keys = () => ['patched'];
let pk;
for (let i = 0; i < 300; i++) pk = Object.keys({ a: 1 });
Object.keys = savedKeys;
out.push(pk.join(',') + ' ' + Object.keys({ b: 2 }).join(','));
console.log(out.join('\n'));
