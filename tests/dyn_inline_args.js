function count() { return arguments.length; }
function first() { return arguments[0]; }
function sumAll() { let s = 0; for (let i = 0; i < arguments.length; i++) s += arguments[i]; return s; }
function mutate(a) { arguments[0] = 99; return a; }
function strictMutate(a) { "use strict"; arguments[0] = 99; return a; }
function defaults(a, b = a + 1, c = b * 2) { return a + b + c; }
function defArgs(a, b = 5) { return arguments.length + ":" + b; }
function rest(a, ...r) { return a + r.length; }
function missing(a, b, c) { return c === undefined ? 1 : 0; }

let r = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
for (let i = 0; i < 4000; i++) {
  r[0] += count(i, i, i);
  r[1] += first(i, 1);
  r[2] += sumAll(1, 2, 3, i);
  r[3] += mutate(i);
  r[4] += strictMutate(i);
  r[5] += defaults(i);
  r[6] += defaults(i, 1);
  r[7] = defArgs(i);
  r[8] += rest(i, 1, 2);
  r[9] += missing(i, 2);
}
console.log(r.join(" "));

function caller() { return arguments.length > 0 ? count.apply(null, arguments) : -1; }
let k = 0;
for (let i = 0; i < 3000; i++) k += caller(1, 2, i);
console.log("apply", k);

function withThis() { return this && this.tag; }
const o = { tag: "T", m: withThis };
let tags = "";
for (let i = 0; i < 3000; i++) tags = o.m() + withThis.call({ tag: "C" }) + String(withThis());
console.log("this", tags);

class K {
  constructor(v) { this.v = v; }
  add(x = 1, y = this.v) { return x + y + arguments.length; }
}
const kk = new K(10);
let ka = 0;
for (let i = 0; i < 3000; i++) ka += kk.add() + kk.add(2) + kk.add(2, 3);
console.log("method-defaults", ka);
