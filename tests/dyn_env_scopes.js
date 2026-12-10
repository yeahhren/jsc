function tdz() {
  const out = [];
  try { out.push(x); } catch (e) { out.push(e.constructor.name); }
  let x = 1;
  out.push(x);
  const f = () => y;
  try { f(); } catch (e) { out.push(e.constructor.name); }
  let y = 2;
  out.push(f());
  {
    const g = () => z;
    try { g(); } catch (e) { out.push(e.constructor.name); }
    let z = 3;
    out.push(g());
  }
  try { (function () { w = 5; let w; })(); } catch (e) { out.push(e.constructor.name); }
  return out.join(",");
}
console.log("tdz", tdz());

function loops() {
  const fs = [];
  for (let i = 0; i < 5; i++) fs.push(() => i);
  const a = fs.map(f => f()).join("");
  const gs = [];
  for (let i = 0, j = 10; i < 3; i++, j--) gs.push(() => i * 100 + j);
  const b = gs.map(f => f()).join(",");
  const hs = [];
  for (const k of ["p", "q", "r"]) hs.push(() => k);
  const c = hs.map(f => f()).join("");
  const ks = [];
  for (const k in { m: 1, n: 2 }) ks.push(() => k);
  const d = ks.map(f => f()).join("");
  const vs = [];
  for (var v = 0; v < 3; v++) vs.push(() => v);
  const e = vs.map(f => f()).join("");
  const ms = [];
  for (let i = 0; i < 3; i++) { ms.push(() => i); i += 0; }
  const f2 = ms.map(f => f()).join("");
  const inc = [];
  for (let i = 0; i < 3; i++) inc.push(() => ++i);
  const g = inc.map(f => f()).join("") + inc.map(f => f()).join("");
  let wh = 0;
  const ws = [];
  while (wh < 3) { let c = wh * 2; ws.push(() => c); wh++; }
  const h = ws.map(f => f()).join("");
  return [a, b, c, d, e, f2, g, h].join("|");
}
console.log("loops", loops());

function big() {
  let s = "";
  const fns = [];
  for (let r = 0; r < 200; r++) {
    let a0 = r, a1 = r + 1, a2 = r + 2, a3 = r + 3, a4 = r + 4, a5 = r + 5, a6 = r + 6, a7 = r + 7;
    let b0 = "x" + r, b1 = [r], b2 = { r }, b3 = r * 2, b4 = r * 3, b5 = r * 4, b6 = r * 5, b7 = r * 6;
    fns.push(() => a0 + a1 + a2 + a3 + a4 + a5 + a6 + a7 + b0.length + b1[0] + b2.r + b3 + b4 + b5 + b6 + b7);
    fns.push(() => { a0++; b1.push(a0); return b1.length; });
  }
  let t = 0;
  for (const f of fns) t += f();
  for (const f of fns) t += f();
  return t;
}
console.log("big", big());

function nested() {
  let a = 1;
  function l1() {
    let b = 2;
    function l2() {
      let c = 3;
      return () => { a++; b++; c++; return a * 100 + b * 10 + c; };
    }
    return l2();
  }
  const f = l1();
  const g = l1();
  return [f(), f(), g(), a].join(",");
}
console.log("nested", nested());

function wide() {
  const names = [];
  let src = "";
  for (let i = 0; i < 700; i++) { src += "let v" + i + " = " + i + ";"; names.push("v" + i); }
  src += "return () => " + names.join("+") + ";";
  const f = new Function(src)();
  return f();
}
console.log("wide", wide());

function strs() {
  const fs = [];
  for (let i = 0; i < 2000; i++) {
    let s = "str" + i;
    let t = s + s;
    fs.push(() => s.length + t.length);
  }
  let n = 0;
  for (const f of fs) n += f();
  return n;
}
console.log("strs", strs());

function catchScope() {
  const out = [];
  try { throw 7; } catch (e) { out.push(() => e); }
  try { throw { a: 1, b: 2 }; } catch ({ a, b }) { out.push(() => a + b); }
  return out.map(f => f()).join(",");
}
console.log("catch", catchScope());

function switchScope() {
  const out = [];
  for (let i = 0; i < 3; i++) {
    switch (i) {
      case 0: { let q = "zero"; out.push(() => q); break; }
      case 1: let q = "one"; out.push(() => q); break;
      default: out.push(() => "other");
    }
  }
  return out.map(f => f()).join(",");
}
console.log("switch", switchScope());

function classScope() {
  let n = 0;
  class A { constructor() { this.id = ++n; } get id2() { return this.id * 2; } static make() { return new A(); } }
  const B = class Named { who() { return Named.name; } };
  return [A.make().id2, new A().id, new B().who(), n].join(",");
}
console.log("class", classScope());

function argsMapping(a, b) {
  arguments[0] = 10;
  b = 20;
  const f = () => a + b + arguments.length;
  return f();
}
console.log("args", argsMapping(1, 2, 3));

function defaults(a, b = () => a, c = a + 1) {
  var a = 5;
  return [a, b(), c].join(",");
}
console.log("defaults", defaults(1));
