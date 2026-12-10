"use strict";
const out = [];
const show = (v) => (Object.is(v, -0) ? "-0" : String(v));
const p = (label, v) => out.push(label + " " + (Array.isArray(v) ? v.map(show).join(",") : show(v)));

const edges = [0, -0, 1, -1, 2147483647, -2147483648, 2147483648, -2147483649, 4294967295, 4294967296, 0.5, -0.5, NaN, Infinity, -Infinity, 1e21, 2 ** 53, -(2 ** 53)];

function arith(a, b) {
  return [a + b, a - b, a * b, a / b, a % b, a ** 2, -a, +a, a | 0, a >>> 0, a >> 1, a << 1, a & b, a ^ b, ~a];
}
for (const a of [0, 1, -1, 7, -7, 2147483647, -2147483648, 65536, 46341]) {
  for (const b of [0, 1, -1, 2, -2, 3, 2147483647, -2147483648, 65536]) p("ar " + a + " " + b, arith(a, b));
}

let acc = 0;
for (let i = 0; i < 100000; i++) acc = (acc + i * 7919) | 0;
p("loop|0", acc);
let ov = 2147483600;
for (let i = 0; i < 100; i++) ov += 1;
p("overflow add", ov);
let mul = 1;
for (let i = 0; i < 40; i++) mul *= 3;
p("overflow mul", mul);
let neg = 0;
for (let i = 0; i < 3; i++) neg = neg * -1;
p("neg zero mul", [0 * -1, -1 * 0, neg, -0 + 0, 0 - 0, -0 - 0, (-4) % 2, 4 % -2, (-1) % 1]);
p("div", [1 / 0, -1 / 0, 0 / 0, 6 / 3, 7 / 2, -6 / 3, (-2147483648) / -1, 1 / -0]);
p("shifts", [1 << 31, 1 << 32, -1 >>> 0, -1 >>> 31, 2147483648 | 0, 4294967296 | 0, 4294967295 >> 0, 1.9 | 0, -1.9 | 0]);

const cmp = [];
for (const a of [0, -0, 1, 1.0, 2 ** 31, NaN, "1", "0", null, undefined, false, true]) {
  for (const b of [0, -0, 1, 1.0, 2 ** 31, NaN, "1"]) cmp.push((a === b ? "s" : "") + (a == b ? "l" : "") + (Object.is(a, b) ? "o" : "") + (a < b ? "<" : "") + (a >= b ? ">=" : "") + ";");
}
out.push("cmp " + cmp.join(""));

const m = new Map();
const keys = [0, -0, 1, 1.0, 1.5, 2 ** 31, 2147483647, -2147483648, NaN, NaN, "1", 4294967295];
for (const k of keys) m.set(k, (m.get(k) || 0) + 1);
p("map", [...m.entries()].map(([k, v]) => show(k) + ":" + v).join("|"));
const s = new Set([0, -0, 3, 3.0, 2 ** 32, 2 ** 32 + 0, NaN, NaN]);
p("set", [...s].map(show).join("|"));
p("includes", [[NaN].includes(NaN), [0].includes(-0), [-0].indexOf(0), [1, 2, 3].indexOf(3.0), [2 ** 31].indexOf(2147483648)]);

const o = {};
for (const k of [0, 1, -1, 2147483647, 2147483648, 4294967294, 4294967295, 1.5, -0]) o[k] = k;
p("keys", Object.keys(o).join("|"));
const arr = [];
for (let i = 0; i < 10; i++) arr[i] = i * i;
arr[12] = 0.5;
arr[2 ** 32 - 2] = 1;
p("arr", [arr.length, arr[3], arr[11], arr[12], 3 in arr, 11 in arr]);
const ia = [1, 2, 3];
ia.push(2 ** 31);
ia.push(-0);
ia.push(NaN);
p("ia", ia);
p("ia sum", ia.slice(0, 4).reduce((x, y) => x + y));

p("json", JSON.stringify({ a: 1, b: -0, c: 2147483648, d: [0, -1, 1e21, 1.5, 2 ** 53] }));
const j = JSON.parse('{"a":1,"b":-0,"c":2147483648,"d":[0,-1,1e21,1.5,100,1E2,-0.0,2147483647,-2147483648]}');
p("parse", [j.a, j.b, j.c, ...j.d]);
p("parse ops", [j.a + 1, j.d[4] * j.d[4], j.d[7] + 1, j.d[8] - 1, Object.is(j.b, -0), 1 / j.d[6]]);

const ta = new Int32Array([1, -1, 2147483647, -2147483648]);
const u32 = new Uint32Array([4294967295, 2147483648, 1]);
const u8 = new Uint8Array([255, 0, 128]);
const f64 = new Float64Array([1, -0, 0.5, NaN]);
p("ta", [...ta, ...u32, ...u8, ...f64]);
p("ta ops", [ta[0] + ta[2], ta[3] - 1, u32[0] + 1, u32[1] | 0, u8[0] << 24, f64[1]]);

p("str", edges.map((x) => String(x) + "/" + x.toString(16) + "/" + x.toFixed(1)));
p("num", ["7", "-0", "  12  ", "0x10", "1e3", "2147483648", "-2147483649", ""].map(Number));
p("int", [Number.isInteger(5), Number.isInteger(5.5), Number.isSafeInteger(2 ** 53), Math.round(-0.4), Math.floor(-0), Math.trunc(-0.9), Math.max(-0, 0), Math.min(0, -0), Math.abs(-2147483648)]);
p("charcode", ["A".charCodeAt(0) + 1, "😀".codePointAt(0), "abc".length * 3, "x".repeat(5).length - 6]);
p("typeof", [typeof 1, typeof (1 | 0), typeof (2 ** 31)]);

function fib(n) { return n < 2 ? n : fib(n - 1) + fib(n - 2); }
p("fib", fib(25));
function collatz(n) { let c = 0; while (n !== 1) { n = n % 2 === 0 ? n / 2 : 3 * n + 1; c++; } return c; }
let cs = 0;
for (let i = 1; i < 30000; i++) cs += collatz(i);
p("collatz", cs);
const sieve = new Array(100000).fill(true);
let primes = 0;
for (let i = 2; i < sieve.length; i++) if (sieve[i]) { primes++; for (let k = i * i; k < sieve.length; k += i) sieve[k] = false; }
p("sieve", primes);
let fsum = 0;
for (let i = 0; i < 1000; i++) fsum += i / 3;
p("fsum", fsum);
let mix = 0;
for (let i = 0; i < 1000; i++) mix = (i & 1) ? mix + 0.25 : mix + 1;
p("mix", mix);
const pt = { x: 1, y: 2 };
for (let i = 0; i < 1000; i++) { pt.x = pt.x + 1; pt.y = pt.y * 1.0001; }
p("props", [pt.x, pt.y.toFixed(6)]);

console.log(out.join("\n"));
