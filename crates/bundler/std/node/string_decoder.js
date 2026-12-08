"use strict";
class StringDecoder {
  constructor(encoding = "utf8") {
    const e = String(encoding).toLowerCase().replace("-", "");
    this.encoding = { utf8: "utf8", ucs2: "utf16le", utf16le: "utf16le", latin1: "latin1", binary: "latin1", base64: "base64", base64url: "base64url", hex: "hex", ascii: "ascii" }[e];
    if (!this.encoding) throw Object.assign(new TypeError("Unknown encoding: " + encoding), { code: "ERR_UNKNOWN_ENCODING" });
    this.pending = [];
  }
  write(buf) {
    if (typeof buf === "string") return buf;
    let bytes = this.pending.length ? Buffer.concat([Buffer.from(this.pending), buf]) : Buffer.from(buf.buffer, buf.byteOffset, buf.length);
    this.pending = [];
    let end = bytes.length;
    if (this.encoding === "utf8") {
      let i = end - 1, back = 0;
      while (i >= 0 && back < 4 && (bytes[i] & 0xc0) === 0x80) { i--; back++; }
      if (i >= 0) {
        const lead = bytes[i];
        const need = lead >= 0xf0 ? 4 : lead >= 0xe0 ? 3 : lead >= 0xc0 ? 2 : 1;
        if (need > 1 && end - i < need) end = i;
      }
    } else if (this.encoding === "utf16le") {
      if (end % 2) end -= 1;
      if (end >= 2) { const hi = bytes[end - 1]; if (hi >= 0xd8 && hi <= 0xdb) end -= 2; }
    } else if (this.encoding === "base64" || this.encoding === "base64url") end -= end % 3;
    this.pending = Array.from(bytes.subarray(end));
    return bytes.toString(this.encoding, 0, end);
  }
  end(buf) {
    let out = buf ? this.write(buf) : "";
    if (this.pending.length) { out += Buffer.from(this.pending).toString(this.encoding); this.pending = []; }
    return out;
  }
}
module.exports = { StringDecoder };
