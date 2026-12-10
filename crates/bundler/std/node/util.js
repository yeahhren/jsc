"use strict";
const H = __host;
const { isDeepEqual } = require("overture:deep");

const customInspect = Symbol.for("nodejs.util.inspect.custom");
const customPromisify = Symbol.for("nodejs.util.promisify.custom");

function inspect(value, opts, legacyDepth) {
  if (typeof opts !== "object" || opts === null) opts = typeof opts === "boolean" ? { showHidden: opts, depth: legacyDepth } : {};
  const dflt = inspect.defaultOptions;
  const depth = opts.depth === undefined ? dflt.depth : opts.depth === null ? Infinity : opts.depth;
  const breakLength = opts.breakLength === undefined ? dflt.breakLength : opts.breakLength;
  const maxArrayLength = opts.maxArrayLength === undefined ? 100 : opts.maxArrayLength === null ? Infinity : opts.maxArrayLength;
  if (typeof value === "object" && value !== null && typeof value[customInspect] === "function") {
    const r = value[customInspect](depth, { ...opts, depth, colors: false, stylize: (s) => s }, inspect);
    if (typeof r === "string") return r;
    return H.inspect(r, depth, breakLength, maxArrayLength);
  }
  return H.inspect(value, depth, breakLength, maxArrayLength);
}
inspect.custom = customInspect;
inspect.defaultOptions = { depth: 2, colors: false, showHidden: false, breakLength: 80, compact: 3 };
inspect.colors = { reset: [0, 0], bold: [1, 22], dim: [2, 22], italic: [3, 23], underline: [4, 24], inverse: [7, 27], hidden: [8, 28], strikethrough: [9, 29], black: [30, 39], red: [31, 39], green: [32, 39], yellow: [33, 39], blue: [34, 39], magenta: [35, 39], cyan: [36, 39], white: [37, 39], gray: [90, 39], grey: [90, 39] };
inspect.styles = { special: "cyan", number: "yellow", bigint: "yellow", boolean: "yellow", undefined: "grey", null: "bold", string: "green", symbol: "green", date: "magenta", regexp: "red", module: "underline" };

function format(...args) { return H.format(...args); }
function formatWithOptions(opts, ...args) { return H.format(...args); }

function promisify(fn) {
  if (typeof fn !== "function") throw Object.assign(new TypeError('The "original" argument must be of type function. Received ' + typeof fn), { code: "ERR_INVALID_ARG_TYPE" });
  if (fn[customPromisify]) {
    const f = fn[customPromisify];
    return Object.defineProperty(f, customPromisify, { value: f, enumerable: false, writable: false, configurable: true });
  }
  function wrapped(...args) {
    return new Promise((resolve, reject) => {
      fn.call(this, ...args, (err, ...values) => {
        if (err) return reject(err);
        resolve(values.length > 1 && fn.length >= 0 && wrapped._multi ? values : values[0]);
      });
    });
  }
  Object.setPrototypeOf(wrapped, Object.getPrototypeOf(fn));
  Object.defineProperty(wrapped, customPromisify, { value: wrapped, enumerable: false, writable: false, configurable: true });
  return Object.defineProperties(wrapped, Object.getOwnPropertyDescriptors(fn));
}
promisify.custom = customPromisify;

function callbackify(fn) {
  return function (...args) {
    const cb = args.pop();
    fn.apply(this, args).then((v) => process.nextTick(cb, null, v), (e) => {
      if (!e) { const w = new Error("Promise was rejected with a falsy value"); w.reason = e; w.code = "ERR_FALSY_VALUE_REJECTION"; e = w; }
      process.nextTick(cb, e);
    });
  };
}

function inherits(ctor, superCtor) {
  Object.defineProperty(ctor, "super_", { value: superCtor, writable: true, configurable: true });
  Object.setPrototypeOf(ctor.prototype, superCtor.prototype);
}

const warned = new Set();
function deprecate(fn, msg, code) {
  return function (...args) {
    if (!warned.has(msg)) {
      warned.add(msg);
      process.emitWarning(msg, "DeprecationWarning", code);
    }
    return new.target ? Reflect.construct(fn, args, new.target) : fn.apply(this, args);
  };
}

function debuglog(section) {
  const enabled = new RegExp("(^|,)" + section.replace(/\*/g, ".*") + "(,|$)", "i").test(process.env.NODE_DEBUG || "");
  const f = (...a) => { if (enabled) process.stderr.write(section.toUpperCase() + " " + process.pid + ": " + format(...a) + "\n"); };
  f.enabled = enabled;
  return f;
}

const tag = (v) => Object.prototype.toString.call(v).slice(8, -1);
const types = {
  isDate: (v) => v instanceof Date,
  isRegExp: (v) => v instanceof RegExp,
  isMap: (v) => v instanceof Map,
  isSet: (v) => v instanceof Set,
  isWeakMap: (v) => v instanceof WeakMap,
  isWeakSet: (v) => v instanceof WeakSet,
  isPromise: (v) => v instanceof Promise,
  isTypedArray: (v) => ArrayBuffer.isView(v) && !(v instanceof DataView),
  isUint8Array: (v) => v instanceof Uint8Array,
  isUint8ClampedArray: (v) => v instanceof Uint8ClampedArray,
  isUint16Array: (v) => v instanceof Uint16Array,
  isUint32Array: (v) => v instanceof Uint32Array,
  isInt8Array: (v) => v instanceof Int8Array,
  isInt16Array: (v) => v instanceof Int16Array,
  isInt32Array: (v) => v instanceof Int32Array,
  isFloat32Array: (v) => v instanceof Float32Array,
  isFloat64Array: (v) => v instanceof Float64Array,
  isBigInt64Array: (v) => v instanceof BigInt64Array,
  isBigUint64Array: (v) => v instanceof BigUint64Array,
  isArrayBuffer: (v) => v instanceof ArrayBuffer,
  isSharedArrayBuffer: (v) => typeof SharedArrayBuffer !== "undefined" && v instanceof SharedArrayBuffer,
  isAnyArrayBuffer: (v) => v instanceof ArrayBuffer || (typeof SharedArrayBuffer !== "undefined" && v instanceof SharedArrayBuffer),
  isArrayBufferView: (v) => ArrayBuffer.isView(v),
  isDataView: (v) => v instanceof DataView,
  isNativeError: (v) => v instanceof Error,
  isBoxedPrimitive: (v) => v instanceof Number || v instanceof String || v instanceof Boolean || v instanceof BigInt || v instanceof Symbol,
  isNumberObject: (v) => v instanceof Number,
  isStringObject: (v) => v instanceof String,
  isBooleanObject: (v) => v instanceof Boolean,
  isBigIntObject: (v) => v instanceof BigInt,
  isSymbolObject: (v) => v instanceof Symbol,
  isGeneratorFunction: (v) => typeof v === "function" && tag(v) === "GeneratorFunction",
  isGeneratorObject: (v) => tag(v) === "Generator",
  isAsyncFunction: (v) => typeof v === "function" && (tag(v) === "AsyncFunction" || tag(v) === "AsyncGeneratorFunction"),
  isMapIterator: (v) => tag(v) === "Map Iterator",
  isSetIterator: (v) => tag(v) === "Set Iterator",
  isProxy: () => false,
  isModuleNamespaceObject: (v) => tag(v) === "Module",
  isExternal: () => false,
  isWeakRef: (v) => typeof WeakRef !== "undefined" && v instanceof WeakRef,
};

const nEncode = H.fn("text.encode");
const nEncodeInto = H.fn("text.encodeInto");
const nDecode = H.fn("text.decode");
const nDecodeStream = H.fn("text.decodeStream");

class TextEncoder {
  get encoding() { return "utf-8"; }
}
Object.defineProperty(TextEncoder.prototype, "encoding", { enumerable: true });
Object.defineProperty(TextEncoder.prototype, "encode", { value: nEncode, writable: true, configurable: true, enumerable: true });
Object.defineProperty(TextEncoder.prototype, "encodeInto", { value: nEncodeInto, writable: true, configurable: true, enumerable: true });
Object.defineProperty(TextEncoder.prototype, Symbol.toStringTag, { value: "TextEncoder", configurable: true });

const decoderLabels = { __proto__: null, "utf-8": 0, utf8: 0, "unicode-1-1-utf-8": 0, "utf-16le": 1, "utf-16": 1, ucs2: 1, "ucs-2": 1, latin1: 2, "iso-8859-1": 2, ascii: 2, "us-ascii": 2, "windows-1252": 2 };
const decoderNames = ["utf-8", "utf-16le", "windows-1252"];

class TextDecoder {
  #mode;
  #pending;
  constructor(label = "utf-8", options = undefined) {
    let k = label === "utf-8" ? 0 : decoderLabels[String(label).trim().toLowerCase()];
    if (k === undefined) throw Object.assign(new RangeError('The "' + label + '" encoding is not supported'), { code: "ERR_ENCODING_NOT_SUPPORTED" });
    if (options != null) k |= (options.fatal ? 4 : 0) | (options.ignoreBOM ? 8 : 0);
    this.#mode = k;
  }
  decode(input, options) {
    const m = this.#mode;
    const stream = options != null && !!options.stream;
    if (m < 16 && !stream) return nDecode(input, m);
    let r;
    try {
      r = nDecodeStream(input, (m & 7) | (m & 40 ? 8 : 0), stream, this.#pending);
    } catch (e) {
      this.#pending = undefined;
      this.#mode = m & 15;
      throw e;
    }
    if (stream) {
      this.#pending = r[1];
      this.#mode = m | 16 | (r[2] ? 32 : 0);
    } else {
      this.#pending = undefined;
      this.#mode = m & 15;
    }
    return r[0];
  }
  get encoding() { return decoderNames[this.#mode & 3]; }
  get fatal() { return (this.#mode & 4) !== 0; }
  get ignoreBOM() { return (this.#mode & 8) !== 0; }
}
Object.defineProperty(TextDecoder.prototype.decode, "length", { value: 0 });
Object.defineProperty(TextDecoder.prototype, Symbol.toStringTag, { value: "TextDecoder", configurable: true });

function stripVTControlCharacters(s) { return String(s).replace(/[\u001B\u009B][[\]()#;?]*(?:(?:(?:[a-zA-Z\d]*(?:;[-a-zA-Z\d\/#&.:=?%@~_]*)*)?\u0007)|(?:(?:\d{1,4}(?:;\d{0,4})*)?[\dA-PR-TZcf-ntqry=><~]))/g, ""); }

function styleText(format, text) {
  const fmts = Array.isArray(format) ? format : [format];
  let open = "";
  let close = "";
  for (const f of fmts) {
    const c = inspect.colors[f];
    if (!c) throw Object.assign(new TypeError('The argument \'format\' must be one of: ' + Object.keys(inspect.colors).join(", ") + ". Received " + String(f)), { code: "ERR_INVALID_ARG_VALUE" });
    open += "\u001b[" + c[0] + "m";
    close = "\u001b[" + c[1] + "m" + close;
  }
  return open + text + close;
}

function parseArgs(config = {}) {
  const args = config.args || process.argv.slice(2);
  const options = config.options || {};
  const strict = config.strict !== false;
  const allowPositionals = config.allowPositionals !== undefined ? config.allowPositionals : !strict;
  const values = Object.create(null);
  const positionals = [];
  const tokens = [];
  const shortMap = {};
  for (const [name, o] of Object.entries(options)) if (o.short) shortMap[o.short] = name;
  const set = (name, v) => {
    const o = options[name];
    if (o && o.multiple) (values[name] = values[name] || []).push(v);
    else values[name] = v;
  };
  for (let i = 0; i < args.length; i++) {
    const a = args[i];
    if (a === "--") { positionals.push(...args.slice(i + 1)); break; }
    if (a.startsWith("--")) {
      let [name, val] = a.slice(2).split(/=(.*)/s);
      const neg = !options[name] && name.startsWith("no-") && options[name.slice(3)] && options[name.slice(3)].type === "boolean" && config.allowNegative;
      if (neg) { set(name.slice(3), false); continue; }
      const o = options[name];
      if (!o) { if (strict) throw Object.assign(new TypeError("Unknown option '--" + name + "'"), { code: "ERR_PARSE_ARGS_UNKNOWN_OPTION" }); set(name, val === undefined ? true : val); continue; }
      if (o.type === "string") {
        if (val === undefined) { val = args[++i]; if (val === undefined) throw Object.assign(new TypeError("Option '--" + name + " <value>' argument missing"), { code: "ERR_PARSE_ARGS_INVALID_OPTION_VALUE" }); }
        set(name, val);
      } else set(name, true);
    } else if (a.startsWith("-") && a.length > 1) {
      const letters = a.slice(1);
      for (let j = 0; j < letters.length; j++) {
        const name = shortMap[letters[j]];
        if (!name) { if (strict) throw Object.assign(new TypeError("Unknown option '-" + letters[j] + "'"), { code: "ERR_PARSE_ARGS_UNKNOWN_OPTION" }); set(letters[j], true); continue; }
        if (options[name].type === "string") {
          let val = letters.slice(j + 1);
          if (!val) val = args[++i];
          set(name, val);
          break;
        }
        set(name, true);
      }
    } else {
      if (!allowPositionals && strict) throw Object.assign(new TypeError("Unexpected argument '" + a + "'. This command does not take positional arguments"), { code: "ERR_PARSE_ARGS_UNEXPECTED_POSITIONAL" });
      positionals.push(a);
    }
  }
  for (const [name, o] of Object.entries(options)) if (o.default !== undefined && values[name] === undefined) values[name] = o.default;
  return { values, positionals };
}

function toUSVString(s) { return String(s).toWellFormed(); }

module.exports = {
  inspect, format, formatWithOptions, promisify, callbackify, inherits, deprecate, debuglog, debug: debuglog,
  types, TextEncoder, TextDecoder, stripVTControlCharacters, styleText, parseArgs, toUSVString,
  isDeepStrictEqual: (a, b) => isDeepEqual(a, b, true),
  isArray: Array.isArray,
  isBoolean: (v) => typeof v === "boolean",
  isNull: (v) => v === null,
  isNullOrUndefined: (v) => v == null,
  isNumber: (v) => typeof v === "number",
  isString: (v) => typeof v === "string",
  isSymbol: (v) => typeof v === "symbol",
  isUndefined: (v) => v === undefined,
  isRegExp: types.isRegExp,
  isObject: (v) => v !== null && typeof v === "object",
  isDate: types.isDate,
  isError: (v) => v instanceof Error,
  isFunction: (v) => typeof v === "function",
  isPrimitive: (v) => v === null || (typeof v !== "object" && typeof v !== "function"),
  getSystemErrorName: (n) => ({ [-2]: "ENOENT", [-13]: "EACCES", [-17]: "EEXIST", [-32]: "EPIPE" })[n],
  aborted: () => new Promise(() => {}),
  MIMEType: undefined,
};
