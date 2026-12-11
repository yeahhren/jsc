function addOver(n) { let s = 2147483000; for (let i = 0; i < n; i++) s = s + 1000; return s; }
function addHuge(n) { let s = 9007199254740000; for (let i = 0; i < n; i++) s = s + 1; return s; }
function subOver(n) { let s = -2147483000; for (let i = 0; i < n; i++) s = s - 1000; return s; }
function mulOver(n) { let s = 1; for (let i = 0; i < n; i++) s = s * 7; return s; }
function mulBig(n) { let r = 0; for (let i = 0; i < n; i++) { const x = 3037000499 + i; r = x * x; } return r; }
function negZeroMul(n) { let z = 0; for (let i = 0; i < n; i++) z = z * -1; return z; }
function negZeroMul2(n) { let r = 1; for (let i = 0; i < n; i++) { const a = i - i; r = a * -5; } return r; }
function negZeroNeg(n) { let r = 1; for (let i = 0; i < n; i++) { const a = i - i; r = -a; } return r; }
function modNeg(n) { let r = 0; for (let i = 0; i < n; i++) { const a = -4 - i * 0; r = a % 2; } return r; }
function modNeg2(n) { let r = 0; for (let i = 0; i < n; i++) r = (i - 7) % 3; return r; }
function bits(n) { let r = 0; for (let i = 0; i < n; i++) r = (i + 4294967301) | 0; return r; }
function shl(n) { let r = 0; for (let i = 0; i < n; i++) r = (i + 1) << 31; return r; }
function ushr(n) { let r = 0; for (let i = 0; i < n; i++) r = (i - 5) >>> 0; return r; }
function divs(n) { let r = 0; for (let i = 0; i < n; i++) r = i / 2; return r; }
function incOver(n) { let s = 2147483640; for (let i = 0; i < n; i++) s++; return s; }
function decOver(n) { let s = -2147483640; for (let i = 0; i < n; i++) s--; return s; }
function storeSq(n) { const a = [1, 2, 3, 4, 5, 6, 7, 8]; for (let i = 0; i < n; i++) a[i & 7] = (i + 46340) * (i + 46340); return a; }
function storeNegZero(n) { const a = [1, 2, 3, 4]; for (let i = 0; i < n; i++) { const z = i - i; a[i & 3] = z * -1; } return a; }
function storeMin(n) { const a = [1, 2, 3, 4]; for (let i = 0; i < n; i++) a[i & 3] = -2147483647 - (i & 1); return a; }
function storeFrac(n) { const a = [1, 2, 3, 4]; for (let i = 0; i < n; i++) a[i & 3] = i / 4; return a; }
function storeBool(n) { const a = [true, false, true, false]; for (let i = 0; i < n; i++) a[i & 3] = i & 1; return a; }
function copyInts(n) { const a = []; for (let i = 0; i < n; i++) a.push(i * 3 - 7); const b = []; for (let i = 0; i < n; i++) b.push(0); for (let i = 0; i < n; i++) b[i] = a[i] & 255; return b; }
function readBig(n) { const a = [2147483647, -2147483647, 1.5, -0, 4294967296]; let s = 0; for (let i = 0; i < n; i++) s = s + (a[i % 5] | 0); return s; }
function sumMixed(n) { const a = [1, 2, 3, 0.5]; let s = 0; for (let i = 0; i < n; i++) s += a[i & 3]; return s; }
function idxLoop(a) { let s = 0; for (let i = 0; i < a.length; i++) s = s + a[i] * a[i]; return s; }
const show = (x) => (Object.is(x, -0) ? "-0" : String(x));
const arr = (a) => a.map(show).join(",");
for (let rep = 0; rep < 3; rep++) {
  const out = [];
  for (const n of [1, 5, 1000, 40000]) {
    out.push(
      [addOver(n), addHuge(n), subOver(n), mulOver(n), mulBig(n), negZeroMul(n), negZeroMul2(n), negZeroNeg(n), modNeg(n), modNeg2(n), bits(n), shl(n), ushr(n), divs(n), incOver(n), decOver(n)].map(show).join(" "),
      arr(storeSq(n)), arr(storeNegZero(n)), arr(storeMin(n)), arr(storeFrac(n)), arr(storeBool(n)),
      show(copyInts(n).reduce((p, c) => p + c, 0)), show(readBig(n)), show(sumMixed(n))
    );
  }
  out.push(show(idxLoop([1, 2, 3, 46341, 1e10, -0])));
  console.log(rep, out.join(" | "));
}
let hot = 0;
for (let k = 0; k < 3000; k++) hot += negZeroMul(k & 3) === 0 && Object.is(negZeroMul(1), -0) ? 1 : 0;
console.log("hot", hot);
