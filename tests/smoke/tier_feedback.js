function readX(o) { return o.x; }
function readXY(o) { return o.x + o.y; }
function writeX(o, v) { o.x = v; return o; }
function norm(o) { return Math.sqrt(o.x * o.x + o.y * o.y); }
function floorAll(a) { let s = 0; for (let i = 0; i < a.length; i++) s += Math.floor(a[i] * 1.5); return s; }
function pushAll(n) { const a = []; for (let i = 0; i < n; i++) a.push(Math.abs(i - 50)); return a.length + a[n - 1]; }

class A { constructor(x) { this.x = x; this.y = 1; } }
class B { constructor(x) { this.y = 2; this.x = x; } }
const proto = { x: 9, y: 4 };

function phase(label, make, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const o = make(i);
    s += readX(o) + readXY(o);
    s += norm(o);
    writeX(o, i & 7);
    s += readX(o);
  }
  console.log(label, Math.round(s * 1000) / 1000);
}

phase("mono A", (i) => new A(i), 20000);
phase("mono B", (i) => new B(i), 20000);
phase("mixed", (i) => (i % 3 === 0 ? new A(i) : i % 3 === 1 ? new B(i) : { x: i, y: 3 }), 20000);
phase("proto", (i) => Object.create(proto), 20000);
proto.x = 11;
phase("proto changed", (i) => Object.create(proto), 20000);
Object.defineProperty(proto, "x", { get() { return 5; }, configurable: true });
phase("proto getter", (i) => Object.create(proto), 20000);

const nums = [];
for (let i = 0; i < 1000; i++) nums.push(i * 0.37);
let f = 0;
for (let k = 0; k < 200; k++) f += floorAll(nums);
console.log("floor", f);
const savedFloor = Math.floor;
Math.floor = (v) => -v;
f = 0;
for (let k = 0; k < 200; k++) f += floorAll(nums);
console.log("floor patched", Math.round(f));
Math.floor = savedFloor;
f = 0;
for (let k = 0; k < 200; k++) f += floorAll(nums);
console.log("floor restored", f);

let p = 0;
for (let k = 0; k < 2000; k++) p += pushAll(100);
console.log("push", p);
