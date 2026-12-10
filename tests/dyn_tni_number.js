const out = [];
const show = v => Object.is(v, -0) ? '-0' : typeof v === 'string' ? JSON.stringify(v) : String(v);
const vals = [0, -0, 1, 1.5, -2, NaN, Infinity, -Infinity, 9007199254740991, 9007199254740992, -9007199254740991, 1e21, 5e-324, '5', '', null, undefined, true, [], {}, 10n];
for (const v of vals) {
  out.push([Number.isNaN(v), Number.isFinite(v), Number.isInteger(v), Number.isSafeInteger(v)].join(','));
  if (typeof v !== 'bigint') out.push([isNaN(v), isFinite(v)].join(','));
}
const strs = ['42', '  42px', '-0', '0x1F', '0x', '1e3', '.5', '-.5e-2', 'Infinity', '-Infinity', 'infinity', '', '  ', '  7', '12abc', '0b101', '08', '1_000', '+3', '\n\t9', '3.14.15', '1e', 'e5', '123456789012345678901234567890', '-0x10'];
for (const s of strs) {
  out.push(s.length + ':' + [parseInt(s), parseFloat(s), parseInt(s, 16), parseInt(s, 2), parseInt(s, 36), parseInt(s, 0), parseInt(s, 1), parseInt(s, 37), parseInt(s, NaN), parseInt(s, 10.9), parseInt(s, -1), parseInt(s, 4294967312)].map(show).join(' '));
  out.push([Number.parseInt(s), Number.parseFloat(s)].map(show).join(' '));
}
out.push(Number.parseInt === parseInt, Number.parseFloat === parseFloat);
out.push([parseInt(12.9), parseInt(-0.9), parseInt(1e21), parseInt(0.0000005), parseFloat(1.5), parseFloat(-0), parseInt(null), parseInt('Infinity'), parseFloat({ toString() { return '7.5'; } })].map(show).join(' '));
const order = [];
const p = { toString() { order.push('s'); return '17'; } };
const rx = { valueOf() { order.push('r'); return 8; } };
out.push(show(parseInt(p, rx)) + ' ' + order.join(''));
try { parseInt(Symbol()); } catch (e) { out.push(e.constructor.name); }
let acc = 0;
for (let i = 0; i < 20000; i++) {
  const s = String(i);
  acc += parseInt(s) + parseFloat(s + '.25') + parseInt(s, 16) + (Number.isInteger(i / 2) ? 1 : 0) + (Number.isNaN(i / 0 - i / 0) ? 1 : 0) + (isFinite(i) ? 1 : 0);
}
out.push(acc);
const save = parseInt;
globalThis.parseInt = s => 'p' + s;
function useP(x) { return parseInt(x); }
out.push(useP('5'));
globalThis.parseInt = save;
out.push(useP('5'));
console.log(out.join('\n'));
