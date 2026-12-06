function fib(n: number): number {
  if (n < 2) return n;
  return fib(n - 1) + fib(n - 2);
}
const t0 = performance.now();
const r = fib(40);
console.log("fib(40) =", r, "ms=" + Math.round(performance.now() - t0));