'use strict';
const { add, run } = require('../lib');

const qs = 'a=1&b=hello%20world&c=%E4%BD%A0%E5%A5%BD&d=x&d=y&e=&f=1+2+3&g=long-value-here&h=9';
const sp = new URLSearchParams(qs);

add('searchparams.parse', () => new URLSearchParams(qs));
add('searchparams.parse_object', () => new URLSearchParams({ a: '1', b: 'two', c: 'three', d: 'four' }));
add('searchparams.toString', () => sp.toString());
add('searchparams.get', () => sp.get('g'));
add('searchparams.getAll', () => sp.getAll('d'));
add('searchparams.has', () => sp.has('h'));
add('searchparams.append_delete', () => {
  sp.append('tmp', 'v');
  sp.delete('tmp');
});
add('searchparams.set', (i) => sp.set('a', String(i & 7)));
add('searchparams.iterate', () => {
  let n = 0;
  for (const [k, v] of sp) n += k.length + v.length;
  return n;
});
add('searchparams.sort', () => new URLSearchParams('z=1&y=2&x=3&w=4&v=5').sort());

run();
