const out = [];
const log = (s) => out.push(String(s));
const tick = (label, n) => {
  let p = Promise.resolve();
  for (let i = 1; i <= n; i++) p = p.then(() => log(label + " tick " + i));
  return p;
};

function section1() {
  log("s1 start");
  tick("A", 6);
  const native = Promise.resolve("native");
  new Promise((r) => r(native)).then((v) => log("adopt native " + v));
  Promise.resolve(native).then((v) => log("Promise.resolve same " + v));
  const thenable = { then(r) { log("thenable.then runs"); r("thenable"); } };
  new Promise((r) => r(thenable)).then((v) => log("adopt thenable " + v));
  Promise.resolve(thenable).then((v) => log("Promise.resolve thenable " + v));
  const settled = Promise.resolve(1);
  settled.then(() => log("then on settled 1"));
  settled.then(() => log("then on settled 2"));
  settled.then(() => log("then on settled 3"));
  let res;
  const pend = new Promise((r) => { res = r; });
  pend.then((v) => log("multi 1 " + v));
  pend.then((v) => log("multi 2 " + v), (e) => log("never " + e));
  pend.catch((e) => log("never catch " + e));
  pend.finally(() => log("multi finally"));
  pend.then((v) => log("multi 3 " + v));
  res("R");
  res("R2");
  log("s1 sync end");
}

function section2() {
  log("s2 start");
  tick("B", 5);
  let resolveSelf;
  const self = new Promise((r) => { resolveSelf = r; });
  resolveSelf(self);
  self.then(() => log("self fulfilled?"), (e) => log("self rejected " + (e instanceof TypeError)));
  new Promise((r) => { r("first"); throw new Error("ignored"); }).then((v) => log("executor throw after resolve " + v));
  new Promise(() => { throw new Error("boom"); }).catch((e) => log("executor throws " + e.message));
  new Promise((r, j) => { j("rej"); r("late"); }).then((v) => log("bad " + v), (e) => log("reject wins " + e));
  const badThen = { then(r) { r("value before throw"); throw new Error("after"); } };
  Promise.resolve(badThen).then((v) => log("thenable resolve then throw " + v), (e) => log("bad " + e));
  const throwsThen = { then() { throw new Error("then throws"); } };
  Promise.resolve(throwsThen).catch((e) => log("thenable then throws " + e.message));
  let getterCalls = 0;
  const getterThen = {};
  Object.defineProperty(getterThen, "then", { get() { getterCalls++; log("then getter " + getterCalls); return (r) => r("from getter"); } });
  new Promise((r) => { r(getterThen); log("after resolve with getter, calls=" + getterCalls); }).then((v) => log("getter result " + v));
  const throwingGetter = {};
  Object.defineProperty(throwingGetter, "then", { get() { throw new Error("getter throws"); } });
  new Promise((r) => r(throwingGetter)).catch((e) => log("getter threw " + e.message));
  const notCallable = { then: 42 };
  Promise.resolve(notCallable).then((v) => log("non-callable then " + v.then));
  const fn = function () {};
  fn.then = (r) => r("fn thenable");
  Promise.resolve(fn).then((v) => log("function thenable " + v));
  log("s2 sync end");
}

function section3() {
  log("s3 start");
  tick("C", 8);
  async function retPrim() { return 1; }
  async function retNative() { return Promise.resolve(2); }
  async function retThenable() { return { then(r) { r(3); } }; }
  async function awaitPrim() { await 0; return 4; }
  async function awaitNative() { await Promise.resolve(); return 5; }
  async function awaitThenable() { await { then(r) { r(); } }; return 6; }
  async function throwsSync() { throw new Error("sync throw"); }
  async function awaitRejected() { try { await Promise.reject(new Error("x")); } catch (e) { return "caught " + e.message; } }
  retPrim().then((v) => log("retPrim " + v));
  retNative().then((v) => log("retNative " + v));
  retThenable().then((v) => log("retThenable " + v));
  awaitPrim().then((v) => log("awaitPrim " + v));
  awaitNative().then((v) => log("awaitNative " + v));
  awaitThenable().then((v) => log("awaitThenable " + v));
  throwsSync().catch((e) => log("throwsSync " + e.message));
  awaitRejected().then((v) => log("awaitRejected " + v));
  (async () => {
    log("iife start");
    const a = await retPrim();
    log("iife a " + a);
    const b = await retNative();
    log("iife b " + b);
    const c = await Promise.all([retPrim(), retNative(), 7]);
    log("iife c " + c);
  })();
  log("s3 sync end");
}

function section4() {
  log("s4 start");
  process.nextTick(() => log("nextTick 1"));
  queueMicrotask(() => {
    log("microtask 1");
    process.nextTick(() => log("nextTick from microtask"));
    queueMicrotask(() => log("microtask nested"));
  });
  Promise.resolve().then(() => {
    log("then A");
    process.nextTick(() => log("nextTick from then"));
  });
  process.nextTick(() => {
    log("nextTick 2");
    Promise.resolve().then(() => log("then from nextTick"));
    process.nextTick(() => log("nextTick nested"));
  });
  (async () => {
    log("async body");
    await null;
    log("async after await");
    process.nextTick(() => log("nextTick from async"));
    await null;
    log("async after second await");
  })();
  setTimeout(() => {
    log("timeout");
    Promise.resolve().then(() => log("then in timeout"));
    process.nextTick(() => log("tick in timeout"));
  }, 0);
  setImmediate(() => log("immediate"));
  log("s4 sync end");
}

function section5() {
  log("s5 start");
  const order = [];
  const p = Promise.resolve();
  p.then(() => order.push("t1")).then(() => order.push("t2")).then(() => order.push("t3"));
  (async () => { order.push("a0"); await p; order.push("a1"); await p; order.push("a2"); await p; order.push("a3"); })();
  (async () => { order.push("b0"); await 1; order.push("b1"); await undefined; order.push("b2"); })();
  p.then(() => order.push("u1")).then(() => order.push("u2"));
  const q = new Promise((r) => setTimeout(r, 1));
  (async () => { await q; order.push("q-await"); })();
  q.then(() => order.push("q-then"));
  (async () => { await q; order.push("q-await2"); })();
  q.then(() => order.push("q-then2"));
  setTimeout(() => log("s5 order " + order.join(",")), 10);
  const rej = Promise.reject(new Error("late"));
  setTimeout(() => rej.catch((e) => log("late catch " + e.message)), 0);
  log("s5 sync end");
}

const sections = [section1, section2, section3, section4, section5];
let k = 0;
function next() {
  if (k >= sections.length) {
    console.log(out.join("\n"));
    return;
  }
  sections[k++]();
  setTimeout(next, 20);
}
process.on("unhandledRejection", () => {});
next();
