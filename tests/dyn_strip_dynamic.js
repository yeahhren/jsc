const parts = [["to", "Upper", "Case"], ["re", "peat"], ["code", "Point", "At"]];
const names = parts.map((p) => p.join(""));
const s = "abc";
for (const n of names) {
  console.log(n, String.prototype[n].call(s, 2));
}
const g = ["Ma", "th"].join("");
const fns = [["m", "ax"], ["c", "brt"], ["tr", "unc"]].map((p) => p.join(""));
for (const f of fns) {
  console.log(f, globalThis[g][f](27, 8.5));
}
const arr = [3, 1, 2];
const k = ["with"].join("");
console.log(Array.prototype[k].call(arr, 0, 9).join(","));
