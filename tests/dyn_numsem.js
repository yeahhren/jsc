"use strict";
const out = [];
function p(...a) { out.push(a.map((x) => (Object.is(x, -0) ? "-0" : String(x))).join(" ")); }

function arith() {
  const M = 2147483647, m = -2147483648;
  p(M + 1, m - 1, M * 2, m * -1, -m, M * M, m * m);
  p(46341 * 46341, -46341 * 46341, 65536 * 32768, 65536 * -32768);
  let z = 0, n = -1, one = 1;
  p(z * n, n * z, -z, z / n, one / (z * n), 0 * -5, -5 * 0, z - 0, -0 + 0, -0 - 0);
  p(7 % 3, -7 % 3, 7 % -3, -6 % 3, 6 % -3, 0 % 5, -0 % 5, 5 % 0, m % -1, M % 2);
  p(7 / 2, -7 / 2, 6 / 3, 1 / 3, m / -1, 0 / 0);
  let s = 0;
  for (let i = 0; i < 100000; i++) s = (s + i * 7) | 0;
  p(s);
  let t = 0;
  for (let i = 0; i < 70000; i++) t += i * i;
  p(t);
  let u = 2147483600;
  for (let i = 0; i < 100; i++) u += 1;
  p(u, u | 0, u >>> 0, u >> 0);
  let w = -2147483600;
  for (let i = 0; i < 100; i++) w -= 1;
  p(w, w | 0, w >>> 0);
}

function bits() {
  const xs = [0, 1, -1, 2147483647, -2147483648, 2147483648, 4294967295, 4294967296, -4294967297, 1.5, -1.5, 1e21, NaN, Infinity, -Infinity, -0];
  for (const x of xs) p(x, x | 0, x >>> 0, x >> 1, x << 1, ~x, x & 0xff, x ^ -1, x >>> 31);
  p(1 << 31, 1 << 32, -1 >>> 0, -1 >>> 28, 5 >>> 1, (1 << 30) * 4);
}

function compare() {
  const a = [0, -0, 1, 1.0, 2.5, NaN, 2147483647, 2147483648, -2147483648];
  for (const x of a) {
    const r = [];
    for (const y of a) r.push((x === y ? "e" : "-") + (Object.is(x, y) ? "s" : "-") + (x < y ? "<" : "-"));
    p(r.join(","));
  }
  p([NaN].includes(NaN), [NaN].indexOf(NaN), [-0].includes(0), [0].indexOf(-0));
}

function collections() {
  const m = new Map();
  m.set(0, "zero");
  m.set(1, "one");
  m.set(2147483648, "big");
  m.set(NaN, "nan");
  m.set(1.5, "frac");
  p(m.get(-0), m.get(0), m.get(1.0), m.get(2 ** 31), m.get(NaN), m.get(3 / 2), m.size);
  m.set(-0, "negzero");
  p(m.get(0), m.size, [...m.keys()].map((k) => (Object.is(k, -0) ? "-0" : k)).join("|"));
  const s = new Set([1, 1.0, 2, 2.0000000001, -0, 0, NaN, NaN]);
  p(s.size, s.has(0), s.has(-0), s.has(2));
  const o = {};
  o[1] = "a";
  o[1.0] = "b";
  o["1"] = "c";
  o[-0] = "z";
  o[2147483648] = "x";
  o[1.5] = "h";
  p(Object.keys(o).join(","), o[0], o[1]);
}

function json() {
  const src = '{"a":1,"b":-0,"c":2147483648,"d":-2147483648,"e":1e3,"f":1.0,"g":0.1,"h":-1,"i":12345678901234567890,"j":[0,-0,1.5]}';
  const v = JSON.parse(src);
  p(JSON.stringify(v));
  p(Object.is(v.b, -0), Object.is(v.j[1], -0), v.e === 1000, v.f === 1, typeof v.a);
  p(JSON.stringify([0, -0, 1 / 3, 1e21, 1e-7, 2 ** 53, -(2 ** 31), NaN, Infinity]));
}

function strings() {
  const xs = [0, -0, 1, -1, 2147483647, -2147483648, 2147483648, 1.5, 0.1 + 0.2, 1e21, 1e-7, 123456789012, -1e-300, 255];
  for (const x of xs) p(String(x), x.toString(16), x.toFixed(2), "" + x, `${x}`, (x).toString(2).length);
  p(parseInt("2147483648"), parseInt("-0"), Number("-0"), +"  42  ", +"0x10", Number(""), Number("1e3"));
  p("abc".charCodeAt(1) + 1, "abc"[1 | 0], "abc".length * 2);
}

function arrays() {
  const a = [1, 2, 3];
  a[5] = 6;
  p(a.length, a.join(), 3 in a, a[3], a.indexOf(undefined), a.includes(undefined));
  const b = [];
  for (let i = 0; i < 10; i++) b.push(i * 2147483647);
  p(b.join());
  const c = [1, 2, 3];
  c[1] = 2.5;
  c[2] = -0;
  p(c.join(), Object.is(c[2], -0));
  const d = new Array(5).fill(0);
  d[2] = 2147483648;
  p(d.join(), d.reduce((x, y) => x + y, 0));
  const e = [3, 1, 2147483648, -1, -0, 0, 1.5];
  p(e.slice().sort((x, y) => x - y).map((x) => (Object.is(x, -0) ? "-0" : x)).join());
  let sum = 0;
  for (let i = 0; i < a.length; i++) sum += a[i] === undefined ? 0 : a[i];
  p(sum);
}

function typed() {
  const i32 = new Int32Array([2147483647, -2147483648, 0, -1]);
  i32[0] += 1;
  i32[2] = 2147483648;
  i32[3] = 1.9;
  p(Array.from(i32).join());
  const u32 = new Uint32Array([4294967295, 2147483648]);
  p(u32[0], u32[1], u32[0] | 0, u32[0] + 1);
  const u8 = new Uint8Array([255, 256, -1, 1.5]);
  const c8 = new Uint8ClampedArray([300, -5, 1.5, 2.5]);
  p(Array.from(u8).join(), Array.from(c8).join());
  const f64 = new Float64Array([-0, NaN, 1.5]);
  p(Object.is(f64[0], -0), f64[1], f64[2]);
  const f32 = new Float32Array([0.1, 16777217]);
  p(f32[0], f32[1]);
  const i16 = new Int16Array([32767]);
  i16[0]++;
  p(i16[0]);
}

function misc() {
  p(typeof 1, typeof 1.5, typeof -0, typeof NaN, Number.isInteger(5), Number.isInteger(5.0), Number.isInteger(5.5), Number.isSafeInteger(2 ** 53));
  p(Math.max(-0, 0), Math.min(0, -0), Math.round(-0.4), Math.round(2.5), Math.round(-2.5), Math.floor(-0.5), Math.ceil(-0.5), Math.trunc(-0.9), Math.abs(-2147483648));
  p(Math.imul(2147483647, 2), Math.clz32(1), Math.sign(-0), Math.pow(2, 31), 2 ** 31 | 0, Math.sqrt(16));
  let k = 0;
  for (let i = 10; i > -10; i -= 3) k += i;
  p(k);
  let x = 1;
  for (let i = 0; i < 40; i++) x *= 2;
  p(x, x | 0);
  p((5).toString(), (-5).toString(), (5).toFixed(0), (1e21).toFixed(2), (-0).toFixed(1), Number.MAX_SAFE_INTEGER + 2);
  const sw = (v) => { switch (v) { case 0: return "zero"; case 1: return "one"; default: return "other"; } };
  p(sw(-0), sw(1.0), sw(1.5), sw("1"));
  let c = 0;
  for (let i = 0; i < 1000; i++) if (i % 3 === 0 || i % 5 === 0) c += i;
  p(c);
}

arith();
bits();
compare();
collections();
json();
strings();
arrays();
typed();
misc();
console.log(out.join("\n"));
