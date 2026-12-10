const out = [];
const show = v => Object.is(v, -0) ? '-0' : String(v);
const vals = [0, -0, 1, -1, 0.5, -0.5, 1.5, -1.5, 2.5, -2.5, 3.7, -3.7, 1e300, -1e300, 5e-324, NaN, Infinity, -Infinity, 2147483648, -2147483649, 4294967296, 0x7fffffff];
const unary = ['abs', 'acos', 'acosh', 'asin', 'asinh', 'atan', 'atanh', 'cbrt', 'ceil', 'cos', 'cosh', 'exp', 'expm1', 'floor', 'fround', 'log', 'log1p', 'log10', 'log2', 'round', 'sign', 'sin', 'sinh', 'sqrt', 'tan', 'tanh', 'trunc', 'clz32'];
function direct(x) {
  return [Math.abs(x), Math.acos(x), Math.acosh(x), Math.asin(x), Math.asinh(x), Math.atan(x), Math.atanh(x), Math.cbrt(x), Math.ceil(x), Math.cos(x), Math.cosh(x), Math.exp(x), Math.expm1(x), Math.floor(x), Math.fround(x), Math.log(x), Math.log1p(x), Math.log10(x), Math.log2(x), Math.round(x), Math.sign(x), Math.sin(x), Math.sinh(x), Math.sqrt(x), Math.tan(x), Math.tanh(x), Math.trunc(x), Math.clz32(x)];
}
function approx(v) {
  if (typeof v !== 'number' || !isFinite(v) || v === 0) return show(v);
  return v.toPrecision(12);
}
for (const x of vals) {
  const r = direct(x);
  out.push(unary.map((n, i) => n + '=' + approx(r[i])).join(' '));
  const viaName = unary.map(n => approx(Math[n](x)));
  out.push(viaName.join(',') === r.map(approx).join(',') ? 'same' : 'diff ' + x);
}
function bin(x, y) {
  return [Math.atan2(x, y), Math.pow(x, y), Math.imul(x, y), Math.max(x, y), Math.min(x, y), Math.hypot(x, y), Math.max(x, y, 1), Math.min(x, y, -1), Math.hypot(x, y, 2)].map(approx).join(' ');
}
const small = [0, -0, 1, -1, 2.5, NaN, Infinity, -Infinity, 3, 0x7fffffff, -0x80000000];
for (const x of small) for (const y of small) out.push(bin(x, y));
out.push([Math.max(), Math.min(), Math.max(3), Math.min(-0), Math.hypot(), Math.hypot(-3), Math.hypot(NaN, Infinity), Math.hypot(3, 4, 12)].map(show).join(' '));
out.push([Math.f16round(1.337), Math.f16round(65520), Math.f16round(-0), Math.f16round(5.960464477539063e-8)].map(show).join(' '));
const order = [];
const obj = n => ({ valueOf() { order.push(n); return n; } });
out.push(show(Math.max(obj(1), obj(2), obj(3))) + ' ' + order.join(''));
order.length = 0;
out.push(show(Math.max(NaN, obj(5))) + ' ' + order.join(''));
out.push(show(Math.sqrt('16')) + ' ' + show(Math.floor('2.5')) + ' ' + show(Math.abs(null)) + ' ' + show(Math.abs(undefined)) + ' ' + show(Math.min(true, 2)) + ' ' + show(Math.round([1.5])));
try { Math.sqrt(Symbol()); } catch (e) { out.push(e.constructor.name); }
try { Math.max(1, 10n); } catch (e) { out.push(e.constructor.name); }
let acc = 0;
for (let i = 0; i < 20000; i++) {
  acc += Math.sqrt(i) + Math.floor(i / 3) + Math.max(i, 100) - Math.min(i, 7) + Math.abs(-i) + Math.trunc(i / 7) + Math.ceil(i / 9);
  acc += Math.sin(i) * Math.cos(i) + Math.atan2(i, 3) + Math.hypot(i, 1) + Math.imul(i, 0x10001) % 7 + Math.clz32(i) + Math.fround(i / 3) + Math.sign(i - 5000);
}
out.push(acc.toPrecision(12));
const save = Math.sqrt;
Math.sqrt = x => 'patched' + x;
function useSqrt(x) { return Math.sqrt(x); }
out.push(useSqrt(4));
Math.sqrt = save;
out.push(useSqrt(4));
const M = { floor: x => 'mine' + x, max: (a, b) => 'mx' };
out.push(M.floor(2.5) + ' ' + M.max(1, 2));
const r = Math.random();
out.push(typeof r + ' ' + (r >= 0 && r < 1));
let rs = new Set();
for (let i = 0; i < 1000; i++) { const q = Math.random(); if (!(q >= 0 && q < 1)) rs.add('bad'); rs.add(Math.floor(q * 10)); }
out.push(rs.size + ' ' + rs.has('bad'));
console.log(out.join('\n'));
