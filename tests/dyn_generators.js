function* count(n) {
  for (let i = 0; i < n; i++) yield i;
  return "done";
}
const g = count(3);
console.log(JSON.stringify([g.next(), g.next(), g.next(), g.next(), g.next()]));
console.log([...count(5)].join(","));

function* echo() {
  let x = yield "first";
  while (true) {
    x = yield "got " + x;
    if (x === "stop") return "stopped";
  }
}
const e = echo();
console.log(e.next("ignored").value, e.next(1).value, e.next("two").value, JSON.stringify(e.next("stop")), JSON.stringify(e.next()));

function* withFinally(log) {
  try {
    log.push("start");
    yield 1;
    log.push("after1");
    yield 2;
    log.push("after2");
  } finally {
    log.push("finally");
  }
  log.push("end");
}
{
  const log = [];
  const it = withFinally(log);
  console.log(JSON.stringify(it.next()), JSON.stringify(it.return(42)), JSON.stringify(it.next()), log.join(","));
}
{
  const log = [];
  const it = withFinally(log);
  it.next();
  it.next();
  try { it.throw(new Error("injected")); } catch (err) { log.push("caught " + err.message); }
  console.log(log.join(","), JSON.stringify(it.next()));
}
{
  const log = [];
  const it = withFinally(log);
  console.log(JSON.stringify(it.return(7)), log.join(","), JSON.stringify(it.next()));
}
{
  const log = [];
  for (const v of withFinally(log)) {
    if (v === 1) break;
  }
  console.log("break:", log.join(","));
}

function* finallyYields() {
  try {
    yield "a";
  } finally {
    yield "cleanup";
    console.log("after cleanup yield");
  }
}
{
  const it = finallyYields();
  console.log(JSON.stringify(it.next()), JSON.stringify(it.return("r")), JSON.stringify(it.next()), JSON.stringify(it.next()));
}

function* finallyOverrides() {
  try {
    yield 1;
  } finally {
    return "override";
  }
}
{
  const it = finallyOverrides();
  it.next();
  console.log(JSON.stringify(it.return("orig")));
}

function* catches() {
  while (true) {
    try {
      yield "waiting";
    } catch (err) {
      console.log("generator caught", err);
    }
  }
}
{
  const it = catches();
  it.next();
  console.log(JSON.stringify(it.throw("E1")), JSON.stringify(it.throw("E2")), JSON.stringify(it.return("bye")), JSON.stringify(it.next()));
}

function* catchReturnSkip() {
  try {
    try {
      yield 1;
    } catch (e) {
      console.log("must not catch return");
    } finally {
      console.log("inner finally");
    }
  } finally {
    console.log("outer finally");
  }
}
{
  const it = catchReturnSkip();
  it.next();
  console.log(JSON.stringify(it.return(9)));
}

function* thrower() {
  yield 1;
  throw new TypeError("gen boom");
}
{
  const it = thrower();
  it.next();
  try { it.next(); } catch (err) { console.log(err.name, err.message); }
  console.log(JSON.stringify(it.next()));
}

function* running() {
  try { it2.next(); } catch (err) { console.log(err.constructor.name, err.message); }
  yield 1;
}
const it2 = running();
it2.next();

function* argsGen(a, b = a * 2, ...rest) {
  yield a;
  yield b;
  yield rest.length;
  yield arguments.length;
}
console.log([...argsGen(1)].join(","), [...argsGen(1, 5, 6, 7)].join(","));

function* defaultThrows(a = (() => { throw new Error("param init"); })()) {
  yield a;
}
try { defaultThrows(); } catch (err) { console.log("eager:", err.message); }

class Tree {
  constructor(v, l, r) { this.v = v; this.l = l; this.r = r; }
  *[Symbol.iterator]() {
    if (this.l) yield* this.l;
    yield this.v;
    if (this.r) yield* this.r;
  }
}
const t = new Tree(4, new Tree(2, new Tree(1), new Tree(3)), new Tree(6, new Tree(5)));
console.log([...t].join(","));

function* delegateInner() {
  const r = yield "i1";
  console.log("inner got", r);
  try {
    yield "i2";
  } finally {
    console.log("inner finally");
  }
  return "inner-ret";
}
function* delegateOuter() {
  const v = yield* delegateInner();
  console.log("delegate returned", v);
  yield "o1";
}
{
  const it = delegateOuter();
  console.log(it.next().value, it.next("sent").value, it.next().value, JSON.stringify(it.next()));
  const it3 = delegateOuter();
  it3.next();
  it3.next();
  console.log(JSON.stringify(it3.return("early")));
}

function* closures() {
  const fns = [];
  for (let i = 0; i < 3; i++) {
    fns.push(() => i);
    yield i;
  }
  yield fns.map((f) => f()).join("");
}
console.log([...closures()].join(","));

function* infinite() {
  let a = 0, b = 1;
  for (;;) {
    yield a;
    [a, b] = [b, a + b];
  }
}
function takeN(it, n) {
  const out = [];
  for (const v of it) {
    if (out.length >= n) break;
    out.push(v);
  }
  return out;
}
console.log(takeN(infinite(), 15).join(","));

const obj = {
  base: 10,
  *gen(n) {
    for (let i = 0; i < n; i++) yield this.base + i;
  },
};
console.log([...obj.gen(3)].join(","));

function* manyLocals(n) {
  let s = 0, str = "", arr = [], o = { k: 1 };
  for (let i = 0; i < n; i++) {
    s += i * 0.5;
    str += String.fromCharCode(97 + (i % 26));
    arr.push(i);
    o.k += i;
    yield s;
  }
  yield [s, str, arr.length, o.k].join("|");
}
let last;
for (const v of manyLocals(30)) last = v;
console.log(last);

let tot = 0;
for (let r = 0; r < 300; r++) {
  for (const v of count(100)) tot += v;
}
console.log(tot);

const gproto = Object.getPrototypeOf(count);
console.log(typeof gproto, Object.prototype.toString.call(count(1)), count(1)[Symbol.iterator]() !== undefined);
console.log(count.prototype === Object.getPrototypeOf(count(1)));

function* genThis() { yield this === undefined ? "undef" : typeof this; }
console.log(genThis().next().value, genThis.call({}).next().value);

function* nestedTry() {
  for (let i = 0; i < 3; i++) {
    try {
      try {
        if (i === 1) throw new Error("x" + i);
        yield "try" + i;
      } finally {
        yield "fin" + i;
      }
    } catch (err) {
      yield "caught " + err.message;
    }
  }
}
console.log([...nestedTry()].join(","));

function plainClosures() {
  const fns = [];
  for (let i = 0; i < 3; i++) fns.push(() => i);
  return fns.map((f) => f()).join("");
}
console.log(plainClosures());

function* usesArguments() {
  yield arguments.length;
  yield arguments[0];
}
console.log([...usesArguments(7, 8)].join(","));

function* loopFinally(n) {
  for (let i = 0; i < n; i++) {
    try {
      if (i === 2) continue;
      yield i;
      if (i === 4) return "early";
    } finally {
      yield "f" + i;
    }
  }
}
console.log(JSON.stringify([...loopFinally(6)]));
{
  const it = loopFinally(6);
  it.next();
  console.log(JSON.stringify(it.return("R")), JSON.stringify(it.next()), JSON.stringify(it.next()));
}

function* scoped() {
  let a = 1;
  {
    let b = a + 1;
    const f = () => a + b;
    yield f();
    b += 10;
    yield f();
  }
  a += 100;
  yield a;
}
console.log([...scoped()].join(","));

const gens = [];
for (let k = 0; k < 50; k++) gens.push(count(k % 7));
let acc = 0;
for (let round = 0; round < 8; round++) {
  for (const g of gens) {
    const r = g.next();
    if (!r.done) acc += r.value;
  }
}
console.log(acc);

function* throwInside() {
  try {
    yield 1;
  } catch (e) {
    yield "c:" + e;
    throw new Error("rethrow " + e);
  }
}
{
  const it = throwInside();
  it.next();
  console.log(JSON.stringify(it.throw("x")));
  try { it.next(); } catch (e) { console.log(e.message); }
  console.log(JSON.stringify(it.next()));
}

function* typedAcross(n) {
  let a = 0.5, b = 1, c = 0;
  for (let i = 0; i < n; i++) {
    a = a * 1.5 + i;
    b = (b * 3 + i) % 1000;
    const got = yield a + b;
    c += typeof got === "number" ? got : 1;
    if (i % 7 === 3) {
      try { yield -a; } finally { c += 0.25; }
    }
  }
  return a + b + c;
}
{
  const out = [];
  for (let r = 0; r < 3; r++) {
    const it = typedAcross(40);
    let s = it.next();
    let k = 0;
    while (!s.done) { out.push(s.value); s = it.next(k++ % 3 === 0 ? k : undefined); }
    out.push("ret", s.value);
  }
  console.log(out.length, out.slice(0, 12).join(), out.slice(-4).join());
}
async function typedAwait(n) {
  let x = 1.25, y = 0;
  for (let i = 0; i < n; i++) {
    x = x * 1.01 + (await i);
    y += await (i * 0.5);
  }
  return [x, y];
}
typedAwait(200).then((r) => console.log("typedAwait", r[0].toFixed(6), r[1]));

function* specSums(arr, rounds) {
  let s = 0;
  for (let r = 0; r < rounds; r++) {
    for (let i = 0; i < arr.length; i++) {
      s += arr[i] * 2;
      if ((i & 7) === 0) yield s;
    }
  }
  return s;
}
async function specAsync(arr, rounds) {
  let s = 0;
  for (let r = 0; r < rounds; r++) {
    for (let i = 0; i < arr.length; i++) {
      s += arr[i] * 2;
      if ((i & 7) === 0) s = await s;
    }
  }
  return s;
}
{
  const nums = [];
  for (let i = 0; i < 64; i++) nums.push(i % 13);
  const mixed = nums.slice();
  mixed[37] = "4";
  mixed[50] = { valueOf() { return 1.5; } };
  const outs = [];
  for (let k = 0; k < 30; k++) {
    let lastv;
    for (const v of specSums(k % 10 === 9 ? mixed : nums, 3)) lastv = v;
    outs.push(lastv);
  }
  const it = specSums(nums, 2);
  it.next();
  it.next();
  const early = specSums(mixed, 1);
  const seen = [];
  for (let s = early.next(); !s.done; s = early.next()) seen.push(s.value);
  console.log(outs.join(","), JSON.stringify(it.next()), seen.join(","));
  Promise.all([specAsync(nums, 3), specAsync(mixed, 2), specAsync(nums, 1)]).then((r) => console.log("specAsync", r.join(",")));
}
