'use strict';
const { add, run, makeText } = require('../lib');

const enc = new TextEncoder();
const dec = new TextDecoder();
const text1k = makeText(1024);
const mixed = 'héllo wörld 你好 '.repeat(40);
const bytes1k = enc.encode(text1k);
const bytesMixed = enc.encode(mixed);
const target = new Uint8Array(4096);
const streamDec = new TextDecoder();
const euro = enc.encode('€€€€€€€€€€');
const chunkA = euro.subarray(0, 14);
const chunkB = euro.subarray(14);
const latin1 = new TextDecoder('latin1');
const utf16 = new TextDecoder('utf-16le');
const utf16bytes = new Uint8Array(2048).fill(65);

add('encoding.TextEncoder_new', () => new TextEncoder());
add('encoding.TextDecoder_new', () => new TextDecoder());
add('encoding.encode_1k', () => enc.encode(text1k));
add('encoding.encode_multibyte', () => enc.encode(mixed));
add('encoding.encodeInto_1k', () => enc.encodeInto(text1k, target));
add('encoding.decode_1k', () => dec.decode(bytes1k));
add('encoding.decode_multibyte', () => dec.decode(bytesMixed));
add('encoding.decode_streaming_split', () => {
  const a = streamDec.decode(chunkA, { stream: true });
  const b = streamDec.decode(chunkB, { stream: true });
  return a.length + b.length + streamDec.decode().length;
});
add('encoding.decode_latin1_1k', () => latin1.decode(bytes1k));
add('encoding.decode_utf16le_2k', () => utf16.decode(utf16bytes));

run();
