function lit(i) {
  return [i, i + 1, i + 2];
}
function mixed(i) {
  return [i, "s" + i, { v: i }, null, undefined, true];
}
function bools(i) {
  return [i % 2 === 0, true, false];
}
function dbl(i) {
  return [i + 0.5, i * 1.25];
}
function nested(i) {
  return [[i], [i, [i + 1]], []];
}

let sum = 0;
let keep = [];
for (let i = 0; i < 20000; i++) {
  const a = lit(i);
  sum += a[0] + a[1] + a[2] + a.length;
  if (i % 997 === 0) keep.push(a);
  const m = mixed(i);
  sum += m.length + m[2].v + (m[1].length | 0);
  const b = bools(i);
  sum += b[0] ? 1 : 0;
  const d = dbl(i);
  sum += d[0] + d[1];
  const n = nested(i);
  sum += n[1][1][0] + n[2].length;
}
console.log("sum", sum, keep.length, keep[3].join(","));

const grow = [];
for (let i = 0; i < 2000; i++) {
  const a = [i, i + 1];
  a.push(i + 2);
  a.push("x");
  a.push(i + 3.5);
  a.unshift(-1);
  a.splice(2, 1, "y", "z");
  if (i % 3 === 0) a.reverse();
  if (i % 5 === 0) a.sort();
  if (i % 7 === 0) a.length = 2;
  if (i % 11 === 0) a.pop();
  if (i % 13 === 0) a.shift();
  a[10] = i;
  grow.push(a);
}
console.log("grow", grow.length, grow[0].join("|"), grow[3].join("|"), grow[1997].join("|"), grow[1].length);

const kinds = [];
for (let i = 0; i < 500; i++) {
  const a = [1, 2, 3];
  a[1] = 2.5;
  a[2] = "s";
  a.push(true);
  kinds.push(a);
  const c = [true, false];
  c.push(3);
  c.push(4.5);
  kinds.push(c);
  const e = [0, -0, 7];
  kinds.push(Object.is(e[1], -0));
}
console.log("kinds", kinds[0].join(","), kinds[1].join(","), kinds[2], kinds.length);

function makeCounters(n) {
  const out = [];
  for (let i = 0; i < n; i++) {
    const cell = [i, 0];
    out.push(() => {
      cell[1]++;
      cell.push(cell[1]);
      return cell.length + cell[0];
    });
  }
  return out;
}
const counters = makeCounters(300);
let cs = 0;
for (let r = 0; r < 20; r++) for (const f of counters) cs += f();
console.log("closures", cs);

function rest(...xs) {
  return xs;
}
let rs = 0;
const restKeep = [];
for (let i = 0; i < 5000; i++) {
  const r = rest(i, i + 1, "a" + i);
  r.push(i);
  rs += r.length + r[0];
  if (i % 1000 === 0) restKeep.push(r);
  const e = rest();
  e.push(1);
  rs += e.length;
}
console.log("rest", rs, restKeep.map((r) => r.join("/")).join(" "));

const obj = { a: 1, b: "two", c: [3] };
let es = 0;
for (let i = 0; i < 3000; i++) {
  for (const [k, v] of Object.entries(obj)) es += k.length + (typeof v === "number" ? v : 1);
  const m = new Map([[i, "x"], ["k" + i, i]]);
  for (const [k, v] of m) es += typeof k === "number" ? 1 : 2;
  for (const pair of m.entries()) {
    pair.push(9);
    es += pair.length;
  }
  for (const [i2, v] of ["p", "q"].entries()) es += i2;
}
console.log("entries", es);

let ms = 0;
const matches = [];
const re = /(\d+)-(\w+)?/;
const reg = /([a-z])(\d)/g;
for (let i = 0; i < 4000; i++) {
  const m = re.exec("id " + i + "-" + (i % 2 ? "ab" : ""));
  ms += m.length + m.index + m[1].length + (m[2] === undefined ? 100 : m[2].length);
  m.push("extra");
  m[0] = "z";
  if (i % 800 === 0) matches.push(m);
  const s = "a1b2c3";
  let x;
  reg.lastIndex = 0;
  while ((x = reg.exec(s)) !== null) ms += x[2] | 0;
  const all = [...s.matchAll(reg)];
  ms += all.length;
}
console.log("regex", ms, matches.map((m) => m.join(",") + ":" + m.index + ":" + m.input).join(" "));

const nodes = [];
for (let i = 0; i < 300; i++) nodes.push({ id: i });
const strs = ["a", "b", "c", "d"];
const withHoles = [1, , 3];
let io = 0;
for (let i = 0; i < 2000; i++) {
  io += nodes.indexOf(nodes[i % 300]) + nodes.indexOf({ id: 1 }) + nodes.includes(nodes[7]);
  io += strs.indexOf("c") + strs.indexOf("c" + "") + strs.includes("e");
  io += [NaN, 1].indexOf(NaN) + [NaN].includes(NaN) + [0].indexOf(-0) + [-0].includes(0);
  io += withHoles.indexOf(undefined) + withHoles.includes(undefined);
  io += [null, undefined, false].indexOf(false) + [null, undefined].indexOf(undefined) + [true].indexOf(true);
  io += nodes.indexOf(nodes[5], 6) + nodes.indexOf(nodes[299], -1);
}
console.log("indexOf", io);
