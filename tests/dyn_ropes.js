const out = [];
const p = (...a) => out.push(a.map((x) => JSON.stringify(x)).join(" "));
function h(s) {
  let x = 0;
  for (let i = 0; i < s.length; i++) x = (x * 31 + s.charCodeAt(i)) | 0;
  return x;
}

let pre = "";
for (let i = 0; i < 200000; i++) pre = String.fromCharCode(97 + (i % 26)) + pre;
p("prepend", pre.length, h(pre), pre.slice(0, 30), pre.at(-1));

let deep = "start";
for (let i = 0; i < 300000; i++) deep = deep + (i % 10);
p("deep", deep.length, h(deep), deep.slice(-12));

let drop = "";
for (let i = 0; i < 300000; i++) drop = "x" + drop + "y";
p("dropdeep", drop.length);
drop = null;

let both = "mid";
for (let i = 0; i < 2000; i++) both = (i % 3 ? "<" + both : both + ">") + (i % 2 ? "é" : "Ā");
p("both", both.length, h(both), both.indexOf("Ā<"), both.lastIndexOf("é>"));

let inter = "";
let acc = 0;
for (let i = 0; i < 20000; i++) {
  inter = inter + "ab" + i;
  if (i % 97 === 0) acc = (acc + inter.charCodeAt(inter.length - 1) + inter.length) | 0;
}
p("interleaved", acc, inter.length, h(inter));

let dbl = "abcdefghijklmnopqrstuvwxyz0123456789";
for (let i = 0; i < 14; i++) dbl = dbl + dbl;
p("double", dbl.length, h(dbl), dbl.slice(1000, 1040));

const wide = "Āāb".repeat(50) + "plain ascii tail of decent length here";
const v1 = wide.slice(150, 188);
const v2 = wide.substring(3, 40);
p("wideviews", v1, v2.length, v1 === "plain ascii tail of decent length here", h(v2), v1.toUpperCase(), [...v2].length);

const base = "the quick brown fox jumps over the lazy dog ".repeat(100);
const views = [];
for (let i = 0; i < 100; i++) views.push(base.slice(i * 7, i * 7 + 40));
const set = new Set(views);
const m = new Map(views.map((v, i) => [v, i]));
p("views", set.size, m.get(base.slice(14, 54)), views[3] === base.substr(21, 40), views.join("|").length, views[5] < views[6], JSON.stringify(views[9]));

let tail = base.slice(10);
for (let i = 0; i < 100; i++) tail += i;
p("viewappend", tail.length, h(tail), base.length, h(base));

let shared = base.slice(0, 100);
const sa = shared + "A".repeat(20);
const sb = shared + "B".repeat(20);
p("sharedappend", sa.slice(95), sb.slice(95), shared.length, h(shared));

let r = "";
for (let i = 0; i < 500; i++) r = "<" + i + ">" + r;
p("ropeops", r.split("><").length, r.replace(/<(\d+)>/g, "$1,").length, r.match(/<4\d\d>/g).length, r.includes("<250>"), r.toUpperCase().length, r.trim() === r, JSON.parse(JSON.stringify(r)) === r);

const keys = [];
for (let i = 0; i < 300; i++) keys.push("prefix-" + "k".repeat(30) + i);
const o = {};
for (const k of keys) o[k] = k.length;
let ks = 0;
for (let i = 0; i < 300; i++) ks += o["prefix-" + "k".repeat(30) + i];
p("ropekeys", ks, Object.keys(o).length, keys[7] === "prefix-kkkkkkkkkkkkkkkkkkkkkkkkkkkkkk7");

function tok(s) {
  const words = s.split(" ");
  let n = 0;
  for (const w of words) {
    switch (w) {
      case "quick": n += 1; break;
      case "lazy": n += 2; break;
      case "dog": n += 3; break;
      default: n += w === "fox" ? 4 : 0;
    }
  }
  return n;
}
p("tok", tok(base), tok(base.slice(4, 400)));

let cmpx = [];
for (let i = 0; i < 50; i++) cmpx.push(("z".repeat(i % 7) + base.slice(i, i + 30)));
cmpx.sort();
p("sort", h(cmpx.join("")), cmpx[0].slice(0, 10), cmpx[49].length);

console.log(out.join("\n"));
