function fib(n) { return n < 2 ? n : fib(n - 1) + fib(n - 2); }
const t = Date.now();
const r = fib(35);
console.log("fib", r, Date.now() - t);
