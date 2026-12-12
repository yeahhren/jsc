function keysOf(o) { const r = []; for (const k in o) r.push(k + "=" + String(o[k])); return r.join(","); }

const out = [];
function log(...a) { out.push(a.join(" ")); }

for (let round = 0; round < 3; round++) {
  const a = { x: 1, y: 2, z: 3 };
  const seen = [];
  for (const k in a) { seen.push(k); if (k === "x") delete a.z; }
  log("delete-last", seen.join(","));

  const b = { p: 1, q: 2, r: 3, s: 4 };
  const seen2 = [];
  for (const k in b) { seen2.push(k + b[k]); if (k === "p") delete b.q; }
  log("delete-mid", seen2.join(","));

  const c = { p: 1, q: 2, r: 3 };
  const seen3 = [];
  for (const k in c) { seen3.push(k); if (k === "p") { delete c.r; c.r = 9; } }
  log("readd", seen3.join(","), c.r);

  const d = { m: 1, n: 2 };
  const seen4 = [];
  for (const k in d) { seen4.push(k); d["new" + k] = 1; }
  log("add", seen4.join(","));

  const proto = { inh: 5, sh: 6 };
  const e = Object.create(proto);
  e.own = 1;
  Object.defineProperty(e, "sh", { value: 7, enumerable: false });
  log("inherit", keysOf(e));

  Object.prototype.leak = 42;
  log("objproto", keysOf({ a: 1 }));
  delete Object.prototype.leak;
  log("objproto-gone", keysOf({ a: 1 }));

  const f = { a: 1 };
  Object.defineProperty(f, "hidden", { value: 2, enumerable: false });
  f[Symbol("s")] = 3;
  Object.defineProperty(f, "g", { get() { return 10 + this.a; }, enumerable: true });
  f.b = 4;
  log("hidden", keysOf(f), JSON.stringify(Object.values(f)), JSON.stringify(Object.entries(f)));

  log("intkeys", keysOf({ 2: 1, a: 1, 1: 1 }), Object.keys({ 2: 1, a: 1, 1: 1 }).join(","));

  log("empty", keysOf({}), keysOf(null), keysOf(undefined), keysOf(5), keysOf("ab"), keysOf([7, 8]));
  class K { constructor() { this.u = 1; this.v = 2; } m() {} }
  log("class", keysOf(new K()));
  log("proxy", keysOf(new Proxy({ pa: 1, pb: 2 }, {})));

  const g1 = { a: 1, b: 2 }, g2 = { a: 3, b: 4 };
  const nest = [];
  for (const k in g1) { for (const j in g2) nest.push(k + j + g2[j]); nest.push(k + g1[k]); }
  log("nested", nest.join(","));

  function early(o) { for (const k in o) { if (k === "b") return k + o[k]; } return "none"; }
  function thrower(o) { try { for (const k in o) { if (k === "a") throw new Error("t" + o[k]); } } catch (err) { return err.message; } }
  function brk(o) { let s = ""; for (const k in o) { s += k; if (k === "b") break; } return s; }
  log("exits", early({ a: 1, b: 2, c: 3 }), thrower({ a: 5 }), brk({ a: 1, b: 2, c: 3 }), keysOf({ a: 1, b: 2 }));

  function* gen(o) { for (const k in o) yield k + o[k]; }
  log("gen", [...gen({ a: 1, b: 2 })].join(","));

  for (const n of [0, 1, 16, 17, 130]) {
    const o = {};
    for (let i = 0; i < n; i++) o["k" + i] = i;
    const ks = Object.keys(o), vs = Object.values(o), es = Object.entries(o);
    let sum = 0;
    for (const k in o) sum += o[k];
    log("size", n, ks.length, vs.length, es.length, ks[n - 1], vs[n - 1], es.length ? es[n - 1].join(":") : "", sum);
  }

  const dict = { a: 1, b: 2, c: 3 };
  delete dict.a;
  dict.d = 4;
  log("dict", keysOf(dict), Object.keys(dict).join(","), Object.values(dict).join(","));
}

let total = 0;
const objs = [];
for (let i = 0; i < 16; i++) objs.push({ a: i, b: i + 1, c: i + 2 });
for (let r = 0; r < 20000; r++) { const o = objs[r & 15]; for (const k in o) total += o[k]; if (r === 10000) objs[3].d = 100; }
log("hot", total);

console.log(out.join("\n"));
