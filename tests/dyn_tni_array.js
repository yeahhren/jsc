const out = [];
const show = a => JSON.stringify(a, (k, v) => v === undefined ? 'U' : Object.is(v, -0) ? '-0' : v) + ' ' + (Array.isArray(a) ? a.length + ' ' + Object.keys(a).join(',') : '');
const log = [];
const cb = tag => function (v, i, arr) { log.push(tag + i + ':' + String(v) + (arr === undefined ? '!' : '') + (this && this.t ? this.t : '')); return typeof v === 'number' ? v * 2 : v; };
const holey = [1, , 3, , 5];
const mixed = [1, 'a', null, undefined, NaN, -0, 0, { x: 1 }, [2], true];
const doubles = [1.5, 2.5, NaN, -0, 3.25];
const sources = [holey, mixed, doubles, [], [7], { length: 3, 0: 'x', 2: 'z' }, 'str'];
const ctx = { t: '#' };
for (const s of sources) {
  log.length = 0;
  const A = Array.prototype;
  out.push(show(A.map.call(s, cb('m'), ctx)));
  out.push(show(A.filter.call(s, (v, i) => i % 2 === 0)));
  A.forEach.call(s, cb('f'));
  out.push(show(A.some.call(s, v => v === 3)) + show(A.every.call(s, v => v !== 'q')));
  out.push(show(A.find.call(s, v => v === undefined)) + show(A.findIndex.call(s, v => v === undefined)));
  out.push(show(A.find.call(s, (v, i) => i === 2)) + show(A.findIndex.call(s, v => v === 'nope')));
  out.push(show(A.reduce.call(s.length ? s : [0], (a, v, i) => a + '|' + i + String(v))));
  out.push(show(A.reduce.call(s, (a, v) => a + 1, 0)));
  out.push(show(A.indexOf.call(s, 3)) + show(A.indexOf.call(s, NaN)) + show(A.includes.call(s, NaN)) + show(A.includes.call(s, undefined)) + show(A.indexOf.call(s, undefined)) + show(A.indexOf.call(s, -0)) + show(A.includes.call(s, 0, 2)) + show(A.indexOf.call(s, 'a', -3)));
  out.push(log.join(' '));
}
try { [].reduce((a, b) => a); } catch (e) { out.push(e.constructor.name + ': ' + e.message); }
try { [, ,].reduce((a, b) => a); } catch (e) { out.push(e.constructor.name); }
out.push(show([, 5, ,].reduce((a, b) => a + b)));
out.push(show([1, 2, 3].reduce((a, b) => a + b, undefined)));
function badCallbacks(bad) {
  const ms = ['map', 'filter', 'forEach', 'some', 'every', 'find', 'findIndex', 'reduce'];
  for (let j = 0; j < ms.length; j++) {
    const m = ms[j];
    try { [1][m](bad); out.push(m + ' ok'); } catch (e) { out.push(m + ' ' + e.constructor.name); }
  }
}
[undefined, null, 1, {}, 'f'].forEach(badCallbacks);
try { Array.prototype.map.call(null, x => x); } catch (e) { out.push('null this ' + e.constructor.name); }
try { Array.prototype.forEach.call(undefined, x => x); } catch (e) { out.push('undef this ' + e.constructor.name); }
const ord = [];
const prox = new Proxy([10, 20, , 40], {
  get(t, k, r) { ord.push('g' + String(k)); return Reflect.get(t, k, r); },
  has(t, k) { ord.push('h' + String(k)); return Reflect.has(t, k); },
});
out.push(show(Array.prototype.map.call(prox, x => x + 1)));
out.push(ord.join(' '));
ord.length = 0;
Array.prototype.filter.call(prox, x => true); Array.prototype.find.call(prox, x => false); Array.prototype.reduce.call(prox, (a, b) => a + b);
out.push(ord.join(' '));
const getters = [1, 2, 3];
Object.defineProperty(getters, 1, { get() { out.push('getter'); return 99; } });
out.push(show(getters.map(x => x)) + show(getters.filter(x => x > 50)) + show(getters.indexOf(99)) + show(getters.includes(99)));
Array.prototype[1] = 'P';
out.push(show([0, , 2].map(x => x)) + show([0, , 2].filter(x => true)) + show([0, , 2].indexOf('P')) + show([0, , 2].includes('P')) + show([0, , 2].find(x => x === 'P')));
delete Array.prototype[1];
Object.prototype[2] = 'OP';
out.push(show([0, 1, ,].map(x => x)) + show([0, 1, ,].some(x => x === 'OP')));
delete Object.prototype[2];
const mut = [1, 2, 3, 4, 5];
out.push(show(mut.map((x, i) => { if (i === 1) { mut.pop(); mut[3] = 'z'; } return x; })));
const grow = [1, 2];
out.push(show(grow.filter((x, i) => { grow.push(i); return true; })) + show(grow));
const shrink = [1, 2, 3, 4];
let visits = 0;
shrink.forEach((x, i) => { visits++; shrink.length = 2; });
out.push(visits);
class MyArr extends Array {}
const ma = MyArr.from([1, 2, 3]);
out.push((ma.map(x => x) instanceof MyArr) + ' ' + (ma.filter(x => x) instanceof MyArr) + ' ' + ma.map(x => x).length);
const sp = [1, 2, 3];
sp.constructor = { [Symbol.species]: function (n) { out.push('species ' + n); return { length: 0 }; } };
out.push(JSON.stringify(sp.map(x => x * 3)) + JSON.stringify(sp.filter(x => x > 1)));
const big = [];
for (let i = 0; i < 1000; i++) big.push(i);
let acc = 0;
for (let r = 0; r < 200; r++) {
  acc += big.map(x => x * 2).filter(x => x % 3 === 0).reduce((a, b) => a + b, 0);
  big.forEach(x => { acc += x & 1; });
  acc += big.some(x => x === r) ? 1 : 0;
  acc += big.every(x => x >= 0) ? 1 : 0;
  acc += big.find(x => x > r) + big.findIndex(x => x === r * 2) + big.indexOf(r) + (big.includes(r + 0.5) ? 1 : 0);
  const f = x => x + r;
  acc += big.map(f).length + big.reduce(function (a, b) { return a > b ? a : b; });
}
out.push(acc);
const st = [];
for (let i = 0; i < 10000; i++) st.push(i * 0.5);
let s2 = 0;
while (st.length) s2 += st.pop();
out.push(s2 + ' ' + st.length + ' ' + show([].pop()) + ' ' + show([1, , 3].pop()));
const hp = [1, , ];
out.push(show(hp.pop()) + show(hp) + show(hp.pop()) + show(hp));
const fr = Object.freeze([1, 2]);
try { fr.push(3); } catch (e) { out.push('frozen push ' + e.constructor.name); }
try { fr.pop(); } catch (e) { out.push('frozen pop ' + e.constructor.name); }
const al = { length: 2, 0: 'a', 1: 'b' };
out.push(Array.prototype.push.call(al, 'c') + ' ' + JSON.stringify(al) + ' ' + Array.prototype.pop.call(al) + ' ' + JSON.stringify(al));
out.push(typeof [].map + ' ' + [].map.length + ' ' + [].map.name + ' ' + [].reduce.length + ' ' + String([].forEach).includes('native code') + ' ' + Object.keys(Array.prototype).length + ' ' + Object.getOwnPropertyDescriptor(Array.prototype, 'map').enumerable);
try { new [].map(x => x); } catch (e) { out.push('new ' + e.constructor.name); }
out.push('map' in [].map ? 'has' : 'no prototype ' + ('prototype' in [].map));
const userMap = { map(f) { return 'user ' + f(1); } };
out.push(userMap.map(x => x + 1));
function kinds(r) {
  const ints = [1, 2, 3, 4];
  const dbls = [1.5, -0, NaN, 2.25];
  const bools = [true, false, true];
  const mixed = [1, 'a', null, undefined, { v: 1 }, 2.5];
  const holes = [1, , 3, , 5];
  holes.length = 8;
  const res = [];
  for (const src of [ints, dbls, bools, mixed, holes]) {
    res.push(show(src.map(x => x)), show(src.map((x, i) => i)), show(src.map(function (x) { return arguments.length; })));
    res.push(show(src.filter(x => x)), show(src.filter((x, i, o) => o === src && i % 2 === 0)));
    res.push(src.some(x => x === 3) + ' ' + src.every(x => x !== 'z') + ' ' + src.find(x => x === 5) + ' ' + src.findIndex(x => x === 5));
    res.push(String(src.reduce((a, b) => a + '|' + b, '')) + ' ' + src.reduce(function (a, b) { return arguments.length; }, 0));
    let seen = 0;
    src.forEach(function (x, i) { seen += arguments.length + i; });
    res.push(seen + ' ' + r);
  }
  return res.join(';');
}
let kres = '';
for (let r = 0; r < 400; r++) kres = kinds(r % 2);
out.push(kres);
const grow2 = [1, 2, 3];
out.push(show(grow2.map((x, i) => { if (i === 0) grow2.push(9); return x * 2; })));
const sealed = Object.preventExtensions([1, 2]);
out.push(show(sealed.map(x => x)) + show(sealed.filter(x => true)));
console.log(out.join('\n'));
