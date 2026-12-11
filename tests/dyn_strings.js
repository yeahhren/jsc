const out = [];
const p = (...a) => out.push(a.map((x) => (typeof x === "string" ? JSON.stringify(x) : String(x))).join(" "));

const ff = "ÿ";
const big = "Ā";
const astral = "\u{1F600}";
const lone = "\ud800";
const trail = "\udc00";
const samples = ["", "a", "abc", ff, big, ff + big, "café", "ß", "µ", "àÀ", astral, lone, trail, lone + "x", "x" + trail, "A" + astral + "z", "ÿþý", "MiXeD CaSe 123", "\t  spaced  \n", "﻿bom"];

for (const s of samples) {
  p("len", s, s.length, [...s].length);
  p("codes", s, Array.from({ length: s.length }, (_, i) => s.charCodeAt(i)).join(","));
  p("cp", s, s.codePointAt(0), s.at(-1), s.charAt(0), s[0]);
  p("case", s, s.toUpperCase(), s.toLowerCase());
  p("trim", s, s.trim(), s.trimStart(), s.trimEnd());
  p("slice", s, s.slice(1), s.slice(-2), s.substring(1, 3), s.substr(-3, 2));
  p("pad", s, s.padStart(6, "ÿ"), s.padEnd(5, big), s.repeat(2));
  p("well", s, s.isWellFormed(), s.toWellFormed());
  p("norm", s, s.normalize("NFD").length, s.normalize("NFC").length);
  p("json", s, JSON.stringify(s), JSON.parse(JSON.stringify(s)) === s);
  p("enc", s, encodeURIComponent(s.isWellFormed() ? s : "x"), escape(s));
}

for (const a of samples) {
  const row = [];
  for (const b of samples) {
    row.push((a === b ? "=" : "") + (a < b ? "<" : a > b ? ">" : "~") + (a + b).length + (a + b === b + a ? "s" : ""));
  }
  p("cmp", a, row.join(" "));
}

for (const a of samples) {
  for (const b of samples) {
    if (!b) continue;
    p("find", a, b, a.indexOf(b), a.lastIndexOf(b), a.includes(b), a.startsWith(b), a.endsWith(b), a.split(b).length, a.replace(b, "<$&>"), a.replaceAll(b, "_"));
  }
}

let s = "";
for (let i = 0; i < 2000; i++) s += String.fromCharCode(i % 7 === 0 ? 0x100 + i : 0x20 + (i % 200));
p("build", s.length, s.charCodeAt(0), s.charCodeAt(7), s.charCodeAt(1999), s.indexOf("Ā"), s.lastIndexOf(" "));
let t = "";
for (let i = 0; i < 3000; i++) t = t + (i % 3 ? "ab" : "ÿ");
p("narrow", t.length, t.charCodeAt(0), t.charCodeAt(2), t.slice(100, 110), t.split("ÿ").length, t.toUpperCase().length);
let u = "";
for (let i = 0; i < 500; i++) u = String(i) + u;
p("prepend", u.length, u.slice(0, 20), u.slice(-20), u.indexOf("250249"));
let tl = "";
for (let i = 0; i < 300; i++) tl = `${tl}<${i}:${i % 2 ? ff : big}>`;
p("template", tl.length, tl.slice(0, 30), tl.charCodeAt(tl.length - 2), tl.split(":").length);
const parts = [];
for (let i = 0; i < 400; i++) parts.push(i % 5 ? "w" + i : "ā" + i);
const joined = parts.join(",");
p("join", joined.length, joined.split(",").length, joined.slice(0, 40), parts.join("").length);

const longL = "x".repeat(100000) + "y";
const longW = "ā".repeat(100000) + "y";
p("long", longL.length, longL.indexOf("y"), longW.indexOf("y"), longL.slice(99990).length, longW.slice(-3), longL.lastIndexOf("x"), (longL + longW).length);
const sub = longL.slice(500, 50500);
p("sub", sub.length, sub === "x".repeat(50000), sub.charCodeAt(49999), (sub + "z").length);

const m = new Map();
for (let i = 0; i < 300; i++) m.set((i % 2 ? "k" : "ā") + i, i);
let ms = 0;
for (let i = 0; i < 300; i++) ms += m.get((i % 2 ? "k" : "ā") + i);
p("map", m.size, ms, m.has("k1"), m.has("ā0"), m.has("k0"));
const o = {};
o["ÿ" + "a"] = 1;
o["Ā" + "a"] = 2;
o["ab".slice(0, 1) + "b"] = 3;
p("obj", JSON.stringify(o), o["ÿa"], o["Āa"], o.ab, Object.keys(o).join("|"));

function sw(k) {
  switch (k) {
    case "alpha": return 1;
    case "ÿ": return 2;
    case "Ā": return 3;
    case "": return 4;
    case "a" + "b": return 5;
    default: return 0;
  }
}
p("switch", ["alpha", "ÿ", "Ā", "", "ab", "x", "alph" + "a", "ÿ".toUpperCase()].map(sw).join(","));

p("regexp", "café Āx ÿ".replace(/\w+/g, "[$&]"), /ÿ/.test("aÿb"), /[Ā-Ȁ]/.exec("abāc").index, "aéb".match(/./gu).length, "ÿÿ".search(/ÿ$/));
p("regexp2", "xÿyĀz".split(/[ÿĀ]/).join("|"), "AbCÀà".replace(/[a-zà]/gi, "_"), /^é$/i.test("É"), astral.match(/./u)[0].length, astral.match(/./)[0].length);
let rs = "";
for (let i = 0; i < 200; i++) rs += i % 2 ? "abé " : "cd ";
p("regexp3", rs.match(/\w+/g).length, rs.replace(/b./g, "#").slice(0, 30), [...rs.matchAll(/(c)(d)/g)].length, rs.lastIndexOf("é"));
const fold = ["ÿ", "Ÿ", "µ", "Μ", "μ", "é", "É", "ß", "ẞ", "k", "K", "s", "ſ", "ÿab", "xxÿab", "XXŸAB"];
const pats = [/Ÿ/i, /ÿ/i, /Μ/i, /μ/i, /µ/i, /É/i, /K/i, /ſ/i, /Ÿab/i, /ÿab/i, /Ÿab/iu, /k/iu, /s/iu, /[Ÿ-ſ]/i, /[^Ā-￿]/, /Ā|ÿ/, /x+ÿ/i, /ab$/i];
for (const re of pats) p("fold", String(re), fold.map((s) => { const m = re.exec(s); return m ? m.index + ":" + m[0].length : "-"; }).join(" "));
let lat = "";
for (let i = 0; i < 300; i++) lat += String.fromCharCode(32 + (i * 7) % 224);
p("bigre", lat.replace(/[À-ÿ]+/g, "<>").length, lat.split(/ÿ|Ā/).length, (lat + "Ā").match(/Ā$/).index, lat.search(/[à-ï]{2}/), /ÿ/.test(lat));
p("bigsub", lat.slice(5, 200) === lat.substring(5, 200), (lat + "Ā").slice(1, 299) === lat.slice(1, 299), (lat + "Ā").slice(0, 300) === lat, new Set([lat, lat.slice(0), lat + ""]).size);
const m2 = new Map();
m2.set((lat + "Ā").slice(0, 300), 1);
p("bigmap", m2.get(lat), m2.has(lat.slice(0, 299) + lat[299]), JSON.stringify(lat).length, JSON.parse(JSON.stringify(lat + "Ā ")) === lat + "Ā ");

p("conv",String(12345), String(-0), String(1e21), (255).toString(16), Number("  42 "), Number("0x1f"), parseInt("ÿ12"), parseFloat("3.5e2x"), +"Ā");
p("fromcc", String.fromCharCode(65, 255, 256, 0xd83d, 0xde00), String.fromCodePoint(0x1f600, 255).length, String.raw`a\n${1}`);
p("iter", [..."aÿĀ" + astral].join("|"), Array.from("xé").length);
p("locale", ["b", "é", "a", "z", "Ā"].sort().join(""), ["b", "é", "a", "z"].sort((x, y) => x.localeCompare(y)).join(""));
p("atob", btoa("ÿþ"), atob(btoa("été")), new TextEncoder().encode("ÿĀ").length, new TextDecoder().decode(new Uint8Array([0xc3, 0xbf, 0xc4, 0x80])));
const subj = "ab12cd345ef" + "Ā";
for (const t of ["[$&]", "$$-$1", "$2$1", "$`|$'", "$0$3$9$10$01$11$", "x$<n>y", "$", "$$$", "a$`b$'c"]) {
  p("tpl" + t, subj.replace(/(\d)(\d)?/g, t), "lorem 12".replace(/(\d)(\d)?/g, t), subj.replace(/(?<n>\d)/, t));
}
const ord = [];
const ta = { toString() { ord.push("ts"); return "T"; }, valueOf() { ord.push("vo"); return 2; } };
const tb = { [Symbol.toPrimitive](h) { ord.push(h); return h === "string" ? "S" : 9; } };
p("concat", `${ta}${tb}${1.5}${-0}${null}${undefined}${true}${10n}`, ta + "|" + tb, "a" + 7, 7 + "a", "x" + -0, "x" + 1e21, 0.1 + "y", "Ā" + 3, 3 + "Ā", ord.join(","));
let thrown = [];
for (const f of [() => `${Symbol("x")}`, () => "a" + Symbol("y"), () => `${ta}${Symbol("z")}${ta}`]) {
  try { f(); } catch (e) { thrown.push(e.constructor.name); }
}
p("concaterr", thrown.join(","), ord.join(","), typeof `${1}`, `${"Ā"}${255}`.length, `${""}`, `${"only"}`, `a${""}b${""}`);
let acc = "";
for (let i = 0; i < 50; i++) acc = `${acc}${i},`;
p("concatloop", acc.length, acc.slice(-6), "n" + 2147483647 + -2147483648 + 4294967296 + 1e300 + NaN + Infinity);
const numsrc = [" 42 ", "  3.5e2x", "﻿-0x1F", "  -12px", "0b101", "Infinityx", "+.5", "1e", "Ā 1", "7Ā", "\t\n 99  ", "123456789012345678901"];
for (const t of numsrc) p("num", t, Number(t), parseFloat(t), parseInt(t), parseInt(t, 16), +t);
const wideSrc = "Ā" + "key-alpha-beta-gamma-delta";
const viewKey = wideSrc.slice(1);
const m3 = new Map([["key-alpha-beta-gamma-delta", 1], ["k", 2], ["Ā", 3]]);
const s3 = new Set(["key-alpha-beta-gamma-delta", "x"]);
let mapHits = 0;
for (let i = 0; i < 300; i++) {
  if (m3.get(viewKey) === 1 && m3.has("k") && m3.get("Ā") === 3 && s3.has(viewKey) && !m3.has("key-alpha-beta-gamma-delt")) mapHits++;
  m3.set(viewKey, 1);
}
p("mapwide", mapHits, m3.size, [...m3.keys()].join("|"));
const arr3 = ["a", "key-alpha-beta-gamma-delta", "Ā", 1];
let arrHits = 0;
for (let i = 0; i < 300; i++) if (arr3.includes(viewKey) && arr3.indexOf("Ā") === 2 && arr3.lastIndexOf(viewKey) === 1 && !arr3.includes("A")) arrHits++;
p("arrwide", arrHits);
let tcount = 0;
const vals = [1, "s", null, undefined, {}, () => 0, 1n, Symbol.iterator, true];
for (let i = 0; i < 300; i++) for (const v of vals) if (typeof v === "string" || typeof v === "function" || typeof v === "bigint") tcount++;
p("typeofs", tcount, [..."aÿĀ😀b"].length, "xyz".search(/y/), (wideSrc + "z").search(/a-b/), "lat".search(/q/));

console.log(out.join("\n"));
