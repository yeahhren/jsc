const t0 = performance.now();
let total = 0;
for (let i = 0; i < 2000000; i++) {
  const s = "item-" + i + ":" + (i * 2);
  total += s.length;
}
const parts: string[] = [];
for (let i = 0; i < 200000; i++) parts.push("x" + i);
const joined = parts.join(",");
console.log(total, joined.length, "ms=" + Math.round(performance.now() - t0));