function summarize(err) {
  const out = [];
  for (const line of err.stack.split("\n").slice(1)) {
    const m = /^\s+at (?:(new )?([\w$]+) \()?.*stack\.js:(\d+):\d+\)?$/.exec(line);
    if (m && m[2]) out.push((m[1] || "") + m[2] + ":" + m[3]);
  }
  return out.join(" ");
}

function inner() {
  return new Error("boom");
}
function middle() {
  return inner();
}
function outer() {
  return middle();
}
const arrow = () => outer();
class Widget {
  constructor() {
    this.err = arrow();
  }
}
console.log(summarize(new Widget().err));

function readIt(o) {
  return o.value.deep;
}
try {
  readIt({});
} catch (e) {
  console.log(e.constructor.name, summarize(e));
}

Error.stackTraceLimit = 2;
function a() {
  return new Error("x");
}
function b() {
  return a();
}
function c() {
  return b();
}
console.log(c().stack.split("\n").length);
Error.stackTraceLimit = 10;

function Custom(msg) {
  this.message = msg;
  Error.captureStackTrace(this, Custom);
}
function makeCustom() {
  return new Custom("hi");
}
const custom = makeCustom();
console.log(custom.stack.split("\n")[0], summarize(custom));

function rec(n) {
  return n ? rec(n - 1) : new Error("deep");
}
console.log(summarize(rec(30)).split(" ").length);

class Failure extends Error {
  constructor(message) {
    super(message);
    this.name = "Failure";
  }
}
function fail() {
  throw new Failure("nope");
}
try {
  fail();
} catch (e) {
  console.log(e.stack.split("\n")[0], summarize(e));
}
