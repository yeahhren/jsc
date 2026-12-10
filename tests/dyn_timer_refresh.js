const out = [];
function work(ms) {
  const end = performance.now() + ms;
  let x = 0;
  while (performance.now() < end) x += Math.sqrt(x + 1);
  return x > 0;
}
const t0 = performance.now();
const h = setTimeout(() => {
  out.push("refreshed waited " + (performance.now() - t0 >= 480));
  let n = 0;
  const t1 = performance.now();
  const iv = setInterval(() => {
    n++;
    if (n === 1) {
      out.push("interval first " + (performance.now() - t1 >= 35));
      iv.refresh();
    } else {
      clearInterval(iv);
      out.push("interval count " + n);
      console.log(out.join("\n"));
    }
  }, 40);
}, 400);
work(100);
h.refresh();
setTimeout(() => out.push("short 20"), 20);
