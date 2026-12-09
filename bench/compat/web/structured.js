'use strict';
const { add, run, makeObject } = require('../lib');

const small = { a: 1, b: 'two', c: [1, 2, 3], d: { e: null, f: true, g: 1.5 } };
const rich = {
  date: new Date(0),
  map: new Map([['a', 1], ['b', 2]]),
  set: new Set([1, 2, 3]),
  buf: new Uint8Array(64),
  big: 123n,
  re: /abc/gi,
  nested: { arr: [1, 2, { x: 1 }] },
};
const big = makeObject();
const typed = new Float64Array(1024);

add('structuredClone.small', () => structuredClone(small));
add('structuredClone.rich', () => structuredClone(rich));
add('structuredClone.object_10k', () => structuredClone(big));
add('structuredClone.typedarray_8k', () => structuredClone(typed));
add('structuredClone.primitive', () => structuredClone('hello'));
add('structuredClone.array_1000_numbers', () => structuredClone(Array.from({ length: 1000 }, (_, i) => i)));

run();
