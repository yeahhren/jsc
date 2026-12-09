'use strict';
const { add, run, makeObject } = require('../lib');

const obj = makeObject();
const text = JSON.stringify(obj);
const pretty = JSON.stringify(obj, null, 2);
const small = { id: 1, name: 'x', tags: ['a', 'b'], nested: { ok: true } };
const smallText = JSON.stringify(small);
const numbers = JSON.stringify(Array.from({ length: 1000 }, (_, i) => i * 1.37));
const strings = JSON.stringify(Array.from({ length: 200 }, (_, i) => 'string value number ' + i + ' with é and "quotes"'));

add('json.stringify_10k', () => JSON.stringify(obj));
add('json.parse_10k', () => JSON.parse(text));
add('json.roundtrip_10k', () => JSON.parse(JSON.stringify(obj)));
add('json.stringify_indent_10k', () => JSON.stringify(obj, null, 2));
add('json.parse_indent_10k', () => JSON.parse(pretty));
add('json.stringify_small', () => JSON.stringify(small));
add('json.parse_small', () => JSON.parse(smallText));
add('json.parse_numbers_1000', () => JSON.parse(numbers));
add('json.parse_strings_200', () => JSON.parse(strings));
add('json.stringify_replacer_array', () => JSON.stringify(obj, ['version', 'items', 'id', 'name']));
add('json.parse_reviver', () => JSON.parse(smallText, (k, v) => v));

run();
