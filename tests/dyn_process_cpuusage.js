const a = process.cpuUsage();
console.log(Object.keys(a).join(','), typeof a.user, typeof a.system, Number.isInteger(a.user), Number.isInteger(a.system), a.user >= 0, a.system >= 0);
let x = 0;
const start = Date.now();
while (process.cpuUsage(a).user === 0 && Date.now() - start < 20000) for (let i = 0; i < 100000; i++) x = (x + i * 7) % 1000003;
const b = process.cpuUsage();
console.log(b.user >= a.user, b.system >= a.system, b.user + b.system > a.user + a.system, x >= 0);
const d = process.cpuUsage(a);
console.log(Object.keys(d).join(','), Number.isInteger(d.user), Number.isInteger(d.system), d.user >= b.user - a.user, d.system >= b.system - a.system, d.user > 0);
console.log(d.user <= process.cpuUsage().user, d.user < 60e6);
const zero = process.cpuUsage({ user: 0, system: 0 });
console.log(zero.user >= b.user, zero.system >= b.system);
const frac = process.cpuUsage({ user: 1.5, system: 0.5 });
console.log(Number.isInteger(frac.user), frac.user % 1 === 0.5 || frac.user % 1 === -0.5);
const big = process.cpuUsage({ user: Number.MAX_SAFE_INTEGER, system: 0 });
console.log(big.user < 0, typeof big.user);
const cases = [1, 'x', true, [], { user: -1, system: 0 }, { user: 'a', system: 0 }, { user: 1 }, { user: 1, system: -5 }, { user: 1, system: 'b' }, { user: NaN, system: 0 }, { user: Infinity, system: 0 }, { user: 2 ** 53, system: 0 }, { user: 1, system: null }, { system: 1 }, {}, () => {}, function named() {}, Symbol('s'), 10n, new Date(0), 'a very long string value that exceeds the limit', new (class {})(), Object.create(null)];
for (const c of cases) {
  try { const r = process.cpuUsage(c); console.log('ok', typeof r.user, typeof r.system); }
  catch (e) { console.log(e.name, e.code, e.message, e instanceof TypeError, e instanceof RangeError); }
}
for (const c of [undefined, null, 0, '', false, NaN]) {
  const r = process.cpuUsage(c);
  console.log('falsy', String(c), Object.keys(r).join(','), Number.isInteger(r.user), r.user >= 0);
}
const ru = process.resourceUsage();
console.log(typeof ru.userCPUTime, typeof ru.systemCPUTime, Number.isInteger(ru.userCPUTime), ru.userCPUTime >= b.user, ru.systemCPUTime >= 0);
console.log(process.cpuUsage.length, typeof process.cpuUsage);
