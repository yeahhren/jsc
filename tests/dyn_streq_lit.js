function kind(b) {
  switch (b) {
    case "select": return 1;
    case "svg": return 2;
    case "": return 3;
    case "thead": case "tbody": case "tfoot": return 4;
    case "ünï": return 5;
    case "\u{1F600}": return 6;
  }
  return 0;
}

const inputs = ["select", "svg", "", "tbody", "tfoot", "ünï", "\u{1F600}", "div", "Select", "sel" + "ect", ["s", "v", "g"].join(""), 1, 0, null, undefined, true, false, {}, [], Symbol.iterator, 10n, NaN, -0, new String("svg")];
const out = [];
for (let r = 0; r < 400; r++) {
  for (const x of inputs) {
    if (r === 399) out.push(kind(x));
    else kind(x);
  }
}
console.log("switch", out.join(","));

function tof(a) {
  let s = "";
  if (typeof a === "string") s += "S";
  if (typeof a !== "number") s += "n";
  if (typeof a === "object") s += "O";
  if (typeof a === "function") s += "F";
  if (typeof a === "undefined") s += "U";
  if (typeof a === "boolean") s += "B";
  if (typeof a === "bigint") s += "I";
  if (typeof a === "symbol") s += "Y";
  return s;
}
const t = [];
for (let r = 0; r < 300; r++) {
  for (const x of [1, "a", null, undefined, {}, () => 1, true, 3n, Symbol("q"), NaN]) {
    const v = tof(x);
    if (r === 299) t.push(v);
  }
}
console.log("typeof", t.join(" "));

function eqs(x) {
  const local = x;
  const a = local === "abc";
  const b = local !== "abc";
  const c = x.toString() === "abc";
  const d = (x + "") !== "";
  return [a, b, c, d].map(Number).join("");
}
const e = [];
for (let r = 0; r < 500; r++) {
  for (const x of ["abc", "ab" + "c", "abd", 5, "", [1, 2], { toString() { return "abc"; } }]) {
    const v = eqs(x);
    if (r === 499) e.push(v);
  }
}
console.log("eqs", e.join(" "));

let hits = 0;
const words = "lorem ipsum dolor sit amet lorem lorem".split(" ");
for (let r = 0; r < 2000; r++) {
  for (let i = 0; i < words.length; i++) {
    if (words[i] === "lorem") hits++;
    if (words[i] !== "sit") hits += 2;
  }
}
console.log("hits", hits);

function cond(x) { return x === "on" ? "yes" : x === "off" ? "no" : "?"; }
const c = [];
for (let r = 0; r < 300; r++) for (const x of ["on", "off", "o" + "n", 1, null]) { const v = cond(x); if (r === 299) c.push(v); }
console.log("cond", c.join(","));

const objs = [{ type: "a" }, { type: "b" }, { type: 1 }, {}];
let cnt = 0;
for (let r = 0; r < 1000; r++) for (const o of objs) if (o.type === "a" || o.type === "b") cnt++;
console.log("props", cnt);

const big = "x".repeat(5000);
let bc = 0;
for (let r = 0; r < 200; r++) if (big + "" === "x".repeat(5000)) bc++;
console.log("long", bc);

function yoda(a) {
  let s = "";
  if ("boolean" === typeof a || "number" === typeof a) s += "P";
  if ("object" !== typeof a) s += "o";
  if ("function" === typeof a) s += "F";
  if ("x" === a) s += "X";
  if ("" !== a) s += "e";
  return s;
}
const yd = [];
for (let r = 0; r < 300; r++) for (const x of [1, true, "x", "", null, () => 0, {}, undefined, 2n]) { const v = yoda(x); if (r === 299) yd.push(v); }
console.log("yoda", yd.join(" "));

const order = [];
function side(v) { order.push(v); return v; }
for (let r = 0; r < 3; r++) if ("a" === side("a") && side("b") !== "a") order.push("ok");
console.log("order", order.join(","));
