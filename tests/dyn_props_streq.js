function kind(t) {
  switch (t) {
    case "select": return 1;
    case "option": return 2;
    case "textarea": return 3;
    case "input": return 4;
    case "img": return 5;
    case "": return 6;
    case "é": return 7;
    case "a\u0000b": return 8;
    default: return 0;
  }
}
function eq(t) { return (t === "div") + 2 * (t !== "span") + 4 * ("img" === t); }

const parts = ["sel", "ect", "im", "g", "di", "v", "spa", "n", "", "é"];
const inputs = ["select", "option", "img", "div", "span", "", "é", "a\u0000b", "SELECT", "selec", "selectx", 5, null, undefined, {}, ["img"], new String("img")];
for (let i = 0; i < 8; i += 2) inputs.push(parts[i] + parts[i + 1]);
inputs.push("é".normalize("NFD"), "ab".slice(0, 1), JSON.parse('"option"'), String.fromCharCode(105, 109, 103), [..."input"].join(""));

let acc = [];
for (let r = 0; r < 3000; r++) {
  let s = "";
  for (const x of inputs) s += kind(x) + "" + eq(x);
  if (r % 1000 === 0) acc.push(s);
}
console.log(acc.join("|"));

const m = new Map();
for (let i = 0; i < 2000; i++) {
  const k = "k" + (i % 7);
  m.set(k, (m.get(k) || 0) + (k === "k3" ? 10 : 1));
}
console.log([...m.entries()].join(";"));

let loose = 0;
for (let i = 0; i < 2000; i++) {
  const v = i % 3 === 0 ? "1" : i % 3 === 1 ? 1 : new String("1");
  if (v == "1") loose++;
  if ("1" == v) loose++;
}
console.log(loose);

const idx = { "0": "zero", "7": "seven", "07": "oh-seven", "4294967295": "big" };
const arrLike = { 0: "a", 1: "b", length: 2 };
let ix = [];
for (let i = 0; i < 1500; i++) {
  const k = String(i % 3 === 0 ? 0 : 7);
  if (i % 500 === 0) ix.push(idx["0"], idx["7"], idx["07"], idx["4294967295"], idx[k], k === "0", k === "7", "0" in arrLike, Array.prototype.indexOf.call(arrLike, "b"), Object.keys(idx).join("/"));
}
console.log(ix.join(","));
function sw(k) { switch (k) { case "0": return "z"; case "7": return "s"; case "07": return "os"; default: return "d"; } }
console.log([0, 7, "07", "0", "7", 1].map((x) => sw(typeof x === "number" ? String(x) : x)).join(""));
