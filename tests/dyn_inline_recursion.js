function fib(n) { return n < 2 ? n : fib(n - 1) + fib(n - 2); }
console.log("fib", fib(25));

function isEven(n) { return n === 0 ? true : isOdd(n - 1); }
function isOdd(n) { return n === 0 ? false : isEven(n - 1); }
let ev = 0;
for (let i = 0; i < 2000; i++) if (isEven(i % 50)) ev++;
console.log("mutual", ev);

class Node {
  constructor(v, l, r) { this.v = v; this.l = l; this.r = r; }
  get size() { return 1 + (this.l ? this.l.size : 0) + (this.r ? this.r.size : 0); }
  sum() { return this.v + (this.l ? this.l.sum() : 0) + (this.r ? this.r.sum() : 0); }
}
function build(d, v) { return d === 0 ? null : new Node(v, build(d - 1, v * 2), build(d - 1, v * 2 + 1)); }
const tree = build(10, 1);
let sz = 0, sm = 0;
for (let i = 0; i < 30; i++) { sz += tree.size; sm += tree.sum(); }
console.log("tree", sz, sm);

function depth(n) {
  try { return depth(n + 1); } catch (e) { return n > 100 ? "deep" : "shallow"; }
}
console.log("overflow", depth(0));

const memo = new Map();
function ways(n) {
  if (n <= 1) return 1;
  if (memo.has(n)) return memo.get(n);
  const r = ways(n - 1) + ways(n - 2);
  memo.set(n, r);
  return r;
}
let w = 0;
for (let i = 0; i < 3000; i++) w = ways(60);
console.log("ways", w);

function acker(m, n) {
  return m === 0 ? n + 1 : n === 0 ? acker(m - 1, 1) : acker(m - 1, acker(m, n - 1));
}
console.log("ack", acker(2, 150));
