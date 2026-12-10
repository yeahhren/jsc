const out = [];
const log = (s) => out.push(String(s));

class MyPromise extends Promise {
  constructor(exec) {
    log("MyPromise ctor");
    super(exec);
    this.tag = "mine";
  }
}

class NoSpecies extends Promise {
  static get [Symbol.species]() {
    log("species getter");
    return Promise;
  }
}

function part1() {
  log("p1 start");
  const m = MyPromise.resolve(1);
  log("instanceof " + (m instanceof MyPromise) + " tag " + m.tag);
  const t = m.then((v) => { log("sub then " + v); return v + 1; });
  log("then result is MyPromise " + (t instanceof MyPromise));
  t.then((v) => log("chained " + v));
  const same = Promise.resolve(m);
  log("Promise.resolve(sub) same " + (same === m));
  const same2 = MyPromise.resolve(m);
  log("MyPromise.resolve(sub) same " + (same2 === m));
  const n = new NoSpecies((r) => r(5));
  const nt = n.then((v) => log("nospecies then " + v));
  log("nospecies then is Promise " + (nt.constructor === Promise) + " " + (nt instanceof NoSpecies));
  const all = MyPromise.all([1, Promise.resolve(2), m]);
  log("all is MyPromise " + (all instanceof MyPromise));
  all.then((v) => log("sub all " + v));
  const race = MyPromise.race([new Promise((r) => setTimeout(() => r("slow"), 5)), 3]);
  race.then((v) => log("sub race " + v));
  (async () => {
    const v = await m;
    log("await subclass " + v);
    const w = await new MyPromise((r) => r(9));
    log("await new subclass " + w);
  })();
  log("p1 sync end");
}

function part2() {
  log("p2 start");
  const p = Promise.resolve(10);
  p.constructor = MyPromise;
  const q = p.then((v) => log("own ctor then " + v));
  log("own ctor then is MyPromise " + (q instanceof MyPromise));
  (async () => {
    const v = await p;
    log("await with own ctor " + v);
  })();
  const r = Promise.resolve(11);
  Object.defineProperty(r, "constructor", { get() { log("ctor getter"); return Promise; } });
  r.then((v) => log("ctor getter then " + v));
  (async () => {
    const v = await r;
    log("await ctor getter " + v);
  })();
  const s = Promise.resolve(12);
  s.constructor = { [Symbol.species]: undefined };
  s.then((v) => log("species undefined " + v));
  const u = Promise.resolve(13);
  u.constructor = undefined;
  u.then((v) => log("ctor undefined " + v));
  try {
    const w = Promise.resolve(14);
    w.constructor = 5;
    w.then(() => {});
  } catch (e) {
    log("ctor not object " + e.constructor.name);
  }
  try {
    const w = Promise.resolve(15);
    w.constructor = { [Symbol.species]: function () {} };
    w.then(() => {});
  } catch (e) {
    log("bad species " + e.constructor.name);
  }
  log("p2 sync end");
}

function part3() {
  log("p3 start");
  const origThen = Promise.prototype.then;
  let thenCalls = 0;
  Promise.prototype.then = function (a, b) {
    thenCalls++;
    return origThen.call(this, a, b);
  };
  const base = thenCalls;
  (async () => {
    await Promise.resolve(1);
    log("await does not call patched then " + (thenCalls - base));
  })();
  async function ret() { return Promise.resolve(2); }
  ret().then((v) => log("return native calls then " + v + " " + (thenCalls - base > 0)));
  Promise.all([Promise.resolve(3), 4]).then((v) => log("all with patched then " + v + " " + (thenCalls - base)));
  setTimeout(() => {
    Promise.prototype.then = origThen;
    const origResolve = Promise.resolve;
    let resolveCalls = 0;
    Promise.resolve = function (x) {
      resolveCalls++;
      return origResolve.call(this, x);
    };
    Promise.all([1, 2, 3]).then((v) => {
      log("all with patched resolve " + v + " " + resolveCalls);
      Promise.resolve = origResolve;
    });
    Promise.race([]).then(() => log("never"));
    Promise.all([]).then((v) => log("all empty " + v.length));
    Promise.allSettled([]).then((v) => log("allSettled empty " + v.length));
    Promise.any([]).catch((e) => log("any empty " + e.constructor.name + " " + e.errors.length));
  }, 0);
  log("p3 sync end");
}

function part4() {
  log("p4 start");
  const origSpecies = Object.getOwnPropertyDescriptor(Promise, Symbol.species);
  Object.defineProperty(Promise, Symbol.species, { get() { log("patched species"); return MyPromise; }, configurable: true });
  const t = Promise.resolve(1).then((v) => v);
  log("patched species then is MyPromise " + (t instanceof MyPromise));
  Object.defineProperty(Promise, Symbol.species, origSpecies);
  const t2 = Promise.resolve(1).then((v) => v);
  log("restored species then is MyPromise " + (t2 instanceof MyPromise));
  const origCtor = Promise.prototype.constructor;
  Promise.prototype.constructor = MyPromise;
  (async () => {
    const v = await Promise.resolve(7);
    log("await with patched proto ctor " + v);
  })().then(() => {
    Promise.prototype.constructor = origCtor;
    log("restored ctor");
  });
  const wr = Promise.withResolvers();
  log("withResolvers " + typeof wr.resolve + " " + typeof wr.reject + " " + (wr.promise instanceof Promise));
  wr.promise.then((v) => log("withResolvers resolved " + v));
  wr.resolve("w");
  wr.resolve("w2");
  wr.reject("x");
  const sub = MyPromise.withResolvers();
  log("sub withResolvers " + (sub.promise instanceof MyPromise));
  sub.reject("sr");
  sub.promise.catch((e) => log("sub withResolvers rejected " + e));
  log("resolve fn length " + wr.resolve.length + " name '" + wr.resolve.name + "'");
  log("p4 sync end");
}

function part5() {
  log("p5 start");
  const order = [];
  const thenable = { then(f) { order.push("thenable then"); f("tv"); } };
  const p1 = Promise.resolve(thenable);
  const p2 = Promise.resolve(Promise.resolve("pv"));
  const p3 = new Promise((r) => r(Promise.resolve("rv")));
  p1.then((v) => order.push("p1 " + v));
  p2.then((v) => order.push("p2 " + v));
  p3.then((v) => order.push("p3 " + v));
  Promise.resolve().then(() => order.push("x1")).then(() => order.push("x2")).then(() => order.push("x3")).then(() => order.push("x4"));
  const rejected = Promise.reject(new Error("r"));
  const adoptRejected = new Promise((r) => r(rejected));
  adoptRejected.catch((e) => order.push("adopted rejection " + e.message));
  rejected.catch(() => order.push("direct catch"));
  const fin = Promise.resolve("f").finally(() => { order.push("finally cb"); return Promise.resolve("ignored"); });
  fin.then((v) => order.push("after finally " + v));
  const finRej = Promise.reject(new Error("fr")).finally(() => order.push("finally on reject"));
  finRej.catch((e) => order.push("finally passes rejection " + e.message));
  const finThrow = Promise.resolve(1).finally(() => { throw new Error("ft"); });
  finThrow.catch((e) => order.push("finally throw " + e.message));
  setTimeout(() => log("p5 order " + order.join(",")), 5);
  log("p5 sync end");
}

const parts = [part1, part2, part3, part4, part5];
let k = 0;
function next() {
  if (k >= parts.length) {
    console.log(out.join("\n"));
    return;
  }
  parts[k++]();
  setTimeout(next, 30);
}
next();
