async function leaf(x) { return x + 1; }
async function mid(x) { const a = await leaf(x); return a * 2; }
async function top(x) { const a = await mid(x); const b = await leaf(a); return b - x; }
function sync(x) { return x & 7; }
async function noawait(x) { return sync(x) + 1; }
async function main() {
  const t = Date.now();
  let s = 0;
  for (let i = 0; i < 300000; i++) s += await top(i);
  for (let i = 0; i < 300000; i++) s += await noawait(i);
  console.log("async_chain", s, Date.now() - t);
}
main();
