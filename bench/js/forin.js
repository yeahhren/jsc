function mk(i) { return { a: i, b: i + 1, c: i + 2, d: 3, e: 4, f: 5, g: 6, h: i & 3 }; }
const objs = [];
for (let i = 0; i < 64; i++) objs.push(mk(i));
const t = Date.now();
let s = 0;
for (let r = 0; r < 400000; r++) {
  const o = objs[r & 63];
  for (const k in o) s += o[k];
}
let n = 0;
for (let r = 0; r < 200000; r++) {
  const o = objs[r & 63];
  n += Object.keys(o).length;
  for (const v of Object.values(o)) n += v & 1;
  n += Object.entries(o)[2][1];
}
console.log("forin", s, n, Date.now() - t);
