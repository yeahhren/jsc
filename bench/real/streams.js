import { Readable, Transform, Writable } from "node:stream";
const t = Date.now();
const N = 200000;
let produced = 0;
const src = new Readable({
  read() {
    if (produced >= N) {
      this.push(null);
      return;
    }
    const b = Buffer.alloc(256);
    for (let i = 0; i < b.length; i += 4) b.writeUInt32LE((produced * 2654435761 + i) >>> 0, i);
    produced++;
    this.push(b);
  },
});
const xf = new Transform({
  transform(chunk, enc, cb) {
    const out = Buffer.from(chunk);
    for (let i = 0; i < out.length; i++) out[i] ^= 0x5a;
    cb(null, out.subarray(0, 128));
  },
});
let bytes = 0;
let sum = 0;
const sink = new Writable({
  write(chunk, enc, cb) {
    bytes += chunk.length;
    sum = (sum + chunk.readUInt32BE(0) + chunk.toString("hex", 0, 4).length) >>> 0;
    cb();
  },
});
sink.on("finish", () => {
  const all = Buffer.concat([Buffer.from("abc"), Buffer.alloc(5, 1)]);
  console.log("streams", produced, bytes, sum, all.toString("base64"), Date.now() - t);
});
src.pipe(xf).pipe(sink);
