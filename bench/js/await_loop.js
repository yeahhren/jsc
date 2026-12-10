async function sumAwait(n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += await i;
  return s;
}
async function sumPromise(n) {
  let s = 0;
  const p = Promise.resolve(2);
  for (let i = 0; i < n; i++) s += await p;
  return s;
}
async function main() {
  const t = Date.now();
  const a = await sumAwait(1000000);
  const b = await sumPromise(1000000);
  console.log("await_loop", a + b, Date.now() - t);
}
main();
