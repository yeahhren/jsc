'use strict';
const { add, addAsync, run, makeText } = require('../lib');

const text = makeText(10 * 1024);
const buf = Buffer.from(text);
const blob = new Blob([text], { type: 'text/plain' });

add('blob.new_string', () => new Blob(['hello world']));
add('blob.new_parts', () => new Blob(['hello ', 'world', buf.subarray(0, 64)], { type: 'text/plain' }));
add('blob.new_10k', () => new Blob([text]));
add('blob.slice', () => blob.slice(100, 5000));
add('blob.size_type', () => blob.size + blob.type.length);
addAsync('blob.text_10k', () => blob.text());
addAsync('blob.arrayBuffer_10k', () => blob.arrayBuffer());
addAsync('blob.bytes_slice_text', () => blob.slice(10, 200).text());

run();
