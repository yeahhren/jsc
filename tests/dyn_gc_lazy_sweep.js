let seed = 12345;
function rnd() {
  seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff;
  return seed / 0x80000000;
}

const pool = new Array(4096).fill(null);
let checksum = 0;
for (let round = 0; round < 60; round++) {
  for (let i = 0; i < 6000; i++) {
    const kind = (rnd() * 5) | 0;
    let o;
    if (kind === 0) o = { a: i, b: "s" + (i % 50), c: [i, i + 1] };
    else if (kind === 1) o = [i, { x: i }, "t" + i];
    else if (kind === 2) o = { p: { q: { r: i } }, list: new Array(20).fill(i) };
    else if (kind === 3) o = new Map([[i, [i]]]);
    else o = { s: ("abc" + i).repeat(3), n: i * 1.5 };
    if (rnd() < 0.08) pool[(rnd() * pool.length) | 0] = o;
  }
  for (let j = 0; j < pool.length; j += 37) {
    const o = pool[j];
    if (o === null) continue;
    if (Array.isArray(o)) checksum += o[0] + o[1].x + o[2].length;
    else if (o instanceof Map) for (const [k, v] of o) checksum += k + v[0];
    else if (o.p) checksum += o.p.q.r + o.list.length;
    else if (o.c) checksum += o.a + o.c[1] + o.b.length;
    else checksum += o.s.length + o.n;
  }
  checksum %= 1000000007;
}
console.log("pool", checksum);

function makeChain(n) {
  let head = null;
  for (let i = 0; i < n; i++) head = { v: i, next: head, tag: [i & 7] };
  return head;
}
let chains = [];
let total = 0;
for (let r = 0; r < 40; r++) {
  chains.push(makeChain(2000));
  if (chains.length > 5) chains.shift();
  for (let i = 0; i < 20000; i++) total += [i, i][1] & 1;
  let c = chains[0];
  let s = 0;
  while (c) {
    s += c.v + c.tag[0];
    c = c.next;
  }
  total += s;
}
console.log("chains", total);

const closures = [];
for (let r = 0; r < 30; r++) {
  for (let i = 0; i < 3000; i++) {
    const box = { n: i, arr: [i, i * 2] };
    const f = () => box.n + box.arr[1];
    if (i % 100 === 0) closures.push(f);
  }
  for (let i = 0; i < 10000; i++) {
    const junk = { a: i, b: [i] };
    total += junk.b[0] & 3;
  }
}
let cl = 0;
for (const f of closures) cl += f();
console.log("closures", closures.length, cl, total);

const big = [];
for (let r = 0; r < 25; r++) {
  const keepMe = [];
  for (let i = 0; i < 4000; i++) {
    const o = { id: r * 4000 + i, payload: "x".repeat(i % 40), arr: [i, i + 1, i + 2, i + 3] };
    if (i % 3 === 0) keepMe.push(o);
  }
  big.push(keepMe);
  if (big.length > 3) big.shift();
  let s = 0;
  for (const k of big) for (const o of k) s += o.arr[3] + o.payload.length;
  total = (total + s) % 1000000007;
}
console.log("big", total, big.length, big[0].length);
