function sieve(n: number): number {
  const flags: boolean[] = [];
  for (let i = 0; i <= n; i++) flags.push(true);
  let count = 0;
  for (let i = 2; i <= n; i++) {
    if (flags[i]) {
      count++;
      for (let j = i * i; j <= n; j += i) flags[j] = false;
    }
  }
  return count;
}
const t0 = performance.now();
let total = 0;
for (let k = 0; k < 5; k++) total += sieve(10000000);
console.log("primes =", total, "ms=" + Math.round(performance.now() - t0));