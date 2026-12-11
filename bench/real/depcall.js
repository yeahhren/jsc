import { Vec, hash, pick, classify, checksum, words } from "hotdep";
const t = Date.now();
let acc = new Vec(0, 0);
let h = 0;
let d = 0;
const counts = { fizz: 0, buzz: 0, fizzbuzz: 0, num: 0 };
const obj = { a: 1, b: 2, c: 3 };
const keys = ["a", "b", "c", "z"];
for (let i = 0; i < 3000000; i++) {
  const v = new Vec(i & 7, (i >> 3) & 7);
  acc = acc.add(v);
  d += v.dot(acc) & 1023;
  const c = classify(i);
  counts[c]++;
  h = hash(c, h);
  d += pick(obj, keys[i & 3]);
}
const arr = [];
for (let i = 0; i < 4096; i++) arr.push((i * 2654435761) & 0xffff);
let cs = 0;
for (let r = 0; r < 600; r++) cs = (cs + checksum(arr)) | 0;
const text = "The quick brown fox, jumps over the lazy dog; again and again! ".repeat(64);
let wc = 0;
for (let r = 0; r < 600; r++) wc += words(text);
console.log("depcall", acc.x, acc.y, d, h, counts.fizz, counts.buzz, counts.fizzbuzz, counts.num, cs, wc, Date.now() - t);
