const log = [];
const p = (...a) => log.push(a.join(" "));

async function* counter(n) {
  for (let i = 0; i < n; i++) {
    p("yield", i);
    yield i;
  }
  return "end";
}

async function* withAwait(n) {
  let acc = 0.5;
  for (let i = 0; i < n; i++) {
    acc = acc * 1.5 + (await Promise.resolve(i));
    yield acc;
  }
}

async function* thrower() {
  try {
    yield 1;
    yield 2;
  } finally {
    p("thrower finally");
  }
}

async function* catcher() {
  while (true) {
    try {
      yield "waiting";
    } catch (e) {
      p("caught", e);
      yield "after " + e;
    }
  }
}

async function* awaitsRejected() {
  try {
    await Promise.reject(new Error("boom"));
  } catch (e) {
    yield "rescued " + e.message;
  }
  yield await new Promise((r) => setTimeout(() => r("late"), 1));
}

function syncIterable(n) {
  return {
    [Symbol.iterator]() {
      let i = 0;
      return {
        next() { return i < n ? { value: Promise.resolve(i++ * 10), done: false } : { value: undefined, done: true }; },
        return() { p("sync return"); return { done: true }; },
      };
    },
  };
}

function customAsync(n) {
  return {
    [Symbol.asyncIterator]() {
      let i = 0;
      return {
        next() { p("custom next", i); return Promise.resolve(i < n ? { value: i++, done: false } : { done: true }); },
        return() { p("custom return"); return Promise.resolve({ done: true }); },
      };
    },
  };
}

async function sumAll(src) {
  let s = 0;
  for await (const v of src) s += v;
  return s;
}

async function* pipeMap(src, f) {
  for await (const v of src) yield f(v);
}

async function* pipeFilter(src, f) {
  for await (const v of src) if (f(v)) yield v;
}

async function main() {
  const order = [];
  const g = counter(3);
  const a = g.next(), b = g.next(), c = g.next(), d = g.next(), e = g.next();
  a.then((r) => order.push("a" + JSON.stringify(r)));
  b.then((r) => order.push("b" + JSON.stringify(r)));
  c.then((r) => order.push("c" + JSON.stringify(r)));
  d.then((r) => order.push("d" + JSON.stringify(r)));
  e.then((r) => order.push("e" + JSON.stringify(r)));
  await Promise.all([a, b, c, d, e]);
  p("order", order.join(","));

  const vals = [];
  for await (const v of withAwait(6)) vals.push(v);
  p("withAwait", vals.join(","));

  const t = thrower();
  p("t1", JSON.stringify(await t.next()));
  p("t2", JSON.stringify(await t.return("R")));
  p("t3", JSON.stringify(await t.next()));

  const c2 = catcher();
  await c2.next();
  p("c1", JSON.stringify(await c2.throw("x")));
  p("c2", JSON.stringify(await c2.next()));
  p("c3", JSON.stringify(await c2.return(7)));

  for await (const v of awaitsRejected()) p("ar", v);

  p("sync", await sumAll(syncIterable(4)));
  p("custom", await sumAll(customAsync(3)));
  for await (const v of customAsync(5)) {
    if (v === 2) break;
  }
  try {
    for await (const v of counter(5)) {
      if (v === 1) throw new Error("stop");
    }
  } catch (err) {
    p("stopped", err.message);
  }

  let total = 0;
  for (let r = 0; r < 200; r++) {
    total += await sumAll(pipeFilter(pipeMap(counter2(50), (x) => x * 3), (x) => x % 2 === 0));
  }
  p("pipe", total);

  const early = counter(2);
  p("early return", JSON.stringify(await early.return("x")), JSON.stringify(await early.next()));
  const unstarted = counter(2);
  try {
    await unstarted.throw(new Error("pre"));
  } catch (err) {
    p("pre-throw", err.message);
  }

  const lines = ["a=1", "b=2", "", "c=3", "bad", "d=4"];
  async function* readLines() {
    for (const l of lines) {
      await null;
      yield l;
    }
  }
  const out = {};
  for await (const l of readLines()) {
    if (!l) continue;
    const [k, v] = l.split("=");
    if (v === undefined) continue;
    out[k] = Number(v);
  }
  p("parsed", JSON.stringify(out));
}

async function* counter2(n) {
  for (let i = 0; i < n; i++) yield i;
}

const ticks = [];
Promise.resolve().then(() => ticks.push("t1")).then(() => ticks.push("t2")).then(() => ticks.push("t3"));
(async () => {
  for await (const v of counter2(3)) ticks.push("v" + v);
})();
setTimeout(() => console.log("ticks", ticks.join(",")), 5);

main().then(() => {
  for (const l of log) console.log(l);
});
