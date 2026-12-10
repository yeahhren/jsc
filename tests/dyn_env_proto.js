function show(o) {
  return JSON.stringify(o);
}
const std = (ks) => ks.filter(k => k !== "arguments" && k !== "caller").join(",");

function F() {}
console.log("own", F.hasOwnProperty("prototype"), Object.prototype.hasOwnProperty.call(F, "prototype"), "prototype" in F);
console.log("names", std(Object.getOwnPropertyNames(F)));
console.log("keys", std(Reflect.ownKeys(function G(a, b) {})));
const d = Object.getOwnPropertyDescriptor(function H() {}, "prototype");
console.log("desc", d.writable, d.enumerable, d.configurable, typeof d.value, d.value.constructor.name);
console.log("ctor", F.prototype.constructor === F, Object.getPrototypeOf(F.prototype) === Object.prototype);
console.log("ctordesc", show(Object.getOwnPropertyDescriptor(F.prototype, "constructor") && Object.keys(Object.getOwnPropertyDescriptor(F.prototype, "constructor"))));
console.log("same", F.prototype === F.prototype);
console.log("instanceof", new F() instanceof F, {} instanceof F, Object.create(F.prototype) instanceof F);

function K() { this.v = 1; }
const k1 = new K();
console.log("construct", Object.getPrototypeOf(k1) === K.prototype, k1.v, k1.constructor === K);

function L() {}
L.prototype = { tag: "replaced" };
console.log("replace", new L().tag, L.prototype.constructor === Object);

function M() {}
M.extra = 1;
console.log("order", std(Object.getOwnPropertyNames(M)));

function N() {}
Object.defineProperty(N, "prototype", { writable: false });
const nd = Object.getOwnPropertyDescriptor(N, "prototype");
console.log("define", nd.writable, typeof nd.value, nd.value.constructor === N);
N.prototype = 5;
console.log("nonwritable", typeof N.prototype);

function P() {}
Object.freeze(P);
console.log("frozen", typeof P.prototype, P.prototype.constructor === P, Object.isFrozen(P));

function Q() {}
console.log("delete", delete Q.prototype, typeof Q.prototype);

const arrow = () => {};
const method = { m() {} }.m;
async function af() {}
function* gf() {}
async function* agf() {}
class C {}
class D extends C {}
console.log("arrow", arrow.hasOwnProperty("prototype"), Object.getOwnPropertyNames(arrow).join(","));
console.log("method", method.hasOwnProperty("prototype"));
console.log("async", af.hasOwnProperty("prototype"));
console.log("gen", gf.hasOwnProperty("prototype"), Object.getPrototypeOf(gf.prototype) === Object.getPrototypeOf(function* () {}).prototype);
console.log("agen", agf.hasOwnProperty("prototype"));
const cd = Object.getOwnPropertyDescriptor(C, "prototype");
console.log("class", cd.writable, cd.enumerable, cd.configurable, Object.getOwnPropertyNames(C).join(","));
console.log("derived", Object.getPrototypeOf(D.prototype) === C.prototype, new D() instanceof C);
console.log("bound", F.bind(null).hasOwnProperty("prototype"), new (F.bind(null))() instanceof F);

function R() {}
class S extends R {}
console.log("extendsFn", new S() instanceof R, Object.getPrototypeOf(S.prototype) === R.prototype);

function T() {}
const proxy = new Proxy(T, {});
console.log("proxy", proxy.prototype === T.prototype, new proxy() instanceof T);

function U() {}
console.log("descs", std(Object.keys(Object.getOwnPropertyDescriptors(U))));
console.log("entries", Object.entries(U).length, Object.keys(U).length, JSON.stringify(Object.assign({}, U)));

function V() {}
const vProtoBefore = Reflect.get(V, "prototype");
console.log("reflect", vProtoBefore === V.prototype, Reflect.has(V, "prototype"));

function W() {}
W.prototype.hello = function () { return "hi"; };
console.log("methodOnProto", new W().hello());

function X() {}
const xs = [];
for (const k in X) xs.push(k);
console.log("forin", xs.length);

function makeMany() {
  const fs = [];
  for (let i = 0; i < 1000; i++) fs.push(function () { return i; });
  let n = 0;
  for (const f of fs) n += f();
  const probe = fs[500];
  return [n, typeof probe.prototype, probe.prototype.constructor === probe, fs[0].prototype !== fs[1].prototype].join(",");
}
console.log("many", makeMany());

function Y() {}
Object.setPrototypeOf(Y, null);
console.log("nullproto", Object.getPrototypeOf(Y.prototype) === Object.prototype);

function Z() {}
Object.preventExtensions(Z);
console.log("nonext", typeof Z.prototype, Z.prototype.constructor === Z);

function A2() { return new.target === A2; }
console.log("newtarget", new A2() instanceof A2, Reflect.construct(A2, []) instanceof A2);

function B2() {}
function C2() {}
const b2 = Reflect.construct(B2, [], C2);
console.log("reflectConstruct", Object.getPrototypeOf(b2) === C2.prototype);

function D2() {}
console.log("toStringTag", Object.prototype.toString.call(D2.prototype), String(D2.prototype));
console.log("sealed", Object.isSealed(function () {}), Object.isExtensible(function () {}.prototype));
