function names(e) {
  const out = [];
  for (const line of String(e.stack).split("\n").slice(1)) {
    const m = /at (?:new )?([A-Za-z_$][\w$]*)/.exec(line);
    if (m) out.push(m[1]);
    if (out.length === 2) break;
  }
  return out.join(">");
}

function inner(x) {
  if (x > 2998) throw new Error("boom " + x);
  return x + 1;
}
function outer(n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += inner(i);
  return s;
}
try {
  outer(3000);
} catch (e) {
  console.log(e.message, names(e));
}

function leaf(v) {
  if (v === 4000) null.f;
  return v;
}
function mid(v) {
  return leaf(v) * 2;
}
function top(n) {
  let s = 0;
  for (let i = 0; i <= n; i++) s += mid(i);
  return s;
}
try {
  top(5000);
} catch (e) {
  console.log(e instanceof TypeError, names(e));
}

function thrower(o) {
  if (o.bad) throw o;
  return o.v;
}
function loop(arr) {
  let s = 0, caught = 0;
  for (let i = 0; i < arr.length; i++) {
    try {
      s += thrower(arr[i]);
    } catch (x) {
      caught += x.v;
    }
  }
  return [s, caught];
}
const items = [];
for (let i = 0; i < 4000; i++) items.push({ bad: i % 1000 === 999, v: i });
console.log(loop(items).join(" "));

function cap() {
  const o = {};
  Error.captureStackTrace(o, cap);
  return o.stack.split("\n").length > 1;
}
function capLoop() {
  let k = 0;
  for (let i = 0; i < 3000; i++) if (cap()) k++;
  return k;
}
console.log("cap", capLoop());

function strictInner() {
  "use strict";
  return this === undefined ? "undef" : typeof this;
}
function sloppyCaller() {
  let r;
  for (let i = 0; i < 3000; i++) r = strictInner();
  return r;
}
console.log("strict-this", sloppyCaller());

function sloppyCallee() { return typeof this; }
function strictCaller() {
  "use strict";
  let r;
  for (let i = 0; i < 3000; i++) r = sloppyCallee();
  return r;
}
console.log("sloppy-this", strictCaller());

function strictWrite(o) {
  "use strict";
  o.frozen = 1;
  return o.frozen;
}
function sloppyLoop() {
  const f = Object.freeze({ frozen: 0 });
  let errs = 0;
  for (let i = 0; i < 3000; i++) {
    try { strictWrite(f); } catch (e) { errs++; }
  }
  return errs;
}
console.log("strict-write", sloppyLoop());

function nt() { return new.target === undefined; }
function ntLoop() {
  let k = 0;
  for (let i = 0; i < 3000; i++) if (nt()) k++;
  return k;
}
console.log("newtarget", ntLoop());
