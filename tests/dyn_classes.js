const log = [];
const say = (...a) => log.push(a.join(" "));

let seq = 0;
const tick = (tag) => { say("init", tag, ++seq); return seq; };

class Base {
  a = tick("Base.a");
  #p = tick("Base.#p");
  static count = 0;
  static #made = 0;
  static { Base.count = 100; say("static block", Base.count); }
  constructor(x) {
    say("Base ctor", x, this.a, this.#p);
    this.x = x;
    Base.#made++;
  }
  get p() { return this.#p; }
  set p(v) { this.#p = v; }
  #secret() { return "secret" + this.x; }
  reveal() { return this.#secret(); }
  static made() { return Base.#made; }
  static has(o) { return #p in o; }
  describe() { return "Base(" + this.x + ")"; }
  ["comp" + "uted"]() { return "computed " + this.x; }
  static peek(o) { return o.#p; }
}

class Derived extends Base {
  b = tick("Derived.b");
  #q = this.a + 1000;
  static tag = "D";
  constructor(x, y) {
    say("Derived pre-super");
    super(x);
    say("Derived post-super", this.b, this.#q);
    this.y = y;
  }
  describe() { return "Derived<" + super.describe() + "," + this.y + ">"; }
  get q() { return this.#q; }
  bump(k) { super.x = this.x + k; return super["describe"](); }
}

for (let i = 0; i < 3; i++) {
  const d = new Derived(i, i * 2);
  say(d.describe(), d.q, d.p, d.reveal(), d.computed(), d.bump(10), d.x);
  d.p = 7;
  say("p now", d.p, Base.has(d), Base.has({}), Derived.tag);
}
say("made", Base.made(), "count", Base.count);
try { Base.peek({}); } catch (e) { say(e.constructor.name, "brand"); }

class NoSuper extends Base { constructor() { } }
try { new NoSuper(); } catch (e) { say(e.constructor.name, "nosuper"); }

class Twice extends Base { constructor() { super(1); super(2); } }
try { new Twice(); } catch (e) { say(e.constructor.name, "twice"); }

class EarlyThis extends Base { constructor() { this.z = 1; super(1); } }
try { new EarlyThis(); } catch (e) { say(e.constructor.name, "early"); }

class RetPrim extends Base { constructor() { super(1); return 5; } }
try { new RetPrim(); } catch (e) { say(e.constructor.name, "retprim"); }

class RetObj extends Base { constructor() { super(1); return { obj: true }; } }
say("retobj", JSON.stringify(new RetObj()));

class ArrowSuper extends Base {
  constructor(v) {
    const go = () => super(v);
    go();
    say("arrow this", this.x);
  }
}
say("arrow", new ArrowSuper(9).x);

class CondSuper extends Base {
  constructor(v) {
    if (v > 0) super(v); else super(-v);
  }
}
say("cond", new CondSuper(3).x, new CondSuper(-4).x);

class LoopSuper extends Base {
  constructor(n) {
    let made = false;
    for (let i = 0; i < n; i++) {
      if (!made) { super(i + 50); made = true; }
    }
    if (!made) super(0);
  }
}
say("loop", new LoopSuper(3).x, new LoopSuper(0).x);

class NT { constructor() { this.nt = new.target === NT ? "NT" : new.target.name; } }
class NT2 extends NT {}
say("newtarget", new NT().nt, new NT2().nt);

function makeClass(k) {
  return class Local {
    v = k * 2;
    static s = k;
    get dbl() { return this.v * 2; }
  };
}
let acc = 0;
for (let i = 0; i < 200; i++) {
  const C = makeClass(i);
  acc += new C().dbl + C.s;
}
say("makeClass", acc);

class Counter {
  #n = 0;
  inc() { return ++this.#n; }
  static isCounter(o) { return #n in o; }
}
const c = new Counter();
let s = 0;
for (let i = 0; i < 1000; i++) s += c.inc();
say("counter", s, Counter.isCounter(c), Counter.isCounter([]));

class Acc { static #total = 0; static add(v) { Acc.#total += v; return Acc.#total; } }
for (let i = 0; i < 10; i++) Acc.add(i);
say("static private", Acc.add(0));

class GS {
  static #v = 1;
  static get v() { return GS.#v; }
  static set v(x) { GS.#v = x * 2; }
  get #hidden() { return "hid"; }
  show() { return this.#hidden; }
}
GS.v = 21;
say("static accessors", GS.v, new GS().show());

class FieldOrder extends Base {
  first = (say("first"), 1);
  ["second"] = (say("second"), 2);
  third = this.first + this.second;
}
const fo = new FieldOrder(5);
say("field order", fo.first, fo.second, fo.third);

const key = "dyn";
class Computed { [key + "A"] = 1; static [key + "S"] = 2; [`${key}M`]() { return 3; } }
say("computed keys", new Computed().dynA, Computed.dynS, new Computed().dynM());

function outerCap(seed) {
  let x = seed;
  function mid(k) {
    class K { m() { return x * 10 + k; } static s() { x += 1; return x; } }
    return new K().m() + K.s();
  }
  let t = 0;
  for (let i = 0; i < 400; i++) t += mid(i % 3);
  return t + x;
}
let oc = 0;
for (let i = 0; i < 50; i++) oc += outerCap(i);
say("nested class captures outer", oc);

class FieldBase { constructor() { this.seen = this.f; } }
class FieldDerived extends FieldBase { f = 7; g = this.f + 1; constructor(v) { super(); this.v = v; } }
let fd = 0;
for (let i = 0; i < 3000; i++) { const o = new FieldDerived(i); fd += o.g + o.v + (o.seen === undefined ? 1 : 0); }
class FieldOnly { a = 1; b = this.a + 1; }
let fonly = 0;
for (let i = 0; i < 3000; i++) fonly += new FieldOnly().b;
say("hot field ctors", fd, fonly);

console.log(log.join("\n"));
