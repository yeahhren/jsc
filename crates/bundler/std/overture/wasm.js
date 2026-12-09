"use strict";
const W = __host.wasm;

class CompileError extends Error {}
class LinkError extends Error {}
class RuntimeError extends Error {}
for (const C of [CompileError, LinkError, RuntimeError]) {
  Object.defineProperty(C.prototype, "name", { value: C.name, writable: true, configurable: true, enumerable: false });
}
W.init(CompileError, LinkError, RuntimeError);

const modH = new WeakMap();
const memH = new WeakMap();
const tabH = new WeakMap();
const globH = new WeakMap();
const instExports = new WeakMap();
const funcIds = new WeakMap();
const funcObjs = new Map();
const memObjs = new Map();
const tabObjs = new Map();
const globObjs = new Map();

const tag = (C, name) => Object.defineProperty(C.prototype, Symbol.toStringTag, { value: name, configurable: true });
const isObj = (v) => v !== null && (typeof v === "object" || typeof v === "function");

const u32 = (v, what, ctx) => {
  const n = Number(v);
  if (!Number.isFinite(n) || n < 0 || n > 4294967295) throw new TypeError(`${ctx}: ${what} must be convertible to a valid number`);
  return Math.trunc(n);
};

const bytesOf = (src, ctx) => {
  if (src instanceof ArrayBuffer || (typeof SharedArrayBuffer !== "undefined" && src instanceof SharedArrayBuffer)) return new Uint8Array(src);
  if (ArrayBuffer.isView(src)) return new Uint8Array(src.buffer, src.byteOffset, src.byteLength);
  throw new TypeError(`${ctx}: Argument 0 must be a buffer source`);
};

const modId = (m, ctx) => {
  const id = modH.get(m);
  if (id === undefined) throw new TypeError(`${ctx}: Argument 0 must be a WebAssembly.Module`);
  return id;
};

const funcOf = (id) => {
  let f = funcObjs.get(id);
  if (f === undefined) {
    f = W.func(id);
    funcObjs.set(id, f);
    funcIds.set(f, id);
  }
  return f;
};

const memOf = (id) => {
  let m = memObjs.get(id);
  if (m === undefined) {
    m = Object.create(Memory.prototype);
    memH.set(m, id);
    memObjs.set(id, m);
  }
  return m;
};

const tabOf = (id) => {
  let t = tabObjs.get(id);
  if (t === undefined) {
    t = Object.create(Table.prototype);
    tabH.set(t, id);
    tabObjs.set(id, t);
  }
  return t;
};

const globOf = (id) => {
  let g = globObjs.get(id);
  if (g === undefined) {
    g = Object.create(Global.prototype);
    globH.set(g, id);
    globObjs.set(id, g);
  }
  return g;
};

class Module {
  constructor(bytes) {
    modH.set(this, W.compile(bytesOf(bytes, "WebAssembly.Module()")));
  }
  static imports(m) {
    return W.imports(modId(m, "WebAssembly.Module.imports()")).map((r) => ({ module: r[0], name: r[1], kind: r[2] }));
  }
  static exports(m) {
    return W.exports(modId(m, "WebAssembly.Module.exports()")).map((r) => ({ name: r[0], kind: r[1] }));
  }
  static customSections(m, name) {
    const id = modId(m, "WebAssembly.Module.customSections()");
    if (name === undefined) throw new TypeError("WebAssembly.Module.customSections(): Argument 1 is required");
    return W.customSections(id, String(name)).map((u) => u.buffer.slice(u.byteOffset, u.byteOffset + u.byteLength));
  }
}
tag(Module, "WebAssembly.Module");

const link = (mid, importObject, ctx) => {
  const descs = W.imports(mid);
  if (descs.length > 0 && !isObj(importObject)) throw new TypeError(`${ctx}: Imports argument must be present and must be an object`);
  if (importObject !== undefined && !isObj(importObject)) throw new TypeError(`${ctx}: Argument 1 must be an object`);
  const kinds = [];
  const vals = [];
  for (let i = 0; i < descs.length; i++) {
    const d = descs[i];
    const ns = importObject[d[0]];
    if (!isObj(ns)) throw new TypeError(`${ctx}: Import #${i} "${d[0]}": module is not an object or function`);
    const v = ns[d[1]];
    const at = `${ctx}: Import #${i} "${d[0]}" "${d[1]}"`;
    switch (d[2]) {
      case "function": {
        if (typeof v !== "function") throw new LinkError(`${at}: function import requires a callable`);
        const fid = funcIds.get(v);
        if (fid !== undefined) {
          kinds.push(1);
          vals.push(fid);
        } else {
          kinds.push(0);
          vals.push(v);
        }
        break;
      }
      case "memory": {
        const h = memH.get(v);
        if (h === undefined) throw new LinkError(`${at}: memory import must be a WebAssembly.Memory object`);
        kinds.push(2);
        vals.push(h);
        break;
      }
      case "table": {
        const h = tabH.get(v);
        if (h === undefined) throw new LinkError(`${at}: table import requires a WebAssembly.Table`);
        kinds.push(3);
        vals.push(h);
        break;
      }
      default: {
        let h = globH.get(v);
        if (h === undefined) {
          if (!d[4] && ((typeof v === "number" && d[3] !== "i64") || (typeof v === "bigint" && d[3] === "i64"))) {
            h = W.globalNew(d[3], false, v);
          } else if (typeof v === "number" || typeof v === "bigint") {
            throw new LinkError(`${at}: global import must be a ${d[4] ? "WebAssembly.Global object" : d[3] === "i64" ? "BigInt" : "number"}`);
          } else {
            throw new LinkError(`${at}: global import must be a number, valid Wasm reference, or WebAssembly.Global object`);
          }
        }
        kinds.push(4);
        vals.push(h);
      }
    }
  }
  const out = W.instantiate(mid, kinds, vals);
  const exports = Object.create(null);
  for (const e of out) {
    exports[e[0]] = e[1] === 0 ? funcOf(e[2]) : e[1] === 1 ? tabOf(e[2]) : e[1] === 2 ? memOf(e[2]) : globOf(e[2]);
  }
  return Object.freeze(exports);
};

class Instance {
  constructor(module, importObject) {
    instExports.set(this, link(modId(module, "WebAssembly.Instance()"), importObject, "WebAssembly.Instance()"));
  }
  get exports() {
    const e = instExports.get(this);
    if (e === undefined) throw new TypeError("WebAssembly.Instance.exports: Receiver is not a WebAssembly.Instance");
    return e;
  }
}
tag(Instance, "WebAssembly.Instance");

const maxOf = (desc, initial, ctx, limit) => {
  if (desc.maximum === undefined) return undefined;
  const max = u32(desc.maximum, "Property 'maximum'", ctx);
  if (max < initial) throw new RangeError(`${ctx}: Property 'maximum': value ${max} is below the lower bound ${initial}`);
  if (limit !== undefined && max > limit) throw new RangeError(`${ctx}: Property 'maximum': value ${max} is above the upper bound ${limit}`);
  return max;
};

const initialOf = (desc, ctx, limit) => {
  const raw = desc.initial !== undefined ? desc.initial : desc.minimum;
  if (raw === undefined) throw new TypeError(`${ctx}: Property 'initial' is required`);
  const initial = u32(raw, "Property 'initial'", ctx);
  if (limit !== undefined && initial > limit) throw new RangeError(`${ctx}: Property 'initial': value ${initial} is above the upper bound ${limit}`);
  return initial;
};

class Memory {
  constructor(desc) {
    const ctx = "WebAssembly.Memory()";
    if (!isObj(desc)) throw new TypeError(`${ctx}: Argument 0 must be a memory descriptor`);
    const initial = initialOf(desc, ctx, 65536);
    const max = maxOf(desc, initial, ctx, 65536);
    memH.set(this, W.memNew(initial, max));
  }
  get buffer() {
    const id = memH.get(this);
    if (id === undefined) throw new TypeError("WebAssembly.Memory.buffer: Receiver is not a WebAssembly.Memory");
    return W.memBuffer(id);
  }
  grow(delta) {
    const id = memH.get(this);
    if (id === undefined) throw new TypeError("WebAssembly.Memory.grow(): Receiver is not a WebAssembly.Memory");
    const r = W.memGrow(id, u32(delta, "Argument 0", "WebAssembly.Memory.grow()"));
    if (r < 0) throw new RangeError("WebAssembly.Memory.grow(): Maximum memory size exceeded");
    return r;
  }
}
tag(Memory, "WebAssembly.Memory");

const tabId = (t, ctx) => {
  const id = tabH.get(t);
  if (id === undefined) throw new TypeError(`${ctx}: Receiver is not a WebAssembly.Table`);
  return id;
};

const funcArg = (v, ctx) => {
  if (v === null || v === undefined) return -1;
  const id = funcIds.get(v);
  if (id === undefined) throw new TypeError(`${ctx}: Argument 1 is invalid for table: function-typed object expected`);
  return id;
};

class Table {
  constructor(desc, init) {
    const ctx = "WebAssembly.Table()";
    if (!isObj(desc)) throw new TypeError(`${ctx}: Argument 0 must be a table descriptor`);
    const el = String(desc.element);
    if (el !== "anyfunc" && el !== "funcref") throw new TypeError(`${ctx}: Descriptor property 'element' must be a WebAssembly reference type`);
    const initial = initialOf(desc, ctx, 10000000);
    const max = maxOf(desc, initial, ctx);
    const id = W.tableNew(initial, max);
    const f = funcArg(init, ctx);
    if (f >= 0) for (let i = 0; i < initial; i++) W.tableSet(id, i, f);
    tabH.set(this, id);
  }
  get length() {
    return W.tableLen(tabId(this, "WebAssembly.Table.length"));
  }
  get(index) {
    const id = tabId(this, "WebAssembly.Table.get()");
    const r = W.tableGet(id, u32(index, "Argument 0", "WebAssembly.Table.get()"));
    return r < 0 ? null : funcOf(r);
  }
  set(index, value = null) {
    const id = tabId(this, "WebAssembly.Table.set()");
    W.tableSet(id, u32(index, "Argument 0", "WebAssembly.Table.set()"), funcArg(value, "WebAssembly.Table.set()"));
  }
  grow(delta, value = null) {
    const id = tabId(this, "WebAssembly.Table.grow()");
    const r = W.tableGrow(id, u32(delta, "Argument 0", "WebAssembly.Table.grow()"), funcArg(value, "WebAssembly.Table.grow()"));
    if (r < 0) throw new RangeError("WebAssembly.Table.grow(): failed to grow table");
    return r;
  }
}
tag(Table, "WebAssembly.Table");

const globId = (g, ctx) => {
  const id = globH.get(g);
  if (id === undefined) throw new TypeError(`${ctx}: Receiver is not a WebAssembly.Global`);
  return id;
};

class Global {
  constructor(desc, v) {
    const ctx = "WebAssembly.Global()";
    if (!isObj(desc)) throw new TypeError(`${ctx}: Argument 0 must be a global descriptor`);
    const t = String(desc.value);
    if (t !== "i32" && t !== "i64" && t !== "f32" && t !== "f64") throw new TypeError(`${ctx}: Descriptor property 'value' must be a WebAssembly type`);
    globH.set(this, W.globalNew(t, !!desc.mutable, v));
  }
  get value() {
    return W.globalGet(globId(this, "WebAssembly.Global.value"));
  }
  set value(v) {
    W.globalSet(globId(this, "WebAssembly.Global.value"), v);
  }
  valueOf() {
    return W.globalGet(globId(this, "WebAssembly.Global.valueOf()"));
  }
}
tag(Global, "WebAssembly.Global");

const validate = (bytes) => W.validate(bytesOf(bytes, "WebAssembly.validate()"));

const compile = (bytes) =>
  new Promise((resolve, reject) => {
    try {
      resolve(new Module(bytes));
    } catch (e) {
      reject(e);
    }
  });

function instantiate(source, importObject = undefined) {
  return new Promise((resolve, reject) => {
    try {
      if (source instanceof Module) {
        resolve(new Instance(source, importObject));
        return;
      }
      if (!(source instanceof ArrayBuffer) && !ArrayBuffer.isView(source) && !(typeof SharedArrayBuffer !== "undefined" && source instanceof SharedArrayBuffer)) {
        throw new TypeError("WebAssembly.instantiate(): Argument 0 must be a buffer source or a WebAssembly.Module object");
      }
      const module = new Module(source);
      resolve({ module, instance: new Instance(module, importObject) });
    } catch (e) {
      reject(e);
    }
  });
}

const bytesFromResponse = async (source, ctx) => {
  const r = await source;
  if (!isObj(r) || typeof r.arrayBuffer !== "function") throw new TypeError(`${ctx}: Argument 0 must be a Response or a Promise resolving to a Response`);
  const ct = r.headers && typeof r.headers.get === "function" ? r.headers.get("content-type") : null;
  if (typeof ct !== "string" || ct.split(";")[0].trim().toLowerCase() !== "application/wasm") {
    throw new TypeError(`${ctx}: Incorrect response MIME type. Expected 'application/wasm'.`);
  }
  if (r.ok === false) throw new TypeError(`${ctx}: HTTP status code is not ok`);
  return new Uint8Array(await r.arrayBuffer());
};

const compileStreaming = async (source) => new Module(await bytesFromResponse(source, "WebAssembly.compileStreaming()"));

async function instantiateStreaming(source, importObject = undefined) {
  const module = new Module(await bytesFromResponse(source, "WebAssembly.instantiateStreaming()"));
  return { module, instance: new Instance(module, importObject) };
}

const WebAssembly = {};
const members = { Module, Instance, Memory, Table, Global, CompileError, LinkError, RuntimeError, validate, compile, instantiate, compileStreaming, instantiateStreaming };
for (const k of Object.keys(members)) {
  Object.defineProperty(WebAssembly, k, { value: members[k], writable: true, configurable: true, enumerable: false });
}
Object.defineProperty(WebAssembly, Symbol.toStringTag, { value: "WebAssembly", configurable: true });

module.exports = { WebAssembly };
