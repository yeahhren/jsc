const kinds = [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float32Array, Float64Array];
const vals = [0, 1, -1, 127, 128, 255, 256, 300, -129, 32767, 32768, 65535, 65536, 2147483647, 2147483648, 4294967295, 4294967296, -2147483649, 1.5, -1.5, 2.9999, -2.9999, 0.5, 1e10, -1e10, 1e19, -1e19, 1e300, NaN, Infinity, -Infinity, -0, 16777217, 3.4e38, 1e-50];

function write(a, i, v) { a[i] = v; }
function read(a, i) { return a[i]; }
function fillLoop(a, v) { for (let i = 0; i < a.length; i++) a[i] = v; }
function sumLoop(a) { let s = 0; for (let i = 0; i < a.length; i++) s += a[i]; return s; }

for (const K of kinds) {
  const out = [];
  const a = new K(4);
  for (const v of vals) {
    for (let rep = 0; rep < 400; rep++) write(a, rep & 3, v);
    out.push(Object.is(read(a, 3), -0) ? "-0" : String(read(a, 3)));
  }
  console.log(K.name, out.join(" "));
}

const big = new Float64Array(1000);
for (let r = 0; r < 5; r++) fillLoop(big, r * 0.5);
console.log("sum f64", sumLoop(big));
const u8 = new Uint8Array(1000);
for (let r = 0; r < 5; r++) for (let i = 0; i < u8.length; i++) u8[i] = i * (r + 1);
console.log("sum u8", sumLoop(u8));
const sub = u8.subarray(10, 20);
for (let r = 0; r < 500; r++) sub[r % 10] = r;
console.log("sub", Array.from(sub).join(","), u8[9], u8[20]);
const i32 = new Int32Array(new ArrayBuffer(64), 8, 5);
for (let r = 0; r < 500; r++) i32[r % 5] = r * 1000003;
console.log("offset", Array.from(i32).join(","));

const o = new Uint8Array(4);
for (let r = 0; r < 400; r++) { o[r & 3] = r; }
console.log("oob", o[4], o[-1], o[1.5], o["2"], o[100000], (o[7] = 9, o[7]), o.length);

const rb = new ArrayBuffer(8, { maxByteLength: 64 });
const tv = new Uint8Array(rb);
function touch(a) { let s = 0; for (let i = 0; i < a.length; i++) { a[i] = i + 1; s += a[i]; } return s; }
for (let r = 0; r < 300; r++) touch(tv);
console.log("rb8", touch(tv), tv.length);
rb.resize(32);
console.log("rb32", touch(tv), tv.length);
rb.resize(4);
console.log("rb4", touch(tv), tv.length, tv[5]);

const dbuf = new ArrayBuffer(16);
const dv = new Int32Array(dbuf);
for (let r = 0; r < 500; r++) dv[r & 3] = r;
console.log("before", dv[3], dv.length);
dbuf.transfer();
console.log("after", dv[3], dv.length);
for (let r = 0; r < 500; r++) dv[r & 3] = r;
console.log("after write", dv[0], dv.length);

const sb = new SharedArrayBuffer(4, { maxByteLength: 16 });
const sv = new Uint8Array(sb);
for (let r = 0; r < 400; r++) sv[r & 3] = r;
sb.grow(12);
for (let r = 0; r < 400; r++) sv[r % 12] = r;
console.log("shared", Array.from(sv).join(","), sv.length);

function poly(x, i) { return x[i]; }
const pa = [10, 20, 30], pt = new Float32Array([1.5, 2.5, 3.5]), ps = "abc";
let acc = [];
for (let r = 0; r < 600; r++) { const v = [poly(pa, r % 3), poly(pt, r % 3), poly(ps, r % 3)]; if (r > 596) acc.push(v.join("|")); }
console.log("poly", acc.join(" "));
