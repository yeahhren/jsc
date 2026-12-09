function cntGt(a) { let c = 0; for (let i = 0; i < a.length; i++) { if (a[i] > 0.5) c++; } return c; }
function cntLe(a, k) { let c = 0; for (let i = 0; i < a.length; i++) { if (a[i] <= k) c++; } return c; }
function sumIf(a) { let c = 0; for (let i = 0; i < a.length; i++) { if (a[i] > 0.5) c += a[i] * 2; } return c; }
function sumTern(a) { let c = 0; for (let i = 0; i < a.length; i++) { c += a[i] > 0.5 ? a[i] : -1; } return c; }
function cntBool(a) { let c = 0; for (let i = 0; i < a.length; i++) { c += a[i] > 0.5; } return c; }
function cntNe(a) { let c = 0; for (let i = 0; i < a.length; i++) { if (a[i] != a[i]) c++; } return c; }
function cntEq(a, k) { let c = 0; for (let i = 0; i < a.length; i++) { if (a[i] === k) c++; } return c; }
function cntNot(a) { let c = 0; for (let i = 0; i < a.length; i++) { if (!(a[i] > 0.5)) c++; } return c; }
function cntIdx(a) { let c = 0; for (let i = 0; i < a.length; i++) { if (i > 5) c++; } return c; }
function sumIdx(a) { let c = 0; for (let i = 0; i < a.length; i++) { c += i * a[i]; } return c; }
function nested(a) { let c = 0; for (let i = 0; i < a.length; i++) { if (a[i] > 0.2) { if (a[i] < 0.8) c += a[i]; } } return c; }
function negz(a) { let c = -0; for (let i = 0; i < a.length; i++) { if (a[i] > 1e9) c += a[i]; } return Object.is(c, -0); }
function offset(a) { let c = 0; for (let i = 0; i < a.length - 1; i++) { if (a[i + 1] > a[i]) c++; } return c; }
function twoAcc(a) { let c = 0, d = 0; for (let i = 0; i < a.length; i++) { if (a[i] > 0.5) c++; d += a[i]; } return [c, d]; }
function ternSel(a) { let c = 0; for (let i = 0; i < a.length; i++) { c += a[i] > 0.5 ? 1 : 0; } return c; }
function storeFn(a) { let c = 0; for (let i = 0; i < a.length; i++) { if (a[i] > 0.5) c++; a[i] = a[i] * 2; } return c; }

const N = 5000;
function make(f) { const r = []; for (let i = 0; i < N; i++) r.push(f(i)); return r; }
const plain = make(i => (i % 7) * 0.25);
const withNaN = make(i => (i % 11 === 0 ? NaN : (i % 5) * 0.3));
const withInf = make(i => (i % 13 === 0 ? Infinity : i % 17 === 0 ? -Infinity : (i % 3) * 0.4));
const withNegZero = make(i => (i % 2 ? -0 : 0));
const ints = make(i => i % 9);
const holes = make(i => i); delete holes[3]; delete holes[100];
const mixed = make(i => (i % 50 === 0 ? "x" : i % 50 === 1 ? null : i % 50 === 2 ? true : i * 0.001));
const f64 = Float64Array.from(plain);
const f32 = Float32Array.from(plain);
const i32 = Int32Array.from(ints);
const u8 = Uint8Array.from(ints);
const tiny = [1, 0.2, 0.9];

const sets = { plain, withNaN, withInf, withNegZero, ints, holes, mixed, f64, f32, i32, u8, tiny };
const fns = { cntGt, sumIf, sumTern, cntBool, cntNe, cntNot, cntIdx, sumIdx, nested, negz, offset, twoAcc, ternSel };
const out = [];
for (const [fname, f] of Object.entries(fns)) {
  for (const [sname, s] of Object.entries(sets)) {
    for (let rep = 0; rep < 3; rep++) {
      const r = f(s);
      out.push(fname + "/" + sname + "=" + (Array.isArray(r) ? r.map(String).join(",") : Object.is(r, -0) ? "-0" : String(r)));
    }
  }
}
for (const k of [0, 0.25, 0.5, 100]) {
  out.push("cntLe/" + k + "=" + cntLe(plain, k) + "," + cntLe(withNaN, k) + "," + cntLe(f64, k));
  out.push("cntEq/" + k + "=" + cntEq(plain, k) + "," + cntEq(ints, k) + "," + cntEq(withNaN, k));
}
const copy = plain.slice();
out.push("storeFn=" + storeFn(copy) + "," + copy[7] + "," + copy[4999]);
const f64c = Float64Array.from(plain);
out.push("storeFn64=" + storeFn(f64c) + "," + f64c[7] + "," + f64c[4999]);
console.log(out.join("\n"));
