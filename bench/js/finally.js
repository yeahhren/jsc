let calls = 0;
function guarded(x) {
  try {
    if (x % 1000 === 999) return -1;
    return x * 2;
  } finally {
    calls++;
  }
}
function loop(n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    try {
      s += i;
      if (i % 7 === 0) continue;
      s ^= 1;
    } finally {
      s += 1;
    }
  }
  return s;
}
const t = Date.now();
let s = 0;
for (let i = 0; i < 3000000; i++) s += guarded(i);
s += loop(3000000);
console.log("finally", s, calls, Date.now() - t);
