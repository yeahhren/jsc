function churn(n) {
  let keep = null;
  for (let i = 0; i < n; i++) keep = { i, s: "x" + i, a: [i, i + 1] };
  return keep.i;
}

async function waiter(p, tag) {
  const v = await p;
  return tag + ":" + v.name + ":" + v.list.length;
}

async function main() {
  const out = [];
  let resolve;
  const shared = new Promise((r) => (resolve = r));
  const waits = [];
  for (let i = 0; i < 50; i++) {
    waits.push(waiter(shared, "w" + i));
    churn(2000);
  }
  const thens = [];
  for (let i = 0; i < 20; i++) {
    thens.push(shared.then((v) => v.name + i));
    thens.push(shared.catch(() => "never" + i));
    churn(1000);
  }
  resolve({ name: "obj" + churn(10), list: Array.from({ length: 7 }, (_, i) => ({ i })) });
  const ws = await Promise.all(waits);
  out.push(ws[0], ws[49], ws.length);
  const ts = await Promise.all(thens);
  out.push(ts[0], ts[38], ts.length);

  const single = [];
  for (let i = 0; i < 2000; i++) {
    let r;
    const p = new Promise((x) => (r = x));
    single.push(p.then((v) => v.k * 2));
    if (i % 100 === 0) churn(5000);
    r({ k: i });
  }
  const sum = (await Promise.all(single)).reduce((a, b) => a + b, 0);
  out.push(sum);

  const fwd = [];
  for (let i = 0; i < 500; i++) {
    let r;
    const inner = new Promise((x) => (r = x));
    fwd.push(Promise.resolve(inner).then((v) => v.s));
    const outer = new Promise((x) => x(inner));
    fwd.push(outer.then((v) => v.s.length));
    churn(300);
    r({ s: "v" + i });
  }
  const f = await Promise.all(fwd);
  out.push(f[0], f[1], f[998], f[999]);

  const settled = await Promise.allSettled(
    Array.from({ length: 300 }, (_, i) => (i % 3 === 0 ? Promise.reject(new Error("e" + i)) : { then(r) { churn(200); r({ i }); } })),
  );
  out.push(settled.filter((s) => s.status === "rejected").length, settled[1].value.i, settled[0].reason.message);
  const any = await Promise.any([Promise.reject(new Error("a")), new Promise((r) => setTimeout(() => r({ won: churn(100) }), 1))]);
  out.push(any.won);
  try {
    await Promise.any(Array.from({ length: 40 }, (_, i) => Promise.reject({ i, pad: churn(50) })));
  } catch (e) {
    out.push(e.errors.length, e.errors[39].i);
  }
  console.log(out.join(" "));
}

main();
