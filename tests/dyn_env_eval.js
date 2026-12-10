function grow() {
  var a = 1;
  const before = () => a;
  eval("var b = 2; var c = 3; var d = 4; var e = 5; var f = 6;");
  const after = () => a + b + c + d + e + f;
  eval("var g = 7; function h() { return g * 2; }");
  return [before(), after(), g, h(), typeof b].join(",");
}
console.log("grow", grow());

function growMany() {
  var base = 0;
  let total = 0;
  for (let i = 0; i < 40; i++) {
    eval("var x" + i + " = " + i + ";");
  }
  const read = () => { let s = 0; for (let i = 0; i < 40; i++) s += eval("x" + i); return s; };
  total = read();
  eval("x5 = 500;");
  return total + "," + read() + "," + base;
}
console.log("growMany", growMany());

function growClosure() {
  var k = "k";
  const fs = [];
  for (let i = 0; i < 10; i++) {
    eval("var v" + i + " = " + (i * 3) + ";");
    fs.push(new Function("return 1;"));
    fs.push(() => eval("v" + i));
  }
  return fs.map(f => f()).join(",") + k;
}
console.log("growClosure", growClosure());

function evalLet() {
  let a = 1;
  eval("let a = 2; var q = a;");
  return [a, q].join(",");
}
console.log("evalLet", evalLet());

function strictEval() {
  "use strict";
  eval("var s = 1;");
  return typeof s;
}
console.log("strictEval", strictEval());

function withScope() {
  const o = { p: 1, q: 2 };
  let r = 10;
  const out = [];
  with (o) {
    out.push(p + q + r);
    p = 5;
    var z = q * 3;
    out.push(() => p + q + r + z);
  }
  o.q = 100;
  out.push(out[1]());
  out[1] = o.p;
  return out.join(",");
}
console.log("with", withScope());

function withShadow() {
  var x = "outer";
  const o = { x: "obj" };
  const fs = [];
  with (o) {
    fs.push(() => x);
    delete o.x;
    fs.push(() => x);
  }
  return fs.map(f => f()).join(",");
}
console.log("withShadow", withShadow());

function withUnscopables() {
  const arr = [1, 2, 3];
  var values = "v";
  with (arr) {
    return [typeof values, length].join(",");
  }
}
console.log("unscopables", withUnscopables());

function evalInBlock() {
  const out = [];
  {
    let t = 1;
    eval("var u = t + 1;");
    out.push(u);
  }
  out.push(u);
  return out.join(",");
}
console.log("evalBlock", evalInBlock());

function evalFuncDecl() {
  eval("function made(a) { return a + 1; }");
  const m = made;
  eval("function made(a) { return a + 2; }");
  return [m(1), made(1)].join(",");
}
console.log("evalFunc", evalFuncDecl());

globalThis.gv = 1;
function globalEval() {
  (0, eval)("var gv2 = gv + 1;");
  return gv2;
}
console.log("globalEval", globalEval());

function deepGrowth() {
  var a = 0;
  return (function () {
    var b = 1;
    return (function () {
      eval("var c = 2; a = 10;");
      return a + b + c;
    })();
  })();
}
console.log("deep", deepGrowth());

function evalArgs() {
  eval("var arguments2 = arguments.length;");
  return arguments2;
}
console.log("evalArgs", evalArgs(1, 2, 3));
