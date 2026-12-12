import fs from "node:fs";
import path from "node:path";

const out = path.resolve(process.argv[2] || "bigdep-out");
const count = Number(process.argv[3] || 600);
const pkg = path.join(out, "node_modules", "bigdep");
fs.rmSync(out, { recursive: true, force: true });
fs.mkdirSync(path.join(pkg, "lib"), { recursive: true });

function field(i, k) {
  return `f${(i * 7 + k) % 23}_${k}`;
}

function moduleSource(i) {
  const fields = Array.from({ length: 8 + (i % 9) }, (_, k) => field(i, k));
  const base = i > 0 && i % 3 !== 0 ? `require("./m${i - 1}.js").Entity${i - 1}` : "Base";
  const lines = [];
  lines.push(`"use strict";`);
  if (base === "Base") lines.push(`const { Base, BigDepError } = require("./base.js");`);
  else lines.push(`const { BigDepError } = require("./base.js");`);
  lines.push(`class Entity${i} extends ${base} {`);
  lines.push(`  constructor(client, data) {`);
  lines.push(`    super(client, data);`);
  lines.push(`    this.kind${i} = ${i};`);
  lines.push(`    this._patch${i}(data);`);
  lines.push(`  }`);
  lines.push(`  _patch${i}(data) {`);
  for (const f of fields) {
    lines.push(`    if ("${f}" in data) this.${f} = data.${f} ?? null;`);
  }
  lines.push(`    if (data.items !== undefined) this.items = Array.isArray(data.items) ? data.items.map((x) => x * ${(i % 5) + 1}) : [];`);
  lines.push(`  }`);
  for (let g = 0; g < 4; g++) {
    lines.push(`  get computed${g}() {`);
    lines.push(`    return \`\${this.${fields[g % fields.length]}}:${i}:${g}\`;`);
    lines.push(`  }`);
  }
  lines.push(`  equals(other) {`);
  lines.push(`    if (!other || other.kind${i} !== this.kind${i}) return false;`);
  for (const f of fields.slice(0, 4)) lines.push(`    if (this.${f} !== other.${f}) return false;`);
  lines.push(`    return true;`);
  lines.push(`  }`);
  lines.push(`  toJSON() {`);
  lines.push(`    const o = {};`);
  for (const f of fields) lines.push(`    if (this.${f} !== undefined) o.${f} = this.${f};`);
  lines.push(`    return o;`);
  lines.push(`  }`);
  lines.push(`  async fetch${i}(force = false) {`);
  lines.push(`    if (!force && this.cached${i}) return this.cached${i};`);
  lines.push(`    const r = await this.client.request("GET", "/e${i}/" + this.id, { force });`);
  lines.push(`    this.cached${i} = r;`);
  lines.push(`    return r;`);
  lines.push(`  }`);
  lines.push(`  validate${i}(opts = {}) {`);
  lines.push(`    if (typeof opts !== "object") throw new BigDepError("E${i}_TYPE", "options must be an object");`);
  lines.push(`    for (const [k, v] of Object.entries(opts)) {`);
  lines.push(`      if (v === undefined) throw new BigDepError("E${i}_UNDEF", k);`);
  lines.push(`    }`);
  lines.push(`    return { ...opts, kind: ${i} };`);
  lines.push(`  }`);
  lines.push(`  static resolve${i}(x) {`);
  lines.push(`    switch (typeof x) {`);
  lines.push(`      case "string": return x.trim().toLowerCase();`);
  lines.push(`      case "number": return String(x | 0);`);
  lines.push(`      case "object": return x === null ? null : x.id ?? null;`);
  lines.push(`      default: return null;`);
  lines.push(`    }`);
  lines.push(`  }`);
  lines.push(`}`);
  lines.push(`function helper${i}(list, pred) {`);
  lines.push(`  const out = [];`);
  lines.push(`  for (let j = 0; j < list.length; j++) if (pred(list[j], j)) out.push(list[j]);`);
  lines.push(`  return out;`);
  lines.push(`}`);
  lines.push(`module.exports = { Entity${i}, helper${i} };`);
  return lines.join("\n") + "\n";
}

fs.writeFileSync(
  path.join(pkg, "lib", "base.js"),
  `"use strict";
class BigDepError extends Error {
  constructor(code, msg) {
    super(code + ": " + msg);
    this.code = code;
  }
  get name() {
    return "BigDepError [" + this.code + "]";
  }
}
class Base {
  constructor(client, data) {
    Object.defineProperty(this, "client", { value: client });
    this.id = data.id;
  }
  _clone() {
    return Object.assign(Object.create(this), this);
  }
}
module.exports = { Base, BigDepError };
`,
);
for (let i = 0; i < count; i++) fs.writeFileSync(path.join(pkg, "lib", `m${i}.js`), moduleSource(i));
const idx = [`"use strict";`, `exports.BigDepError = require("./lib/base.js").BigDepError;`];
for (let i = 0; i < count; i++) idx.push(`Object.assign(exports, require("./lib/m${i}.js"));`);
fs.writeFileSync(path.join(pkg, "index.js"), idx.join("\n") + "\n");
fs.writeFileSync(path.join(pkg, "package.json"), JSON.stringify({ name: "bigdep", version: "1.0.0", main: "index.js" }, null, 2));
fs.writeFileSync(path.join(out, "package.json"), JSON.stringify({ name: "bigdep-app", private: true, dependencies: { bigdep: "1.0.0" } }, null, 2));
const last = count - 1;
fs.writeFileSync(
  path.join(out, "main.js"),
  `"use strict";
const dep = require("bigdep");
const client = { request: async (m, p) => m + " " + p };
let sum = 0;
const items = [];
for (let k = 0; k < 200; k++) {
  const e = new dep.Entity${last}(client, { id: "id" + k, ${field(last, 0)}: k, ${field(last, 1)}: "v" + k, items: [k, k + 1] });
  items.push(e);
  sum += e.items[1] + (e.equals(items[0]) ? 1 : 0);
}
const picked = dep.helper0(items, (e, j) => j % 7 === 0);
console.log("entities", items.length, "picked", picked.length, "sum", sum);
console.log("json", JSON.stringify(items[3].toJSON()));
console.log("computed", items[5].computed0, dep.Entity0.resolve0("  ABC "), dep.Entity1.resolve1(42.7));
try {
  items[0].validate${last}({ a: undefined });
} catch (e) {
  console.log("error", e.name, e.message);
}
items[1].fetch${last}().then((r) => console.log("fetch", r));
`,
);
console.log(out);
