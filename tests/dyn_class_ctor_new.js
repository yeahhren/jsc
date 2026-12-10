const out = [];
const log = (...a) => out.push(a.map(String).join(" "));
class A { constructor(a, b) { this.a = a; this.b = b; } sum() { return this.a + this.b; } }
class B extends A {}
class C extends B { constructor(a) { super(a, 10); this.c = 3; } }
class D extends C {}
class F extends A { x = 5; }
class R extends A { constructor() { super(1, 2); return { r: 1 }; } }
class N extends A { constructor() { try { this.a = 1; } catch (e) { log("tdz", e.constructor.name); } super(3, 4); } }
function Plain(x) { this.x = x; }
class P extends Plain {}
class Arr extends Array {}
class M extends Map {}
class E extends Error {}
const Dyn = class extends A {};
for (let i = 0; i < 3000; i++) {
  const b = new B(i, 1);
  const c = new C(i);
  const d = new D(i);
  const f = new F(i, 2);
  const r = new R();
  const p = new P(i);
  if (i % 1000 === 0) {
    log(b.sum(), b instanceof A, b.constructor.name, Object.keys(b).join());
    log(c.sum(), c.c, Object.keys(c).join(), Object.getPrototypeOf(c) === C.prototype);
    log(d.sum(), Object.keys(d).join(), d instanceof C, d.constructor === D);
    log(f.x, f.sum(), Object.keys(f).join());
    log(JSON.stringify(r), r instanceof R);
    log(p.x, p instanceof Plain, p instanceof P);
    const n = new N();
    log(n.a, n.b);
    const ar = new Arr(3);
    log(ar.length, ar instanceof Arr, Array.isArray(ar));
    const m = new M([[1, 2]]);
    log(m.get(1), m instanceof M);
    const e = new E("msg");
    log(e.message, e instanceof E, e instanceof Error);
    log(new Dyn(1, 2).sum());
    const nt = Reflect.construct(A, [1, 2], D);
    log(Object.getPrototypeOf(nt) === D.prototype, nt.sum());
    const nt2 = Reflect.construct(B, [5, 6], C);
    log(Object.getPrototypeOf(nt2) === C.prototype, nt2.sum());
  }
}
class Swap extends A {}
Object.setPrototypeOf(Swap, class { constructor() { this.swapped = true; } });
log(JSON.stringify(new Swap()));
class Bad extends A {}
Object.setPrototypeOf(Bad, {});
try { new Bad(); } catch (e) { log(e.constructor.name); }
try { B(); } catch (e) { log(e.constructor.name); }
function NoProto() { this.y = 1; }
NoProto.prototype = 5;
log(Object.getPrototypeOf(new NoProto()) === Object.prototype);
class Deep extends D {}
let depth = 0;
class Rec { constructor(n) { depth++; this.n = n; if (n > 0) this.next = new Rec(n - 1); } }
log(new Rec(50).next.next.n, depth);
class G extends A { get g() { return this.a; } }
log(new G(9, 1).g, new Deep(1).sum());
console.log(out.join("\n"));
