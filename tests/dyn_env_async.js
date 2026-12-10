function* gen(n) {
  let acc = 0;
  for (let i = 0; i < n; i++) {
    const add = () => (acc += i);
    yield add;
  }
  return acc;
}
{
  const fs = [];
  for (const f of gen(5)) fs.push(f);
  console.log("gen", fs.map(f => f()).join(","), fs.map(f => f()).join(","));
}

function* counterGen() {
  let c = 0;
  const inc = () => ++c;
  while (true) {
    const cmd = yield inc;
    if (cmd === "stop") return c;
  }
}
{
  const g = counterGen();
  const inc = g.next().value;
  inc(); inc();
  g.next();
  inc();
  console.log("counterGen", g.next("stop").value);
}

async function asyncCapture() {
  const fs = [];
  for (let i = 0; i < 4; i++) {
    let v = i * 10;
    await null;
    fs.push(() => v + i);
    v += 1;
  }
  return fs.map(f => f()).join(",");
}

async function asyncNested() {
  let total = 0;
  const work = async (k) => {
    let local = k;
    await Promise.resolve();
    local *= 2;
    total += local;
    return () => local;
  };
  const gets = await Promise.all([1, 2, 3].map(work));
  return [total, gets.map(g => g()).join("")].join(":");
}

async function* agen() {
  for (let i = 0; i < 3; i++) {
    let sq = i * i;
    await null;
    yield () => sq;
  }
}

async function tdzAsync() {
  try {
    await null;
    x;
  } catch (e) {
    return e.constructor.name;
  }
  let x = 1;
}

(async () => {
  console.log("asyncCapture", await asyncCapture());
  console.log("asyncNested", await asyncNested());
  const out = [];
  for await (const f of agen()) out.push(f);
  console.log("agen", out.map(f => f()).join(","));
  console.log("tdzAsync", await tdzAsync());
  let shared = 0;
  const tasks = [];
  for (let i = 0; i < 5; i++) {
    tasks.push((async () => { await null; shared += i; return () => i; })());
  }
  const fs = await Promise.all(tasks);
  console.log("shared", shared, fs.map(f => f()).join(""));
  const many = [];
  for (let i = 0; i < 3000; i++) {
    let a = i, b = "s" + i, c = [i];
    many.push(async () => { await null; return a + b.length + c[0]; });
  }
  let sum = 0;
  for (const f of many) sum += await f();
  console.log("many", sum);
})();
