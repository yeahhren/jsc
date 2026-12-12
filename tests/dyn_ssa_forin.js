function keys(o) {
  let s = "";
  let n = 0;
  for (const k in o) {
    if (k === "skip") continue;
    s += k;
    n += typeof o[k] === "number" ? o[k] : 1;
    if (n > 1e9) break;
  }
  return s.length + n;
}
function nested(a, b) {
  let t = 0;
  for (const x in a) for (const y in b) t += a[x] * b[y];
  return t;
}
function mutate(o) {
  let c = 0;
  for (const k in o) {
    delete o.b;
    c++;
  }
  return c;
}
function thrower(o) {
  try {
    for (const k in o) if (k === "boom") throw new Error(k);
    return 0;
  } catch (e) {
    return e.message.length;
  }
}
let acc = 0;
const proto = { inh: 5 };
for (let i = 0; i < 300000; i++) {
  const o = Object.create(proto);
  o.a = i & 7; o.skip = 1; o.c = 2;
  acc += keys(o);
  acc += nested({ p: 1, q: 2 }, [3, 4, 5]);
  acc += mutate({ a: 1, b: 2, c: 3 });
  acc += thrower(i % 1000 === 0 ? { boom: 1 } : { x: 1 });
  acc += keys(null) + keys(undefined) + keys("ab");
}
console.log(acc);
