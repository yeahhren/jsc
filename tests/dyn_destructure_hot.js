function pairs(list) {
  let s = 0;
  for (const [a, b] of list) s += a * 3 + b;
  return s;
}

function restOf(arr) {
  const [first, , third, ...tail] = arr;
  return (first ?? 0) + (third ?? 0) + tail.length;
}

function restIn(arr) {
  let [x, ...ys] = arr;
  let t = x ?? 0;
  for (const y of ys) t += y;
  return t;
}

function skip(arr) {
  const [, , c = 9, , e] = arr;
  return c * 10 + (e ?? -1);
}

function nested(rows) {
  let out = 0;
  for (const [k, [p, q], ...more] of rows) out += k + p * q + more.length;
  return out;
}

function* gen(n) {
  for (let i = 0; i < n; i++) yield i;
}

function fromGen(n) {
  const [a, b, ...c] = gen(n);
  return (a ?? 0) + (b ?? 0) + c.length;
}

function swap(n) {
  let a = 1;
  let b = 2;
  for (let i = 0; i < n; i++) [a, b] = [b, a + b];
  return a % 1000003;
}

const list = [];
for (let i = 0; i < 64; i++) list.push([i, i & 7]);
const rows = [];
for (let i = 0; i < 16; i++) rows.push([i, [i, i + 1], i, i * 2]);

let total = 0;
for (let r = 0; r < 4000; r++) {
  const k = r % 9;
  total += pairs(list);
  total += restOf([r, k, k * 2, 1, 2, 3].slice(0, k));
  total += restIn([k, 1, 2, 3, 4].slice(0, k + 1));
  total += skip([1, 2, k % 3 === 0 ? undefined : k, 4, r % 5 === 0 ? undefined : r]);
  total += nested(rows);
  total += fromGen(k);
  total += swap(k + 10);
  total %= 1000000007;
}
console.log(total);
