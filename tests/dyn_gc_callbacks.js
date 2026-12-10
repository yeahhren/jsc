"use strict";
const argc = typeof process === "object" ? process.argv.length > 0 : true;
const out = [];
function junk(n) {
  let keep = null;
  for (let i = 0; i < n; i++) keep = { i, next: keep && i % 64 ? keep : null, s: [i, i + 1] };
  return keep;
}
function sum(o) {
  let s = 0;
  while (o) { s += o.i; o = o.next; }
  return s;
}

let acc = 0;
[1, 2, 3].forEach((x) => { const j = junk(20000 * x); acc += sum(j) % 1000; });
out.push("forEach " + acc);

const objs = [];
for (let i = 0; i < 300; i++) objs.push({ k: (i * 7919) % 300, tag: "t" + i });
const sorted = objs.slice().sort((a, b) => { junk(40); return a.k - b.k; });
out.push("sort " + sorted.slice(0, 5).map((o) => o.k + o.tag).join(","));
const arr = objs.slice(0, 50);
arr.sort((a, b) => { if (arr.length > 10) arr.length = 0; junk(500); return b.k - a.k; });
out.push("sort-mutate " + arr.length + " " + arr.slice(0, 3).map((o) => o && o.k).join(","));
const big = [];
for (let i = 0; i < 4000; i++) big.push({ k: (i * 104729) % 4001, p: { s: "p" + i } });
big.sort((a, b) => { const t = { a: a.p.s + "|", b: [b.k] }; junk(8); return a.k - b.k || t.b.length - 1; });
let okBig = true;
for (let i = 1; i < big.length; i++) if (big[i - 1].k > big[i].k || typeof big[i].p.s !== "string") okBig = false;
out.push("sort-big " + okBig + " " + big.slice(0, 3).map((o) => o.k + o.p.s).join(","));
const strs = [];
for (let i = 0; i < 3000; i++) strs.push({ n: (i * 7841) % 3001, toString() { junk(4); return "s" + String(this.n).padStart(5, "0"); } });
strs.sort();
let okStr = true;
for (let i = 1; i < strs.length; i++) if (strs[i - 1].n > strs[i].n) okStr = false;
out.push("sort-default " + okStr + " " + strs.slice(0, 3).map((o) => o.n).join(","));

const mapped = objs.map((o) => { junk(200); return { k: o.k * 2, w: [o.tag] }; });
out.push("map " + mapped.filter((o) => { junk(100); return o.k % 3 === 0; }).map((o) => o.k + o.w[0]).slice(0, 4).join(","));
out.push("reduce " + objs.reduce((p, o) => { junk(50); return { n: p.n + o.k, prev: p }; }, { n: 0, prev: null }).n);

const text = "a1b22c333d4444e".repeat(40);
const replaced = text.replace(/\d+/g, (m) => { junk(300); return "<" + m.length + ">"; });
out.push("replace " + replaced.length + " " + replaced.slice(0, 30));
out.push("split " + text.split(/(\d)/).length);

const json = JSON.stringify(objs.slice(0, 120).map((o) => ({ o, list: [o.k, { deep: o.tag }] })));
const revived = JSON.parse(json, function (k, v) {
  if (k === "deep") { junk(150); return { wrapped: v, n: v.length }; }
  return v;
});
out.push("reviver " + revived.length + " " + revived[7].list[1].deep.wrapped + " " + revived[119].list[1].deep.n);
out.push("stringify " + JSON.stringify(revived.slice(0, 40), (k, v) => { if (k === "n") { junk(100); return [v, { x: v }]; } return v; }).length);

class Box {
  constructor(i) { this.i = i; this.kids = [{ k: i }, { k: -i }]; }
  toJSON() { junk(200); return { boxed: this.i, made: { t: "x".repeat(this.i % 7) }, kids: this.kids }; }
}
const boxes = [];
for (let i = 0; i < 150; i++) boxes.push(new Box(i));
const tj = JSON.stringify({ boxes, nested: { more: boxes.slice(0, 20) } });
out.push("toJSON " + tj.length);
const rp = JSON.stringify(boxes.slice(0, 60), function (k, v) {
  if (k === "k") { junk(150); return { orig: v, fresh: [v, v * 2, { z: String(v) }] }; }
  return v;
}, 2);
out.push("replacer " + rp.length);
const graph = { nodes: [], byId: new Map(), tags: new Set() };
for (let i = 0; i < 3000; i++) {
  const n = { id: i, label: "n" + i, edges: [], meta: { w: i * 0.5, list: [i, i + 1, i + 2] } };
  graph.nodes.push(n);
  graph.byId.set(i, n);
  graph.tags.add("t" + (i % 50));
  if (i > 0) { n.edges.push(graph.nodes[i - 1]); graph.nodes[(i * 7) % i].edges.push(n); }
}
let cg = 0;
for (let r = 0; r < 4; r++) {
  junk(20000);
  const c = structuredClone(graph);
  cg += c.nodes.length + c.byId.size + c.tags.size + c.nodes[2999].edges[0].meta.list[2];
  cg += c.byId.get(1500) === c.nodes[1500] ? 1 : 0;
}
out.push("clone " + cg);

const groups = Map.groupBy(objs, (o) => { junk(60); return { even: o.k % 2 === 0 }.even; });
out.push("groupBy " + groups.get(true).length + " " + groups.get(false).length);
const entries = Object.entries(Object.fromEntries(objs.slice(0, 80).map((o) => [o.tag, { v: o.k }])));
out.push("entries " + entries.length + " " + entries[79][1].v);

function* gen(n) {
  for (let i = 0; i < n; i++) { const j = junk(3000); yield { i, s: sum(j) % 997 }; }
}
let gs = 0;
for (const g of gen(40)) gs += g.s + g.i;
out.push("generator " + gs);
out.push("spread " + [...gen(10)].map((g) => g.s).reduce((a, b) => a + b, 0));

const m = new Map();
for (let i = 0; i < 200; i++) m.set({ id: i }, { v: i });
let ms = 0;
m.forEach((v, k) => { junk(300); ms += v.v + k.id; });
out.push("mapForEach " + ms);

function mkFresh(i) {
  const box = { v: i };
  return (x) => x + box.v;
}
let fc = 0;
for (let i = 0; i < 20000; i++) {
  const f = mkFresh(i);
  fc = (fc + f(1)) % 1000003;
  if (i % 97 === 0) junk(200);
}
out.push("freshClosures " + fc);
let fb = 0;
for (let i = 0; i < 5000; i++) {
  fb += Math.max.bind(null, i)(3);
  if (i % 53 === 0) junk(200);
}
out.push("freshBound " + fb);

class Obj {
  constructor(v) { this.v = v; }
  async step(n) {
    let t = 0;
    for (let i = 0; i < n; i++) { await null; const j = junk(5000); t += sum(j) % 101 + this.v; }
    return t;
  }
}
async function main() {
  const rs = await Promise.all([1, 2, 3, 4].map((v) => new Obj(v).step(10)));
  out.push("async " + rs.join(","));
  const settled = await Promise.allSettled([Promise.reject({ e: junk(100) && 1 }), new Obj(9).step(3)]);
  out.push("settled " + settled.map((s) => s.status).join(","));
  out.push("argv " + argc);
  const before = process.memoryUsage().rss;
  [0].forEach(() => { for (let r = 0; r < 60; r++) junk(50000); });
  const grown = (process.memoryUsage().rss - before) / 1048576;
  out.push("rss " + (grown < 400 ? "bounded" : "grew " + Math.round(grown) + "MB"));
  console.log(out.join("\n"));
}
main();
