const uleb = (n) => {
  const o = [];
  do {
    let b = n & 0x7f;
    n >>>= 7;
    if (n) b |= 0x80;
    o.push(b);
  } while (n);
  return o;
};
const str = (s) => [...uleb(s.length), ...Buffer.from(s)];
const vec = (items) => [...uleb(items.length), ...items.flat()];
const sec = (id, body) => [id, ...uleb(body.length), ...body];
const mod = (...secs) => new Uint8Array([0, 0x61, 0x73, 0x6d, 1, 0, 0, 0, ...secs.flat()]);
const I32 = 0x7f, I64 = 0x7e, F32 = 0x7d, F64 = 0x7c;
const sig = (params, results) => [0x60, ...vec(params.map((x) => [x])), ...vec(results.map((x) => [x]))];
const body = (code) => {
  const b = [0, ...code, 0x0b];
  return [...uleb(b.length), ...b];
};
const exp = (name, kind, idx) => [...str(name), kind, idx];

const numeric = mod(
  sec(1, vec([sig([I32, I32], [I32]), sig([I64, I64], [I64]), sig([F32], [F32]), sig([], []), sig([F64, F64], [F64])])),
  sec(3, vec([[0], [0], [1], [3], [2], [4]])),
  sec(7, vec([exp("add", 0, 0), exp("div", 0, 1), exp("add64", 0, 2), exp("trap", 0, 3), exp("f32id", 0, 4), exp("mul", 0, 5)])),
  sec(10, vec([body([0x20, 0, 0x20, 1, 0x6a]), body([0x20, 0, 0x20, 1, 0x6d]), body([0x20, 0, 0x20, 1, 0x7c]), body([0x00]), body([0x20, 0]), body([0x20, 0, 0x20, 1, 0xa2])])),
  sec(0, [...str("meta"), 1, 2, 3]),
);

const memory = mod(
  sec(1, vec([sig([I32], [I32]), sig([I32, I32], [])])),
  sec(3, vec([[0], [0], [1]])),
  sec(5, vec([[1, 1, 4]])),
  sec(7, vec([exp("memory", 2, 0), exp("load", 0, 0), exp("grow", 0, 1), exp("store", 0, 2)])),
  sec(10, vec([body([0x20, 0, 0x2d, 0, 0]), body([0x20, 0, 0x40, 0]), body([0x20, 0, 0x20, 1, 0x36, 2, 0])])),
  sec(11, vec([[0, 0x41, 8, 0x0b, ...str("hello")]])),
);

const imports = mod(
  sec(1, vec([sig([I32], []), sig([I32], [I32]), sig([I32, I32], []), sig([], [I32])])),
  sec(2, vec([[...str("env"), ...str("log"), 0, 0], [...str("env"), ...str("twice"), 0, 1], [...str("env"), ...str("mem"), 2, 0, 1], [...str("env"), ...str("base"), 3, I32, 0]])),
  sec(3, vec([[1], [2], [3]])),
  sec(7, vec([exp("run", 0, 2), exp("poke", 0, 3), exp("base", 0, 4)])),
  sec(10, vec([body([0x20, 0, 0x10, 0, 0x20, 0, 0x10, 1]), body([0x20, 0, 0x20, 1, 0x3a, 0, 0]), body([0x23, 0])])),
);

const tables = mod(
  sec(1, vec([sig([], [I32]), sig([I32], [I32])])),
  sec(3, vec([[0], [0], [1], [0]])),
  sec(4, vec([[0x70, 0, 2]])),
  sec(6, vec([[I32, 1, 0x41, 5, 0x0b]])),
  sec(7, vec([exp("tbl", 1, 0), exp("counter", 3, 0), exp("dispatch", 0, 2), exp("inc", 0, 3), exp("f0", 0, 0)])),
  sec(9, vec([[0, 0x41, 0, 0x0b, ...vec([[0], [1]])]])),
  sec(10, vec([body([0x41, 10]), body([0x41, 20]), body([0x20, 0, 0x11, 0, 0]), body([0x23, 0, 0x41, 1, 0x6a, 0x24, 0, 0x23, 0])])),
);

const thrown = (f) => {
  try {
    f();
  } catch (e) {
    return e;
  }
  return null;
};
const show = (e) => (e ? `${e.constructor.name}:${e.name}:${e.message}` : "no error");
const kind = (e) => (e ? e.name : "no error");

async function main() {
  console.log(typeof WebAssembly, Object.prototype.toString.call(WebAssembly));
  console.log(WebAssembly.validate(numeric), WebAssembly.validate(new Uint8Array([1, 2, 3])));
  console.log(kind(thrown(() => new WebAssembly.Module(new Uint8Array([1, 2, 3])))), thrown(() => new WebAssembly.Module(1)).name);

  const m = new WebAssembly.Module(numeric);
  console.log(WebAssembly.Module.exports(m).map((e) => `${e.name}:${e.kind}`).join(","));
  console.log(new Uint8Array(WebAssembly.Module.customSections(m, "meta")[0]).join(","), WebAssembly.Module.customSections(m, "nope").length);
  const e = new WebAssembly.Instance(m).exports;
  console.log(Object.getPrototypeOf(e), Object.isFrozen(e), Object.keys(e).join(","));
  console.log(e.add(2, 3), e.add(0x7fffffff, 1), e.add("7", 1.9), e.add.name, e.add.length, e.f32id.length, typeof e.add);
  console.log(show(thrown(() => e.div(1, 0))));
  console.log(show(thrown(() => e.trap())));
  console.log(e.div(-7, 2), e.mul(1.5, 2), e.f32id(0.1));
  console.log(e.add64(1n, 2n), e.add64(2n ** 63n - 1n, 1n), typeof e.add64(0n, 0n));
  console.log(kind(thrown(() => e.add64(1, 2))));

  const mx = (await WebAssembly.instantiate(memory)).instance.exports;
  const mem = mx.memory;
  console.log(mem instanceof WebAssembly.Memory, mem.buffer.byteLength, mem.buffer === mem.buffer);
  console.log(Buffer.from(mem.buffer, 8, 5).toString(), mx.load(9));
  mx.store(100, 0x01020304);
  const view = new Uint8Array(mem.buffer);
  console.log(view[100], view[103]);
  view[200] = 77;
  console.log(mx.load(200));
  const old = mem.buffer;
  console.log(mx.grow(1), old.byteLength, mem.buffer.byteLength, view.length, old === mem.buffer);
  console.log(new Uint8Array(mem.buffer)[8], mem.buffer.byteLength);
  const old2 = mem.buffer;
  console.log(mem.grow(1), old2.byteLength, mem.buffer.byteLength);
  console.log(kind(thrown(() => mem.grow(5))), mx.grow(9));
  console.log(show(thrown(() => mx.load(4 * 65536))));
  const own = new WebAssembly.Memory({ initial: 1, maximum: 2 });
  console.log(own.buffer.byteLength, own.grow(1), own.buffer.byteLength, kind(thrown(() => own.grow(1))), kind(thrown(() => new WebAssembly.Memory({}))));

  const logs = [];
  const shared = new WebAssembly.Memory({ initial: 1 });
  const env = { log: (x) => logs.push(x), twice: (x) => x * 2, mem: shared, base: 42 };
  const ix = (await WebAssembly.instantiate(await WebAssembly.compile(imports), { env })).exports;
  console.log(ix.run(21), logs.join(","), ix.base());
  ix.poke(5, 0x1ff);
  console.log(new Uint8Array(shared.buffer)[5]);
  const g = new WebAssembly.Global({ value: "i32" }, 7);
  console.log(new WebAssembly.Instance(new WebAssembly.Module(imports), { env: { ...env, base: g } }).exports.base());
  const boom = new Error("boom");
  const caught = thrown(() => new WebAssembly.Instance(new WebAssembly.Module(imports), { env: { ...env, twice: () => { throw boom; } } }).exports.run(1));
  console.log(caught === boom, caught instanceof WebAssembly.RuntimeError);
  console.log(kind(thrown(() => new WebAssembly.Instance(new WebAssembly.Module(imports)))));
  console.log(kind(thrown(() => new WebAssembly.Instance(new WebAssembly.Module(imports), {}))));
  console.log(kind(thrown(() => new WebAssembly.Instance(new WebAssembly.Module(imports), { env: { ...env, log: 1 } }))));
  console.log(kind(thrown(() => new WebAssembly.Instance(new WebAssembly.Module(imports), { env: { ...env, mem: {} } }))));
  console.log(kind(thrown(() => new WebAssembly.Instance(new WebAssembly.Module(imports), { env: { ...env, base: "x" } }))));

  const tx = new WebAssembly.Instance(new WebAssembly.Module(tables)).exports;
  console.log(tx.tbl.length, tx.dispatch(0), tx.dispatch(1), tx.tbl.get(0)(), tx.tbl.get(0) === tx.f0, tx.tbl === tx.tbl);
  console.log(kind(thrown(() => tx.dispatch(2))));
  tx.tbl.set(0, tx.tbl.get(1));
  console.log(tx.dispatch(0), tx.tbl.grow(2), tx.tbl.length, tx.tbl.get(3));
  console.log(kind(thrown(() => tx.tbl.set(0, () => 1))), kind(thrown(() => tx.tbl.get(10))));
  console.log(tx.counter.value, tx.inc(), tx.counter.value);
  tx.counter.value = 100;
  console.log(tx.inc(), tx.counter.valueOf(), tx.counter instanceof WebAssembly.Global);
  const fixed = new WebAssembly.Global({ value: "i64" }, 5n);
  console.log(fixed.value, kind(thrown(() => { fixed.value = 6n; })));
  const mutable = new WebAssembly.Global({ value: "f32", mutable: true }, 1.1);
  mutable.value = 2.2;
  console.log(mutable.value);
  const jsTable = new WebAssembly.Table({ element: "anyfunc", initial: 1 });
  jsTable.set(0, tx.f0);
  console.log(jsTable.get(0)(), jsTable.length);

  const res = new Response(numeric, { headers: { "content-type": "application/wasm" } });
  const streamed = await WebAssembly.instantiateStreaming(Promise.resolve(res));
  console.log(streamed.instance.exports.add(20, 22), streamed.module instanceof WebAssembly.Module);
  const rejected = await WebAssembly.compileStreaming(new Response(numeric)).catch((x) => x);
  console.log(kind(rejected));
  console.log(await WebAssembly.instantiate(1).catch((x) => x.name));
}

main().catch((e) => console.log("FAIL", e && e.stack ? e.stack : e));
