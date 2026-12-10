function show(x) { return Object.is(x, -0) ? "-0" : String(x); }
function modv(a, b) { return a % b; }
function mod10(a) { return a % 10; }
function mod8(a) { return a % 8; }
function modm3(a) { return a % -3; }
const xs = [0, -0, 1, -1, 7, -7, 10, -10, 20, -20, 2147483647, -2147483648, 2147483648, -2147483649, 4294967296, 9007199254740991, -9007199254740991, 1e18, -1e18, 0.5, -0.5, 5.5, NaN, Infinity, -Infinity];
const ys = [1, -1, 2, -2, 3, -3, 10, 0, -0, 7.5, 2147483647, -2147483648, 4294967296, NaN, Infinity, -Infinity];
const out = [];
for (let r = 0; r < 3; r++) {
  for (const x of xs) {
    let line = show(x) + ":";
    for (const y of ys) line += " " + show(modv(x, y));
    line += " | " + show(mod10(x)) + " " + show(mod8(x)) + " " + show(modm3(x));
    if (r === 2) out.push(line);
  }
}
console.log(out.join("\n"));
function loopmod(n) {
  let s = 0, z = 0;
  for (let i = -n; i < n; i++) {
    const m = i % 7;
    s += m;
    if (Object.is(m, -0)) z++;
    s += (i * 3) % (i + n + 1);
    s += (i % 4) / 4;
  }
  return s + ":" + z;
}
console.log(loopmod(1000), loopmod(100000));
function big(n) {
  let h = 0;
  for (let i = 0; i < n; i++) h = (h * 31 + i) % 1000000007;
  return h;
}
console.log(big(200000));
function neg1(n) {
  let s = 0;
  for (let i = 0; i < n; i++) { const d = (i & 1) ? -1 : 3; s += (-2147483648 + i) % d; }
  return s;
}
console.log(neg1(1000));
