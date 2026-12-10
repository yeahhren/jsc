function sumMap(m) {
  let s = 0;
  for (const [k, v] of m) s += k * 3 + v;
  return s;
}

function destr(arr) {
  const [a, b] = arr;
  return a * 10 + b;
}

function run(tag) {
  const m = new Map();
  for (let i = 0; i < 50; i++) m.set(i, i * 2);
  let s = 0;
  for (let r = 0; r < 200; r++) s += sumMap(m);
  let d = 0;
  for (let r = 0; r < 2000; r++) d += destr([r & 7, 3]);
  console.log(tag, s, d);
}

run("warm");

let closed = 0;
Object.prototype.return = function () { closed++; return {}; };
run("objret");
console.log("closed", closed);
delete Object.prototype.return;
closed = 0;
run("restored");
console.log("closed", closed);

const AIP = Object.getPrototypeOf([][Symbol.iterator]());
const IP = Object.getPrototypeOf(AIP);
IP.return = function () { closed++; return {}; };
run("itret");
console.log("closed", closed);
delete IP.return;
closed = 0;

const origNext = AIP.next;
let nexts = 0;
AIP.next = function () { nexts++; return origNext.call(this); };
run("next");
console.log("nexts", nexts > 0);
AIP.next = origNext;

const origIter = Array.prototype[Symbol.iterator];
let iters = 0;
Array.prototype[Symbol.iterator] = function () { iters++; return origIter.call(this); };
run("iter");
console.log("iters", iters > 0);
Array.prototype[Symbol.iterator] = origIter;

const proxyProto = { next() { return { done: true, value: undefined }; } };
Object.setPrototypeOf(proxyProto, IP);
const saved = Object.getPrototypeOf(AIP);
Object.setPrototypeOf(AIP, { __proto__: IP, return() { closed++; return {}; } });
closed = 0;
run("proto");
console.log("closed", closed);
Object.setPrototypeOf(AIP, saved);
closed = 0;
run("final");
console.log("closed", closed);
