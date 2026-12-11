function countTruthy(a) { let c = 0; for (let i = 0; i < a.length; i++) if (a[i]) c++; return c; }
function countFalsy(a) { let c = 0; for (let i = 0; i < a.length; i++) if (!a[i]) c++; return c; }
function firstTrue(a) { for (let i = 0; i < a.length; i++) if (a[i]) return i; return -1; }
function andMask(a, m) { let s = 0; for (let i = 0; i < a.length; i++) s = s + (a[i] & m); return s; }
function orAll(a) { let s = 0; for (let i = 0; i < a.length; i++) s = s | a[i]; return s; }
function sumLocal(a) { let s = 0; for (let i = 0; i < a.length; i++) { const v = a[i]; s = s + v; } return s; }
function cmpCount(a, k) { let c = 0; for (let i = 0; i < a.length; i++) if (a[i] < k) c++; return c; }
function copyMask(a, b) { for (let i = 0; i < a.length; i++) b[i] = a[i] & 15; return b; }
function scale(a, k) { for (let i = 0; i < a.length; i++) a[i] = a[i] * k; return a; }
function isort(a) { for (let i = 1; i < a.length; i++) { const v = a[i]; let j = i - 1; while (j >= 0 && a[j] > v) { a[j + 1] = a[j]; j--; } a[j + 1] = v; } return a; }
function qsort(a, lo, hi) { while (lo < hi) { const p = a[(lo + hi) >> 1]; let i = lo, j = hi; while (i <= j) { while (a[i] < p) i++; while (a[j] > p) j--; if (i <= j) { const t = a[i]; a[i] = a[j]; a[j] = t; i++; j--; } } if (j - lo < hi - i) { qsort(a, lo, j); lo = i; } else { qsort(a, i, hi); hi = j; } } return a; }
function sieve(n) { const f = []; for (let i = 0; i <= n; i++) f.push(true); for (let i = 2; i * i <= n; i++) if (f[i]) for (let j = i * i; j <= n; j += i) f[j] = false; let c = 0; for (let i = 2; i <= n; i++) if (f[i]) c++; return c; }
const show = (x) => (Object.is(x, -0) ? "-0" : typeof x === "string" ? JSON.stringify(x) : String(x));
const arr = (a) => Array.from(a, show).join(",");
const t = (f) => { try { return f(); } catch (e) { return e.constructor.name; } };
const doc = { valueOf() { return 3; } };
const cases = [
  [true, false, true, true, false],
  [0, 1, 2, -3, 0, 7],
  [0.5, 0, -0, NaN, 2.25],
  ["", "a", "0", "b"],
  [null, undefined, {}, [], 0n, 1n],
  [1, , 3, , 5],
  [1, 2.5, "x", true, null],
  new Int32Array([0, 1, -1, 5]),
  new Float64Array([0, -0, NaN, 1.5]),
  [2147483647, -2147483648, 4294967295, 1e21, -1],
  [doc, 1, 2],
];
for (let rep = 0; rep < 3; rep++) {
  const out = [];
  for (const c of cases) {
    out.push([t(() => countTruthy(c)), t(() => countFalsy(c)), t(() => firstTrue(c)), t(() => andMask(c, 6)), t(() => orAll(c)), t(() => show(sumLocal(c))), t(() => cmpCount(c, 2))].map(show).join(" "));
  }
  const ints = [];
  for (let i = 0; i < 300; i++) ints.push((i * 7919) % 301 - 150);
  out.push(arr(copyMask(ints, new Array(300).fill(0)).slice(0, 12)));
  out.push(arr(scale(ints.slice(0, 10), 3)), arr(scale(ints.slice(0, 10), 0.5)), arr(scale(ints.slice(0, 10), -0)), arr(scale([1, 2, 3], 1e10)));
  out.push(arr(isort(ints.slice()).slice(0, 15)), arr(isort([3, 1.5, -0, 0, -2, 2.5])), arr(isort(["b", "a", "c"])));
  out.push(arr(qsort(ints.slice(), 0, 299).slice(140, 160)), arr(qsort([5, 1.25, 3, -7, 0, -0.5], 0, 5)));
  out.push(sieve(1000 + rep));
  const holes = [1, 2, 3];
  holes[6] = 7;
  out.push(countTruthy(holes), arr(copyMask(holes, [])), show(sumLocal(holes)));
  const mixed = [1, 2, 3, 4];
  for (let i = 0; i < 4; i++) mixed[i] = i === 2 ? "s" : mixed[i] + 1;
  out.push(arr(mixed));
  const boo = [true, true, false];
  for (let i = 0; i < 3; i++) boo[i] = i === 1 ? 0 : !boo[i];
  out.push(arr(boo), countTruthy(boo));
  console.log(rep, out.join(" | "));
}
let hot = 0;
const big = [];
for (let i = 0; i < 5000; i++) big.push(i & 7);
const bigb = big.map((x) => x > 3);
for (let k = 0; k < 300; k++) hot += countTruthy(bigb) + andMask(big, 5) + cmpCount(big, 4) + orAll(big);
console.log("hot", hot);
