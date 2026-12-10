"use strict";
const H = __host;
const N = H.fn;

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
Buffer.poolSize = 65536;

const proto = Buffer.prototype;
N("buffer.init")(proto, Buffer);

Buffer.alloc = N("buffer.alloc");
Buffer.allocUnsafe = N("buffer.allocUnsafe");
Buffer.allocUnsafeSlow = N("buffer.allocUnsafeSlow");
Buffer.from = N("buffer.from");
Buffer.of = (...items) => Buffer.from(items);
Buffer.isBuffer = N("buffer.isBuffer");
Buffer.isEncoding = N("buffer.isEncoding");
Buffer.byteLength = N("buffer.byteLength");
Buffer.compare = N("buffer.compareStatic");
Buffer.concat = N("buffer.concat");

proto[Symbol.for("nodejs.util.inspect.custom")] = function () {
  const max = 50;
  let hex = "";
  const n = Math.min(this.length, max);
  for (let i = 0; i < n; i += 1) hex += (i ? " " : "") + (this[i] < 16 ? "0" : "") + this[i].toString(16);
  const rest = this.length - n;
  return "<Buffer " + hex + (rest > 0 ? " ... " + rest + " more byte" + (rest > 1 ? "s" : "") : "") + ">";
};

proto.toString = N("buffer.toString");
proto.toLocaleString = proto.toString;
proto.toJSON = N("buffer.toJSON");
proto.equals = N("buffer.equals");
proto.compare = N("buffer.compare");
proto.copy = N("buffer.copy");
proto.slice = N("buffer.slice");
proto.subarray = N("buffer.subarray");
proto.fill = N("buffer.fill");
proto.indexOf = N("buffer.indexOf");
proto.lastIndexOf = N("buffer.lastIndexOf");
proto.includes = N("buffer.includes");
proto.write = N("buffer.write");
proto.swap16 = N("buffer.swap16");
proto.swap32 = N("buffer.swap32");
proto.swap64 = N("buffer.swap64");

for (const enc of ["utf8", "hex", "base64", "base64url", "latin1", "ascii", "ucs2", "utf16le"]) {
  proto[enc + "Slice"] = N("buffer.sl:" + enc);
  proto[enc + "Write"] = N("buffer.wt:" + enc);
}

for (const t of ["UInt8", "Int8", "UInt16LE", "UInt16BE", "Int16LE", "Int16BE", "UInt32LE", "UInt32BE", "Int32LE", "Int32BE", "FloatLE", "FloatBE", "DoubleLE", "DoubleBE", "BigInt64LE", "BigInt64BE", "BigUInt64LE", "BigUInt64BE"]) {
  const r = N("buffer.rd:" + t);
  const w = N("buffer.wr:" + t);
  proto["read" + t] = r;
  proto["write" + t] = w;
  if (t.includes("UInt")) {
    proto["read" + t.replace("UInt", "Uint")] = r;
    proto["write" + t.replace("UInt", "Uint")] = w;
  }
}
for (const [le, name] of [["LE", "LE"], ["BE", "BE"]]) {
  proto["readUInt" + name] = proto["readUint" + name] = N("buffer.rdv:" + le + ":u");
  proto["readInt" + name] = N("buffer.rdv:" + le + ":s");
  proto["writeUInt" + name] = proto["writeUint" + name] = N("buffer.wrv:" + le + ":u");
  proto["writeInt" + name] = N("buffer.wrv:" + le + ":s");
}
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
  isUtf8: N("buffer.isUtf8"),
  isAscii: N("buffer.isAscii"),
  transcode: N("buffer.transcode"),
};
for (const k of ["Blob", "File"]) Object.defineProperty(module.exports, k, { get() { return require("overture:blob")[k]; }, enumerable: true, configurable: true });
