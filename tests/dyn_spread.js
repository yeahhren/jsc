function show(label, o) {
  const keys = Reflect.ownKeys(o).map((k) => String(k));
  const parts = keys.map((k) => {
    const d = Object.getOwnPropertyDescriptor(o, k) || Object.getOwnPropertyDescriptor(o, Symbol.for(k.slice(7, -1)));
    return d ? k + "=" + String(d.value) + (d.writable ? "w" : "") + (d.enumerable ? "e" : "") + (d.configurable ? "c" : "") : k;
  });
  console.log(label, parts.join(" "));
}

const base = { id: 1, label: "abc", score: 3.5, tags: ["x"] };
const a = { ...base };
show("copy", a);
a.label = "changed";
console.log("independent", base.label, a.label, a.tags === base.tags);

show("override", { ...base, label: "q" });
show("before", { label: "first", ...base });
show("both", { x: 0, ...base, id: 9, y: 2 });
show("two", { ...base, ...{ score: 7, extra: true } });
show("empty", { ...{} });
show("nullish", { ...null, ...undefined, k: 1 });
show("array", { ...[10, 20, 30] });
show("string", { ..."hey" });
show("number", { ...5, n: 1 });

const frozen = Object.freeze({ f: 1, g: 2 });
show("frozen", { ...frozen });

const hidden = { v: 1 };
Object.defineProperty(hidden, "secret", { value: 2, enumerable: false });
show("nonenum", { ...hidden });

let calls = 0;
const withGetter = { a: 1, get b() { calls++; return this.a + 1; }, c: 3 };
show("getter", { ...withGetter });
console.log("getter calls", calls);

const sym = Symbol.for("s");
const withSym = { a: 1, [sym]: 2, b: 3 };
const ws = { ...withSym };
console.log("sym", Object.keys(ws).join(","), ws[sym]);

const withIdx = { b: 1, 2: "two", a: 2, 0: "zero" };
show("indexed", { ...withIdx });

class P { constructor() { this.own = 1; } get proto() { return 5; } }
P.prototype.inherited = 7;
const pi = new P();
show("instance", { ...pi });

const accTarget = { get a() { return "acc"; }, ...{ a: "data" } };
show("acc-target", accTarget);

const proto = { inh: 1 };
const child = Object.create(proto);
child.own = 2;
show("proto", { ...child });

const nullProto = Object.create(null);
nullProto.z = 26;
nullProto.y = 25;
show("nullproto", { ...nullProto });

const dict = {};
for (let i = 0; i < 200; i++) dict["k" + i] = i;
delete dict.k5;
const dc = { ...dict };
console.log("dict", Object.keys(dc).length, dc.k4, dc.k5, dc.k199);

const { label, ...rest } = base;
show("rest", rest);
console.log("rest label", label);
const { id, tags, ...rest2 } = base;
show("rest2", rest2);
const { ...all } = base;
show("restall", all);
const { a: ra, ...rr } = withGetter;
show("rest-getter", rr);
const { [sym]: rs, ...rsym } = withSym;
console.log("rest-sym", Object.keys(rsym).join(","), rs, rsym[sym]);

function Button({ variant = "primary", children, ...rest }) {
  return { className: `btn btn-${variant}`, type: "button", ...rest, children };
}
for (let i = 0; i < 3; i++) show("button" + i, Button({ variant: i ? "link" : undefined, "data-post": i, children: "c" + i }));

function render(vnode) {
  return vnode.type({ ...vnode.props, children: vnode.children });
}
const Row = ({ item, selected, children }) => item.id * 10 + (selected ? 1 : 0) + children.length;
let acc = 0;
for (let i = 0; i < 2000; i++) {
  acc += render({ type: Row, props: { item: { id: i }, selected: i % 3 === 0, key: i }, children: [i] });
}
console.log("render", acc);

let st = { items: [], selected: -1, sort: "id", page: 1 };
for (let i = 0; i < 1000; i++) st = { ...st, page: st.page + 1, selected: i };
show("state", st);

const big = [];
for (let i = 0; i < 300; i++) big.push({ id: i, label: "x" + i });
const mapped = big.map((it, i) => (i % 10 === 0 ? { ...it, label: it.label + "!" } : it));
console.log("mapped", mapped[0].label, mapped[1].label, mapped[290].label, mapped.filter((x, i) => x !== big[i]).length);

const nonExt = Object.preventExtensions({ q: 1 });
try {
  Object.assign(nonExt, { ...base });
} catch (e) {
  console.log("nonext", e instanceof TypeError);
}
