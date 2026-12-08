"use strict";
const F = __host.ffi;

const FFIType = {
  char: 0, int8_t: 1, i8: 1, uint8_t: 2, u8: 2, int16_t: 3, i16: 3, uint16_t: 4, u16: 4, int32_t: 5, i32: 5, int: 5,
  uint32_t: 6, u32: 6, int64_t: 7, i64: 7, uint64_t: 8, u64: 8, double: 9, f64: 9, float: 10, f32: 10, bool: 11,
  ptr: 12, pointer: 12, void: 13, cstring: 14, i64_fast: 15, int64_t_fast: 15, u64_fast: 16, uint64_t_fast: 16, function: 17,
  fn: 17, usize: 8, isize: 7, buffer: 12,
};
for (const k of Object.keys(FFIType)) FFIType[FFIType[k]] = FFIType[FFIType[k]] === undefined ? k : FFIType[FFIType[k]];

const suffix = process.platform === "win32" ? "dll" : process.platform === "darwin" ? "dylib" : "so";

const norm = (t) => (typeof t === "string" || typeof t === "number" ? t : undefined);
const types = (a) => (a || []).map((t) => {
  const n = norm(t);
  if (n === undefined) throw new TypeError("Invalid FFI type: " + String(t));
  return n;
});

const addrOf = (p) => (p === null || p === undefined ? 0 : typeof p === "number" ? p : F.address(p));
const ptr = (view, byteOffset = 0) => {
  const a = F.address(view);
  if (a === null) throw new TypeError("ptr() expects a TypedArray, ArrayBuffer or DataView");
  return a + byteOffset;
};

class CString extends String {
  constructor(p, byteOffset = 0, byteLength) {
    const a = addrOf(p);
    super(a === 0 ? "" : F.cstring(a, byteOffset));
    this.ptr = a;
    this.byteOffset = byteOffset;
    this.byteLength = byteLength !== undefined ? byteLength : Buffer.byteLength(String(this));
  }
  get arrayBuffer() { return toArrayBuffer(this.ptr, this.byteOffset, this.byteLength); }
}

const toBuffer = (p, byteOffset = 0, byteLength) => {
  const a = addrOf(p);
  if (byteLength === undefined) byteLength = F.cstring(a, byteOffset).length;
  const u = F.copyOut(a, byteOffset, byteLength);
  return Buffer.from(u.buffer, u.byteOffset, u.byteLength);
};
const toArrayBuffer = (p, byteOffset = 0, byteLength) => {
  const u = toBuffer(p, byteOffset, byteLength);
  return u.buffer.slice(u.byteOffset, u.byteOffset + u.byteLength);
};

const rd = (t) => (p, off = 0) => F.read(t, addrOf(p), off);
const read = {
  u8: rd("u8"), i8: rd("i8"), u16: rd("u16"), i16: rd("i16"), u32: rd("u32"), i32: rd("i32"), f32: rd("f32"), f64: rd("f64"),
  u64: rd("u64"), i64: rd("i64"), ptr: rd("ptr"), intptr: rd("i64"), bool: rd("bool"),
};
const wr = (t) => (p, off, v) => F.write(t, addrOf(p), off || 0, v);
const write = {
  u8: wr("u8"), i8: wr("i8"), u16: wr("u16"), i16: wr("i16"), u32: wr("u32"), i32: wr("i32"), f32: wr("f32"), f64: wr("f64"),
  u64: wr("u64"), i64: wr("i64"), ptr: wr("ptr"), bool: wr("bool"),
};

const bindFn = (address, def) => {
  const f = F.bind(address, types(def.args), def.returns === undefined ? 13 : norm(def.returns));
  return f;
};

const link = (lib, symbols, handle) => {
  const out = {};
  for (const name of Object.keys(symbols)) {
    const def = symbols[name];
    const address = def.ptr !== undefined ? addrOf(def.ptr) : handle(name);
    const fn = bindFn(address, def);
    Object.defineProperty(fn, "name", { value: name });
    out[name] = fn;
  }
  return out;
};

const dlopen = (path, symbols) => {
  const p = path === null || path === undefined ? undefined : String(path.pathname !== undefined && path.href ? path.pathname : path);
  const lib = F.dlopen(p);
  const out = link(lib, symbols, (name) => F.sym(lib, name));
  return { symbols: out, close() { for (const k of Object.keys(out)) delete out[k]; } };
};

const linkSymbols = (symbols) => ({ symbols: link(null, symbols, () => { throw new TypeError("linkSymbols requires a ptr for every symbol"); }), close() {} });

const CFunction = (def) => bindFn(addrOf(def.ptr), def);

class JSCallback {
  constructor(fn, def) {
    if (typeof fn !== "function") throw new TypeError("JSCallback expects a function");
    const c = F.callback(fn, types(def.args), def.returns === undefined ? 13 : norm(def.returns));
    this._id = c.id;
    this.ptr = c.ptr;
    this.threadsafe = !!def.threadsafe;
  }
  close() { if (this._id !== undefined) { F.release(this._id); this._id = undefined; } }
  [Symbol.dispose]() { this.close(); }
}

const alloc = (n) => F.alloc(n);
const free = (p, n = 0) => F.free(addrOf(p), n);

module.exports = {
  dlopen, linkSymbols, CFunction, JSCallback, CString, FFIType, suffix, ptr, toBuffer, toArrayBuffer, read, write, alloc, free,
  viewSource() { throw new Error("viewSource is not supported: FFI calls are bound natively"); },
};
