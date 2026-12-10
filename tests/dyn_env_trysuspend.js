function churn(n) {
  let keep = null;
  for (let i = 0; i < n; i++) keep = { i, s: "x" + i, a: [i, i + 1], next: keep && i % 50 ? keep : null };
  return keep.i;
}

function* nested(tag) {
  const log = [];
  for (let i = 0; i < 3; i++) {
    let outer = tag + "o" + i;
    const fo = () => outer;
    try {
      let mid = [i, tag];
      const fm = () => mid.join("/");
      try {
        let inner = { v: i * 10 };
        const fi = () => inner.v;
        yield fo() + "|" + fm() + "|" + fi();
        if (i === 1) throw new Error("e" + i);
        inner.v++;
        yield "after:" + fi();
      } catch (e) {
        let c = e.message + ":" + fm();
        const fc = () => c;
        yield "caught:" + fc();
        outer += "!";
      } finally {
        let f = "fin" + i;
        const ff = () => f + fo();
        yield ff();
      }
    } finally {
      log.push(fo());
    }
  }
  return log.join(",");
}

function* thrower() {
  let a = "A";
  const fa = () => a;
  try {
    let b = "B";
    const fb = () => b;
    try {
      yield fa() + fb();
      yield "unreached";
    } catch (e) {
      let c = "C" + e;
      yield fa() + fb() + (() => c)();
    } finally {
      yield "f1" + fb();
    }
  } finally {
    yield "f2" + fa();
  }
}

function drive(g, steps) {
  const out = [];
  for (let r = g.next(); !r.done; r = g.next()) {
    churn(steps);
    out.push(r.value);
  }
  return out;
}

const res = [];
for (let k = 0; k < 4; k++) res.push(drive(nested("g" + k), 3000).join(" "));
console.log("nested", res[0]);
console.log("same", res.every((x, k) => x === res[0].replaceAll("g0", "g" + k)));

const t = thrower();
const tl = [t.next().value];
churn(5000);
tl.push(t.throw("X").value);
churn(5000);
tl.push(t.next().value);
churn(5000);
tl.push(t.next().value);
churn(5000);
tl.push(JSON.stringify(t.next()));
console.log("throw", tl.join(" "));

const t2 = thrower();
const rl = [t2.next().value];
churn(5000);
rl.push(t2.return("R").value);
churn(5000);
rl.push(t2.next().value);
churn(5000);
rl.push(JSON.stringify(t2.next()));
console.log("return", rl.join(" "));

const tick = () => new Promise((r) => setTimeout(r, 0));
async function asyncNested(tag) {
  const out = [];
  for (let i = 0; i < 3; i++) {
    let o = tag + i;
    const fo = () => o;
    try {
      let m = { n: i };
      const fm = () => m.n;
      try {
        await tick();
        churn(4000);
        if (i === 2) throw new Error("bad" + fm());
        out.push(fo() + ":" + fm());
        await null;
        churn(2000);
      } catch (e) {
        let c = e.message;
        await tick();
        churn(4000);
        out.push("c:" + (() => c + fo())());
      } finally {
        await tick();
        churn(2000);
        out.push("f:" + fm());
      }
    } finally {
      out.push("F:" + fo());
    }
  }
  return out.join(",");
}

(async () => {
  const all = await Promise.all([asyncNested("a"), asyncNested("b"), asyncNested("c")]);
  console.log("async", all.join(" | "));
})();
