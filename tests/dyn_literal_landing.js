const src = Array.from({ length: 60000 }, (_, i) => i);
let bad = 0;
let first = "";
for (let r = 0; r < 3; r++) {
  const m = src.map(x => ({ x, s: "s" + x, a: [x, x * 2] }));
  for (let i = 0; i < m.length; i++) {
    if (m[i].s !== "s" + i || m[i].a === undefined || m[i].a[1] !== i * 2) {
      bad++;
      if (!first) first = r + "/" + i + " " + JSON.stringify(m[i]);
    }
  }
}
console.log("bad", bad, first);

function mk(n) {
  const out = [];
  for (let i = 0; i < n; i++) {
    out.push({ i, t: typeof i === "number" ? "n" + i : i, k: { v: i + 1, w: [i] }, z: i & 1 ? "odd" : "even" });
  }
  return out;
}
let sum = 0;
let keys = "";
for (let r = 0; r < 40; r++) {
  const a = mk(2000);
  for (const o of a) {
    sum += o.i + o.k.v + o.k.w[0] + o.t.length + o.z.length;
    if (Object.keys(o).length !== 4) keys = JSON.stringify(o);
  }
}
console.log(sum, keys);

function mk3(i) { return { a: i, b: "x" + i, c: i * 2 }; }
let ktotal = 0;
for (let i = 0; i < 100000; i++) ktotal += Object.keys(mk3(i)).length;
console.log(ktotal);
