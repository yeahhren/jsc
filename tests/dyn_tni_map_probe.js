const out = [];
const show = v => Object.is(v, -0) ? '-0' : typeof v === 'object' && v !== null ? JSON.stringify(v) : String(v);
function hot(m, ks) {
  let r = '';
  for (let rep = 0; rep < 600; rep++) {
    r = '';
    for (let i = 0; i < ks.length; i++) r += show(m.get(ks[i])) + (m.has(ks[i]) ? 'y' : 'n') + ',';
  }
  return r;
}
function hotSet(s, ks) {
  let r = '';
  for (let rep = 0; rep < 600; rep++) {
    r = '';
    for (let i = 0; i < ks.length; i++) r += s.has(ks[i]) ? 'y' : 'n';
  }
  return r;
}
const m = new Map();
m.set(0, 'zero').set(1, 'one').set(-5, 'm5').set(2147483647, 'max').set(-2147483648, 'min').set(1.5, 'f').set(NaN, 'nan');
m.set('a', 'A').set('', 'E').set('k' + 1, 'K1').set(undefined, 'U').set(null, 'N').set(true, 'T');
out.push(hot(m, [0, -0, 1, 1.0, 2 - 1, -5, 2147483647, -2147483648, 1.5, NaN, 2, -1, 'a', 'k1', 'k' + (2 - 1), '', 'b', undefined, null, true, false, 3e9]));
const ints = new Map();
for (let i = -300; i < 300; i++) ints.set(i * 7, i);
let s1 = 0;
for (let r = 0; r < 20; r++) for (let i = -2200; i < 2200; i++) { const v = ints.get(i); if (v !== undefined) s1 += v; if (ints.has(i)) s1++; }
out.push(s1);
const strs = new Map();
const made = [];
for (let i = 0; i < 2000; i++) { const k = 'key' + i; made.push(k); strs.set(k, i); }
let s2 = 0;
for (let r = 0; r < 5; r++) for (let i = 0; i < 2500; i++) {
  const fresh = 'key' + i;
  const v1 = strs.get(fresh);
  const v2 = strs.get(i < 2000 ? made[i] : fresh);
  if (v1 !== v2) s2 += 1000000;
  if (v1 !== undefined) s2 += v1;
  if (strs.has(fresh)) s2++;
}
out.push(s2);
for (let i = 0; i < 2000; i += 3) strs.delete(made[i]);
let s3 = 0;
for (let r = 0; r < 5; r++) for (let i = 0; i < 2000; i++) { if (strs.has(made[i])) s3++; const v = strs.get('key' + i); if (v !== undefined) s3 += v; }
out.push(s3, strs.size);
const set = new Set([0, 1, 'x', 'y' + 'z', -7, 0.5]);
out.push(hotSet(set, [0, -0, 1, 'x', 'yz', 'y', -7, 0.5, 2, NaN, undefined]));
const sub = new (class extends Map {})([[1, 'sub'], ['s', 'S']]);
out.push(hot(sub, [1, 's', 2]));
const objs = new Map();
const o1 = {}, o2 = {};
objs.set(o1, 'o1');
out.push(hot(objs, [o1, o2, 1, 'o1']));
const big = new Map([[10n, 'ten']]);
out.push(hot(big, [10n, 10, '10']));
const sym = Symbol('q');
const syms = new Map([[sym, 'sym']]);
out.push(hot(syms, [sym, Symbol('q'), 'q']));
function bad(f) { try { return show(f()); } catch (e) { return e.constructor.name; } }
const g = Map.prototype.get, h = Map.prototype.has, sh = Set.prototype.has;
let br = '';
for (let i = 0; i < 400; i++) br = [bad(() => g.call(new Set([1]), 1)), bad(() => h.call(new Set([1]), 1)), bad(() => sh.call(new Map([[1, 1]]), 1)), bad(() => g.call(new WeakMap(), {})), bad(() => sh.call({}, 1))].join(' ');
out.push(br);
const grow = new Map();
let s4 = 0;
for (let i = 0; i < 5000; i++) { grow.set(i, i * 2); grow.set('g' + i, i); if (grow.get(i >> 1) === (i >> 1) * 2) s4++; if (grow.has('g' + (i >> 1))) s4++; if (i % 7 === 0) grow.delete(i >> 2); }
out.push(s4, grow.size);
const cleared = new Map([[1, 1], ['a', 2]]);
let s5 = '';
for (let i = 0; i < 300; i++) { if (i === 150) cleared.clear(); s5 = show(cleared.get(1)) + show(cleared.has('a')); }
out.push(s5);
const live = new Map([[1, { n: 1 }]]);
let keep;
for (let i = 0; i < 1000; i++) { keep = live.get(1); live.set(1, { n: i }); }
out.push(keep.n, live.get(1).n);
const ow = new Map();
for (let i = 0; i < 500; i++) ow.set(i, { v: i });
ow.set('s', 0).set(2.5, 'x').set(-0, 'z');
for (let r = 0; r < 200; r++) for (let i = 0; i < 500; i++) { ow.set(i, { v: i + r, pad: [r, i] }); ow.set('s', ow.get('s') + 1); ow.set(2.5, 'x' + (r & 3)); ow.set(r & 1 ? 0 : -0, r); }
let s6 = 0;
for (const [k, v] of ow) s6 += typeof v === 'object' ? v.v + v.pad[0] : typeof v === 'number' ? v : v.length;
out.push(s6, ow.size, ow.set(1, 5) === ow, ow.get(1), ow.get(2.5), ow.get(0), ow.get(-0), [...ow.keys()].slice(-3).map(show).join(','));
const dk = new Map([[1.25, 'a'], [3, 'b'], [-0, 'c']]);
let s7 = '';
for (let i = 0; i < 500; i++) { const x = (i % 5) * 0.25 + 0.75; s7 = show(dk.get(x)) + show(dk.has(x * 2)) + show(dk.get(i * 0)) + show(dk.has(-0)); }
out.push(s7);
console.log(out.join('\n'));
