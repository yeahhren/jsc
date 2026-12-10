function sloppy(a) { return a; }
function strictF() { 'use strict'; }
const arrow = () => {};
const asyncArrow = async () => {};
class K { m() {} static s() {} get g() { return 1; } }
class D extends K {}
function* gen() {}
async function af() {}
async function* agf() {}
const obj = { meth() {}, f: function () {}, *gm() {}, async am() {} };
const bound = sloppy.bind(null);
const fns = {
  sloppy, strictF, arrow, asyncArrow, K, D, m: K.prototype.m, s: K.s,
  g: Object.getOwnPropertyDescriptor(K.prototype, 'g').get, gen, af, agf,
  meth: obj.meth, objF: obj.f, gm: obj.gm, am: obj.am, bound, native: Math.max,
  fnCtor: new Function('a', 'return a'), strictCtor: new Function('"use strict"; return 1'),
  nestedStrict: (function () { 'use strict'; return function () {}; })(),
};
for (const [name, f] of Object.entries(fns)) {
  const r = [name, Object.prototype.hasOwnProperty.call(f, 'arguments'), Object.prototype.hasOwnProperty.call(f, 'caller')];
  for (const k of ['arguments', 'caller']) {
    const d = Object.getOwnPropertyDescriptor(f, k);
    r.push(d ? JSON.stringify(d) : '-');
    try { r.push(String(f[k])); } catch (e) { r.push(e.constructor.name); }
    try { f[k] = 1; r.push('set ok'); } catch (e) { r.push('set ' + e.constructor.name); }
  }
  r.push(Object.getOwnPropertyNames(f).join('|'));
  r.push('arguments' in f, 'caller' in f);
  console.log(r.join(' '));
}
const fpa = Object.getOwnPropertyDescriptor(Function.prototype, 'arguments');
const fpc = Object.getOwnPropertyDescriptor(Function.prototype, 'caller');
console.log(typeof fpa.get, typeof fpa.set, fpa.get === fpa.set, fpa.get === fpc.get, fpa.enumerable, fpa.configurable, fpa.get.name === '', fpa.get.length);
try { fpa.get.call(sloppy); } catch (e) { console.log('thrower sloppy', e.constructor.name); }
try { fpa.get.call(arrow); } catch (e) { console.log('thrower arrow', e.constructor.name); }
(function () { 'use strict'; try { strictF.caller = 2; } catch (e) { console.log('strict set', e.constructor.name); } })();
(function () { 'use strict'; try { sloppy.caller = 2; } catch (e) { console.log('strict set sloppy', e.constructor.name); } })();
console.log(delete sloppy.arguments, delete sloppy.caller, Object.prototype.hasOwnProperty.call(sloppy, 'caller'));
(function () { 'use strict'; try { delete sloppy.caller; } catch (e) { console.log('strict delete', e.constructor.name); } })();
(function () { 'use strict'; try { arguments.callee; } catch (e) { console.log('callee', e.constructor.name); } })();
console.log((function () { return typeof arguments.callee; })());
console.log(JSON.stringify(Object.getOwnPropertyDescriptors(function q() {}), (k, v) => typeof v === 'object' && v !== null && 'value' in v && typeof v.value === 'object' && v.value !== null ? 'obj' : v));
const many = [];
for (let i = 0; i < 1000; i++) many.push(function () { return i; });
console.log(many.filter(f => f.caller === null && f.arguments === null).length, many[999]());
console.log(Object.isFrozen(sloppy), Object.isSealed(sloppy));
Object.freeze(sloppy);
console.log(Object.isFrozen(sloppy), sloppy.caller, sloppy.arguments);
