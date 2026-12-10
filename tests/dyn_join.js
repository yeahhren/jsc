function clamp(n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const t = (i % 37) / 18 - 0.5;
    s += t < 0 ? 0 : t > 1 ? 1 : t;
  }
  return s;
}
console.log(clamp(1000), clamp(200000));
function mixed(n) {
  let s = 0, k = "";
  for (let i = 0; i < n; i++) {
    const v = i % 5 === 0 ? "x" : i % 3 === 0 ? 2 : 0.5;
    if (typeof v === "string") k += v; else s += v;
  }
  return s + k.length;
}
console.log(mixed(1000), mixed(30000));
function intjoin(n) {
  let a = 0;
  for (let i = 0; i < n; i++) {
    a += i & 1 ? (i | 0) : i > 10 ? 1.5 : -0;
  }
  return a;
}
console.log(intjoin(100), intjoin(100000));
function flip(n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const v = i < n - 3 ? (i % 2 ? 1 : 2) : i === n - 2 ? "s" : null;
    s = s + v;
  }
  return s;
}
console.log(flip(10), flip(50000));
function objs(n) {
  const o = { a: 1, b: 2 };
  let s = 0;
  for (let i = 0; i < n; i++) {
    o.a = o.b + 1;
    s += o.a;
    o.b = i % 3;
    s += o.a + o.b;
  }
  return s;
}
console.log(objs(100), objs(100000));
function arr(n) {
  const a = [1, 2, 3, 4];
  let s = 0;
  for (let i = 0; i < n; i++) {
    a[i & 3] = a[(i + 1) & 3] + 1;
    s += a[i & 3] + a.length;
    if (i % 1000 === 999) a.length = 4;
  }
  return s;
}
console.log(arr(100), arr(100000));
