const SRC = `
fn fib(n) { if (n < 2) { return n; } return fib(n - 1) + fib(n - 2); }
fn sum(list) { let s = 0; for x in list { s = s + x; } return s; }
fn map(list, f) { let out = []; for x in list { push(out, f(x)); } return out; }
fn range(a, b) { let out = []; let i = a; while (i < b) { push(out, i); i = i + 1; } return out; }
fn make_counter() { let c = { n: 0 }; return fn() { c.n = c.n + 1; return c.n; }; }
fn qsort(xs) {
  if (len(xs) < 2) { return xs; }
  let p = xs[0]; let lo = []; let hi = [];
  let i = 1;
  while (i < len(xs)) { if (xs[i] < p) { push(lo, xs[i]); } else { push(hi, xs[i]); } i = i + 1; }
  return concat(concat(qsort(lo), [p]), qsort(hi));
}
let total = 0;
let counter = make_counter();
for k in range(0, 40) {
  let xs = map(range(0, 30), fn(x) { return (x * 7919 + k * 31) % 101; });
  let sorted = qsort(xs);
  total = total + sum(sorted) + sorted[0] * 3 + counter();
  let obj = { name: "item" + k, tags: ["a", "b"], depth: { v: k } };
  if (obj.depth.v % 3 == 0 && obj.name != "item3") { total = total + len(obj.name); } else { total = total - 1; }
}
total = total + fib(16);
print(total);
`;

const KW = new Set(["fn", "let", "if", "else", "while", "for", "in", "return", "true", "false", "null"]);
const PUNCT2 = new Set(["==", "!=", "<=", ">=", "&&", "||"]);

class Lexer {
  constructor(src) {
    this.src = src;
    this.pos = 0;
    this.tokens = [];
  }
  run() {
    const s = this.src;
    const n = s.length;
    while (this.pos < n) {
      const c = s.charCodeAt(this.pos);
      if (c === 32 || c === 10 || c === 13 || c === 9) { this.pos++; continue; }
      const start = this.pos;
      if (c >= 48 && c <= 57) {
        while (this.pos < n && s.charCodeAt(this.pos) >= 48 && s.charCodeAt(this.pos) <= 57) this.pos++;
        this.tokens.push({ type: "num", value: Number(s.slice(start, this.pos)), pos: start });
      } else if ((c >= 97 && c <= 122) || (c >= 65 && c <= 90) || c === 95) {
        while (this.pos < n && /[A-Za-z0-9_]/.test(s[this.pos])) this.pos++;
        const w = s.slice(start, this.pos);
        this.tokens.push({ type: KW.has(w) ? w : "id", value: w, pos: start });
      } else if (c === 34) {
        this.pos++;
        while (s.charCodeAt(this.pos) !== 34) this.pos++;
        this.tokens.push({ type: "str", value: s.slice(start + 1, this.pos), pos: start });
        this.pos++;
      } else {
        const two = s.slice(this.pos, this.pos + 2);
        if (PUNCT2.has(two)) { this.tokens.push({ type: two, value: two, pos: start }); this.pos += 2; }
        else { this.tokens.push({ type: s[this.pos], value: s[this.pos], pos: start }); this.pos++; }
      }
    }
    this.tokens.push({ type: "eof", value: null, pos: n });
    return this.tokens;
  }
}

const PREC = { "||": 1, "&&": 2, "==": 3, "!=": 3, "<": 4, ">": 4, "<=": 4, ">=": 4, "+": 5, "-": 5, "*": 6, "/": 6, "%": 6 };

class Parser {
  constructor(tokens) { this.t = tokens; this.i = 0; }
  peek() { return this.t[this.i]; }
  next() { return this.t[this.i++]; }
  eat(type) {
    const tok = this.t[this.i];
    if (tok.type !== type) throw new SyntaxError(`expected ${type} got ${tok.type} at ${tok.pos}`);
    this.i++;
    return tok;
  }
  maybe(type) { if (this.t[this.i].type === type) { this.i++; return true; } return false; }
  program() {
    const body = [];
    while (this.peek().type !== "eof") body.push(this.statement());
    return { kind: "Block", body };
  }
  block() {
    this.eat("{");
    const body = [];
    while (!this.maybe("}")) body.push(this.statement());
    return { kind: "Block", body };
  }
  statement() {
    const tok = this.peek();
    switch (tok.type) {
      case "fn":
        if (this.t[this.i + 1].type === "id") {
          this.next();
          const name = this.eat("id").value;
          return { kind: "Let", name, init: this.fnRest() };
        }
        break;
      case "let": {
        this.next();
        const name = this.eat("id").value;
        this.eat("=");
        const init = this.expr(0);
        this.eat(";");
        return { kind: "Let", name, init };
      }
      case "if": {
        this.next();
        this.eat("(");
        const test = this.expr(0);
        this.eat(")");
        const then = this.block();
        const alt = this.maybe("else") ? (this.peek().type === "if" ? this.statement() : this.block()) : null;
        return { kind: "If", test, then, alt };
      }
      case "while": {
        this.next();
        this.eat("(");
        const test = this.expr(0);
        this.eat(")");
        return { kind: "While", test, body: this.block() };
      }
      case "for": {
        this.next();
        const name = this.eat("id").value;
        this.eat("in");
        const iter = this.expr(0);
        return { kind: "For", name, iter, body: this.block() };
      }
      case "return": {
        this.next();
        const arg = this.expr(0);
        this.eat(";");
        return { kind: "Return", arg };
      }
    }
    const e = this.expr(0);
    if (this.maybe("=")) {
      const value = this.expr(0);
      this.eat(";");
      return { kind: "Assign", target: e, value };
    }
    this.eat(";");
    return { kind: "Expr", expr: e };
  }
  fnRest() {
    this.eat("(");
    const params = [];
    if (!this.maybe(")")) {
      do params.push(this.eat("id").value); while (this.maybe(","));
      this.eat(")");
    }
    return { kind: "Fn", params, body: this.block() };
  }
  expr(minPrec) {
    let left = this.unary();
    for (;;) {
      const op = this.peek().type;
      const p = PREC[op];
      if (p === undefined || p <= minPrec) return left;
      this.next();
      left = { kind: "Bin", op, left, right: this.expr(p) };
    }
  }
  unary() {
    if (this.maybe("-")) return { kind: "Neg", arg: this.unary() };
    if (this.maybe("!")) return { kind: "Not", arg: this.unary() };
    return this.postfix(this.primary());
  }
  postfix(e) {
    for (;;) {
      if (this.maybe("(")) {
        const args = [];
        if (!this.maybe(")")) {
          do args.push(this.expr(0)); while (this.maybe(","));
          this.eat(")");
        }
        e = { kind: "Call", callee: e, args };
      } else if (this.maybe("[")) {
        e = { kind: "Index", obj: e, key: this.expr(0) };
        this.eat("]");
      } else if (this.maybe(".")) {
        e = { kind: "Member", obj: e, name: this.eat("id").value };
      } else return e;
    }
  }
  primary() {
    const tok = this.next();
    switch (tok.type) {
      case "num": return { kind: "Num", value: tok.value };
      case "str": return { kind: "Str", value: tok.value };
      case "true": return { kind: "Bool", value: true };
      case "false": return { kind: "Bool", value: false };
      case "null": return { kind: "Null" };
      case "id": return { kind: "Var", name: tok.value };
      case "fn": return this.fnRest();
      case "(": { const e = this.expr(0); this.eat(")"); return e; }
      case "[": {
        const items = [];
        if (!this.maybe("]")) { do items.push(this.expr(0)); while (this.maybe(",")); this.eat("]"); }
        return { kind: "Arr", items };
      }
      case "{": {
        const props = [];
        if (!this.maybe("}")) {
          do { const k = this.eat("id").value; this.eat(":"); props.push([k, this.expr(0)]); } while (this.maybe(","));
          this.eat("}");
        }
        return { kind: "Obj", props };
      }
    }
    throw new SyntaxError("unexpected " + tok.type + " at " + tok.pos);
  }
}

class Scope {
  constructor(parent) { this.vars = new Map(); this.parent = parent; }
  get(name) {
    for (let s = this; s; s = s.parent) if (s.vars.has(name)) return s.vars.get(name);
    throw new ReferenceError(name);
  }
  set(name, v) {
    for (let s = this; s; s = s.parent) if (s.vars.has(name)) { s.vars.set(name, v); return; }
    throw new ReferenceError(name);
  }
  define(name, v) { this.vars.set(name, v); }
}

class ReturnSignal { constructor(value) { this.value = value; } }

class Closure {
  constructor(node, scope) { this.node = node; this.scope = scope; }
  call(interp, args) {
    const s = new Scope(this.scope);
    const ps = this.node.params;
    for (let i = 0; i < ps.length; i++) s.define(ps[i], args[i] ?? null);
    const r = interp.execBlock(this.node.body, s);
    return r instanceof ReturnSignal ? r.value : null;
  }
}

class Interp {
  constructor() {
    this.output = [];
    this.global = new Scope(null);
    const out = this.output;
    this.global.define("print", { native: (args) => { out.push(args.map(String).join(" ")); return null; } });
    this.global.define("len", { native: ([x]) => x.length });
    this.global.define("push", { native: ([a, v]) => { a.push(v); return null; } });
    this.global.define("concat", { native: ([a, b]) => a.concat(b) });
  }
  execBlock(block, scope) {
    const body = block.body;
    for (let i = 0; i < body.length; i++) {
      const r = this.exec(body[i], scope);
      if (r !== undefined) return r;
    }
    return undefined;
  }
  exec(n, scope) {
    switch (n.kind) {
      case "Let": scope.define(n.name, this.eval(n.init, scope)); return;
      case "Expr": this.eval(n.expr, scope); return;
      case "Assign": {
        const v = this.eval(n.value, scope);
        const t = n.target;
        if (t.kind === "Var") scope.set(t.name, v);
        else if (t.kind === "Member") this.eval(t.obj, scope)[t.name] = v;
        else if (t.kind === "Index") this.eval(t.obj, scope)[this.eval(t.key, scope)] = v;
        return;
      }
      case "If":
        if (this.truthy(this.eval(n.test, scope))) return this.execBlock(n.then, new Scope(scope));
        if (n.alt) return n.alt.kind === "Block" ? this.execBlock(n.alt, new Scope(scope)) : this.exec(n.alt, scope);
        return;
      case "While":
        while (this.truthy(this.eval(n.test, scope))) {
          const r = this.execBlock(n.body, new Scope(scope));
          if (r !== undefined) return r;
        }
        return;
      case "For": {
        const it = this.eval(n.iter, scope);
        for (const x of it) {
          const s = new Scope(scope);
          s.define(n.name, x);
          const r = this.execBlock(n.body, s);
          if (r !== undefined) return r;
        }
        return;
      }
      case "Return": return new ReturnSignal(this.eval(n.arg, scope));
    }
    throw new Error("bad stmt " + n.kind);
  }
  truthy(v) { return v !== null && v !== false && v !== 0; }
  eval(n, scope) {
    switch (n.kind) {
      case "Num": case "Str": case "Bool": return n.value;
      case "Null": return null;
      case "Var": return scope.get(n.name);
      case "Fn": return new Closure(n, scope);
      case "Arr": return n.items.map((e) => this.eval(e, scope));
      case "Obj": { const o = {}; for (const [k, e] of n.props) o[k] = this.eval(e, scope); return o; }
      case "Member": return this.eval(n.obj, scope)[n.name] ?? null;
      case "Index": return this.eval(n.obj, scope)[this.eval(n.key, scope)] ?? null;
      case "Neg": return -this.eval(n.arg, scope);
      case "Not": return !this.truthy(this.eval(n.arg, scope));
      case "Bin": {
        if (n.op === "&&") { const l = this.eval(n.left, scope); return this.truthy(l) ? this.eval(n.right, scope) : l; }
        if (n.op === "||") { const l = this.eval(n.left, scope); return this.truthy(l) ? l : this.eval(n.right, scope); }
        const a = this.eval(n.left, scope);
        const b = this.eval(n.right, scope);
        switch (n.op) {
          case "+": return a + b;
          case "-": return a - b;
          case "*": return a * b;
          case "/": return a / b;
          case "%": return a % b;
          case "<": return a < b;
          case ">": return a > b;
          case "<=": return a <= b;
          case ">=": return a >= b;
          case "==": return a === b;
          case "!=": return a !== b;
        }
        throw new Error("bad op");
      }
      case "Call": {
        const f = this.eval(n.callee, scope);
        const args = n.args.map((a) => this.eval(a, scope));
        if (f instanceof Closure) return f.call(this, args);
        return f.native(args);
      }
    }
    throw new Error("bad expr " + n.kind);
  }
}

function countNodes(n) {
  if (Array.isArray(n)) { let c = 0; for (const x of n) c += countNodes(x); return c; }
  if (n && typeof n === "object") { let c = n.kind ? 1 : 0; for (const k in n) c += countNodes(n[k]); return c; }
  return 0;
}

const t = Date.now();
let h = 0;
let nodes = 0;
let lastOut = "";
for (let rep = 0; rep < 30; rep++) {
  const toks = new Lexer(SRC).run();
  const ast = new Parser(toks).program();
  nodes += countNodes(ast);
  const it = new Interp();
  it.execBlock(ast, it.global);
  lastOut = it.output.join("|");
  h = (Math.imul(h, 31) + toks.length + Number(lastOut)) | 0;
}
let bad = 0;
for (const s of ["let x = ;", "fn (", "if (1) { let", "let y = [1, 2"]) {
  try { new Parser(new Lexer(s).run()).program(); } catch (e) { if (e instanceof SyntaxError) bad++; }
}
console.log("lang", h >>> 0, lastOut, nodes, bad, Date.now() - t);
