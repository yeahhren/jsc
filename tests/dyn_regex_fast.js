function show(label, v) {
  console.log(label, JSON.stringify(v));
}

function scanCases(text) {
  const out = [];
  for (const re of [/\d+/g, /\s+/g, /[a-f0-9]+/g, /\w+/g, /[A-Z_]+/g, /[\xfe-Ă]+/g, /[,;:!?]/g, /[&<>"' ]/g, /[^a-z]+/g]) {
    re.lastIndex = 0;
    let c = 0;
    let first = -1;
    let last = -1;
    while (re.test(text)) {
      if (first < 0) first = re.lastIndex;
      last = re.lastIndex;
      c++;
    }
    out.push([re.source, c, first, last, re.lastIndex]);
  }
  return out;
}

const pad = "abcdefghijklmnopqrstuvwxyz";
const narrow = pad + pad + "1" + pad + "  \t" + pad.slice(0, 15) + "Z" + pad.slice(0, 16) + "\xfe\xff" + pad + "9";
const wide = narrow + "Āā xĂ" + pad.slice(0, 7) + "42";
show("scan narrow", scanCases(narrow));
show("scan wide", scanCases(wide));
for (let k = 0; k < 40; k++) {
  const s = (pad + pad).slice(0, k) + "7" + pad.slice(k % 26);
  const w = "Ā" + s;
  if (!/\d/.test(s) || s.search(/\d/) !== k || w.search(/\d/) !== k + 1 || w.search(/[0-9]/) !== k + 1) console.log("boundary fail", k);
}

function testLoop(re, s) {
  let c = 0;
  const seen = [];
  while (re.test(s)) {
    c++;
    seen.push(re.lastIndex);
    if (c > 50) break;
  }
  return [c, seen, re.lastIndex];
}
show("test g", testLoop(/o/g, "foo boo zoo"));
show("test y", testLoop(/o/y, "oo boo"));
const nonG = /o/;
nonG.lastIndex = 5;
show("test nong", [nonG.test("o"), nonG.lastIndex]);

const li = /a/g;
for (const v of [-1, 0.5, 2.9, NaN, "1", 100, Infinity, -Infinity, 3]) {
  li.lastIndex = v;
  const r = li.test("aaa");
  show("lastIndex " + String(v), [r, li.lastIndex]);
}
const liObj = /a/g;
let reads = 0;
liObj.lastIndex = { valueOf() { reads++; return 1; } };
show("lastIndex valueOf", [liObj.exec("aaa").index, liObj.lastIndex, reads]);
const sticky = /b/y;
sticky.lastIndex = 1;
show("sticky", [sticky.exec("abb")?.index, sticky.lastIndex, sticky.exec("abb")?.index, sticky.lastIndex, sticky.exec("abb"), sticky.lastIndex]);
const frozen = /a/g;
Object.defineProperty(frozen, "lastIndex", { writable: false, value: 0 });
try {
  frozen.test("aaa");
  console.log("frozen no throw");
} catch (e) {
  console.log("frozen", e instanceof TypeError);
}
try {
  frozen.test("bbb");
  console.log("frozen miss no throw");
} catch (e) {
  console.log("frozen miss", e instanceof TypeError);
}
const frozenNonG = /a/;
Object.defineProperty(frozenNonG, "lastIndex", { writable: false, value: 0 });
show("frozen nong", [frozenNonG.test("aaa"), frozenNonG.exec("xa").index]);

function execLoop(re, s) {
  const out = [];
  let m;
  while ((m = re.exec(s)) !== null) {
    out.push([m.index, m[0], m[1], m.length, re.lastIndex]);
    if (m[0] === "") re.lastIndex++;
    if (out.length > 30) break;
  }
  return out;
}
show("exec loop", execLoop(/e(\w)?/g, "the end eel e"));
show("exec loop wide", execLoop(/e(\w)?/g, "thĀe end eel e"));

const named = /(?<word>[a-z]+)-(?<num>\d+)?/dg;
const nm = named.exec("xx abc-12 def-");
show("named", [nm.index, nm.groups.word, nm.groups.num, nm.indices[0], nm.indices[1], nm.indices.groups.word, nm.indices.groups.num, Object.keys(nm)]);
const nm2 = named.exec("xx abc-12 def-");
show("named2", [nm2.index, nm2.groups.word, nm2.groups.num, nm2.indices[2], nm2.indices.groups.num, named.lastIndex]);
const plain = /b(c)?/.exec("abd");
show("plain keys", [Object.keys(plain), plain.length, plain[1], plain.input, plain.index, plain.groups, "indices" in plain]);

let execCalls = 0;
const proto = RegExp.prototype;
const origExec = proto.exec;
const patched = /x/g;
let hits = 0;
const subject = "x.x.x.x.x.x";
while (patched.test(subject)) {
  hits++;
  if (hits === 2) {
    proto.exec = function (s) {
      execCalls++;
      return origExec.call(this, s);
    };
  }
}
show("patched test", [hits, execCalls, patched.lastIndex]);
execCalls = 0;
const iterRe = /x/g;
const viaAll = [];
for (const m of subject.matchAll(iterRe)) {
  viaAll.push(m.index);
  if (viaAll.length === 2) proto.exec = origExec;
}
show("patched matchAll", [viaAll, execCalls]);
execCalls = 0;
const iter2 = subject.matchAll(/x/g);
const got = [];
for (const m of iter2) {
  got.push(m.index);
  if (got.length === 3) {
    proto.exec = function (s) {
      execCalls++;
      const r = origExec.call(this, s);
      if (r) r[0] = "X" + r[0];
      return r;
    };
  }
}
proto.exec = origExec;
show("matchAll patched midway", [got, execCalls]);

const fakeNext = [];
const it3 = "a1b2c3".matchAll(/\d/g);
fakeNext.push(it3.next().value[0]);
fakeNext.push([...it3].map((m) => m[0]));
fakeNext.push(it3.next());
show("iter manual", fakeNext);
show("iter spread", [..."aXbXc".matchAll(/X/g)].map((m) => [m.index, m.input]));
show("iter array from", Array.from("q1w22e333".matchAll(/(\d)+/g), (m) => m[0] + ":" + m[1]));

show("empty u", [..."a\u{1F600}b".matchAll(/(?:)/gu)].map((m) => m.index));
show("empty nonu", [..."a\u{1F600}b".matchAll(/(?:)/g)].map((m) => m.index));
show("empty u match", "a\u{1F600}b".match(/(?:)/gu).length);
show("empty replace u", "a\u{1F600}b".replace(/(?:)/gu, "-"));
show("empty replace", "a\u{1F600}b".replace(/(?:)/g, "-").length);
show("empty split u", "a\u{1F600}b".split(/(?:)/u).length);
show("empty split", "a\u{1F600}b".split(/(?:)/).length);
const eu = /(?:)/gu;
eu.lastIndex = 2;
show("lastIndex mid surrogate u", [eu.exec("a\u{1F600}b").index, eu.lastIndex]);
const en = /(?:)/g;
en.lastIndex = 2;
show("lastIndex mid surrogate", [en.exec("a\u{1F600}b").index, en.lastIndex]);
const lead = /\uDE00/u;
show("lone half u", [lead.test("\u{1F600}"), /\uDE00/.test("\u{1F600}")]);

class MyRe extends RegExp {
  exec(s) {
    const r = super.exec(s);
    if (r) r.sub = true;
    return r;
  }
}
const mr = new MyRe("o", "g");
show("subclass test", [mr.test("foo"), mr.lastIndex]);
show("subclass matchAll", [..."foo".matchAll(mr)].map((m) => [m.index, m.sub]));
show("subclass replace", "foo".replace(new MyRe("o", "g"), "0"));
show("subclass split", "a,b,c".split(new MyRe(",")));

const custom = {
  [Symbol.match](s) { return ["custom match " + s]; },
  [Symbol.replace](s, r) { return "custom replace " + s + r; },
  [Symbol.split](s) { return ["custom", s]; },
  [Symbol.search]() { return 42; },
};
show("symbol overrides", ["abc".match(custom), "abc".replace(custom, "!"), "abc".split(custom), "abc".search(custom)]);
const ownExec = /a/g;
ownExec.exec = function () { return null; };
show("own exec", [ownExec.test("aaa"), "aaa".replace(ownExec, "b"), "aaa".match(ownExec)]);
const ownFlags = /a/g;
Object.defineProperty(ownFlags, "flags", { value: "" });
show("own flags", ["aaa".replace(ownFlags, "b"), [..."aaa".matchAll(/a/g)].length, ownFlags.flags]);
show("flags getter", [/a/dgimsuy.flags, /a/v.flags, Object.getOwnPropertyDescriptor(RegExp.prototype, "flags").get.call({ global: true, sticky: 1 })]);

show("legacy", [/(\d)(\d)/.test("x12y"), RegExp.$1, RegExp.$2, RegExp.lastMatch, RegExp.leftContext, RegExp.rightContext]);
const lg = /(\w)x/g;
lg.test("axbxcx");
lg.test("axbxcx");
show("legacy g", [RegExp.$1, RegExp.input, lg.lastIndex]);

const big = "lorem ipsum dolor sit amet, 12345 consectetur ".repeat(2000);
const bigW = big + "ā";
for (const s of [big, bigW]) {
  const re = /\d+/g;
  let c = 0;
  while (re.test(s)) c++;
  const re2 = /e(\w)/g;
  let n = 0, m;
  while ((m = re2.exec(s)) !== null) n += m[1].charCodeAt(0);
  let p = 0;
  for (const mm of s.matchAll(/(\w+) (\w+)/g)) p += mm[2].length + mm.index;
  show("big", [s.length, c, n, p, s.split(/,\s*/).length, s.replace(/\d+/g, "#").length, s.match(/am/g).length]);
}
for (let k = 0; k < 3; k++) {
  const tl = /[aeiou][a-z]/g;
  let c = 0;
  while (tl.test(big)) c++;
  show("tier " + k, c);
}

function hot(label, re, inputs) {
  const out = [];
  for (let round = 0; round < 60; round++) {
    for (const s of inputs) {
      re.lastIndex = 0;
      const all = [];
      let m;
      if (re.global) {
        while ((m = re.exec(s)) !== null) {
          all.push(m.index + ":" + m.join("|"));
          if (m[0] === "") re.lastIndex++;
        }
      } else {
        m = re.exec(s);
        all.push(m ? m.index + ":" + m.join("|") : "null");
      }
      if (round === 0 || round === 59) out.push(all.join(","));
    }
  }
  show(label, out);
}
const mails = ["contact a.b+c@x-y.example.org or bob@host.io, not @bad or x@y", "no at sign here at all", "trailing@", "@lead x@y.z" + " pad".repeat(50) + " q@r.s"];
hot("email", /[\w.+-]+@[\w-]+\.[\w.]+/g, mails);
hot("email wide", /[\w.+-]+@[\w-]+\.[\w.]+/g, mails.map((s) => s + "ā"));
hot("caps reset", /(a)?b(c)|(d)e/g, ["ab abd dabc de ae xbc", "aaab bbbc dde"]);
hot("counted", /(?:ab){2,3}c|x{2}/g, ["abababc ababc abc xx xxx abababababc", "abx xab"]);
hot("multiline bol", /^\w+$/gm, ["one\ntwo three\nfour\n\nfive"]);
hot("word boundary", /\b\w{3}\b/g, ["ab abc abcd xyz q"]);
hot("lazy", /<.+?>|[A-Z]\w*?[a-z]/g, ["<a><bb> Hello World ZZ Zz"]);
hot("nonglobal", /(\d+)-(\d+)?x/, ["a 12-x 3-4x", "none", "1-2-3x"]);
hot("anchored", /^(\w+)\s(\w+)$/, ["hello world", "hello  world", "a b"]);
hot("sticky hot", /\w+\s*/y, ["alpha beta  gamma"]);
hot("empty alt", /a*|b/g, ["baaac", ""]);
hot("dot", /a.c/g, ["abc a\nc aXc", "a c aāc"]);
hot("lead run", /\d+x|[a-z]+!/g, ["123 456x abc def! 99", "1x2x33x"]);
hot("comma", /\s*,\s*/, ["a , b,c ,d"]);
const splitHot = [];
for (let i = 0; i < 80; i++) splitHot.push("x, y ,z,,w".split(/\s*,\s*/).join("|") + "/" + "a1b22c".split(/(\d)+/).join("|") + "/" + "abc".split(/(?:)/).length);
show("split loop", [splitHot[0], splitHot[79]]);
const replHot = [];
for (let i = 0; i < 80; i++) replHot.push("a-b-cc".replace(/-(\w)/g, "[$1]") + "a\u{1F600}b".replace(/(?:)/gu, ".") + "xyx".replace(/y/y, "Y") + "xyx".replace(/x/y, "X"));
show("replace loop", [replHot[0], replHot[79]]);
const stickyRepl = /b/y;
stickyRepl.lastIndex = 1;
show("sticky replace li", ["abb".replace(stickyRepl, "B"), stickyRepl.lastIndex, "abb".replace(stickyRepl, "B"), stickyRepl.lastIndex]);
const nonGlobalRepl = /b/;
nonGlobalRepl.lastIndex = 7;
show("nonglobal replace li", ["abb".replace(nonGlobalRepl, "B"), nonGlobalRepl.lastIndex]);
