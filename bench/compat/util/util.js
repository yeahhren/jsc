'use strict';
const { add, addAsync, run, makeObject } = require('../lib');
const util = require('util');

const small = { a: 1, b: 'two', c: [1, 2, 3], d: { e: null, f: true } };
const big = makeObject();
const arr = Array.from({ length: 100 }, (_, i) => i * 3);
const map = new Map([['a', 1], ['b', { x: 1 }], ['c', [1, 2]]]);

function cbSync(a, b, cb) {
  cb(null, a + b);
}
function cbNextTick(a, b, cb) {
  process.nextTick(cb, null, a + b);
}
const pSync = util.promisify(cbSync);
const pTick = util.promisify(cbNextTick);

add('util.format_s_d', () => util.format('%s has %d items', 'cart', 42));
add('util.format_j', () => util.format('%j and %s', small, 'text'));
add('util.format_o', () => util.format('%o', small));
add('util.format_extra_args', () => util.format('value:', 1, 'two', true, null));
add('util.inspect_small', () => util.inspect(small));
add('util.inspect_array_100', () => util.inspect(arr));
add('util.inspect_map', () => util.inspect(map));
add('util.inspect_nested_depth0', () => util.inspect(big, { depth: 0 }));
add('util.inspect_nested_depth3', () => util.inspect(big, { depth: 3, breakLength: 120 }));
add('util.isDeepStrictEqual', () => util.isDeepStrictEqual(small, { a: 1, b: 'two', c: [1, 2, 3], d: { e: null, f: true } }));
add('util.types_isPromise', () => util.types.isPromise(small));
add('util.promisify_create', () => util.promisify(cbSync));
addAsync('util.promisify_call_sync_cb', () => pSync(1, 2));
addAsync('util.promisify_call_nexttick_cb', () => pTick(1, 2));

run();
