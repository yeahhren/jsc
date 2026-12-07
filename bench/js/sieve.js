function sieve(n) {
  const a = new Array(n + 1).fill(true);
  let count = 0;
  for (let i = 2; i <= n; i++) {
    if (a[i]) { count++; for (let j = i * 2; j <= n; j += i) a[j] = false; }
  }
  return count;
}
const t = Date.now();
const r = sieve(20000000);
console.log("sieve", r, Date.now() - t);
