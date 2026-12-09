'use strict';
const { addAsync, run } = require('../lib');
const { Readable, Transform, Writable, PassThrough, pipeline } = require('stream');

const chunk = Buffer.alloc(16 * 1024, 97);
const chunks = [];
for (let i = 0; i < 64; i++) chunks.push(chunk);

function fromChunks() {
  return Readable.from(chunks, { objectMode: false });
}

function customReadable() {
  let i = 0;
  return new Readable({
    read() {
      if (i < 64) {
        i++;
        this.push(chunk);
      } else {
        this.push(null);
      }
    },
  });
}

function upper() {
  return new Transform({
    transform(c, enc, cb) {
      const out = Buffer.allocUnsafe(c.length);
      for (let i = 0; i < c.length; i += 64) out[i] = c[i] ^ 1;
      cb(null, out);
    },
  });
}

function sink() {
  let bytes = 0;
  const w = new Writable({
    write(c, enc, cb) {
      bytes += c.length;
      cb();
    },
  });
  w.count = () => bytes;
  return w;
}

function run1(readable, mid) {
  return new Promise((resolve, reject) => {
    const w = sink();
    const stages = [readable].concat(mid, [w]);
    pipeline(...stages, (err) => {
      if (err) reject(err);
      else if (w.count() !== 1024 * 1024) reject(new Error('wrong byte count ' + w.count()));
      else resolve(w.count());
    });
  });
}

addAsync('stream.pipeline_from_transform_writable_1mb', () => run1(fromChunks(), [upper()]));
addAsync('stream.pipeline_custom_transform_writable_1mb', () => run1(customReadable(), [upper()]));
addAsync('stream.pipeline_from_passthrough_writable_1mb', () => run1(fromChunks(), [new PassThrough()]));
addAsync('stream.pipeline_from_writable_1mb', () => run1(fromChunks(), []));
addAsync('stream.async_iterate_1mb', async () => {
  let n = 0;
  for await (const c of customReadable()) n += c.length;
  return n;
});
addAsync('stream.pipeline_3_transforms_1mb', () => run1(fromChunks(), [upper(), upper(), upper()]));

run();
