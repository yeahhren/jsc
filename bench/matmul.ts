function matmul(a: number[], b: number[], c: number[], n: number): void {
  for (let i = 0; i < n; i++) {
    for (let k = 0; k < n; k++) {
      const aik = a[i * n + k];
      for (let j = 0; j < n; j++) {
        c[i * n + j] += aik * b[k * n + j];
      }
    }
  }
}
const n = 400;
const a: number[] = [];
const b: number[] = [];
const c: number[] = [];
for (let i = 0; i < n * n; i++) {
  a.push((i % 7) + 1);
  b.push((i % 5) + 1);
  c.push(0);
}
const t0 = performance.now();
matmul(a, b, c, n);
let s = 0;
for (let i = 0; i < n * n; i++) s += c[i];
console.log("checksum =", s, "ms=" + Math.round(performance.now() - t0));