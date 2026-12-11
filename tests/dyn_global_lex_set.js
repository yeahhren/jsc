const out = [];
try { early = 1; } catch (e) { out.push("tdz " + e.constructor.name); }
let early = 0;
let s = 0;
var v = 0;
const k = 5;
let str = "";
function bump(n) { for (let i = 0; i < n; i++) { s += i; v += 2; str = "x" + i; } }
function* g(n) { for (let i = 0; i < n; i++) { s += 1; yield i; } }
async function a(n) { for (let i = 0; i < n; i++) { s += await i; } }
for (let r = 0; r < 3; r++) bump(1000);
out.push("s " + s, "v " + v, "str " + str);
for (const x of g(500)) s -= x;
out.push("after gen " + s);
for (let i = 0; i < 2000; i++) { s = s + 1; early = s; }
out.push("loop " + s + " " + early);
function setK() { k = 6; }
for (let i = 0; i < 3; i++) { try { setK(); } catch (e) { out.push("const " + e.constructor.name); } }
out.push("k " + k);
Object.defineProperty(globalThis, "ro", { value: 1, writable: false, configurable: true });
function setRo() { ro = 2; }
for (let i = 0; i < 3; i++) setRo();
out.push("ro " + ro);
function setRoStrict() { "use strict"; ro = 3; }
try { setRoStrict(); } catch (e) { out.push("ro strict " + e.constructor.name); }
let obj = null;
for (let i = 0; i < 100; i++) obj = { i, tag: "t" + i };
out.push("obj " + obj.i + obj.tag);
bump(1);
out.push("v again " + v);
a(300).then(() => {
  out.push("async " + s);
  console.log(out.join("\n"));
});
