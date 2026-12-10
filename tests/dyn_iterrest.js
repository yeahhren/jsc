function head(s) {
  const [name, ...args] = s.split(" ");
  return name + ":" + args.length + ":" + args.join("+");
}
function mid(list) {
  const [a, , b = 9, ...rest] = list;
  return [a, b, rest.length, rest[0]];
}
function* gen(n) { for (let i = 0; i < n; i++) yield i * 2; }
function fromGen(n) {
  const [first, ...more] = gen(n);
  return first + more.reduce((x, y) => x + y, 0);
}
function nested(o) {
  const { k: [x, ...ys], ...others } = o;
  return x + ys.length + Object.keys(others).length;
}
function fromSet(s) {
  let [p, ...q] = s;
  q.push(p);
  return q.join("");
}
let acc = 0;
const out = [];
for (let i = 0; i < 5000; i++) {
  const r = [head("cmd a b c".slice(0, 3 + (i % 7))), mid([i, 1, undefined, 3, 4].slice(0, i % 6)), fromGen(i % 5), nested({ k: [i, 1, 2], z: 1, w: 2 }), fromSet(new Set(["a", "b", "c", String(i % 3)]))];
  acc += JSON.stringify(r).length;
  if (i < 8) out.push(JSON.stringify(r));
}
console.log(out.join("\n"));
console.log(acc);
