const out = [];
const log = (s) => out.push(String(s));
const fmt = (v) => JSON.stringify(v);

function part1() {
  log("c1 start");
  const order = [];
  let p = Promise.resolve();
  for (let i = 1; i <= 8; i++) p = p.then(() => order.push("t" + i));
  const thenable = { then(r) { order.push("thenable.then"); r("T"); } };
  Promise.all([1, Promise.resolve(2), thenable, new Promise((r) => setTimeout(() => r(4), 1))]).then((v) => order.push("all " + fmt(v)));
  Promise.all([Promise.resolve(1), Promise.resolve(2)]).then((v) => order.push("all2 " + fmt(v)));
  Promise.all([Promise.resolve(1), Promise.reject(new Error("e1")), Promise.reject(new Error("e2"))]).catch((e) => order.push("all rejects " + e.message));
  Promise.allSettled([1, Promise.reject(new Error("bad")), Promise.resolve(3)]).then((v) => order.push("allSettled " + fmt(v.map((x) => x.status + ":" + (x.value ?? x.reason.message)))));
  Promise.race([Promise.resolve("first"), Promise.resolve("second")]).then((v) => order.push("race " + v));
  Promise.race([new Promise(() => {}), Promise.reject(new Error("race rej"))]).catch((e) => order.push("race rejects " + e.message));
  Promise.any([Promise.reject(new Error("a")), Promise.resolve("any ok"), Promise.resolve("later")]).then((v) => order.push("any " + v));
  Promise.any([Promise.reject(new Error("a")), Promise.reject(new Error("b"))]).catch((e) => order.push("any agg " + e.constructor.name + " " + e.errors.map((x) => x.message).join("/")));
  Promise.all([]).then((v) => order.push("all empty " + fmt(v)));
  Promise.all(new Set([Promise.resolve("s1"), "s2"])).then((v) => order.push("all set " + fmt(v)));
  function* gen() { yield 1; yield Promise.resolve(2); yield 3; }
  Promise.all(gen()).then((v) => order.push("all gen " + fmt(v)));
  Promise.all("ab").then((v) => order.push("all string " + fmt(v)));
  Promise.all(5).catch((e) => order.push("all non-iterable " + e.constructor.name));
  Promise.all([1, 2]).then((v) => { v.push(3); order.push("all fresh array " + fmt(v)); });
  const arr = [Promise.resolve("x")];
  arr.extra = 1;
  Promise.all(arr).then((v) => order.push("all array with prop " + fmt(v)));
  const holes = [, Promise.resolve("h")];
  Promise.all(holes).then((v) => order.push("all holes " + fmt(v)));
  setTimeout(() => log("c1 order " + order.join(" | ")), 10);
  log("c1 sync end");
}

function part2() {
  log("c2 start");
  const order = [];
  const ps = [];
  for (let i = 0; i < 5; i++) ps.push(new Promise((r) => setTimeout(() => r(i), 5 - i)));
  Promise.all(ps).then((v) => order.push("timed all " + fmt(v)));
  Promise.race(ps).then((v) => order.push("timed race " + v));
  Promise.any(ps).then((v) => order.push("timed any " + v));
  const resolvers = [];
  const manual = [0, 1, 2].map(() => new Promise((r, j) => resolvers.push([r, j])));
  Promise.all(manual).then((v) => order.push("manual all " + fmt(v)), (e) => order.push("manual all rejected " + e));
  Promise.allSettled(manual).then((v) => order.push("manual allSettled " + fmt(v)));
  resolvers[2][0]("c");
  resolvers[0][0]("a");
  resolvers[1][1]("b-err");
  resolvers[1][0]("b-late");
  const it = {
    [Symbol.iterator]() {
      let i = 0;
      return {
        next() { i++; if (i === 3) throw new Error("iter boom"); return { value: i, done: false }; },
        return() { order.push("return called"); return {}; },
      };
    },
  };
  Promise.all(it).catch((e) => order.push("iter throw " + e.message));
  const closing = {
    [Symbol.iterator]() {
      let i = 0;
      return {
        next() { i++; return { value: i, done: i > 5 }; },
        return() { order.push("closing return"); return {}; },
      };
    },
  };
  class ThrowingThen extends Promise {
    static resolve(v) { return { get then() { throw new Error("then getter " + v); } }; }
  }
  ThrowingThen.all(closing).catch((e) => order.push("closing " + e.message));
  const adopted = [{ get then() { throw new Error("adopt getter"); } }];
  Promise.all(adopted).catch((e) => order.push("adopted getter " + e.message));
  class Weird {
    constructor(exec) { exec((v) => order.push("weird resolve " + fmt(v)), (e) => order.push("weird reject " + e)); }
    static resolve(v) { return { then(a, b) { order.push("weird then"); a(v * 10); } }; }
  }
  Promise.all.call(Weird, [1, 2]);
  Promise.race.call(Weird, [7]);
  Promise.allSettled.call(Weird, [3]);
  Promise.any.call(Weird, [4]);
  const p = Promise.resolve(1);
  p.then = function (a, b) { order.push("own then on element"); return Promise.prototype.then.call(this, a, b); };
  Promise.all([p, 2]).then((v) => order.push("own then all " + fmt(v)));
  setTimeout(() => log("c2 order " + order.join(" | ")), 20);
  log("c2 sync end");
}

function part3() {
  log("c3 start");
  const order = [];
  const r1 = Promise.reject(new Error("one"));
  const r2 = Promise.reject(new Error("two"));
  Promise.all([r1, r2]).catch((e) => order.push("all first rejection " + e.message));
  Promise.allSettled([r1, r2]).then((v) => order.push("settled both " + v.map((x) => x.reason.message).join(",")));
  Promise.race([r2, r1]).catch((e) => order.push("race first " + e.message));
  Promise.any([r1, Promise.resolve("ok")]).then((v) => order.push("any skips " + v));
  const big = [];
  for (let i = 0; i < 1000; i++) big.push(i % 3 === 0 ? Promise.resolve(i) : i);
  Promise.all(big).then((v) => order.push("big sum " + v.reduce((a, b) => a + b, 0)));
  Promise.allSettled(big).then((v) => order.push("big settled " + v.filter((x) => x.status === "fulfilled").length));
  Promise.resolve().then(() => order.push("m1")).then(() => order.push("m2")).then(() => order.push("m3"));
  const rp = Promise.reject(new Error("rejected static"));
  rp.catch((e) => order.push("Promise.reject " + e.message));
  const already = Promise.resolve("same");
  order.push("Promise.resolve identity " + (Promise.resolve(already) === already));
  setTimeout(() => log("c3 order " + order.join(" | ")), 5);
  log("c3 sync end");
}

const parts = [part1, part2, part3];
let k = 0;
function next() {
  if (k >= parts.length) {
    console.log(out.join("\n"));
    return;
  }
  parts[k++]();
  setTimeout(next, 40);
}
next();
