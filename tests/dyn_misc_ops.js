const out = [];
const say = (...a) => out.push(a.map(String).join(" "));

function opt(o) {
  return [o?.a, o?.a?.b, o?.["k"], o?.f?.(), o?.g?.(1, 2), o?.a?.b?.c ?? "dflt"].join(",");
}
const objs = [null, undefined, {}, { a: { b: { c: 3 } }, k: "kk", f() { return "F" }, g: (x, y) => x + y }, { a: null }];
let r = "";
for (let i = 0; i < 300; i++) r = objs.map(opt).join("|");
say("opt", r);

function optCallThis(o) { return o.m?.() ?? "none"; }
const holder = { v: 5, m() { return this.v; } };
let t = 0;
for (let i = 0; i < 100; i++) t += optCallThis(holder);
say("optthis", t, optCallThis({}));

function rest(arr) {
  const [a, , b = 9, ...more] = arr;
  let x, ys;
  [x, ...ys] = more;
  return [a, b, more.length, x, ys.length].join(",");
}
let rr = "";
for (let i = 0; i < 200; i++) rr = rest([1, 2, undefined, 4, 5, 6]);
say("rest", rr, rest("abcdef"), rest(new Set([7, 8])));

class P { constructor(...xs) { this.sum = xs.reduce((a, b) => a + b, 0); } }
function spreadNew(xs) { return new P(...xs, 100).sum; }
let sn = 0;
for (let i = 0; i < 200; i++) sn += spreadNew([i, 1]);
say("spreadnew", sn);
try { spreadNew.call(null, 5); } catch (e) { say("spreadnew err", e.constructor.name); }
function notCtor() { const f = () => 1; return new f(...[1]); }
try { notCtor(); } catch (e) { say("notctor", e.constructor.name); }

function constAssign(k) {
  const c = k;
  if (k > 5) c = 3;
  return c;
}
let ca = 0;
for (let i = 0; i < 6; i++) ca += constAssign(i);
try { constAssign(9); } catch (e) { say("const", ca, e.constructor.name, e.message); }

function accessors(v) {
  const o = { _v: v, get v() { return this._v * 2; }, set v(x) { this._v = x; }, ["k" + v]: v, __proto__: { inh: "yes" } };
  o.v = o.v + 1;
  return [o._v, o.v, o["k" + v], o.inh].join(",");
}
let ac = "";
for (let i = 0; i < 100; i++) ac = accessors(i);
say("accessors", ac);

function tag(strs, ...vals) { return strs.raw.join("|") + "#" + vals.join("+"); }
function tagged(x) { return tag`a${x}b${x + 1}\n`; }
let tg = "";
for (let i = 0; i < 100; i++) tg = tagged(i);
say("tagged", tg, tagged(1) === tagged(1));
function sameSite() { return ((s) => s)`x`; }
say("templatecache", sameSite() === sameSite());

function labels(n) {
  let c = 0;
  outer: for (let i = 0; i < n; i++) {
    inner: for (let j = 0; j < n; j++) {
      if (j === i) continue outer;
      if (i + j > n) break outer;
      c++;
    }
  }
  blk: { if (n > 3) break blk; c += 1000; }
  return c;
}
say("labels", labels(5), labels(2));

function sloppyArgs(a, b) {
  let s = 0;
  for (let i = 0; i < arguments.length; i++) s += arguments[i];
  return s + arguments.length;
}
let sa = 0;
for (let i = 0; i < 200; i++) sa += sloppyArgs(i, 1, 2);
say("sloppyargs", sa);
function mapped(a) { arguments[0] = 99; return a; }
function mapped2(a) { a = 7; return arguments[0]; }
say("mapped", mapped(1), mapped2(1));

function objRest(o) { const { a, ...others } = o; return a + ":" + Object.keys(others).join(","); }
say("objrest", objRest({ a: 1, b: 2, c: 3 }));

function deleteOps(o) { delete o.x; delete o["y"]; return Object.keys(o).join(","); }
say("delete", deleteOps({ x: 1, y: 2, z: 3 }));

function inOps(o) { return ["a" in o, "b" in o, o instanceof Object].join(","); }
say("in", inOps({ a: 1 }));

function exp(x) { let y = x ** 2; y **= 2; return y; }
say("exp", exp(3));

function nullish(a, b) { let x = a; x ??= b; let y = a; y ||= b; let z = a; z &&= b; return [x, y, z].join(","); }
say("logical-assign", nullish(0, 5), nullish(null, 5), nullish(3, 5));

function gen() { const it = { *[Symbol.iterator]() { yield 1; yield 2; yield 3; } }; const [p, ...q] = it; return p + q.length; }
say("iter-rest", gen());

function swapper(a, b) { [a, b] = [b, a]; return a - b; }
let sw = 0;
for (let i = 0; i < 100; i++) sw += swapper(i, 1);
say("swap", sw);

function newTargetFn() { return new.target === undefined ? "call" : "new"; }
say("nt", newTargetFn(), new newTargetFn() instanceof newTargetFn);

function typeofs(v) { return typeof v + typeof undeclaredGlobalVar; }
say("typeof", typeofs(1), typeofs("s"));

function bigints(n) { let x = 10n; return (x * BigInt(n)).toString(); }
say("bigint", bigints(12));

function regex(s) { return /a(b+)c/g.exec(s)?.[1] ?? "-"; }
say("regex", regex("xabbbc"), regex("q"));

console.log(out.join("\n"));
