const strs = ["200", "0", "00012", "-0", "+5", "-17", "123456789012345", "1234567890123456", "12345678901234567890", "1.5", " 42 ", "\t7\n", "1e3", "0x1F", "0b101", "0o17", "Infinity", "-Infinity", "+Infinity", "", "  ", "abc", "12abc", "1.2.3", ".5", "5.", "1e", "  9 　", "٣", "1٣", "-", "+", "0x", "1_000"];
for (const s of strs) {
  const a = +s;
  const b = parseFloat(s);
  const c = parseInt(s, 10);
  console.log(JSON.stringify(s), Object.is(a, -0) ? "-0" : a, Object.is(b, -0) ? "-0" : b, c);
}
const long = "1".repeat(70) + ".5";
console.log(+long, parseFloat(long), parseFloat(long + "é"), parseFloat("3.25éx"), parseFloat("  -2.5e2zz"));
const nums = [0, -0, 1, 9, 10, -1, -9, -10, 99, 100, 255, 65535, 2147483647, -2147483648, 4294967296, 999999999999999, 1e15, -999999999999999, 1e21, 1.5, -0.5, 0.1, 1e-7, 123456789.125, NaN, Infinity, -Infinity, 2 ** 53, -(2 ** 53)];
for (const n of nums) console.log(String(n), `${n}`, n + "", [n].join(","), (n).toString());
let acc = "";
for (let i = -50; i < 50; i += 7) acc += `${i}|${i * 1000}|${i / 4}|`;
console.log(acc);
const rec = {};
const keys = ["ts", "ip", "status", "1", "2", "x"];
for (let r = 0; r < 3; r++) for (let i = 0; i < keys.length; i++) rec[keys[i]] = i + r;
console.log(JSON.stringify(rec), Object.keys(rec).join());
