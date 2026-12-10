class Interp {
  constructor() { this.depth = 0; }
  eval(n) { return typeof n === "number" ? n : this.eval(n.l) + this.eval(n.r); }
  evaluate(n) { return this.eval(n) * 2; }
}
const it = new Interp();
let acc = 0;
const tree = { l: { l: 1, r: 2 }, r: { l: 3, r: { l: 4, r: 5 } } };
for (let i = 0; i < 20000; i++) acc += it.evaluate(tree);
const retrieval = (medieval) => medieval + 1;
function realEval(a, b) { return eval("arguments.length + a + b + (this === undefined ? 0 : 1)"); }
function spreadEval(s) { return [...eval(s)]; }
console.log(acc, retrieval(1), realEval(1, 2, 3), spreadEval("[1,2]").length);
const o = { eval(s) { return eval(s); }, get evalCount() { return 3; } };
function local() { var q = 5; return eval("q * 2") + eval /* c */ ("q"); }
function viaSpread(...xs) { return eval(...xs); }
class Holder {
  static eval(x) { return x + 1; }
  get eval() { return 42; }
  async *evalGen() { yield 1; }
}
let s = 0;
for (let i = 0; i < 3000; i++) s += Holder.eval(i) + new Holder().eval + o.evalCount;
console.log(o.eval("typeof o"), local(), viaSpread("1 + 2"), s);
class Machine {
  constructor(n) {
    this.ops = [(x) => x + n, (x) => x * 2];
    this.n = n;
  }
  eval(x) { return this.ops.reduce((a, f) => f(a), x); }
}
class Evaluator extends Machine {
  constructor(n, src) {
    super(n);
    this.v = eval(src);
  }
}
let m = 0;
for (let i = 0; i < 5000; i++) m += new Machine(i & 7).eval(i);
console.log(m, new Evaluator(2, "this.n * 10 + arguments.length").v);
