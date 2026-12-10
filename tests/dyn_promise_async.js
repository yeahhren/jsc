const out = [];
const log = (s) => out.push(String(s));

function part1() {
  const order = [];
  const mark = (s) => order.push(s);
  async function leaf(x) { mark("leaf " + x); return x + 1; }
  async function mid(x) { mark("mid in " + x); const a = await leaf(x); mark("mid got " + a); return a * 2; }
  async function top(x) { const a = await mid(x); mark("top a " + a); const b = await leaf(a); mark("top b " + b); return b; }
  top(1).then((v) => mark("top done " + v));
  Promise.resolve().then(() => mark("t1")).then(() => mark("t2")).then(() => mark("t3")).then(() => mark("t4")).then(() => mark("t5")).then(() => mark("t6"));
  async function returnsAwaited() { return await Promise.resolve("ra"); }
  async function returnsPromise() { return Promise.resolve("rp"); }
  returnsAwaited().then((v) => mark(v));
  returnsPromise().then((v) => mark(v));
  async function loop(n) { let s = 0; for (let i = 0; i < n; i++) { s += await i; mark("loop " + i); } return s; }
  loop(3).then((v) => mark("loop sum " + v));
  async function thrower() { await null; throw new Error("late throw"); }
  thrower().catch((e) => mark("caught " + e.message));
  async function nested() {
    try {
      await thrower();
    } catch (e) {
      mark("nested caught " + e.message);
      return "recovered";
    } finally {
      mark("nested finally");
    }
  }
  nested().then((v) => mark("nested " + v));
  setTimeout(() => log("a1 " + order.join(",")), 5);
}

function part2() {
  const order = [];
  const mark = (s) => order.push(s);
  async function* agen() {
    mark("agen start");
    yield 1;
    mark("agen after 1");
    yield Promise.resolve(2);
    mark("agen after 2");
    const x = yield 3;
    mark("agen got " + x);
    return 4;
  }
  (async () => {
    for await (const v of agen()) mark("for await " + v);
    mark("for await done");
  })();
  async function* src() { for (let i = 0; i < 3; i++) { await null; yield i; } }
  (async () => {
    const it = src();
    const all = await Promise.all([it.next(), it.next(), it.next(), it.next()]);
    mark("queued nexts " + all.map((r) => r.done ? "done" : r.value).join("/"));
  })();
  (async () => {
    for await (const v of [Promise.resolve("s1"), "s2", Promise.resolve("s3")]) mark("sync iter " + v);
  })();
  Promise.resolve().then(() => mark("p1")).then(() => mark("p2")).then(() => mark("p3")).then(() => mark("p4"));
  setTimeout(() => log("a2 " + order.join(",")), 5);
}

function part3() {
  const order = [];
  const mark = (s) => order.push(s);
  let chain = Promise.resolve(0);
  for (let i = 0; i < 2000; i++) chain = chain.then((v) => v + (i & 3));
  chain.then((v) => mark("chain " + v));
  let rchain = Promise.reject(new Error("start"));
  for (let i = 0; i < 100; i++) rchain = rchain.then(() => mark("never"));
  rchain.catch((e) => mark("rchain " + e.message));
  let mixed = Promise.resolve(1);
  for (let i = 0; i < 50; i++) mixed = mixed.then((v) => (i % 2 ? Promise.resolve(v + 1) : v + 1));
  mixed.then((v) => mark("mixed " + v));
  const fan = Promise.resolve("fan");
  let c = 0;
  for (let i = 0; i < 100; i++) fan.then(() => c++);
  fan.then(() => mark("fan count " + c));
  async function many() {
    let s = 0;
    const p = Promise.resolve(2);
    for (let i = 0; i < 1000; i++) s += await p;
    for (let i = 0; i < 1000; i++) s += await i;
    return s;
  }
  many().then((v) => mark("many " + v));
  setTimeout(() => log("a3 " + order.join(",")), 10);
}

function part4() {
  const order = [];
  const mark = (s) => order.push(s);
  const p = new Promise((resolve) => {
    resolve(Promise.resolve("inner"));
    mark("resolved with native");
  });
  p.then((v) => mark("outer " + v));
  Promise.resolve().then(() => mark("q1")).then(() => mark("q2")).then(() => mark("q3"));
  async function awaitsThenable() {
    const v = await { then(r) { mark("thenable then called"); r("tv"); } };
    mark("awaited thenable " + v);
  }
  awaitsThenable();
  async function awaitsSettledReject() {
    const r = Promise.reject(new Error("sr"));
    try { await r; } catch (e) { mark("await rejected " + e.message); }
  }
  awaitsSettledReject();
  const unhandledLater = Promise.reject(new Error("handled later"));
  Promise.resolve().then(() => unhandledLater.catch((e) => mark("late handle " + e.message)));
  setTimeout(() => log("a4 " + order.join(",")), 5);
}

const parts = [part1, part2, part3, part4];
let k = 0;
function next() {
  if (k >= parts.length) {
    setTimeout(() => console.log(out.join("\n")), 20);
    return;
  }
  parts[k++]();
  setTimeout(next, 30);
}
next();
