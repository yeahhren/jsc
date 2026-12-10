function show(label, e) {
  const d = Object.getOwnPropertyDescriptor(e, 'stack');
  console.log(label, Object.prototype.hasOwnProperty.call(e, 'stack'), 'stack' in e, d && typeof d.get, d && typeof d.set, d && d.enumerable, d && d.configurable, d && 'value' in d);
  console.log(label, JSON.stringify(Object.keys(e)), JSON.stringify(e), Object.getOwnPropertyNames(e).join(','));
  console.log(label, typeof e.stack, String(e.stack).split('\n')[0]);
}
show('Error', new Error('boom'));
show('ErrorNoMsg', new Error());
show('TypeError', new TypeError('t'));
show('RangeError', new RangeError('r'));
show('SyntaxError', new SyntaxError('s'));
show('ReferenceError', new ReferenceError('x'));
show('EvalError', new EvalError('x'));
show('URIError', new URIError('x'));
show('call', Error('noNew'));
class MyErr extends Error { constructor(m) { super(m); this.name = 'MyErr'; } }
show('MyErr', new MyErr('mine'));
class Plain extends TypeError {}
show('Plain', new Plain('p'));
show('Cause', new Error('c', { cause: 1 }));
show('Agg', new AggregateError([1], 'agg'));
try { null.x; } catch (e) { show('thrown', e); }
try { undefinedVar; } catch (e) { show('ref', e); }
try { (1)(); } catch (e) { show('call', e); }
Promise.any([Promise.reject(1)]).catch(e => show('any', e));
const a = new Error('a'), b = new Error('b');
const da = Object.getOwnPropertyDescriptor(a, 'stack'), db = Object.getOwnPropertyDescriptor(b, 'stack');
console.log(da.get === db.get, da.set === db.set, JSON.stringify(da.get.name), da.get.length, da.set.length, Object.keys(da).join(','));
console.log(da.get.call({}), da.get.call(b).split('\n')[0], da.get.call(1));
const e2 = new Error('w');
e2.stack = 'custom';
console.log(e2.stack, typeof Object.getOwnPropertyDescriptor(e2, 'stack').get, Object.keys(e2).length);
e2.stack = 5;
console.log(e2.stack);
const po = {};
da.set.call(po, 7);
console.log(Object.getOwnPropertyNames(po).length, po.stack);
const e3 = new Error('d');
console.log(delete e3.stack, 'stack' in e3, Object.prototype.hasOwnProperty.call(e3, 'stack'));
console.log(Object.prototype.hasOwnProperty.call(Error.prototype, 'stack'), Object.getOwnPropertyNames(Error.prototype).sort().join(','));
const sp = Object.create(Error.prototype);
console.log(Object.prototype.hasOwnProperty.call(sp, 'stack'), sp.stack);
const co = {};
Error.captureStackTrace(co);
const cd = Object.getOwnPropertyDescriptor(co, 'stack');
console.log(typeof cd.get, cd.enumerable, cd.configurable, cd.get === da.get, typeof co.stack, Object.keys(co).length, co.stack.split('\n')[0]);
function F(m) { Error.captureStackTrace(this, F); this.message = m; this.name = 'F'; }
F.prototype = Object.create(Error.prototype);
console.log(new F('hi').stack.split('\n')[0]);
try { Error.captureStackTrace(Object.freeze({})); } catch (e) { console.log(e.constructor.name); }
const e5 = new Error('e5');
Object.defineProperty(e5, 'stack', { value: 1 });
console.log(e5.stack, Object.getOwnPropertyDescriptor(e5, 'stack').writable);
const e6 = new Error('e6');
e6.stack;
Error.captureStackTrace(e6);
e6.message = 'e6b';
console.log(e6.stack.split('\n')[0]);
console.log(Object.keys(new Error('k')).length, JSON.stringify({ e: new Error('z') }));
const e4 = new Error('m4');
console.log(e4.stack.split('\n')[0]);
e4.message = 'changed';
console.log(e4.stack.split('\n')[0]);
const lazy = new Error('before');
lazy.message = 'after';
console.log(lazy.stack.split('\n')[0]);
const copy = { ...new Error('spread') };
console.log(JSON.stringify(copy), Object.assign({}, new TypeError('as')).stack);
let n = 0;
for (let i = 0; i < 1000; i++) {
  try { null[i]; } catch (e) { if (Object.prototype.hasOwnProperty.call(e, 'stack')) n++; }
}
console.log(n);
