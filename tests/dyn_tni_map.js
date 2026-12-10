const out = [];
const show = v => typeof v === 'object' && v !== null ? (v instanceof Map ? 'Map' + v.size : v instanceof Set ? 'Set' + v.size : JSON.stringify(v)) : Object.is(v, -0) ? '-0' : String(v);
const obj = { o: 1 };
const keys = ['a', 'b', '', 'a' + 'b', 1, -0, 0, NaN, 2.5, 2 ** 31, -1, null, undefined, true, false, obj, Symbol.for('s'), 10n];
function mapOps(m) {
  const r = [];
  for (let i = 0; i < keys.length; i++) r.push(show(m.set(keys[i], i)));
  for (let i = 0; i < keys.length; i++) r.push(show(m.get(keys[i])) + show(m.has(keys[i])));
  r.push(show(m.get('missing')) + show(m.has({ o: 1 })) + show(m.get(0)) + show(m.get(-0)));
  r.push(show(m.delete('a')) + show(m.delete('a')) + show(m.has('a')) + show(m.get('a')) + show(m.delete(NaN)) + show(m.has(NaN)));
  r.push(show(m.set('a', 'again').get('a')) + show(m.size) + [...m.keys()].map(String).join(','));
  return r.join(' ');
}
function setOps(s) {
  const r = [];
  for (let i = 0; i < keys.length; i++) r.push(show(s.add(keys[i])));
  for (let i = 0; i < keys.length; i++) r.push(show(s.has(keys[i])));
  r.push(show(s.add('a')) + show(s.has(-0)) + show(s.delete(0)) + show(s.has(0)) + show(s.delete(0)) + show(s.has('missing')));
  r.push([...s].map(String).join(','));
  return r.join(' ');
}
for (let rep = 0; rep < 3; rep++) {
  out.push(mapOps(new Map()));
  out.push(setOps(new Set()));
}
class M2 extends Map {}
class S2 extends Set {}
out.push(mapOps(new M2()));
out.push(setOps(new S2()));
const fake = { get(k) { return 'fake' + k; }, set(k, v) { return 'fs'; }, has() { return 'fh'; }, delete() { return 'fd'; }, add() { return 'fa'; } };
out.push(show(fake.get(1)) + show(fake.set(1, 2)) + show(fake.has(1)) + show(fake.delete(1)) + show(fake.add(1)));
const wm = new WeakMap();
const ws = new WeakSet();
out.push(show(wm.set(obj, 5) === wm) + show(wm.get(obj)) + show(wm.has(obj)) + show(wm.delete(obj)) + show(wm.has(obj)));
out.push(show(ws.add(obj) === ws) + show(ws.has(obj)) + show(ws.delete(obj)) + show(ws.has(obj)));
function bad(f) {
  try { return show(f()); } catch (e) { return e.constructor.name; }
}
const MP = Map.prototype;
const SP = Set.prototype;
out.push([bad(() => MP.get.call(new Set(), 1)), bad(() => MP.set.call({}, 1, 2)), bad(() => MP.has.call(1, 1)), bad(() => MP.delete.call(null, 1)), bad(() => SP.add.call(new Map(), 1)), bad(() => SP.has.call('s', 1)), bad(() => SP.delete.call(undefined, 1))].join(' '));
function poly(c, k) { return c.has(k); }
const pm = new Map([['x', 1]]);
const ps = new Set(['x']);
let pt = '';
for (let i = 0; i < 400; i++) pt = show(poly(pm, 'x')) + show(poly(ps, 'x')) + show(poly(fake, 'x')) + show(poly(new WeakSet(), obj));
out.push(pt);
const saved = MP.get;
MP.get = function (k) { return 'patched' + k; };
const pmm = new Map([[1, 2]]);
let pg = '';
for (let i = 0; i < 300; i++) pg = pmm.get(1);
out.push(pg);
MP.get = saved;
for (let i = 0; i < 300; i++) pg = pmm.get(1);
out.push(show(pg));
const big = new Map();
const bigs = new Set();
let acc = 0;
for (let i = 0; i < 5000; i++) {
  const k = 'k' + (i % 700);
  const v = big.get(k);
  if (v === undefined) big.set(k, i); else { acc += v; if (i % 3 === 0) big.delete(k); }
  if (bigs.has(i % 300)) bigs.delete(i % 300); else bigs.add(i % 300);
}
out.push(acc + ' ' + big.size + ' ' + bigs.size);
const chain = new Map().set('a', 1).set('b', 2).set('a', 3);
out.push([...chain].join(';') + ' ' + [...new Set().add(1).add(2).add(1)].join(','));
const live = new Map([[1, 1], [2, 2], [3, 3]]);
const seen = [];
for (const [k] of live) { seen.push(k); if (k === 1) { live.delete(2); live.set(4, 4); } }
out.push(seen.join(','));
console.log(out.join('\n'));
