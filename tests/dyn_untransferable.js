"use strict";
const { isMarkedAsUntransferable, markAsUntransferable, MessageChannel } = require("worker_threads");

const show = (name, f) => {
  try {
    const r = f();
    console.log(name, "ok", JSON.stringify(r));
  } catch (e) {
    console.log(name, e.name, JSON.stringify(e.message), e.code, e instanceof DOMException);
  }
};

const pooled = Buffer.from("abc");
show("pool from", () => isMarkedAsUntransferable(pooled.buffer));
show("pool unsafe", () => isMarkedAsUntransferable(Buffer.allocUnsafe(8).buffer));
show("pool hex", () => isMarkedAsUntransferable(Buffer.from("abcd", "hex").buffer));
show("pool concat", () => isMarkedAsUntransferable(Buffer.concat([Buffer.from("a"), Buffer.from("b")]).buffer));
show("alloc", () => isMarkedAsUntransferable(Buffer.alloc(8).buffer));
show("slow", () => isMarkedAsUntransferable(Buffer.allocUnsafeSlow(8).buffer));
show("big", () => isMarkedAsUntransferable(Buffer.from("x".repeat(40000)).buffer));
show("view only", () => isMarkedAsUntransferable(pooled));
show("plain ab", () => isMarkedAsUntransferable(new ArrayBuffer(4)));
show("prims", () => [isMarkedAsUntransferable(1), isMarkedAsUntransferable(null), isMarkedAsUntransferable(undefined), isMarkedAsUntransferable("s")]);

show("transfer", () => pooled.buffer.transfer());
show("transferToFixedLength", () => pooled.buffer.transferToFixedLength(4));
show("still usable", () => pooled.toString() + " " + pooled.buffer.byteLength + " " + pooled.buffer.detached);

show("clone transfer pool", () => structuredClone(pooled, { transfer: [pooled.buffer] }));
show("clone transfer pool ab", () => structuredClone(pooled.buffer, { transfer: [pooled.buffer] }));
show("clone pool no transfer", () => structuredClone(pooled.buffer.slice(0, 3)).byteLength);
show("clone order", () => {
  const a = new ArrayBuffer(4);
  try {
    structuredClone(1, { transfer: [a, pooled.buffer] });
  } catch (e) {
    return [e.name, a.byteLength];
  }
});

show("mark ab", () => {
  const a = new ArrayBuffer(4);
  markAsUntransferable(a);
  let r;
  try { a.transfer(); } catch (e) { r = e.message; }
  return [isMarkedAsUntransferable(a), r, a.byteLength];
});
show("mark ab clone", () => {
  const a = new ArrayBuffer(4);
  markAsUntransferable(a);
  return structuredClone(a, { transfer: [a] });
});
show("mark ab plain clone", () => {
  const a = new ArrayBuffer(4);
  markAsUntransferable(a);
  return structuredClone(a).byteLength;
});
show("mark obj", () => {
  const o = {};
  markAsUntransferable(o);
  return [isMarkedAsUntransferable(o), isMarkedAsUntransferable(Object.create(o))];
});
show("mark fn", () => {
  const f = () => {};
  markAsUntransferable(f);
  return isMarkedAsUntransferable(f);
});
show("mark prim", () => {
  markAsUntransferable(5);
  return isMarkedAsUntransferable(5);
});
show("mark view", () => {
  const u = new Uint8Array(4);
  markAsUntransferable(u);
  return [isMarkedAsUntransferable(u), isMarkedAsUntransferable(u.buffer)];
});

show("clone transfer ok", () => {
  const u = new Uint8Array([1, 2, 3, 4]);
  const r = structuredClone({ x: u.buffer, y: new Uint8Array(u.buffer, 1, 2) }, { transfer: [u.buffer] });
  return [r.x.byteLength, r.y[0], r.y[1], r.y.buffer === r.x, u.byteLength, u.buffer.detached];
});
show("clone transfer unused", () => {
  const a = new ArrayBuffer(4);
  structuredClone(1, { transfer: [a] });
  return a.detached;
});
show("clone transfer obj", () => structuredClone(1, { transfer: [{}] }));
show("clone transfer num", () => structuredClone(1, { transfer: [1] }));
show("clone transfer dup", () => { const a = new ArrayBuffer(4); return structuredClone(1, { transfer: [a, a] }); });
show("clone transfer detached", () => { const a = new ArrayBuffer(4); a.transfer(); return structuredClone(1, { transfer: [a] }); });
show("clone transfer sab", () => structuredClone(1, { transfer: [new SharedArrayBuffer(4)] }));
show("clone transfer notiter", () => structuredClone(1, { transfer: 5 }));
show("clone opts num", () => structuredClone(1, 5));
show("clone opts null", () => structuredClone(1, null));
show("clone transfer undef", () => structuredClone(1, { transfer: undefined }));

const { port1, port2 } = new MessageChannel();
show("post pool", () => { port1.postMessage(pooled, [pooled.buffer]); return pooled.buffer.byteLength; });
show("post pool opts", () => { port1.postMessage(pooled, { transfer: [pooled.buffer] }); return pooled.buffer.byteLength; });
show("post ab", () => { const a = new ArrayBuffer(4); port1.postMessage(a, [a]); return a.byteLength; });
show("post set", () => { const a = new ArrayBuffer(4); port1.postMessage(1, new Set([a])); return a.byteLength; });
show("post invalid", () => port1.postMessage(1, [{}]));
show("post dup", () => { const a = new ArrayBuffer(4); port1.postMessage(1, [a, a]); });
show("post num", () => port1.postMessage(1, 5));
show("post str", () => port1.postMessage(1, "ab"));
port1.close();
