"use strict";
function show(label, f) {
  let r;
  try {
    r = f();
  } catch (e) {
    r = "throws " + e.name + " " + (e.code || "") + " " + e.message;
  }
  if (r instanceof Uint8Array) r = "U[" + Array.from(r).join(",") + "]";
  console.log(label, typeof r === "string" ? JSON.stringify(r) : String(r));
}

const te = new TextEncoder();
const td = new TextDecoder();
const strs = ["", "a", "hello", "héllo", "日本語", "\u{1F600}", "a\u{1F600}b", "\uD800", "\uDC00", "x\uD800", "\uD800𐀀", "􏿿", "abc\uD83D", "\u0080߿ࠀ￿", "The quick brown fox jumps over the lazy dog. 0123456789 abcdefg".repeat(3), "ascii then é".repeat(9)];
for (const s of strs) {
  show("encode " + JSON.stringify(s).slice(0, 30), () => te.encode(s));
  for (const n of [0, 1, 2, 3, 4, 5, 7, 16, 200]) {
    const d = new Uint8Array(n);
    show("encodeInto " + JSON.stringify(s).slice(0, 30) + " " + n, () => { const r = te.encodeInto(s, d); return JSON.stringify(r) + " " + Object.keys(r).join(",") + " " + Array.from(d).join(","); });
  }
}
show("encodeInto u16 dest", () => { const d = new Uint16Array(4); const r = te.encodeInto("abcé", d); return JSON.stringify(r) + Array.from(new Uint8Array(d.buffer)).join(","); });
show("encodeInto offset view", () => { const ab = new ArrayBuffer(8); const d = new Uint8Array(ab, 2, 4); const r = te.encodeInto("hello", d); return JSON.stringify(r) + Array.from(new Uint8Array(ab)).join(","); });
show("encodeInto dataview", () => { const d = new DataView(new ArrayBuffer(4)); return JSON.stringify(te.encodeInto("hi", d)); });
show("encodeInto int8", () => { const d = new Int8Array(3); return JSON.stringify(te.encodeInto("é", d)) + Array.from(d).join(","); });
show("encodeInto buffer", () => { const d = Buffer.alloc(3); return JSON.stringify(te.encodeInto("abcd", d)) + d.toString(); });
show("encodeInto non-string", () => { const d = new Uint8Array(8); return JSON.stringify(te.encodeInto(12345, d)) + Array.from(d).join(","); });
show("encodeInto no dest", () => te.encodeInto("a"));
show("encodeInto bad dest", () => te.encodeInto("a", [1, 2]));
show("encodeInto detached", () => { const ab = new ArrayBuffer(4); const d = new Uint8Array(ab); ab.transfer(); return JSON.stringify(te.encodeInto("ab", d)); });
show("encode undefined", () => te.encode());
show("encode num", () => te.encode(12));
show("encode obj", () => te.encode({ toString() { return "ok"; } }));
show("encoding", () => te.encoding);
show("result proto", () => Object.getPrototypeOf(te.encodeInto("a", new Uint8Array(2))) === Object.prototype);
show("result mutable", () => { const r = te.encodeInto("a", new Uint8Array(2)); r.read = 9; r.extra = 1; return JSON.stringify(r); });
show("many", () => { const d = new Uint8Array(64); let s = 0; for (let i = 0; i < 5000; i++) { const r = te.encodeInto("v" + i + "é", d); s += r.read * 3 + r.written; } return s; });

const bufs = [[], [0x61, 0x62], [0xef, 0xbb, 0xbf, 0x61], [0xc3, 0xa9], [0xc3], [0xe6, 0x97, 0xa5], [0xf0, 0x9f, 0x98, 0x80], [0xff, 0x41], [0xed, 0xa0, 0x80], [0xc2, 0x80, 0xc3, 0xbf], [0xe0, 0x80, 0x41], [0xf4, 0x90, 0x80, 0x80]];
for (const b of bufs) {
  const u = new Uint8Array(b);
  show("decode " + b.join(","), () => td.decode(u));
  show("decode fatal " + b.join(","), () => new TextDecoder("utf-8", { fatal: true }).decode(u));
  show("decode ignoreBOM " + b.join(","), () => new TextDecoder("utf-8", { ignoreBOM: true }).decode(u));
  show("decode latin1 " + b.join(","), () => new TextDecoder("latin1").decode(u));
  show("decode utf16 " + b.join(","), () => new TextDecoder("utf-16le").decode(u));
}
show("decode stream", () => { const d = new TextDecoder(); return d.decode(new Uint8Array([0xe6, 0x97]), { stream: true }) + "|" + d.decode(new Uint8Array([0xa5, 0x61])); });
show("decode stream end", () => { const d = new TextDecoder(); return d.decode(new Uint8Array([0xe6]), { stream: true }) + "|" + d.decode(); });
show("decode dataview", () => td.decode(new DataView(new Uint8Array([0x68, 0x69]).buffer)));
show("decode ab", () => td.decode(new Uint8Array([0x68, 0x69]).buffer));
show("decode u16", () => td.decode(new Uint16Array([0x6968])));
show("decode bad", () => td.decode("x"));
show("decode long ascii", () => td.decode(te.encode("abc".repeat(500))).length);
show("decode long mixed", () => td.decode(te.encode("aé日\u{1F600}".repeat(300))).length);
show("decoder bad label", () => new TextDecoder("nope"));
show("decoder props", () => { const d = new TextDecoder("UTF8", { fatal: true }); return d.encoding + d.fatal + d.ignoreBOM; });
