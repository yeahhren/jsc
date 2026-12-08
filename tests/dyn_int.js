function sum(n) { let s = 0; for (let i = 0; i < n; i++) { s += i * 2; } return s; }
console.log(sum(1000), sum(0), sum(100000));
function big(n) { let s = 0; for (let i = 0; i < n; i++) { s += i * 4294967296; } return s; }
console.log(big(5000), big(100000));
function ovf() { let s = 1; for (let i = 0; i < 70; i++) { s = s * 2; } return s; }
console.log(ovf());
function negz() { let a = 0; let b = -1; let r = a * b; return 1 / r; }
console.log(negz());
function negz2(n) { let r = 0; for (let i = 0; i < n; i++) { r = i * -1; } return 1 / r; }
console.log(negz2(1), negz2(3));
function mods(n) { let s = 0; for (let i = -5; i < n; i++) { s += i % 3; } return s; }
console.log(mods(20));
function modz(n) { let r = 7; for (let i = -3; i < n; i++) { r = i % 3; } return Object.is(r, -0); }
console.log(modz(1), modz(-1));
function bits(n) { let h = 0; for (let i = 0; i < n; i++) { h = (h * 31 + i) | 0; h ^= h << 13; h ^= h >>> 7; h ^= h << 17; } return h; }
console.log(bits(1000), bits(100000));
function shifts() { let a = 1; let r = 0; for (let i = 0; i < 40; i++) { r += (a << i) + (-1 >>> i) + (-8 >> (i & 7)); } return r; }
console.log(shifts());
function cmp(n) { let c = 0; for (let i = 0; i < n; i++) { if (i === 5) c += 100; if (i !== 7) c++; if (i >= 3 && i <= 8) c += 1000; if (i > 9) c -= 1; } return c; }
console.log(cmp(20));
function mixed(a) { let s = 0; for (let i = 0; i < a.length; i++) { s += a[i] | 0; s += i; } return s; }
console.log(mixed([1, 2, 3.7, -4.2, 1e12, "5", undefined]));
function flt(n) { let x = 0; for (let i = 0; i < n; i++) { x += 0.5; x |= 0; x += i; } return x; }
console.log(flt(10));
function toDouble(n) { let s = 0; for (let i = 0; i < n; i++) { s += i; s = s / 2; } return s; }
console.log(toDouble(30));
function dec(n) { let c = n; let k = 0; while (c > 0) { c--; k += c; } return k; }
console.log(dec(100), dec(0));
function neg(n) { let s = 0; for (let i = -n; i < n; i++) { s -= i; s += -i; } return s; }
console.log(neg(10));
function huge() { let s = 9007199254740991; s += 1; s += 1; s += 1; return s; }
console.log(huge());
function huge2() { let i = 9007199254740990; for (let k = 0; k < 5; k++) { i++; } return i; }
console.log(huge2());
function sel(n) { let s = 0; for (let i = 0; i < n; i++) { s += i % 2 === 0 ? i * 3 : i + 1; } return s; }
console.log(sel(20));
function fallback(n) { let s = 0; for (let i = 0; i < n; i++) { s = s + i; if (i == 3) s = "x"; } return s; }
console.log(fallback(6));
function neg0lit() { let z = -0; let s = 0; for (let i = 0; i < 2; i++) { s = z + i; } return Object.is(z, -0); }
console.log(neg0lit());
function arr(n) { const a = []; for (let i = 0; i < n; i++) a.push(i * i); let s = 0; for (let i = 0; i < n; i++) s += a[i] % 7; return s; }
console.log(arr(1000));
function thr(n) { let i = 0; try { for (; i < n; i++) { if (i == 5) throw new Error("e"); } } catch (e) { return i; } return -1; }
console.log(thr(10));
