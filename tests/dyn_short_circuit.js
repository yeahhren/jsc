"use strict";
let log = "";
function f(i, v) {
  log += i;
  return v;
}
const vals = [0, 1, "", "x", null, undefined, NaN, {}, -0, 0n, 2n];
const forms = [
  [(a, b, c) => { if (f(0, a) && f(1, b)) return "T"; return "F"; }, (a, b, c) => !!(f(0, a) && f(1, b))],
  [(a, b, c) => { if (f(0, a) || f(1, b)) return "T"; return "F"; }, (a, b, c) => !!(f(0, a) || f(1, b))],
  [(a, b, c) => { if (!f(0, a) && f(1, b)) return "T"; return "F"; }, (a, b, c) => !!(!f(0, a) && f(1, b))],
  [(a, b, c) => { if (!(f(0, a) || f(1, b))) return "T"; return "F"; }, (a, b, c) => !!!(f(0, a) || f(1, b))],
  [(a, b, c) => { if (f(0, a) && (f(1, b) || f(2, c))) return "T"; return "F"; }, (a, b, c) => !!(f(0, a) && (f(1, b) || f(2, c)))],
  [(a, b, c) => { if ((f(0, a) || f(1, b)) && !f(2, c)) return "T"; return "F"; }, (a, b, c) => !!((f(0, a) || f(1, b)) && !f(2, c))],
  [(a, b, c) => { if (!!f(0, a) || (f(1, b) && f(2, c))) return "T"; return "F"; }, (a, b, c) => !!(!!f(0, a) || (f(1, b) && f(2, c)))],
  [(a, b, c) => { if (f(0, a) ?? f(1, b)) return "T"; return "F"; }, (a, b, c) => !!(f(0, a) ?? f(1, b))],
  [(a, b, c) => (f(0, a) && f(1, b) ? "T" : "F"), (a, b, c) => !!(f(0, a) && f(1, b))],
  [(a, b, c) => (!(f(0, a) && !f(1, b)) || f(2, c) ? "T" : "F"), (a, b, c) => !!(!(f(0, a) && !f(1, b)) || f(2, c))],
  [(a, b, c) => { let k = 0; while (f(0, a) && !f(1, b)) { if (++k > 1) break; } return k ? "T" : "F"; }, (a, b, c) => { const r = !!(f(0, a) && !f(1, b)); if (r) f(0, a) && f(1, b); return r; }],
  [(a, b, c) => { let k = 0; for (; !f(0, a) || f(1, b);) { if (++k > 1) break; } return k ? "T" : "F"; }, (a, b, c) => { const r = !!(!f(0, a) || f(1, b)); if (r) !f(0, a) || f(1, b); return r; }],
];
let bad = 0;
let n = 0;
for (let rep = 0; rep < 400; rep++) {
  for (let fi = 0; fi < forms.length; fi++) {
    const [test, ref] = forms[fi];
    for (const a of vals) for (const b of vals) for (const c of [0, "x"]) {
      log = "";
      const got = test(a, b, c);
      const gl = log;
      log = "";
      const want = ref(a, b, c) ? "T" : "F";
      const wl = log;
      n++;
      if (got !== want || gl !== wl) {
        if (bad++ < 5) console.log("mismatch form", fi, String(a), String(b), c, got, want, gl, wl);
      }
    }
  }
}
let s = "";
for (let i = 0; i < 10 && !(i > 6); i++) s += i;
let j = 0;
while (!(j >= 3) || (j < 5 && j !== 4)) j++;
let k = 0;
do k++; while (k < 3 || (k === 3 && !false));
console.log(bad === 0 ? "ok" : "FAIL " + bad, n, s, j, k);
