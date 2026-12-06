function mandel(w: number, h: number, maxIter: number): number {
  let inside = 0;
  for (let py = 0; py < h; py++) {
    for (let px = 0; px < w; px++) {
      const x0 = (px / w) * 3.5 - 2.5;
      const y0 = (py / h) * 2 - 1;
      let x = 0;
      let y = 0;
      let i = 0;
      while (x * x + y * y <= 4 && i < maxIter) {
        const xt = x * x - y * y + x0;
        y = 2 * x * y + y0;
        x = xt;
        i++;
      }
      if (i === maxIter) inside++;
    }
  }
  return inside;
}
const t0 = performance.now();
console.log("inside =", mandel(1600, 1200, 500), "ms=" + Math.round(performance.now() - t0));