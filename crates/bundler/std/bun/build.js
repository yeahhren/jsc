"use strict";
const H = __host;
const fs = require("node:fs");
const path = require("node:path");
const { Blob } = require("overture:blob");

const transformOp = H.op("bundler.transform");
const scanOp = H.op("bundler.scan");
const buildOp = H.op("bundler.build");
const hashOp = H.op("crypto.hash");

const LOADERS = ["js", "jsx", "ts", "tsx"];

function loaderOf(value, fallback) {
  const l = value === undefined ? fallback : value;
  if (!LOADERS.includes(l)) throw new TypeError('Unsupported loader "' + l + '": expected one of ' + LOADERS.join(", "));
  return l;
}

function source(code) {
  if (typeof code === "string") return code;
  if (ArrayBuffer.isView(code)) return Buffer.from(code.buffer, code.byteOffset, code.byteLength).toString("utf8");
  if (code instanceof ArrayBuffer) return Buffer.from(code).toString("utf8");
  throw new TypeError("Transpiler input must be a string or a typed array");
}

class Transpiler {
  constructor(options = {}) {
    if (options === null || typeof options !== "object") throw new TypeError("Transpiler options must be an object");
    for (const key of Object.keys(options)) {
      if (!["loader", "target", "tsconfig", "macro", "minifyWhitespace", "trimUnusedImports", "inline", "deadCodeElimination", "exports", "autoImportJSX", "treeShaking", "jsxImportSource"].includes(key)) {
        throw new TypeError("Transpiler option \"" + key + "\" is not supported");
      }
    }
    this._loader = loaderOf(options.loader, "js");
    this._minify = !!options.minifyWhitespace;
    this._jsx = options.jsxImportSource || (options.tsconfig && options.tsconfig.compilerOptions && options.tsconfig.compilerOptions.jsxImportSource) || "overture/ui";
  }
  transformSync(code, loader) {
    return transformOp(source(code), loaderOf(loader, this._loader), this._jsx, this._minify);
  }
  transform(code, loader) {
    return new Promise((resolve, reject) => {
      let text;
      try { text = source(code); } catch (e) { reject(e); return; }
      const l = loaderOf(loader, this._loader);
      setImmediate(() => {
        try { resolve(transformOp(text, l, this._jsx, this._minify)); } catch (e) { reject(e); }
      });
    });
  }
  scan(code, loader) {
    const r = JSON.parse(scanOp(source(code), loaderOf(loader, this._loader)));
    return { imports: r.imports, exports: r.exports };
  }
  scanImports(code, loader) {
    return this.scan(code, loader).imports;
  }
}

function hex(bytes) {
  let s = "";
  for (const b of bytes) s += b.toString(16).padStart(2, "0");
  return s;
}

class BuildArtifact extends Blob {
  constructor(text, meta) {
    super([text], { type: "text/javascript;charset=utf-8" });
    this.path = meta.path;
    this.kind = meta.kind;
    this.hash = meta.hash;
    this.loader = "js";
    this.sourcemap = null;
  }
}

class BuildMessage {
  constructor(message, level) {
    this.name = "BuildMessage";
    this.message = message;
    this.level = level || "error";
    this.position = null;
  }
  toString() { return this.message; }
}

const SUPPORTED = new Set(["entrypoints", "outdir", "target", "format", "minify", "naming", "define", "root", "throw", "sourcemap", "jsx", "write"]);

function naming(pattern, name, hash) {
  return pattern.replace(/\[name\]/g, name).replace(/\[ext\]/g, "js").replace(/\[hash\]/g, hash).replace(/\[dir\]\//g, "");
}

async function build(config) {
  if (config === null || typeof config !== "object") throw new TypeError("Bun.build expects a config object");
  for (const key of Object.keys(config)) {
    if (!SUPPORTED.has(key)) throw new TypeError("Bun.build option \"" + key + "\" is not supported by Overture");
  }
  const entries = config.entrypoints;
  if (!Array.isArray(entries) || entries.length === 0 || entries.some((e) => typeof e !== "string")) throw new TypeError("Bun.build requires a non-empty entrypoints array of strings");
  if (config.format !== undefined && config.format !== "esm" && config.format !== "cjs" && config.format !== "iife") throw new TypeError('Bun.build format must be "esm", "cjs" or "iife"');
  if (config.target !== undefined && !["bun", "node", "browser"].includes(config.target)) throw new TypeError('Bun.build target must be "bun", "node" or "browser"');
  if (config.sourcemap !== undefined && config.sourcemap !== "none" && config.sourcemap !== false) throw new TypeError("Bun.build sourcemaps are not supported by Overture");
  const minify = config.minify === true || (config.minify && typeof config.minify === "object" && !!config.minify.whitespace);
  const root = config.root ? path.resolve(config.root) : process.cwd();
  const pattern = typeof config.naming === "string" ? config.naming : (config.naming && config.naming.entry) || "[dir]/[name].[ext]";
  const define = {};
  if (config.define) for (const k of Object.keys(config.define)) define[k] = String(config.define[k]);
  const logs = [];
  const outputs = [];
  for (const entry of entries) {
    const abs = path.resolve(root, entry);
    try {
      const r = JSON.parse(buildOp(JSON.stringify({ entry: abs, minify, define, jsx: config.jsx && config.jsx.importSource })));
      const hash = hex(hashOp("sha256", Buffer.from(r.code))).slice(0, 16);
      const name = path.basename(abs).replace(/\.[^.]+$/, "");
      const rel = naming(pattern, name, hash);
      const out = config.outdir ? path.resolve(config.outdir, rel) : "./" + rel;
      outputs.push(new BuildArtifact(r.code, { path: out, kind: "entry-point", hash }));
    } catch (e) {
      logs.push(new BuildMessage(e.message));
    }
  }
  const success = logs.length === 0;
  if (success && config.outdir && config.write !== false) {
    for (const o of outputs) {
      fs.mkdirSync(path.dirname(o.path), { recursive: true });
      fs.writeFileSync(o.path, Buffer.from(await o.arrayBuffer()));
    }
  }
  if (!success && config.throw !== false) {
    const err = new AggregateError(logs, "Bundle failed: " + logs.map((l) => l.message).join("; "));
    err.name = "AggregateError";
    err.logs = logs;
    throw err;
  }
  return { success, outputs, logs };
}

module.exports = { Transpiler, build };
