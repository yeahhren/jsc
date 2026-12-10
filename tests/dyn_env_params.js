function basic(a, b = () => a) {
  var a = 5;
  return [a, b()].join(",");
}
console.log("basic", basic(1), basic(2, () => 9));

function assignLater(a, get = () => a, set = (v) => { a = v; }) {
  var a;
  const first = a;
  a = 10;
  set(20);
  return [first, a, get()].join(",");
}
console.log("assignLater", assignLater(3));

function noVar(a, b = () => a) {
  a = 7;
  return b();
}
console.log("noVar", noVar(1));

function hidden(g = () => typeof x) {
  var x = 1;
  return [g(), x].join(",");
}
console.log("hidden", hidden());

function funcDecl(a, b = () => a) {
  function a() { return "fn"; }
  return [typeof a, b()].join(",");
}
console.log("funcDecl", funcDecl(4));

function argsObj(a, b = () => arguments.length) {
  var arguments;
  return [typeof arguments, arguments.length, b()].join(",");
}
console.log("argsObj", argsObj(1, undefined, 3));

function argsReplace(a, b = () => arguments[0]) {
  var arguments = ["body"];
  return [arguments[0], b()].join(",");
}
console.log("argsReplace", argsReplace("param"));

function argsUnmapped(a, b = 2) {
  arguments[0] = 99;
  var a;
  return [a, arguments[0]].join(",");
}
console.log("argsUnmapped", argsUnmapped(1));

function evalParam(a, b = eval("a + 1")) {
  var a = 50;
  return [a, b].join(",");
}
console.log("evalParam", evalParam(1));

function evalBody(a, b = () => a) {
  eval("var a = 8");
  return [a, b()].join(",");
}
console.log("evalBody", evalBody(1));

function evalBodyNew(g = () => typeof fresh) {
  eval("var fresh = 1");
  return [typeof fresh, g()].join(",");
}
console.log("evalBodyNew", evalBodyNew());

function destructure({ a }, b = () => a) {
  var a = "body";
  return [a, b()].join(",");
}
console.log("destructure", destructure({ a: "param" }));

function rest(a, ...r) {
  var a = a + r.length;
  return a;
}
console.log("rest", rest(1, 2, 3));

function simple(a, b) {
  var a = a + 1;
  const f = () => a + b;
  return [a, f(), arguments[0]].join(",");
}
console.log("simple", simple(1, 2));

function simpleMapped(a) {
  arguments[0] = 5;
  var a;
  return a;
}
console.log("simpleMapped", simpleMapped(1));

function letBody(a, b = () => a) {
  let c = a * 2;
  var a = c;
  return [a, b(), c].join(",");
}
console.log("letBody", letBody(3));

function loopClosures(n, mk = (i) => () => i + n) {
  var n = 100;
  const out = [];
  for (let i = 0; i < 3; i++) out.push(mk(i), () => i + n);
  return out.map(f => f()).join(",");
}
console.log("loopClosures", loopClosures(1));

function* genParams(a, b = () => a) {
  var a = "body";
  yield b();
  yield a;
}
console.log("gen", [...genParams("param")].join(","));

async function asyncParams(a, b = () => a) {
  var a = "body";
  await null;
  return [a, b()].join(",");
}

const arrow = (a, b = () => a) => { var a = 2; return [a, b()].join(","); };
console.log("arrow", arrow(1));

class K {
  m(a, b = () => a) { var a = "m"; return [a, b()].join(","); }
  static s(a, b = () => a) { var a = "s"; return [a, b()].join(","); }
}
console.log("method", new K().m("p"), K.s("q"));

function annexB(a, b = () => a) {
  { function a() {} }
  return [typeof a, b()].join(",");
}
console.log("annexB", annexB(1));

function hot(a, b = () => a) {
  var a = a * 2;
  return a + b();
}
let hs = 0;
for (let i = 0; i < 20000; i++) hs += hot(i);
console.log("hot", hs);

asyncParams("p").then(r => console.log("async", r));
