function fib(n: number): number {
  if (n < 2) return n;
  return fib(n - 1) + fib(n - 2);
}

const greeting = "hello";
console.log(greeting + ", world!", 1 + 2);
console.log("fib(20) =", fib(20));

let sum = 0;
for (let i = 0; i < 10; i++) {
  sum += i * i;
}
console.log("sum of squares:", sum);