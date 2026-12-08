"use strict";
async function chunks(s) { const out = []; for await (const c of s) out.push(typeof c === "string" ? Buffer.from(c) : Buffer.from(c.buffer ? new Uint8Array(c.buffer, c.byteOffset, c.byteLength) : c)); return out; }
module.exports = {
  async text(s) { return Buffer.concat(await chunks(s)).toString(); },
  async json(s) { return JSON.parse(Buffer.concat(await chunks(s)).toString()); },
  async buffer(s) { return Buffer.concat(await chunks(s)); },
  async arrayBuffer(s) { const b = Buffer.concat(await chunks(s)); return b.buffer.slice(b.byteOffset, b.byteOffset + b.length); },
  async blob(s) { return new Blob(await chunks(s)); },
};
