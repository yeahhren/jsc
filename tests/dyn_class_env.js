const out = [];
const say = (...a) => out.push(a.map(String).join(" "));

function factory(base) {
  let made = 0;
  const label = "L" + base;
  class Item {
    static kind = label;
    #id;
    constructor(v) { this.#id = ++made; this.v = v + base; }
    get id() { return this.#id; }
    tag() { return label + ":" + this.#id + ":" + made; }
    static count() { return made; }
  }
  class Special extends Item {
    extra = made * 10;
    constructor(v) { super(v); this.after = () => this.v + this.extra; }
    tag() { return "S(" + super.tag() + ")"; }
    static count() { return super.count() + 1000; }
  }
  const bump = () => { made += 100; };
  return { Item, Special, bump };
}
let s = "";
for (let i = 0; i < 50; i++) {
  const { Item, Special, bump } = factory(i);
  const a = new Item(1);
  const b = new Special(2);
  if (i === 49) {
    bump();
    s = [a.tag(), b.tag(), b.after(), Item.count(), Special.count(), Item.kind, Special.kind, b.id].join(",");
  }
}
say("factory", s);

const proto = { greet() { return "proto-hi"; } };
const lit = {
  __proto__: proto,
  greet() { return "lit>" + super.greet(); },
  get g() { return super.greet().toUpperCase(); },
};
let g = "";
for (let i = 0; i < 100; i++) g = lit.greet() + "|" + lit.g;
say("literal super", g);

class A { static who() { return "A"; } m() { return "A.m"; } }
class B extends A {
  static who() { return "B>" + super.who(); }
  m() { const f = () => super.m(); return "B>" + f(); }
  set s(v) { super.prop = v; }
}
const bb = new B();
bb.s = 5;
say("static super", B.who(), bb.m(), bb.prop);

function counterClass() {
  let hits = 0;
  return class {
    static { hits += 1; }
    #n = (hits += 10);
    static hits() { return hits; }
    n() { return this.#n; }
  };
}
let tot = 0;
for (let i = 0; i < 20; i++) {
  const K = counterClass();
  tot += new K().n() + K.hits();
}
say("static block env", tot);

function brand(o) {
  class C { #x = 1; static check(v) { try { return v.#x; } catch (e) { return e.constructor.name; } } }
  return C.check(o) + "/" + C.check(new C());
}
say("brand", brand({}), brand(null));

class Base { constructor() { this.order = ["base"]; } }
class Mid extends Base { f1 = this.order.push("mid-field"); constructor() { super(); this.order.push("mid-ctor"); } }
class Leaf extends Mid { f2 = this.order.push("leaf-field"); constructor() { super(); this.order.push("leaf-ctor"); } }
say("order", new Leaf().order.join(","));

class DefaultDerived extends Mid { x = 1; }
say("default derived", new DefaultDerived().order.join(","), new DefaultDerived().x);

class Thrower extends Base { f = (() => { throw new Error("field boom"); })(); }
try { new Thrower(); } catch (e) { say("field throw", e.message); }

class PrivStatic { static #p() { return "sp"; } static call() { return PrivStatic.#p(); } }
say("private static method", PrivStatic.call());

class PrivAcc { #v = 1; get #w() { return this.#v * 3; } set #w(x) { this.#v = x; } run() { this.#w = 4; return this.#w; } }
say("private accessor", new PrivAcc().run());

try { class X { #m() {} static t(o) { o.#m = 1; } } X.t(new X()); } catch (e) { say("assign private method", e.constructor.name); }

console.log(out.join("\n"));
