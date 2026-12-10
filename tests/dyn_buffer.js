"use strict";
const { Buffer } = require("node:buffer");

function show(label, f) {
  let r;
  try {
    r = f();
  } catch (e) {
    r = "throws " + e.name + " " + (e.code || "") + " " + e.message;
  }
  if (r instanceof Uint8Array) r = (Buffer.isBuffer(r) ? "B" : "U") + "[" + Array.from(r).join(",") + "]";
  console.log(label, typeof r === "string" ? JSON.stringify(r) : String(r));
}

const encs = ["utf8", "utf-8", "hex", "base64", "base64url", "latin1", "binary", "ascii", "ucs2", "utf16le"];
const strs = ["", "a", "hello world", "héllo wörld", "日本語", "\u{1F600}x", "\uD800", "ab\uDC00cd", "\uD83D", "\x00\x7f\x80\xff", "zz", "abc", "0g1f2e", "SGVsbG8gV29ybGQ=", "SGVsbG8_V29y-ZA", "SGV sbG8\n", "S=GVs", "aĀb"];
for (const e of encs) {
  for (const s of strs) {
    show("from " + e + " " + JSON.stringify(s), () => Buffer.from(s, e));
    show("byteLength " + e + " " + JSON.stringify(s), () => Buffer.byteLength(s, e));
  }
}

const bytes = [
  [],
  [0x61],
  [0x68, 0x65, 0x6c, 0x6c, 0x6f],
  [0xc3, 0xa9, 0x41],
  [0xe6, 0x97, 0xa5, 0xe6],
  [0xff, 0xfe, 0x80, 0x00, 0x7f],
  [0xf0, 0x9f, 0x98, 0x80, 0xf0, 0x9f],
  [0xed, 0xa0, 0x80, 0x41],
  [0xc0, 0x80, 0xe0, 0x80, 0x80],
  [0x00, 0xd8, 0x00, 0xdc, 0x41],
];
for (const e of encs) {
  for (const b of bytes) {
    const buf = Buffer.from(b);
    show("toString " + e + " " + b.join(","), () => buf.toString(e));
    show("toString range " + e + " " + b.join(","), () => buf.toString(e, 1, 4));
  }
}

const big = Buffer.from("The quick brown fox jumps over the lazy dog. 0123456789 abcdefg".repeat(20));
show("big utf8", () => big.toString().length);
show("big hex", () => big.toString("hex").slice(0, 40) + big.toString("hex").length);
show("big b64", () => big.toString("base64").slice(-40));
show("big b64url", () => big.toString("base64url").slice(-40));
show("big latin1 len", () => big.toString("latin1").length);
show("roundtrip b64", () => Buffer.from(big.toString("base64"), "base64").equals(big));
show("roundtrip hex", () => Buffer.from(big.toString("hex"), "hex").equals(big));
show("roundtrip ucs2", () => Buffer.from(big.toString("ucs2"), "ucs2").length);
const nonascii = Buffer.from("héllo wörld ünïcode — 日本語テキスト ✓ ".repeat(5));
show("nonascii utf8", () => nonascii.toString());
show("nonascii latin1", () => nonascii.toString("latin1").length);
show("nonascii ascii", () => nonascii.toString("ascii").slice(0, 30));

show("toString start NaN", () => Buffer.from("abcdef").toString("utf8", NaN, 3));
show("toString start neg", () => Buffer.from("abcdef").toString("utf8", -5, 3));
show("toString end big", () => Buffer.from("abcdef").toString("utf8", 2, 100));
show("toString end<start", () => Buffer.from("abcdef").toString("utf8", 4, 2));
show("toString bad enc", () => Buffer.from("abcdef").toString("nope"));
show("toString enc null", () => Buffer.from("abcdef").toString(null));
show("toString str start", () => Buffer.from("abcdef").toString("utf8", "2", "4"));

show("alloc", () => Buffer.alloc(5));
show("alloc fill num", () => Buffer.alloc(5, 257));
show("alloc fill str", () => Buffer.alloc(7, "abc"));
show("alloc fill hex", () => Buffer.alloc(5, "a1b2", "hex"));
show("alloc fill badhex", () => Buffer.alloc(5, "zz", "hex"));
show("alloc fill buf", () => Buffer.alloc(5, Buffer.from([1, 2])));
show("alloc fill empty buf", () => Buffer.alloc(5, Buffer.alloc(0)));
show("alloc neg", () => Buffer.alloc(-1));
show("alloc str", () => Buffer.alloc("5"));
show("alloc fill utf8 split", () => Buffer.alloc(5, "é"));
show("allocUnsafe len", () => Buffer.allocUnsafe(10).length);
show("allocUnsafeSlow len", () => Buffer.allocUnsafeSlow(10).length);
show("allocUnsafe proto", () => Object.getPrototypeOf(Buffer.allocUnsafe(3)) === Buffer.prototype);
show("allocUnsafe 0", () => Buffer.allocUnsafe(0));
show("tag", () => Object.prototype.toString.call(Buffer.alloc(1)));
show("isBuffer", () => Buffer.isBuffer(Buffer.alloc(1)) + " " + Buffer.isBuffer(new Uint8Array(1)));
show("instanceof", () => (Buffer.alloc(1) instanceof Uint8Array) + " " + (Buffer.from("a") instanceof Buffer));

const f = Buffer.alloc(10);
show("fill 1", () => f.fill(1));
show("fill range", () => f.fill(2, 3, 6));
show("fill str off", () => f.fill("xy", 1));
show("fill str enc", () => f.fill("6162", "hex"));
show("fill str off enc", () => f.fill("6162", 2, "hex"));
show("fill str off end enc", () => f.fill("6162", 2, 5, "hex"));
show("fill bad enc", () => f.fill("a", "nope"));
show("fill bad range", () => f.fill(1, -1));
show("fill end over", () => f.fill(1, 0, 11));
show("fill off>end", () => f.fill(3, 5, 2));
show("fill bad enc + range", () => f.fill("a", 0, 20, "nope"));
show("fill empty str", () => f.fill(""));
show("fill bool", () => f.fill(true));
show("fill float", () => f.fill(3.9));
show("fill neg", () => f.fill(-1));
show("fill obj", () => f.fill({ valueOf() { return 9; } }));
show("fill u16", () => f.fill(new Uint16Array([0x102, 0x304])));
show("fill ucs2", () => f.fill("ab", "ucs2"));
show("fill b64", () => f.fill("AQID", "base64"));

const w = Buffer.alloc(8);
show("write", () => w.write("hello") + " " + w.toString());
show("write off", () => w.write("ab", 6) + " " + w.toString("hex"));
show("write off len", () => w.write("xyz", 1, 2) + " " + w.toString("hex"));
show("write enc", () => w.write("ffee", "hex") + " " + w.toString("hex"));
show("write off enc", () => w.write("ffee", 4, "hex") + " " + w.toString("hex"));
show("write partial utf8", () => w.write("aaaaaaa日") + " " + w.toString("hex"));
show("write surrogate", () => w.write("\uD800z") + " " + w.toString("hex"));
show("write ucs2 odd", () => w.write("abc", 3, "ucs2") + " " + w.toString("hex"));
show("write latin1", () => w.write("éĀx", "latin1") + " " + w.toString("hex"));
show("write ascii", () => w.write("éĀx", "ascii") + " " + w.toString("hex"));
show("write b64", () => w.write("AQIDBAUGBwgJ", "base64") + " " + w.toString("hex"));
show("write bad hex", () => w.write("a1zz", "hex") + " " + w.toString("hex"));
show("write off over", () => w.write("a", 9));
show("write nonstr", () => w.write(5));
show("write bad enc", () => w.write("a", "nope"));
show("utf8Write", () => w.utf8Write("QQ", 2) + " " + w.toString("hex"));
show("latin1Write", () => w.latin1Write("ZZ", 0) + " " + w.toString("hex"));
show("hexSlice", () => w.hexSlice(1, 3));

const hay = Buffer.from("abcabcabdabcabcxyzéabc");
show("indexOf str", () => hay.indexOf("abd"));
show("indexOf str off", () => hay.indexOf("abc", 4));
show("indexOf neg off", () => hay.indexOf("abc", -6));
show("indexOf byte", () => hay.indexOf(0x78));
show("indexOf byte 256+", () => hay.indexOf(0x178));
show("indexOf buf", () => hay.indexOf(Buffer.from("cxy")));
show("indexOf empty", () => hay.indexOf(""));
show("indexOf empty off", () => hay.indexOf("", 100));
show("indexOf hex", () => hay.indexOf("6162", 1, "hex"));
show("indexOf enc as off", () => hay.indexOf("6162", "hex"));
show("indexOf ucs2", () => Buffer.from("abcd", "ucs2").indexOf("c", 0, "ucs2"));
show("indexOf utf8 nonascii", () => hay.indexOf("é"));
show("indexOf latin1 nonascii", () => Buffer.from("xé", "latin1").indexOf("é", 0, "latin1"));
show("indexOf missing", () => hay.indexOf("zzz"));
show("indexOf bad", () => hay.indexOf({}));
show("lastIndexOf str", () => hay.lastIndexOf("abc"));
show("lastIndexOf off", () => hay.lastIndexOf("abc", 10));
show("lastIndexOf neg", () => hay.lastIndexOf("abc", -10));
show("lastIndexOf byte", () => hay.lastIndexOf(0x61));
show("lastIndexOf empty", () => hay.lastIndexOf(""));
show("includes", () => hay.includes("xyz") + " " + hay.includes("xyzz"));
const big4 = Buffer.from("The quick brown fox jumps over the lazy dog. 0123456789 abcdefg".repeat(64) + "needle-in-hay");
show("indexOf long needle", () => big4.indexOf("lazy dog. 0123456789 abcdefgThe quick"));
show("indexOf tail", () => big4.indexOf("needle-in-hay"));
show("lastIndexOf long", () => big4.lastIndexOf("brown fox jumps"));

const a = Buffer.from([1, 2, 3]);
const b = Buffer.from([1, 2, 4]);
show("compare", () => a.compare(b) + " " + b.compare(a) + " " + a.compare(a));
show("compare prefix", () => Buffer.from([1, 2]).compare(a));
show("compare ranges", () => a.compare(b, 0, 2, 0, 2));
show("compare range err", () => a.compare(b, 0, 9));
show("compare bad", () => a.compare("x"));
show("Buffer.compare", () => Buffer.compare(a, b));
show("equals", () => a.equals(Buffer.from([1, 2, 3])) + " " + a.equals(b));
show("equals bad", () => a.equals([1]));
show("concat", () => Buffer.concat([a, b, Buffer.alloc(0), new Uint8Array([9])]));
show("concat len", () => Buffer.concat([a, b], 4));
show("concat len big", () => Buffer.concat([a], 6));
show("concat empty", () => Buffer.concat([]));
show("concat bad", () => Buffer.concat([a, "x"]));
show("concat not array", () => Buffer.concat("x"));
const c = Buffer.from("abcdefgh");
show("copy", () => c.copy(w, 1, 2, 5) + " " + w.toString("hex"));
show("copy overlap", () => c.copy(c, 2, 0, 5) + " " + c.toString());
show("copy neg", () => c.copy(w, -1));
show("slice", () => c.slice(2, 5).toString());
show("slice neg", () => c.slice(-3).toString());
show("subarray shares", () => { const s = c.subarray(1, 3); s[0] = 0x5a; return c.toString(); });
show("slice float", () => c.slice(1.7, 4.2).toString());
show("slice str", () => c.slice("1", "3").toString());
show("toJSON", () => JSON.stringify(Buffer.from([1, 2, 3])));
show("from json", () => Buffer.from({ type: "Buffer", data: [5, 6] }));
show("from arraylike", () => Buffer.from({ length: 3, 0: 1, 1: 300, 2: -1 }));
show("from array floats", () => Buffer.from([1.5, -1, 256, "7", null]));
show("from ab", () => { const ab = new ArrayBuffer(8); const v = Buffer.from(ab, 2, 3); v[0] = 7; return new Uint8Array(ab).join(","); });
show("from ab oob", () => Buffer.from(new ArrayBuffer(4), 5));
show("from u16", () => Buffer.from(new Uint16Array([1, 0x1ff])));
show("from buf copies", () => { const x = Buffer.from("ab"); const y = Buffer.from(x); y[0] = 0x7a; return x.toString() + y.toString(); });
show("from num", () => Buffer.from(5));
show("from null", () => Buffer.from(null));
show("of", () => Buffer.of(1, 2, 3));
show("swap16", () => Buffer.from([1, 2, 3, 4]).swap16());
show("swap32", () => Buffer.from([1, 2, 3, 4]).swap32());
show("swap64 bad", () => Buffer.from([1, 2, 3, 4]).swap64());
show("isEncoding", () => ["utf8", "UTF-8", "hex", "Base64", "binary", "nope", "", "ucs-2", 1].map((e) => Buffer.isEncoding(e)).join(","));
show("readUInt32LE", () => Buffer.from([1, 2, 3, 4, 5]).readUInt32LE(1));
show("readInt16BE", () => Buffer.from([0xff, 0xfe]).readInt16BE(0));
show("read oob", () => Buffer.from([1, 2]).readUInt32LE(0));
show("read float off", () => Buffer.from([1, 2, 3, 4]).readUInt8(1.5));
show("read off str", () => Buffer.from([1, 2, 3, 4]).readUInt8("1"));
show("read off range", () => Buffer.from([1, 2, 3, 4]).readUInt16LE(3));
show("write uint8 range", () => Buffer.alloc(2).writeUInt8(300));
show("writeDoubleLE", () => { const x = Buffer.alloc(8); x.writeDoubleLE(1.5); return x; });
show("buffer prop", () => { const x = Buffer.alloc(4); return x.buffer instanceof ArrayBuffer && x.buffer.byteLength >= 4; });
show("alloc buffer exact", () => { const x = Buffer.alloc(4); return x.buffer.byteLength + " " + x.byteOffset; });
show("alloc via buffer", () => { const x = Buffer.alloc(4); new Uint8Array(x.buffer, x.byteOffset, 4)[1] = 9; return x; });
show("parent", () => Buffer.alloc(3).parent instanceof ArrayBuffer);
show("from utf8 view writes", () => { const x = Buffer.from("abc"); const u = new Uint8Array(x.buffer, x.byteOffset, x.length); u[0] = 0x41; return x.toString(); });
show("unsafe offset ok", () => { const x = Buffer.allocUnsafe(5); return x.byteOffset + x.length <= x.buffer.byteLength; });
show("transcode", () => require("node:buffer").transcode(Buffer.from("hé"), "utf8", "latin1"));
show("isUtf8", () => require("node:buffer").isUtf8(Buffer.from([0xc3, 0xa9])) + " " + require("node:buffer").isUtf8(Buffer.from([0xc3])));
show("isAscii", () => require("node:buffer").isAscii(Buffer.from("abc")));
show("inspect", () => require("node:util").inspect(Buffer.from("hello")));
show("ta subarray", () => { const x = Buffer.alloc(6, 1); const y = x.subarray(2); y.fill(5); return x; });
show("sort", () => Buffer.from([3, 1, 2]).sort());
show("map", () => Buffer.from([1, 2]).map((v) => v * 2));
show("set", () => { const x = Buffer.alloc(4); x.set([1, 2], 1); return x; });
show("ta methods", () => { const x = Buffer.from("hello"); return x.reverse().toString() + x.at(-1) + x.join("-"); });
show("structuredClone", () => { const x = structuredClone(Buffer.from("ab")); return x.constructor.name + x.length; });
show("many allocs", () => { let s = 0; for (let i = 0; i < 2000; i++) { const x = Buffer.alloc(i % 100, i & 255); s += x.length + (x.length ? x[0] : 0); } return s; });
show("many from", () => { let s = 0; for (let i = 0; i < 2000; i++) { const x = Buffer.from("v" + i); s += x.length + x[1]; } return s; });
function room(r) {
  let a = Buffer.allocUnsafe(8);
  if (a.buffer.byteLength !== 65536) return null;
  let left = 65536 - a.byteOffset - 8;
  while (left - r > 30000) {
    Buffer.allocUnsafe(30000);
    a = Buffer.allocUnsafe(8);
    left = 65536 - a.byteOffset - 8;
  }
  const need = left - r - 8;
  if (need > 0) Buffer.allocUnsafe(need);
  return Buffer.allocUnsafe(1);
}
const probes = [];
function poolProbe(label, r, mk) {
  const p = room(r);
  if (p === null) return probes.push(["pool " + label, "no pool"]);
  const b = mk();
  const same = b.buffer === p.buffer;
  probes.push(["pool " + label, [65536 - p.byteOffset - 8, same, same ? b.byteOffset - p.byteOffset : b.byteOffset, b.length, b.buffer.byteLength].join(" ")]);
}
function flushProbes() {
  for (const [l, v] of probes) show(l, () => v);
  probes.length = 0;
}
show("poolSize", () => Buffer.poolSize);
show("pool adjacent", () => { const x = Buffer.allocUnsafe(10), y = Buffer.allocUnsafe(10), z = Buffer.allocUnsafe(3), w = Buffer.from("hello"), v = Buffer.concat([w, w]); return [x.buffer === y.buffer, y.byteOffset - x.byteOffset, z.byteOffset - y.byteOffset, w.byteOffset - z.byteOffset, v.byteOffset - w.byteOffset, x.buffer.byteLength].join(" "); });
show("pool sizes", () => [4095, 32767, 32768, 40000].map((n) => [Buffer.allocUnsafe(n).buffer.byteLength, Buffer.from("a".repeat(n)).buffer.byteLength, Buffer.alloc(n).buffer.byteLength, Buffer.allocUnsafeSlow(n).buffer.byteLength].join("/")).join(" "));
show("pool utf8 big", () => { const d = Buffer.from("€".repeat(10923)); const e = Buffer.from("€".repeat(5462)); return d.length + " " + d.buffer.byteLength + " " + e.length + " " + e.buffer.byteLength; });
poolProbe("utf8 len250", 900, () => Buffer.from("a".repeat(250)));
poolProbe("utf8 len200", 900, () => Buffer.from("a".repeat(200)));
poolProbe("utf8 len230", 900, () => Buffer.from("a".repeat(230)));
poolProbe("hex len460", 900, () => Buffer.from("ab".repeat(230), "hex"));
poolProbe("hex len400", 900, () => Buffer.from("ab".repeat(200), "hex"));
poolProbe("b64 len400", 900, () => Buffer.from("QUJD".repeat(100), "base64"));
poolProbe("latin1 len250", 900, () => Buffer.from("a".repeat(250), "latin1"));
poolProbe("ucs2 len200", 900, () => Buffer.from("a".repeat(200), "ucs2"));
poolProbe("utf8 len9000", 30000, () => Buffer.from("a".repeat(9000)));
poolProbe("badhex", 900, () => Buffer.from("abzz", "hex"));
poolProbe("arr 890", 900, () => Buffer.from(new Array(890).fill(1)));
poolProbe("arr 901", 900, () => Buffer.from(new Array(901).fill(1)));
poolProbe("u16", 900, () => Buffer.from(new Uint16Array(10).fill(300)));
poolProbe("u8 copy", 900, () => Buffer.from(new Uint8Array(100)));
poolProbe("concat 900", 900, () => Buffer.concat([Buffer.alloc(450), Buffer.alloc(450)]));
poolProbe("concat 880", 900, () => Buffer.concat([Buffer.alloc(440), Buffer.alloc(440)]));
poolProbe("concat tl", 900, () => Buffer.concat([Buffer.alloc(450, 1)], 800));
poolProbe("unsafe 0", 900, () => Buffer.allocUnsafe(0));
poolProbe("from empty", 900, () => Buffer.from(""));
poolProbe("alloc small", 900, () => Buffer.alloc(10));
poolProbe("slow small", 900, () => Buffer.allocUnsafeSlow(10));
poolProbe("concat bad", 900, () => { try { Buffer.concat([Buffer.alloc(10), "abc"]); } catch (e) { return Buffer.allocUnsafe(1); } });
flushProbes();
show("concat tl zero", () => Array.from(Buffer.concat([Buffer.from([1, 2])], 5)).join(","));
show("concat bad msg", () => Buffer.concat([Buffer.alloc(1), "abc"]));
show("own hex partial", () => { const b = Buffer.from("ab".repeat(20000) + "zz", "hex"); return b.length + " " + b.buffer.byteLength + " " + b.byteOffset; });
show("concat getter reads", () => { let reads = 0; const list = [Buffer.from("ab")]; Object.defineProperty(list, 1, { get() { reads++; return Buffer.from("cd"); }, enumerable: true }); const a = Buffer.concat(list).toString() + reads; reads = 0; return a + " " + Buffer.concat(list, 3).toString() + reads; });
show("concat tl bad", () => Buffer.concat([Buffer.alloc(2), new Uint16Array(2)], 3));
show("concat tl neg", () => Buffer.concat([Buffer.alloc(2)], -1));
show("concat tl frac", () => Buffer.concat([Buffer.alloc(2)], 1.5));
show("poolSize change", () => { const old = Buffer.poolSize; Buffer.poolSize = 100; const q = Buffer.allocUnsafe(10); const q2 = Buffer.allocUnsafe(60); const q3 = Buffer.from("x".repeat(60)); Buffer.poolSize = old; return [q.buffer.byteLength, q2.buffer.byteLength, q3.buffer.byteLength].join(" "); });
show("many unsafe keep", () => { const keep = []; for (let i = 0; i < 3000; i++) { const x = Buffer.allocUnsafe(i % 50 + 1); x.fill(i & 255); keep.push(x); } let ok = true; for (let i = 0; i < keep.length; i++) if (keep[i][0] !== (i & 255) || keep[i].length !== i % 50 + 1) ok = false; return ok; });
