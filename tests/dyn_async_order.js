const out = [];
const log = (s) => out.push(s);

async function a1() {
  log("a1 start");
  await undefined;
  log("a1 after await undefined");
  await null;
  log("a1 after await null");
  return "a1 done";
}
async function a2() {
  log("a2 start");
  const v = await Promise.resolve("p");
  log("a2 got " + v);
  const w = await 42;
  log("a2 got " + w);
  return w;
}
async function a3() {
  log("a3 start");
  const thenable = { then(res) { log("thenable.then called"); res("T"); } };
  const v = await thenable;
  log("a3 got " + v);
  return Promise.resolve("a3 returns promise");
}
async function a4() {
  log("a4 start");
  try {
    await Promise.reject(new Error("rej"));
  } catch (e) {
    log("a4 caught " + e.message);
  } finally {
    log("a4 finally");
  }
  throw new Error("a4 throws");
}
async function noAwait(x) {
  log("noAwait " + x);
  return x * 2;
}
const pending = [];
let resolveLater;
const later = new Promise((r) => { resolveLater = r; });
async function waitsLater() {
  log("waitsLater start");
  const v = await later;
  log("waitsLater got " + v);
}

log("sync start");
setTimeout(() => log("timeout 0"), 0);
process.nextTick(() => log("nextTick 1"));
queueMicrotask(() => log("microtask 1"));
Promise.resolve().then(() => log("then 1")).then(() => log("then 1b")).then(() => log("then 1c"));
pending.push(a1().then((v) => log("a1 resolved " + v)));
pending.push(a2().then((v) => log("a2 resolved " + v)));
pending.push(a3().then((v) => log("a3 resolved " + v)));
pending.push(a4().catch((e) => log("a4 rejected " + e.message)));
pending.push(noAwait(5).then((v) => log("noAwait resolved " + v)));
pending.push(waitsLater());
queueMicrotask(() => log("microtask 2"));
process.nextTick(() => log("nextTick 2"));
Promise.resolve().then(() => { log("then 2"); resolveLater("L"); });
log("sync end");

Promise.all(pending).then(() => {
  log("all settled");
  setTimeout(() => {
    console.log(out.join("\n"));
    part2();
  }, 5);
});

async function part2() {
  const o2 = [];
  async function inner(i) {
    o2.push("inner" + i + " a");
    await null;
    o2.push("inner" + i + " b");
    await null;
    o2.push("inner" + i + " c");
    return i;
  }
  async function outer() {
    o2.push("outer start");
    const r = await inner(1);
    o2.push("outer got " + r);
    const s = await Promise.all([inner(2), inner(3)]);
    o2.push("outer all " + s.join());
  }
  const p = outer();
  Promise.resolve().then(() => o2.push("tick A")).then(() => o2.push("tick B")).then(() => o2.push("tick C")).then(() => o2.push("tick D"));
  await p;
  console.log(o2.join("\n"));

  let sum = 0;
  async function step(i) { if (i % 3 === 0) await i; return i; }
  for (let i = 0; i < 2000; i++) sum += await step(i);
  console.log("sum", sum);

  async function loopAwait(n) {
    let s = 0;
    for (let i = 0; i < n; i++) {
      try {
        s += await (i % 5 === 0 ? Promise.resolve(i) : i);
        if (i % 7 === 0) throw i;
      } catch (e) {
        s -= e;
      } finally {
        s += 0.5;
      }
    }
    return s;
  }
  console.log("loopAwait", await loopAwait(300));

  const self = { tag: "outer" };
  const arrow = await (async function () { return async (x) => { await 0; return this.tag + x; }; }).call(self);
  console.log("arrow", await arrow(1));

  class C {
    constructor() { this.v = 5; }
    async m(k) { await null; return this.v * k; }
    static async s() { return "static"; }
  }
  console.log("method", await new C().m(3), await C.s());

  async function argsAsync(a, b = 2) { await null; return [a, b, arguments.length].join(); }
  console.log("args", await argsAsync(1), await argsAsync(1, 9, 9));

  async function closure() {
    const fs = [];
    for (let i = 0; i < 3; i++) {
      await null;
      fs.push(() => i);
    }
    return fs.map((f) => f()).join("");
  }
  console.log("closure", await closure());

  async function rejectsLater() {
    await null;
    throw new RangeError("late");
  }
  try { await rejectsLater(); } catch (e) { console.log("late", e.name, e.message); }

  const o3 = [];
  async function x() { o3.push(1); await undefined; o3.push(3); }
  x();
  o3.push(2);
  await null;
  o3.push(4);
  await null;
  console.log("o3", o3.join());

  const o4 = [];
  async function retP() { return Promise.resolve(1); }
  async function retV() { return 1; }
  retP().then(() => o4.push("retP"));
  retV().then(() => o4.push("retV"));
  Promise.resolve().then(() => o4.push("t1")).then(() => o4.push("t2")).then(() => o4.push("t3")).then(() => o4.push("t4"));
  await new Promise((r) => setTimeout(r, 1));
  console.log("o4", o4.join());

  const o5 = [];
  const resolved = Promise.resolve("R");
  async function awaitResolved() { o5.push("before"); const v = await resolved; o5.push("after " + v); }
  awaitResolved();
  resolved.then(() => o5.push("then on resolved"));
  await new Promise((r) => setTimeout(r, 1));
  console.log("o5", o5.join());

  const P = class extends Promise {};
  const o6 = [];
  async function awaitSub() { const v = await P.resolve(7); o6.push("sub " + v); }
  awaitSub();
  Promise.resolve().then(() => o6.push("u1")).then(() => o6.push("u2")).then(() => o6.push("u3"));
  await new Promise((r) => setTimeout(r, 1));
  console.log("o6", o6.join());

  const o7 = [];
  const thenGetter = { get then() { o7.push("get then"); return undefined; } };
  async function awaitGetter() { const v = await thenGetter; o7.push("got " + (v === thenGetter)); }
  awaitGetter();
  o7.push("sync");
  await new Promise((r) => setTimeout(r, 1));
  console.log("o7", o7.join());
  await part3();
  await part4();
}

async function part4() {
  const o = [];
  async function syncLeaf(x) { o.push("leaf" + x); return x; }
  async function syncThrow(x) { o.push("throw" + x); throw x; }
  async function objLeaf(x) { return { v: x }; }
  async function thenLeaf(x) { return { then(r) { o.push("then" + x); r(x); } }; }
  async function caller(tag) {
    o.push(tag + ":a");
    const a = await syncLeaf(1);
    o.push(tag + ":b" + a);
    try { await syncThrow(2); } catch (e) { o.push(tag + ":c" + e); }
    const b = await objLeaf(3);
    o.push(tag + ":d" + b.v);
    const c = await thenLeaf(4);
    o.push(tag + ":e" + c);
    return a + c;
  }
  async function run() {
    const p1 = caller("X");
    const p2 = caller("Y");
    Promise.resolve().then(() => o.push("t1")).then(() => o.push("t2")).then(() => o.push("t3")).then(() => o.push("t4")).then(() => o.push("t5")).then(() => o.push("t6"));
    o.push("sync");
    const r = await p1 + await p2;
    o.push("r" + r);
  }
  for (let i = 0; i < 3; i++) {
    o.length = 0;
    await run();
    await new Promise((r) => setTimeout(r, 1));
    console.log("p4", o.join());
  }
  const o2 = [];
  async function leaf2() { return 7; }
  async function c2() { o2.push("c2a"); const v = await leaf2(); o2.push("c2b" + v); }
  const saved = Object.getOwnPropertyDescriptor(Promise.prototype, "constructor");
  Object.defineProperty(Promise.prototype, "constructor", { get() { o2.push("ctor"); return Promise; }, configurable: true });
  c2();
  Promise.resolve().then(() => o2.push("u1")).then(() => o2.push("u2"));
  await new Promise((r) => setTimeout(r, 1));
  Object.defineProperty(Promise.prototype, "constructor", saved);
  console.log("ctor", o2.join());
  const o3 = [];
  Promise.prototype.constructor = function Fake() {};
  c3();
  async function c3() { o3.push("a"); const v = await leaf2(); o3.push("b" + v); }
  Promise.resolve().then(() => o3.push("v1")).then(() => o3.push("v2")).then(() => o3.push("v3"));
  await new Promise((r) => setTimeout(r, 1));
  Promise.prototype.constructor = Promise;
  console.log("fake", o3.join());
}

async function part3() {
  async function deep(n) { return n === 0 ? 0 : 1 + await deep(n - 1); }
  console.log("deep", await deep(200));
  async function argsAfter() { const a = arguments.length; await null; return a + arguments.length; }
  console.log("argsAfter", await argsAfter(1, 2, 3));
  async function closLoop() {
    const fs = [];
    for (let i = 0; i < 3; i++) { fs.push(() => i); await i; }
    return fs.map((f) => f()).join("");
  }
  console.log("closLoop", await closLoop());
  async function finAwait() {
    const log = [];
    try { await Promise.reject("boom"); } catch (e) { log.push("c" + e); await null; } finally { log.push("f"); await null; log.push("f2"); }
    return log.join();
  }
  console.log("finAwait", await finAwait());
  const order = [];
  async function A() { order.push("A1"); await B(); order.push("A2"); }
  async function B() { order.push("B1"); await null; order.push("B2"); }
  A();
  Promise.resolve().then(() => order.push("P1")).then(() => order.push("P2")).then(() => order.push("P3"));
  await new Promise((r) => setTimeout(r, 1));
  console.log("order", order.join());
  const rejOrder = [];
  async function R() { try { await Promise.reject(1); } catch { rejOrder.push("R"); } }
  R();
  Promise.resolve().then(() => rejOrder.push("Q1")).then(() => rejOrder.push("Q2"));
  await new Promise((r) => setTimeout(r, 1));
  console.log("rejOrder", rejOrder.join());
}
