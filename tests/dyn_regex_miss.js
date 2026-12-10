const out = [];
const log = (...a) => out.push(a.map((x) => (typeof x === "string" ? x : JSON.stringify(x))).join(" "));
const inputs = ["", "/users/42", "/users/42/posts", "/user", "/users/", "abc", "/USERS/7", "users/1", "/users/42\n/users/9"];
const pats = [/^\/users\/(\d+)$/, /^\/users\/(\d+)$/i, /^\/users\/(\d+)$/m, /^\/users/, /^$/, /\/users\/(\d+)/, /^(?:\/users)\/(\d+)$/, /^\/u(s)ers\/(?<id>\d+)$/, /^\/users\/(\d+)$/g, /^\/users\/(\d+)$/y, /\/users\/(\d+)/g, /\/users\/(\d+)/y, /^\/users\/(\d+)$/u, /^\/users\/(\d+)$/gm];
for (const re of pats) {
  for (const s of inputs) {
    re.lastIndex = 0;
    const t = re.test(s);
    const l1 = re.lastIndex;
    re.lastIndex = 0;
    const e = re.exec(s);
    const l2 = re.lastIndex;
    re.lastIndex = 3;
    const t3 = re.test(s);
    const l3 = re.lastIndex;
    re.lastIndex = 0;
    const mm = s.match(re);
    const l4 = re.lastIndex;
    re.lastIndex = 2;
    const sr = s.search(re);
    const l5 = re.lastIndex;
    re.lastIndex = 1;
    const rp = s.replace(re, "<$&|$1>");
    const l6 = re.lastIndex;
    let all = "-";
    if (re.global) { re.lastIndex = 5; all = JSON.stringify([...s.matchAll(re)].map((m) => [m.index, m[0], m[1]])) + re.lastIndex; }
    const sp = s.split(re).length;
    log(String(re), JSON.stringify(s), t, l1, e && [e.index, ...e], e && e.groups, l2, t3, l3, mm, l4, sr, l5, rp, l6, all, sp);
  }
}
const g = /a/g;
g.lastIndex = 10;
log("g-miss", g.test("aaa"), g.lastIndex, g.exec("aaa"), g.lastIndex);
g.lastIndex = 1;
log("g-hit", g.test("aaa"), g.lastIndex, g.test("aaa"), g.lastIndex, g.test("aaa"), g.lastIndex);
const y = /b/y;
y.lastIndex = 1;
log("y", y.test("ab"), y.lastIndex, y.test("ab"), y.lastIndex, y.test("ba"), y.lastIndex);
const ro = /x/g;
Object.defineProperty(ro, "lastIndex", { writable: false, value: 2 });
try { ro.test("abc"); log("ro-miss", "no throw", ro.lastIndex); } catch (e) { log("ro-miss", e.constructor.name, ro.lastIndex); }
const ro2 = /x/;
Object.defineProperty(ro2, "lastIndex", { writable: false, value: 2 });
log("ro-nonglobal", ro2.test("abc"), ro2.lastIndex);
const li = /a/g;
li.lastIndex = { valueOf() { log("valueOf"); return 1; } };
log("li-obj", li.test("ba"), li.lastIndex);
li.lastIndex = "-5";
log("li-neg", li.test("bb"), li.lastIndex);
li.lastIndex = 2 ** 40;
log("li-huge", li.test("a"), li.lastIndex);
const ma = /^\/x\/(\d+)$/g;
log("matchAll-miss", [...ma[Symbol.matchAll]("/y/1")].length, ma.lastIndex);
const ma2 = /(\d)/g;
ma2.lastIndex = 2;
const iter = "1a2b3".matchAll(ma2);
ma2.lastIndex = 0;
log("matchAll-li", [...iter].map((m) => m.index).join(","), ma2.lastIndex);
const sub = /^a/;
sub.exec = function (s) { log("custom-exec", s); return null; };
log("custom-test", sub.test("abc"), "abc".search(sub), "abc".replace(sub, "Z"));
const proto = RegExp.prototype.exec;
RegExp.prototype.exec = function (s) { return s === "hit" ? Object.assign(["hit"], { index: 0, input: s }) : null; };
log("patched-proto", /^q$/.test("hit"), /^q$/.test("miss"), "hit".match(/^zz/) && "hit".match(/^zz/)[0]);
RegExp.prototype.exec = proto;
const cls = class extends RegExp { exec(s) { return super.exec(s); } };
log("subclass", new cls("^ab$").test("ab"), new cls("^ab$").test("abc"));
const flagsRe = /^a/;
Object.defineProperty(flagsRe, "flags", { value: "g" });
log("own-flags", "aaa".replace(flagsRe, "b"));
log("legacy", /^(z)(q)?$/.test("z"), RegExp.$1, RegExp.lastMatch, /^nope$/.test("x"), RegExp.$1);
let hits = 0;
let misses = 0;
const routes = [];
for (let i = 0; i < 300; i++) routes.push(new RegExp("^/api/v" + (i % 5) + "/r" + i + "/(\\d+)$"));
const paths = [];
for (let i = 0; i < 300; i += 7) paths.push("/api/v" + (i % 5) + "/r" + i + "/" + i * 3);
paths.push("/api/v9/r1/1", "/static/x.css", "");
for (const p of paths) {
  for (const r of routes) {
    const m = r.exec(p);
    if (m) { hits++; break; }
    misses++;
    if (r.test(p)) hits += 1000;
    if (p.match(r)) hits += 1000;
  }
}
log("router", hits, misses);
const uni = /^\u{1F600}x/u;
log("unicode", uni.test("\u{1F600}x"), uni.test("\uD83Dx"), /^\uD83D/u.test("\u{1F600}"), /^\uD83D/.test("\u{1F600}"));
const ci = /^abc/i;
log("ci", ci.test("ABCd"), ci.test("xabc"), /^ß/i.test("SS"), /^k/i.test("K"), /^k/iu.test("K"));
const ml = /^b/m;
log("multiline", ml.test("a\nb"), ml.exec("a\nb").index, /^b/.test("a\nb"));
const alt = /^(?:ab|cd)$/;
log("alt", alt.test("ab"), alt.test("cd"), alt.test("ac"));
const look = /^(?=a)ab/;
log("look", look.test("ab"), look.test("b"), /^(?!a)b/.test("b"));
const emp = /^/g;
log("empty-g", "abc".replace(emp, "-"), "abc".match(emp), emp.lastIndex);
console.log(out.join("\n"));
