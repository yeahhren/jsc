"use strict";
const base = 36, tMin = 1, tMax = 26, skew = 38, damp = 700, initialBias = 72, initialN = 128;
const adapt = (delta, num, first) => { let k = 0; delta = first ? Math.floor(delta / damp) : delta >> 1; delta += Math.floor(delta / num); for (; delta > ((base - tMin) * tMax) >> 1; k += base) delta = Math.floor(delta / (base - tMin)); return Math.floor(k + ((base - tMin + 1) * delta) / (delta + skew)); };
const digit = (d) => d + 22 + 75 * (d < 26);
const ucs2decode = (s) => Array.from(s, (c) => c.codePointAt(0));
const ucs2encode = (a) => String.fromCodePoint(...a);
function encode(input) {
  const cps = ucs2decode(input), out = [];
  let n = initialN, delta = 0, bias = initialBias;
  for (const c of cps) if (c < 128) out.push(String.fromCharCode(c));
  const basic = out.length;
  let h = basic;
  if (basic) out.push("-");
  while (h < cps.length) {
    let m = Infinity;
    for (const c of cps) if (c >= n && c < m) m = c;
    delta += (m - n) * (h + 1); n = m;
    for (const c of cps) {
      if (c < n) delta++;
      if (c === n) {
        let q = delta;
        for (let k = base; ; k += base) { const t = k <= bias ? tMin : k >= bias + tMax ? tMax : k - bias; if (q < t) break; out.push(String.fromCharCode(digit(t + ((q - t) % (base - t))))); q = Math.floor((q - t) / (base - t)); }
        out.push(String.fromCharCode(digit(q))); bias = adapt(delta, h + 1, h === basic); delta = 0; h++;
      }
    }
    delta++; n++;
  }
  return out.join("");
}
function decode(input) {
  const out = [];
  let b = input.lastIndexOf("-");
  if (b < 0) b = 0;
  for (let j = 0; j < b; j++) out.push(input.charCodeAt(j));
  let n = initialN, i = 0, bias = initialBias;
  for (let idx = b > 0 ? b + 1 : 0; idx < input.length;) {
    const old = i;
    for (let w = 1, k = base; ; k += base) {
      const c = input.charCodeAt(idx++);
      const d = c - 48 < 10 ? c - 22 : c - 65 < 26 ? c - 65 : c - 97 < 26 ? c - 97 : base;
      i += d * w;
      const t = k <= bias ? tMin : k >= bias + tMax ? tMax : k - bias;
      if (d < t) break;
      w *= base - t;
    }
    bias = adapt(i - old, out.length + 1, old === 0);
    n += Math.floor(i / (out.length + 1)); i %= out.length + 1;
    out.splice(i++, 0, n);
  }
  return ucs2encode(out);
}
const toASCII = (s) => s.split(".").map((p) => (/[^\0-\x7e]/.test(p) ? "xn--" + encode(p) : p)).join(".");
const toUnicode = (s) => s.split(".").map((p) => (p.startsWith("xn--") ? decode(p.slice(4)) : p)).join(".");
module.exports = { encode, decode, toASCII, toUnicode, ucs2: { decode: ucs2decode, encode: ucs2encode }, version: "2.1.0" };
