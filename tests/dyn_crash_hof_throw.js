const out = { push: (...a) => console.log(...a), join: () => "" };
const cb = tag => function (v, i, arr) { log.push(tag + i + ':' + String(v) + (arr === undefined ? '!' : '') + (this && this.t ? this.t : '')); return typeof v === 'number' ? v * 2 : v; };
const holey = [1, , 3, , 5];
const mixed = [1, 'a', null, undefined, NaN, -0, 0, { x: 1 }, [2], true];
const doubles = [1.5, 2.5, NaN, -0, 3.25];
const sources = [holey, mixed, doubles, [], [7], { length: 3, 0: 'x', 2: 'z' }, 'str'];
for (const s of sources) {
}
for (const bad of [undefined, null, 1, {}, 'f']) {
  for (const m of ['map', 'filter', 'forEach', 'some', 'every', 'find', 'findIndex', 'reduce']) {
    try { [1][m](bad); out.push(m + ' ok'); } catch (e) { out.push(m + ' ' + e.constructor.name); }
  }
}
for (const m of ['map', 'filter']) {
  try { [1, 2][m](null); } catch (e) { console.log(m + ' ' + typeof e.message + ' ' + (e instanceof TypeError)); }
}
function nested(depth) {
  const k = 'n' + depth;
  for (const s of [[1], 'x', 2]) {
    try {
      if (depth > 0) nested(depth - 1);
      [s].map(undefined);
    } catch (e) {
      console.log(k + ' ' + typeof s + ' ' + e.constructor.name);
    }
  }
}
nested(2);
let total = 0;
for (let r = 0; r < 200; r++) {
  for (const m of ['map', 'some']) {
    try { [r][m](r % 2 ? 0 : x => x); total += 1; } catch (e) { total += m.length + e.constructor.name.length; }
  }
}
console.log(total);
