'use strict';
const { addAsync, run, makeText } = require('../lib');
const zlib = require('zlib');

const data = Buffer.from(makeText(1024 * 1024));
const small = Buffer.from(makeText(1024));
const gz = zlib.gzipSync(data);
const gzSmall = zlib.gzipSync(small);

function call(fn, input) {
  return new Promise((resolve, reject) => fn(input, (err, out) => (err ? reject(err) : resolve(out))));
}

addAsync('zlib.gzip_async_1mb', () => call(zlib.gzip, data));
addAsync('zlib.gunzip_async_1mb', () => call(zlib.gunzip, gz));
addAsync('zlib.deflate_async_1mb', () => call(zlib.deflate, data));
addAsync('zlib.gzip_async_1k', () => call(zlib.gzip, small));
addAsync('zlib.gunzip_async_1k', () => call(zlib.gunzip, gzSmall));
addAsync('zlib.gzip_gunzip_stream_1mb', () =>
  new Promise((resolve, reject) => {
    const gzip = zlib.createGzip();
    const gunzip = zlib.createGunzip();
    let n = 0;
    gunzip.on('data', (c) => {
      n += c.length;
    });
    gunzip.on('end', () => resolve(n));
    gunzip.on('error', reject);
    gzip.on('error', reject);
    gzip.pipe(gunzip);
    for (let i = 0; i < data.length; i += 65536) gzip.write(data.subarray(i, i + 65536));
    gzip.end();
  })
);

run();
