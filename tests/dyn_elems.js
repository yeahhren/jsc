function show(a) { return JSON.stringify(a) + ' ' + a.length; }
const out = [];
let a = []; for (let i = 0; i < 6; i++) a.push(i * 1.5); out.push(show(a));
a[2] = 'x'; out.push(show(a)); a[7] = 1; out.push(show(a)); out.push(String(3 in a) + String(6 in a) + String(7 in a));
let b = [1, 2, 3]; b[1] = NaN; b[2] = -0; out.push(show(b) + Object.is(b[2], -0) + isNaN(b[1]));
b.push(Infinity); b.push(-Infinity); out.push(show(b));
let c = new Array(5); c[2] = 1.5; c[4] = 2; out.push(show(c)); out.push(String(0 in c) + String(2 in c));
let d = new Array(10).fill(true); d[3] = false; d[9] = 1; out.push(show(d));
let e = [true, false, true]; e.push(false); e[1] = true; out.push(show(e)); e.push(1); out.push(show(e));
let f = [1, 2, 3, 4]; delete f[1]; out.push(show(f)); f.length = 2; out.push(show(f)); f.length = 4; out.push(show(f));
let g = [1.5, 2.5]; g.pop(); g.pop(); g.push('s'); out.push(show(g)); g.pop(); g.push(1); out.push(show(g));
let h = []; for (let i = 0; i < 100; i++) h[i] = i * 2; let s = 0; for (let i = 0; i < h.length; i++) s += h[i]; out.push(s);
for (let i = 0; i < h.length; i++) h[i] += 1; for (let i = 0; i < h.length; i++) h[i] *= 0.5; out.push(h.slice(0, 5).join());
let k = [1, 2, 3].map(x => x * 2); k[1] = 'a'; out.push(show(k));
let m = [3, 1, 2].sort(); out.push(show(m)); out.push(show([1.5, 2.5].reverse())); out.push(show([1, 2, 3].concat([4.5, 5])));
let n = [1, 2, 3]; Object.defineProperty(n, 1, { get() { return 42; } }); out.push(show(n));
let o = [1, 2, 3]; Object.freeze(o); o[0] = 9; out.push(show(o));
let p = [1, 2, 3]; p[100000] = 1; out.push(p.length + ' ' + p[100000] + ' ' + p[1]);
let q = [0.1, 0.2]; q[0] += q[1]; out.push(q[0]);
let r = [true, false]; r[0] = r[1]; out.push(show(r));
let t = [1, 2, 3]; t[1] = undefined; out.push(show(t)); t[0] = null; out.push(show(t));
let u = [1, 2, 3]; const arr2 = u.splice(1, 1, 'z', 'y'); out.push(show(u) + show(arr2));
let v = [5, 4, 3]; v.unshift(6.5); v.shift(); out.push(show(v));
let w = [1, 2, 3, 4]; out.push(w.indexOf(3) + ' ' + w.includes(4.5) + ' ' + [NaN].includes(NaN) + ' ' + [true, false].indexOf(false));
let x = Array.from({ length: 4 }, (_, i) => i / 2); out.push(show(x)); x[1] = 7; out.push(Object.keys(x).join());
function sumTo(a) { let s = 0; for (let i = 0; i < a.length; i++) s += a[i]; return s; }
out.push(sumTo([1, 2, 3.5]) + ' ' + sumTo([1, 'a', 3]) + ' ' + sumTo(new Array(3)) + ' ' + sumTo([true, false]));
let y = [1, 2, 3]; for (const z of y) out.push(z); for (const k2 in y) out.push(k2);
console.log(out.join('\n'));
