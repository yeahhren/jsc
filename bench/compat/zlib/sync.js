'use strict';
const { add, run, makeText } = require('../lib');
const zlib = require('zlib');

const data = Buffer.from(makeText(1024 * 1024));
const small = Buffer.from(makeText(1024));
const gz = zlib.gzipSync(data);
const gzSmall = zlib.gzipSync(small);
const df = zlib.deflateSync(data);
const raw = zlib.deflateRawSync(data);

add('zlib.gzipSync_1mb', () => zlib.gzipSync(data));
add('zlib.gunzipSync_1mb', () => zlib.gunzipSync(gz));
add('zlib.gzipSync_1mb_level1', () => zlib.gzipSync(data, { level: 1 }));
add('zlib.deflateSync_1mb', () => zlib.deflateSync(data));
add('zlib.inflateSync_1mb', () => zlib.inflateSync(df));
add('zlib.deflateRawSync_1mb', () => zlib.deflateRawSync(data));
add('zlib.inflateRawSync_1mb', () => zlib.inflateRawSync(raw));
add('zlib.gzipSync_1k', () => zlib.gzipSync(small));
add('zlib.gunzipSync_1k', () => zlib.gunzipSync(gzSmall));
add('zlib.crc32_1mb', () => zlib.crc32(data));

run();
