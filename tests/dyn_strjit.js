const out = [];
const p = (...a) => out.push(a.map((x) => JSON.stringify(x)).join(" "));

const words = ["alpha", "beta", "gam" + "ma", "x".repeat(3), "ÿÿ", "ĀĀ", "", "1", "01", "beta".slice(0), ("be" + "ta").toString()];
function sw(w) {
  switch (w) {
    case "alpha": return 1;
    case "beta": return 2;
    case "gamma": return 3;
    case "xxx": return 4;
    case "ÿÿ": return 5;
    case "ĀĀ": return 6;
    case "": return 7;
    case "1": return 8;
    default: return 0;
  }
}
let s1 = 0;
for (let i = 0; i < 20000; i++) s1 += sw(words[i % words.length]) * (i % 7);
p("switch", s1);

let eq = [0, 0, 0, 0];
const lhs = ["a", "ab", "ab".slice(0, 1), "a" + "b", "1", 1, "ÿ", "Ā", null, undefined, "b".repeat(40), "b".repeat(39) + "b"];
for (let r = 0; r < 3000; r++) {
  for (let i = 0; i < lhs.length; i++) {
    const a = lhs[i], b = lhs[(i + r) % lhs.length];
    if (a === b) eq[0]++;
    if (a !== b) eq[1]++;
    if (a == b) eq[2]++;
    if (a != b) eq[3]++;
  }
}
p("eq", eq);

const strs = ["hello", "ÿxĀy", "a".repeat(50) + "b", "😀z", ""];
let ch = [];
for (const s of strs) {
  let acc = "";
  let codes = 0;
  for (let r = 0; r < 300; r++) {
    for (let i = -2; i < s.length + 2; i++) {
      const c1 = s.charAt(i), c2 = s[i], c3 = s.charAt(i + 0.5), c4 = s.charAt(NaN);
      if (r === 0) acc += c1 + "|" + (c2 === undefined ? "U" : c2) + "|" + c3 + "|" + c4 + ";";
      codes = (codes + (c1.length + (c2 ? c2.charCodeAt(0) : 1))) | 0;
    }
  }
  ch.push([acc, codes]);
}
p("charat", ch);

let rope = "";
for (let i = 0; i < 100; i++) rope = rope + "abcdefghij" + i;
let rc = 0;
for (let r = 0; r < 50; r++) {
  let t = rope + r;
  for (let i = 0; i < t.length; i += 7) rc = (rc + t.charCodeAt(i) + (t[i] === "a" ? 1 : 0) + (t.charAt(i) === "b" ? 2 : 0)) | 0;
}
p("ropechars", rc);

const sym = Symbol("s");
let mixed = 0;
const vals = ["s", sym, 1, "1", true, {}, [], "x".repeat(33)];
for (let r = 0; r < 2000; r++) for (const a of vals) for (const b of vals) if (a === b) mixed++;
p("mixed", mixed);

let nums = "";
for (let i = -5; i < 1100; i += 37) nums += String(i) + "," + (i * 1.5) + "," + `${i}` + ";";
p("nums", nums.length, nums.slice(0, 60), String(1023), String(1024), String(-0), (1e21).toString(), String(2 ** 53));

console.log(out.join("\n"));
