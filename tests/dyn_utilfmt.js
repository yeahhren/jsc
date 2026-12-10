"use strict";
const util = require("node:util");

function show(label, f) {
  let r;
  try {
    r = f();
  } catch (e) {
    r = "throws " + e.name + " " + (e.code || "") + " " + e.message;
  }
  console.log(label, JSON.stringify(r));
}

class Custom {
  toString() { return "custom!"; }
}
class Plain {
  constructor() { this.x = 1; }
}
function fakeErr(msg, stack) {
  return Object.defineProperty(new Error(msg), "stack", { value: stack, writable: true, configurable: true, enumerable: false });
}
const prim = { [Symbol.toPrimitive]() { return "prim"; } };
const sym = Symbol("desc");
const circ = { a: 1 };
circ.self = circ;
const fmts = ["%s", "%d", "%i", "%f", "%j", "%o", "%O", "%c", "%%", "%x", "%", "a%", "%s%s", "%s:%d:%i:%f", "%%s %s", "100%"];
const vals = [
  "str", "", 42, -0, 0, 3.7, -3.7, 1e21, 1e-7, NaN, Infinity, -Infinity, 10n, -5n, true, false, null, undefined, sym,
  "0x1f", "12px", " 7 ", "1e3", {}, { a: 1, b: "x" }, [1, 2, [3, [4]]], [], new Custom(), new Plain(), prim,
  function named() {}, () => 1, new Date(0), fakeErr("boom", "Error: boom\n    at fake (f.js:1:1)"), /re/g, new Map([[1, 2]]), new Set([1]), circ,
  Object.create(null), [undefined, null], { toString: 5 }, new Number(4), new String("s"), Buffer.from("ab"), new Uint8Array(2),
];
for (const f of fmts) {
  for (const v of vals) {
    if (typeof v === "function" && f.includes("%s")) continue;
    if (v instanceof Error && f === "%o") continue;
    let label = typeof v === "symbol" ? "sym" : typeof v === "function" ? "fn" : typeof v === "bigint" ? v + "n" : (() => { try { return JSON.stringify(v); } catch { return "circ"; } })();
    show(f + " " + label, () => util.format(f, v));
  }
}
show("none", () => util.format());
show("single", () => util.format("hello %s"));
show("single obj", () => util.format({ a: 1 }));
show("multi", () => util.format("a", "b", 1, { c: 2 }, [3], null, undefined));
show("extra", () => util.format("%s", "a", "b", 3, { x: [1] }));
show("missing", () => util.format("%s %s %d", "a"));
show("first num", () => util.format(1, 2, "x"));
show("first obj then fmt", () => util.format({}, "%s", 1));
show("pct after args", () => util.format("%s %% %s %%", "a"));
show("pct no args", () => util.format("%% %s"));
show("pct only", () => util.format("%%", 1));
show("adjacent", () => util.format("%s%d%i", "a", 1, 2));
show("c consumes", () => util.format("%c%s", "color: red", "x"));
show("j undefined", () => util.format("%j", undefined));
show("j fn", () => util.format("%j", () => 1));
show("j toJSON", () => util.format("%j", { toJSON() { return "tj"; } }));
show("j bigint", () => util.format("%j", 1n));
show("j throws", () => util.format("%j", { toJSON() { throw new Error("tj"); } }));
show("d valueOf", () => util.format("%d", { valueOf() { return 7; } }));
show("d valueOf throws", () => util.format("%d", { valueOf() { throw new Error("vo"); } }));
show("i str", () => util.format("%i", "42.9abc"));
show("f str", () => util.format("%f", "3.25xyz"));
show("s toString throws", () => util.format("%s", { toString() { throw new Error("ts"); } }));
show("unicode", () => util.format("héllo %s ✓", "wörld 日本"));
show("lone surrogate", () => util.format("%s", "\uD800"));
show("long", () => util.format("%s".repeat(50), ...Array.from({ length: 60 }, (_, i) => i)));
show("formatWithOptions", () => util.formatWithOptions({ colors: false }, "%s=%d", "a", 1));
show("formatWithOptions bad", () => util.formatWithOptions(1, "a"));
show("format length", () => util.format.length + " " + util.format.name);

const ins = [
  "str", "it's", "a\"b'c", "a'b\"c`d", "tab\tnl\nesc\x1b", 42, -0, 1.5, 10n, true, null, undefined, sym,
  {}, { a: 1, b: "two", c: [1, 2, 3], d: { e: null, f: true } }, [1, 2, 3], [, 1], new Array(5), { "a-b": 1, 2: 3, [Symbol("k")]: 4 },
  { a: { b: { c: { d: { e: 1 } } } } }, Array.from({ length: 120 }, (_, i) => i), Array.from({ length: 30 }, (_, i) => "item" + i),
  new Map([["k", { v: 1 }]]), new Set(["a", 1]), new Date(86400000), fakeErr("bad", "Error: bad\n    at fake (f.js:2:2)"), /x/gi, function foo() {}, class Bar {}, () => {},
  circ, Object.create(null), new Plain(), new Custom(), Buffer.from("hi"), new Uint8Array([1, 2]), new Float64Array(2), new ArrayBuffer(3),
  Promise.resolve(4), new Boolean(false), new Number(-0), new String("boxed"), Object.assign(Object.create(null), { x: 1 }),
  { long: "x".repeat(100) }, ["a".repeat(30), "b".repeat(30), "c".repeat(30)], { f() {}, get g() { return 1; }, set h(v) {} },
];
for (const v of ins) {
  let label = typeof v === "symbol" ? "sym" : typeof v === "function" ? "fn" : typeof v === "bigint" ? v + "n" : (() => { try { return JSON.stringify(v); } catch { return "circ"; } })();
  show("inspect " + (label || "").slice(0, 40), () => util.inspect(v));
}
show("inspect depth 0", () => util.inspect({ a: { b: 1 } }, { depth: 0 }));
show("inspect depth null", () => util.inspect({ a: { b: { c: { d: {} } } } }, { depth: null }));
show("inspect breakLength", () => util.inspect({ a: 1, b: 2 }, { breakLength: 3 }));
show("inspect legacy", () => util.inspect({ a: { b: { c: { d: 1 } } } }, false, 0));
show("inspect custom", () => util.inspect({ [util.inspect.custom]() { return "CUSTOM"; } }));
show("inspect custom obj", () => util.inspect({ [util.inspect.custom]() { return { z: 1 }; } }));
