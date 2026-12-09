"use strict";
const H = __host;
const utf8encode = H.op("text.utf8encode");
const utf8decode = H.op("text.utf8decode");
const hexOf = H.op("text.hex");

function invalidArg(name, expected, v) {
  const got = v === null ? "null" : v === undefined ? "undefined" : typeof v === "object" ? "an instance of " + ((v.constructor && v.constructor.name) || "Object") : "type " + typeof v + " (" + String(v) + ")";
  return Object.assign(new TypeError('The "' + name + '" argument must be ' + expected + ". Received " + got), { code: "ERR_INVALID_ARG_TYPE" });
}

function outOfRange(name, range, v) {
  return Object.assign(new RangeError('The value of "' + name + '" is out of range. It must be ' + range + ". Received " + String(v)), { code: "ERR_OUT_OF_RANGE" });
}

class FastBuffer extends Uint8Array {
  constructor(a, b, c) { super(a, b, c); }
}

function Buffer(arg, encodingOrOffset, length) {
  if (typeof arg === "number") {
    if (typeof encodingOrOffset === "string") throw invalidArg("string", "of type string", arg);
    return Buffer.alloc(arg);
  }
  return Buffer.from(arg, encodingOrOffset, length);
}
Object.defineProperty(Buffer, Symbol.species, { get() { return FastBuffer; }, configurable: true });
FastBuffer.prototype.constructor = Buffer;
Buffer.prototype = FastBuffer.prototype;
Object.setPrototypeOf(Buffer, Uint8Array);
Buffer.poolSize = 8192;

function normEnc(enc) {
  if (enc === undefined || enc === null) return "utf8";
  const e = String(enc).toLowerCase();
  switch (e) {
    case "utf8": case "utf-8": return "utf8";
    case "hex": return "hex";
    case "base64": return "base64";
    case "base64url": return "base64url";
    case "latin1": case "binary": return "latin1";
    case "ascii": return "ascii";
    case "ucs2": case "ucs-2": case "utf16le": case "utf-16le": return "utf16le";
  }
  return undefined;
}

function checkEnc(enc) {
  const e = normEnc(enc);
  if (e === undefined) throw Object.assign(new TypeError("Unknown encoding: " + enc), { code: "ERR_UNKNOWN_ENCODING" });
  return e;
}

const B64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const B64URL = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
const B64REV = new Int16Array(256).fill(-1);
for (let i = 0; i < 64; i++) { B64REV[B64.charCodeAt(i)] = i; }
B64REV[45] = 62;
B64REV[95] = 63;

function b64decode(str) {
  const out = [];
  let acc = 0;
  let bits = 0;
  for (let i = 0; i < str.length; i++) {
    const c = str.charCodeAt(i);
    if (c === 61) break;
    const v = c < 256 ? B64REV[c] : -1;
    if (v < 0) continue;
    acc = (acc << 6) | v;
    bits += 6;
    if (bits >= 8) {
      bits -= 8;
      out.push((acc >> bits) & 255);
    }
  }
  return out;
}

function b64encode(bytes, start, end, url) {
  const A = url ? B64URL : B64;
  let out = "";
  let i = start;
  for (; i + 2 < end; i += 3) {
    const n = (bytes[i] << 16) | (bytes[i + 1] << 8) | bytes[i + 2];
    out += A[(n >> 18) & 63] + A[(n >> 12) & 63] + A[(n >> 6) & 63] + A[n & 63];
  }
  if (i + 1 === end) {
    const n = bytes[i] << 16;
    out += A[(n >> 18) & 63] + A[(n >> 12) & 63] + (url ? "" : "==");
  } else if (i + 2 === end) {
    const n = (bytes[i] << 16) | (bytes[i + 1] << 8);
    out += A[(n >> 18) & 63] + A[(n >> 12) & 63] + A[(n >> 6) & 63] + (url ? "" : "=");
  }
  return out;
}

function bytesFromString(str, enc) {
  switch (checkEnc(enc)) {
    case "utf8": return utf8encode(str);
    case "hex": {
      const n = str.length >> 1;
      const out = [];
      for (let i = 0; i < n; i++) {
        const v = parseInt(str.substr(i * 2, 2), 16);
        if (Number.isNaN(v) || !/^[0-9a-fA-F]{2}$/.test(str.substr(i * 2, 2))) break;
        out.push(v);
      }
      return out;
    }
    case "base64": case "base64url": return b64decode(str);
    case "latin1": case "ascii": {
      const out = new Array(str.length);
      for (let i = 0; i < str.length; i++) out[i] = str.charCodeAt(i) & 255;
      return out;
    }
    case "utf16le": {
      const out = new Array(str.length * 2);
      for (let i = 0; i < str.length; i++) { const c = str.charCodeAt(i); out[i * 2] = c & 255; out[i * 2 + 1] = c >> 8; }
      return out;
    }
  }
}

function fromBytes(arr) {
  const b = new FastBuffer(arr.length);
  b.set(arr);
  return b;
}

Buffer.alloc = function alloc(size, fill, encoding) {
  if (typeof size !== "number") throw invalidArg("size", "of type number", size);
  if (size < 0 || size > 2 ** 32 || Number.isNaN(size)) throw outOfRange("size", ">= 0 && <= 4294967296", size);
  const b = new FastBuffer(size);
  if (fill !== undefined && fill !== 0 && size > 0) b.fill(fill, 0, size, encoding);
  return b;
};
Buffer.allocUnsafe = Buffer.allocUnsafeSlow = function allocUnsafe(size) {
  if (typeof size !== "number") throw invalidArg("size", "of type number", size);
  return new FastBuffer(size);
};

Buffer.from = function from(value, encodingOrOffset, length) {
  if (typeof value === "string") return fromBytes(bytesFromString(value, encodingOrOffset));
  if (typeof value === "object" && value !== null) {
    if (value instanceof ArrayBuffer || (typeof SharedArrayBuffer !== "undefined" && value instanceof SharedArrayBuffer)) {
      const off = encodingOrOffset === undefined ? 0 : +encodingOrOffset;
      const len = length === undefined ? value.byteLength - off : +length;
      if (off > value.byteLength) throw Object.assign(new RangeError('"offset" is outside of buffer bounds'), { code: "ERR_BUFFER_OUT_OF_BOUNDS" });
      return new FastBuffer(value, off, len);
    }
    if (ArrayBuffer.isView(value)) {
      if (value instanceof Uint8Array) {
        const b = new FastBuffer(value.length);
        b.set(value);
        return b;
      }
      const b = new FastBuffer(value.length);
      for (let i = 0; i < value.length; i++) b[i] = value[i];
      return b;
    }
    if (Array.isArray(value)) {
      const b = new FastBuffer(value.length);
      for (let i = 0; i < value.length; i++) b[i] = value[i];
      return b;
    }
    if (value.type === "Buffer" && Array.isArray(value.data)) return Buffer.from(value.data);
    const prim = value.valueOf && value.valueOf();
    if (prim != null && prim !== value && (typeof prim === "string" || typeof prim === "object")) return Buffer.from(prim, encodingOrOffset, length);
    if (typeof value[Symbol.toPrimitive] === "function") {
      const p = value[Symbol.toPrimitive]("string");
      if (typeof p === "string") return Buffer.from(p, encodingOrOffset);
    }
    if (typeof value.length === "number") {
      const b = new FastBuffer(value.length);
      for (let i = 0; i < value.length; i++) b[i] = value[i];
      return b;
    }
  }
  throw invalidArg("first", "of type string or an instance of Buffer, ArrayBuffer, or Array or an Array-like Object", value);
};

Buffer.of = (...items) => Buffer.from(items);
Buffer.isBuffer = (b) => b instanceof Buffer;
Buffer.isEncoding = (e) => typeof e === "string" && e.length !== 0 && normEnc(e) !== undefined;
Buffer.byteLength = function byteLength(s, enc) {
  if (typeof s !== "string") {
    if (ArrayBuffer.isView(s) || s instanceof ArrayBuffer) return s.byteLength;
    throw invalidArg("string", "of type string or an instance of Buffer or ArrayBuffer", s);
  }
  switch (normEnc(enc) || "utf8") {
    case "utf8": return utf8encode(s).length;
    case "hex": return s.length >> 1;
    case "base64": case "base64url": return b64decode(s).length;
    case "utf16le": return s.length * 2;
    default: return s.length;
  }
};
Buffer.compare = function compare(a, b) {
  if (!(a instanceof Uint8Array)) throw invalidArg("buf1", "an instance of Buffer or Uint8Array", a);
  if (!(b instanceof Uint8Array)) throw invalidArg("buf2", "an instance of Buffer or Uint8Array", b);
  const n = Math.min(a.length, b.length);
  for (let i = 0; i < n; i++) if (a[i] !== b[i]) return a[i] < b[i] ? -1 : 1;
  return a.length < b.length ? -1 : a.length > b.length ? 1 : 0;
};
Buffer.concat = function concat(list, totalLength) {
  if (!Array.isArray(list)) throw invalidArg("list", "an instance of Array", list);
  if (list.length === 0) return new FastBuffer(0);
  if (totalLength === undefined) {
    totalLength = 0;
    for (const b of list) totalLength += b.length;
  }
  const out = new FastBuffer(totalLength);
  let pos = 0;
  for (const b of list) {
    if (!(b instanceof Uint8Array)) throw invalidArg("list[" + list.indexOf(b) + "]", "an instance of Buffer or Uint8Array", b);
    if (pos + b.length > totalLength) { out.set(b.subarray(0, totalLength - pos), pos); pos = totalLength; break; }
    out.set(b, pos);
    pos += b.length;
  }
  return out;
};

const proto = Buffer.prototype;

function latin1(buf, s, e, mask) {
  let out = "";
  for (let i = s; i < e; i += 1) out += String.fromCharCode(buf[i] & mask);
  return out;
}

proto[Symbol.for("nodejs.util.inspect.custom")] = function () {
  const max = 50;
  let hex = "";
  const n = Math.min(this.length, max);
  for (let i = 0; i < n; i += 1) hex += (i ? " " : "") + (this[i] < 16 ? "0" : "") + this[i].toString(16);
  const rest = this.length - n;
  return "<Buffer" + (n ? " " + hex : "") + (rest > 0 ? " ... " + rest + " more byte" + (rest > 1 ? "s" : "") : "") + ">";
};

proto.toString = function toString(encoding, start, end) {
  if (arguments.length === 0) return utf8decode(this, true);
  start = start === undefined || start < 0 ? 0 : start > this.length ? this.length : start | 0;
  end = end === undefined || end > this.length ? this.length : end < 0 ? 0 : end | 0;
  if (end <= start) return "";
  const view = start === 0 && end === this.length ? this : this.subarray(start, end);
  switch (checkEnc(encoding)) {
    case "utf8": return utf8decode(view, true);
    case "hex": return hexOf(view);
    case "base64": return b64encode(view, 0, view.length, false);
    case "base64url": return b64encode(view, 0, view.length, true);
    case "latin1": return latin1(view, 0, view.length, 255);
    case "ascii": return latin1(view, 0, view.length, 127);
    case "utf16le": {
      let out = "";
      for (let i = 0; i + 1 < view.length; i += 2) out += String.fromCharCode(view[i] | (view[i + 1] << 8));
      return out;
    }
  }
};
proto.toLocaleString = proto.toString;
proto.toJSON = function toJSON() { return { type: "Buffer", data: Array.from(this) }; };
proto.equals = function equals(other) {
  if (!(other instanceof Uint8Array)) throw invalidArg("otherBuffer", "an instance of Buffer or Uint8Array", other);
  return this.length === other.length && Buffer.compare(this, other) === 0;
};
proto.compare = function compare(target, ts = 0, te = target.length, ss = 0, se = this.length) {
  return Buffer.compare(this.subarray(ss, se), target.subarray(ts, te));
};
proto.copy = function copy(target, targetStart = 0, sourceStart = 0, sourceEnd = this.length) {
  sourceEnd = Math.min(sourceEnd, this.length);
  if (sourceStart >= sourceEnd || targetStart >= target.length) return 0;
  const n = Math.min(sourceEnd - sourceStart, target.length - targetStart);
  target.set(this.subarray(sourceStart, sourceStart + n), targetStart);
  return n;
};
proto.slice = function slice(start, end) { return this.subarray(start, end); };
proto.subarray = function subarray(start, end) {
  const len = this.length;
  start = start === undefined ? 0 : start < 0 ? Math.max(len + start, 0) : Math.min(start, len);
  end = end === undefined ? len : end < 0 ? Math.max(len + end, 0) : Math.min(end, len);
  if (end < start) end = start;
  return new FastBuffer(this.buffer, this.byteOffset + start, end - start);
};
proto.fill = function fill(value, offset, end, encoding) {
  if (typeof offset === "string") { encoding = offset; offset = 0; end = this.length; }
  else if (typeof end === "string") { encoding = end; end = this.length; }
  offset = offset === undefined ? 0 : offset >>> 0;
  end = end === undefined ? this.length : end >>> 0;
  if (typeof value === "string") {
    const bytes = bytesFromString(value, encoding);
    if (bytes.length === 0) { Uint8Array.prototype.fill.call(this, 0, offset, end); return this; }
    for (let i = offset, j = 0; i < end; i++, j = (j + 1) % bytes.length) this[i] = bytes[j];
    return this;
  }
  if (value instanceof Uint8Array) {
    if (value.length === 0) return this;
    for (let i = offset, j = 0; i < end; i++, j = (j + 1) % value.length) this[i] = value[j];
    return this;
  }
  Uint8Array.prototype.fill.call(this, typeof value === "boolean" ? +value : value & 255, offset, end);
  return this;
};
function toNeedle(value, enc) {
  if (typeof value === "string") return bytesFromString(value, enc);
  if (typeof value === "number") return [value & 255];
  if (value instanceof Uint8Array) return value;
  throw invalidArg("value", "one of type number or string or an instance of Buffer or Uint8Array", value);
}
proto.indexOf = function indexOf(value, byteOffset, encoding) {
  if (typeof byteOffset === "string") { encoding = byteOffset; byteOffset = 0; }
  const needle = toNeedle(value, encoding);
  let start = byteOffset === undefined ? 0 : byteOffset < 0 ? Math.max(this.length + byteOffset, 0) : byteOffset;
  if (needle.length === 0) return Math.min(start, this.length);
  outer: for (let i = start; i <= this.length - needle.length; i++) {
    for (let j = 0; j < needle.length; j++) if (this[i + j] !== needle[j]) continue outer;
    return i;
  }
  return -1;
};
proto.lastIndexOf = function lastIndexOf(value, byteOffset, encoding) {
  if (typeof byteOffset === "string") { encoding = byteOffset; byteOffset = undefined; }
  const needle = toNeedle(value, encoding);
  let start = byteOffset === undefined ? this.length - needle.length : byteOffset < 0 ? this.length + byteOffset : Math.min(byteOffset, this.length - needle.length);
  outer: for (let i = start; i >= 0; i--) {
    for (let j = 0; j < needle.length; j++) if (this[i + j] !== needle[j]) continue outer;
    return i;
  }
  return -1;
};
proto.includes = function includes(value, byteOffset, encoding) { return this.indexOf(value, byteOffset, encoding) !== -1; };
proto.write = function write(string, offset, length, encoding) {
  if (typeof offset === "string") { encoding = offset; offset = 0; length = undefined; }
  else if (typeof length === "string") { encoding = length; length = undefined; }
  offset = offset === undefined ? 0 : offset >>> 0;
  const remaining = this.length - offset;
  length = length === undefined ? remaining : Math.min(length >>> 0, remaining);
  let bytes = bytesFromString(string, encoding);
  if (bytes.length > length) {
    if (normEnc(encoding) === "utf8") {
      let n = length;
      while (n > 0 && (bytes[n] & 0xc0) === 0x80) n--;
      bytes = Array.prototype.slice.call(bytes, 0, n);
    } else bytes = Array.prototype.slice.call(bytes, 0, length);
  }
  for (let i = 0; i < bytes.length; i++) this[offset + i] = bytes[i];
  return bytes.length;
};
for (const enc of ["utf8", "hex", "base64", "base64url", "latin1", "ascii", "ucs2", "utf16le"]) {
  proto[enc + "Slice"] = function (s, e) { return this.toString(enc, s, e); };
  proto[enc + "Write"] = function (str, o, l) { return this.write(str, o, l, enc); };
}

function checkOffset(buf, offset, size, name) {
  if (offset === undefined) offset = 0;
  if (typeof offset !== "number") throw invalidArg("offset", "of type number", offset);
  if (!Number.isInteger(offset)) throw outOfRange("offset", "an integer", offset);
  if (offset < 0 || offset + size > buf.length) {
    if (buf.length - size < 0) throw Object.assign(new RangeError("Attempt to access memory outside buffer bounds"), { code: "ERR_BUFFER_OUT_OF_BOUNDS" });
    throw outOfRange("offset", ">= 0 and <= " + (buf.length - size), offset);
  }
  return offset;
}

function dv(buf) { return new DataView(buf.buffer, buf.byteOffset, buf.byteLength); }

const readers = [
  ["UInt8", 1, (d, o) => d.getUint8(o)], ["Int8", 1, (d, o) => d.getInt8(o)],
  ["UInt16LE", 2, (d, o) => d.getUint16(o, true)], ["UInt16BE", 2, (d, o) => d.getUint16(o, false)],
  ["Int16LE", 2, (d, o) => d.getInt16(o, true)], ["Int16BE", 2, (d, o) => d.getInt16(o, false)],
  ["UInt32LE", 4, (d, o) => d.getUint32(o, true)], ["UInt32BE", 4, (d, o) => d.getUint32(o, false)],
  ["Int32LE", 4, (d, o) => d.getInt32(o, true)], ["Int32BE", 4, (d, o) => d.getInt32(o, false)],
  ["FloatLE", 4, (d, o) => d.getFloat32(o, true)], ["FloatBE", 4, (d, o) => d.getFloat32(o, false)],
  ["DoubleLE", 8, (d, o) => d.getFloat64(o, true)], ["DoubleBE", 8, (d, o) => d.getFloat64(o, false)],
  ["BigInt64LE", 8, (d, o) => d.getBigInt64(o, true)], ["BigInt64BE", 8, (d, o) => d.getBigInt64(o, false)],
  ["BigUInt64LE", 8, (d, o) => d.getBigUint64(o, true)], ["BigUInt64BE", 8, (d, o) => d.getBigUint64(o, false)],
];
const writers = {
  UInt8: [1, (d, o, v) => d.setUint8(o, v), 0, 255], Int8: [1, (d, o, v) => d.setInt8(o, v), -128, 127],
  UInt16LE: [2, (d, o, v) => d.setUint16(o, v, true), 0, 65535], UInt16BE: [2, (d, o, v) => d.setUint16(o, v, false), 0, 65535],
  Int16LE: [2, (d, o, v) => d.setInt16(o, v, true), -32768, 32767], Int16BE: [2, (d, o, v) => d.setInt16(o, v, false), -32768, 32767],
  UInt32LE: [4, (d, o, v) => d.setUint32(o, v, true), 0, 4294967295], UInt32BE: [4, (d, o, v) => d.setUint32(o, v, false), 0, 4294967295],
  Int32LE: [4, (d, o, v) => d.setInt32(o, v, true), -2147483648, 2147483647], Int32BE: [4, (d, o, v) => d.setInt32(o, v, false), -2147483648, 2147483647],
  FloatLE: [4, (d, o, v) => d.setFloat32(o, v, true)], FloatBE: [4, (d, o, v) => d.setFloat32(o, v, false)],
  DoubleLE: [8, (d, o, v) => d.setFloat64(o, v, true)], DoubleBE: [8, (d, o, v) => d.setFloat64(o, v, false)],
  BigInt64LE: [8, (d, o, v) => d.setBigInt64(o, v, true)], BigInt64BE: [8, (d, o, v) => d.setBigInt64(o, v, false)],
  BigUInt64LE: [8, (d, o, v) => d.setBigUint64(o, v, true)], BigUInt64BE: [8, (d, o, v) => d.setBigUint64(o, v, false)],
};
for (const [name, size, fn] of readers) {
  const m = function (offset) { return fn(dv(this), checkOffset(this, offset, size)); };
  proto["read" + name] = m;
  proto["read" + name.replace("UInt", "Uint")] = m;
}
for (const name of Object.keys(writers)) {
  const [size, fn, min, max] = writers[name];
  const m = function (value, offset) {
    offset = checkOffset(this, offset, size);
    if (min !== undefined && (value < min || value > max)) throw outOfRange("value", ">= " + min + " and <= " + max, value);
    fn(dv(this), offset, value);
    return offset + size;
  };
  proto["write" + name] = m;
  proto["write" + name.replace("UInt", "Uint")] = m;
}
function varRead(le, signed) {
  return function (offset, byteLength) {
    offset = checkOffset(this, offset, byteLength);
    let v = 0;
    for (let i = 0; i < byteLength; i++) v = v * 256 + this[le ? offset + byteLength - 1 - i : offset + i];
    if (signed && v >= 2 ** (8 * byteLength - 1)) v -= 2 ** (8 * byteLength);
    return v;
  };
}
function varWrite(le) {
  return function (value, offset, byteLength) {
    offset = checkOffset(this, offset, byteLength);
    let v = value < 0 ? value + 2 ** (8 * byteLength) : value;
    for (let i = 0; i < byteLength; i++) {
      this[le ? offset + i : offset + byteLength - 1 - i] = v % 256;
      v = Math.floor(v / 256);
    }
    return offset + byteLength;
  };
}
proto.readUIntLE = proto.readUintLE = varRead(true, false);
proto.readUIntBE = proto.readUintBE = varRead(false, false);
proto.readIntLE = varRead(true, true);
proto.readIntBE = varRead(false, true);
proto.writeUIntLE = proto.writeUintLE = varWrite(true);
proto.writeUIntBE = proto.writeUintBE = varWrite(false);
proto.writeIntLE = varWrite(true);
proto.writeIntBE = varWrite(false);
proto.swap16 = function () { for (let i = 0; i + 1 < this.length; i += 2) { const t = this[i]; this[i] = this[i + 1]; this[i + 1] = t; } return this; };
proto.swap32 = function () { for (let i = 0; i + 3 < this.length; i += 4) { let t = this[i]; this[i] = this[i + 3]; this[i + 3] = t; t = this[i + 1]; this[i + 1] = this[i + 2]; this[i + 2] = t; } return this; };
proto.swap64 = function () { for (let i = 0; i + 7 < this.length; i += 8) for (let j = 0; j < 4; j++) { const t = this[i + j]; this[i + j] = this[i + 7 - j]; this[i + 7 - j] = t; } return this; };
proto.reverse = function () { Uint8Array.prototype.reverse.call(this); return this; };
Object.defineProperty(proto, "parent", { get() { return this.buffer; }, configurable: true });
Object.defineProperty(proto, "offset", { get() { return this.byteOffset; }, configurable: true });

const kMaxLength = 2 ** 32;
module.exports = {
  Buffer,
  SlowBuffer: Buffer,
  kMaxLength,
  kStringMaxLength: 2 ** 29 - 24,
  constants: { MAX_LENGTH: kMaxLength, MAX_STRING_LENGTH: 2 ** 29 - 24 },
  INSPECT_MAX_BYTES: 50,
  atob: globalThis.atob,
  btoa: globalThis.btoa,
  isUtf8: (b) => { try { new TextDecoder("utf-8", { fatal: true }).decode(b); return true; } catch { return false; } },
  isAscii: (b) => { for (let i = 0; i < b.length; i++) if (b[i] > 127) return false; return true; },
  transcode: (b, from, to) => Buffer.from(b.toString(from), to),
};
for (const k of ["Blob", "File"]) Object.defineProperty(module.exports, k, { get() { return require("overture:blob")[k]; }, enumerable: true, configurable: true });
