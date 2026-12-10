const out = [];
let seq = 0;
function makeClass(tag, base) {
  const key = "k" + tag;
  class Item extends base {
    static count = 0;
    static #made = 0;
    static { Item.label = "item-" + tag; }
    #secret = tag * 2;
    plain = tag + 1;
    [key] = "computed";
    constructor(v) {
      super(v);
      this.v = v;
      Item.count++;
      Item.#made++;
    }
    get double() { return this.v * 2; }
    set double(x) { this.v = x / 2; }
    #hidden() { return this.#secret + this.plain; }
    reveal() { return this.#hidden() + (#secret in this ? 1 : 0); }
    static made() { return Item.#made; }
    [key + "Method"]() { return key; }
    clone() { return new Item(this.v); }
  }
  return Item;
}
class Base {
  constructor(v) { this.base = v; seq++; }
  hello() { return "base" + this.base; }
}
let acc = 0;
for (let i = 0; i < 3000; i++) {
  const C = makeClass(i % 5, Base);
  const a = new C(i);
  const b = a.clone();
  b.double = 10;
  acc += a.reveal() + b.v + C.count + C.made() + a.double + a.plain + (a["k" + (i % 5)] === "computed" ? 1 : 0);
  if (i < 5) out.push([C.label, a.hello(), a["k" + (i % 5) + "Method"](), Object.keys(a).join("|"), C.name, typeof C].join(","));
}
out.push(acc, seq);

function counterFactory(start) {
  let n = start;
  const Counter = class {
    next() { return ++n; }
    static reset() { n = start; }
  };
  return new Counter();
}
let s = 0;
for (let i = 0; i < 2000; i++) {
  const c = counterFactory(i);
  s += c.next() + c.next();
}
out.push(s);

const classes = [];
for (let i = 0; i < 4; i++) {
  classes.push(class Named { id() { return i * 10 + (Named.name === "Named" ? 1 : 0); } });
}
out.push(classes.map((K) => new K().id()).join(","));

function withPrivateBrand() {
  class P { #x = 1; static has(o) { return #x in o; } }
  return [P.has(new P()), P.has({})].join("/");
}
for (let i = 0; i < 500; i++) withPrivateBrand();
out.push(withPrivateBrand());

class Outer {
  static OPS = { add: (a, b) => a + b, mul: (a, b) => a * b };
  constructor(op) { this.fn = Outer.OPS[op]; }
  run(a, b) { return this.fn(a, b); }
}
let t = 0;
for (let i = 0; i < 3000; i++) t += new Outer(i % 2 ? "add" : "mul").run(i, 3);
out.push(t);
console.log(out.join("\n"));
