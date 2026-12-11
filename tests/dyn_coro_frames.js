const log = [];
const out = (...a) => log.push(a.join(" "));

async function prim(x) { return x + 1; }
async function nonPromise(x) { const a = await x; const b = await (a + 1); return b * 2; }
async function objResult(x) { return { v: x }; }
async function throwsSync(x) { if (x > 0) throw new Error("sync " + x); return x; }
async function throwsLater(x) { await null; throw new RangeError("later " + x); }
async function thenableAwait(x) {
  const t = { then(res, rej) { out("then called", x); res(x * 10); } };
  return await t;
}
async function thenableReject(x) {
  const t = { then(res, rej) { rej(new TypeError("thenable reject " + x)); } };
  try { return await t; } catch (e) { return e.message; }
}
async function awaitRejected(x) {
  try { await Promise.reject(new Error("rej " + x)); return "no"; } catch (e) { return "caught " + e.message; }
}
async function finallyAcross(x) {
  let s = "";
  try { s += "a"; await null; s += "b"; if (x) throw new Error("boom"); s += "c"; }
  catch (e) { s += "E"; await prim(1); s += "e"; }
  finally { s += "f"; await 0; s += "g"; }
  return s;
}
async function returnInFinally(x) {
  try { await null; return "try"; } finally { await null; if (x) return "finally"; }
}
async function throwInFinally(x) {
  try { await null; return "try"; } finally { if (x) { await null; throw new Error("fin " + x); } }
}
async function locals(n) {
  let a = 1, b = "s", c = [1, 2], d = { k: n }, e = 1.5;
  for (let i = 0; i < n; i++) {
    a += await i;
    b += await String(i);
    c.push(await prim(i));
    d.k += await d.k;
    e *= await 1.5;
  }
  return [a, b, c.join(","), d.k, e].join("|");
}
async function nested(x) {
  const inner = async (y) => (await prim(y)) + (await nonPromise(y));
  let t = 0;
  for (let i = 0; i < 3; i++) t += await inner(x + i);
  return t;
}
async function syncDone(x) { return x * 3; }
async function syncThrowObj(x) { throw { code: x }; }

function* gen(n) {
  let got = [];
  try {
    for (let i = 0; i < n; i++) {
      const r = yield i;
      got.push(r);
    }
    return "done:" + got.join(",");
  } finally {
    out("gen finally", got.length);
  }
}
function* genCatch() {
  while (true) {
    try { yield 1; } catch (e) { out("gen caught", e); yield "after " + e; }
  }
}
function* genFinallyYield() {
  try { yield "a"; yield "b"; } finally { yield "cleanup"; out("cleanup resumed"); }
}
function* genReturnInFinally() {
  try { yield 1; } finally { return "override"; }
}
function* deleg() { const r = yield* gen(3); out("deleg got", r); return r; }
function* fib() { let [a, b] = [0, 1]; for (;;) { yield a; [a, b] = [b, a + b]; } }

async function* agen(n) {
  for (let i = 0; i < n; i++) {
    const v = await prim(i);
    const r = yield v;
    if (r) out("agen got", r);
  }
  return "agen end";
}
async function* agenThrow() {
  try { yield 1; yield 2; } finally { await null; out("agen finally"); }
}
async function* agenReject() { yield 1; await Promise.reject(new Error("agen rej")); yield 2; }

async function order() {
  const seq = [];
  const p = Promise.resolve();
  p.then(() => seq.push("t1")).then(() => seq.push("t2")).then(() => seq.push("t3"));
  const a = (async () => { seq.push("a0"); await undefined; seq.push("a1"); await 5; seq.push("a2"); })();
  const b = (async () => { seq.push("b0"); await prim(1); seq.push("b1"); await Promise.resolve(2); seq.push("b2"); })();
  const c = (async () => { seq.push("c0"); const v = await syncDone(2); seq.push("c1:" + v); return v; })();
  queueMicrotask(() => seq.push("q"));
  await Promise.all([a, b, c]);
  await null;
  out("order", seq.join(","));
}

async function main() {
  out("prim", await prim(1));
  out("nonPromise", await nonPromise(3));
  out("objResult", (await objResult(4)).v);
  try { await throwsSync(2); } catch (e) { out("throwsSync", e.message); }
  out("throwsSync0", await throwsSync(0));
  try { await throwsLater(5); } catch (e) { out("throwsLater", e.name, e.message); }
  out("thenable", await thenableAwait(7));
  out("thenableReject", await thenableReject(8));
  out("awaitRejected", await awaitRejected(9));
  out("finallyAcross0", await finallyAcross(0));
  out("finallyAcross1", await finallyAcross(1));
  out("returnInFinally0", await returnInFinally(0));
  out("returnInFinally1", await returnInFinally(1));
  try { await throwInFinally(1); } catch (e) { out("throwInFinally", e.message); }
  out("throwInFinally0", await throwInFinally(0));
  out("locals", await locals(4));
  out("nested", await nested(2));
  try { await syncThrowObj(3); } catch (e) { out("syncThrowObj", e.code); }
  const pend = syncDone(4);
  out("syncDone promise", pend instanceof Promise, await pend);
  let total = 0;
  for (let i = 0; i < 2000; i++) total += await prim(i) + await syncDone(i) + await nonPromise(i);
  out("loop", total);

  const g = gen(4);
  out("g", JSON.stringify(g.next("ignored")), JSON.stringify(g.next("x")), JSON.stringify(g.next("y")));
  out("g return", JSON.stringify(g.return("R")), JSON.stringify(g.next()));
  const g2 = gen(3);
  g2.next();
  try { g2.throw(new Error("into gen")); } catch (e) { out("g2 throw", e.message); }
  out("g2 after", JSON.stringify(g2.next()));
  const g3 = gen(2);
  out("g3 return before start", JSON.stringify(g3.return(5)), JSON.stringify(g3.next()));
  const g4 = gen(2);
  try { g4.throw(new Error("before start")); } catch (e) { out("g4", e.message); }
  out("g4 after", JSON.stringify(g4.next()));
  const gc = genCatch();
  out("gc", JSON.stringify(gc.next()), JSON.stringify(gc.throw("E1")), JSON.stringify(gc.next()), JSON.stringify(gc.throw("E2")));
  const gf = genFinallyYield();
  out("gf", JSON.stringify(gf.next()), JSON.stringify(gf.return("R")), JSON.stringify(gf.next()), JSON.stringify(gf.next()));
  const gr = genReturnInFinally();
  out("gr", JSON.stringify(gr.next()), JSON.stringify(gr.return("R")), JSON.stringify(gr.next()));
  out("deleg", [...deleg()].join(","));
  const dg = deleg();
  out("dg", JSON.stringify(dg.next()), JSON.stringify(dg.next("p")), JSON.stringify(dg.return("Q")));
  let fs = 0;
  for (const x of fib()) { if (x > 1000) break; fs += x; }
  out("fib", fs);
  const it = gen(1000);
  let s = 0;
  for (let r = it.next(); !r.done; r = it.next(r.value)) s += r.value;
  out("manual", s);
  const rs = [];
  const ri = gen(2);
  rs.push(ri.next(), ri.next(), ri.next(), ri.next());
  out("results", rs.map((r) => Object.keys(r).join("/") + "=" + r.value + ":" + r.done).join(" "));
  try { const rg = gen(3); rg.next(); rg.next.call({}); } catch (e) { out("bad receiver", e.constructor.name); }
  function* self() { try { me.next(); } catch (e) { out("reentrant", e.constructor.name); } yield 1; }
  const me = self();
  out("self", JSON.stringify(me.next()));

  const ag = agen(3);
  out("ag", JSON.stringify(await ag.next()), JSON.stringify(await ag.next("hi")), JSON.stringify(await ag.next()), JSON.stringify(await ag.next()), JSON.stringify(await ag.next()));
  const at = agenThrow();
  out("at", JSON.stringify(await at.next()), JSON.stringify(await at.return("r")), JSON.stringify(await at.next()));
  const ar = agenReject();
  out("ar", JSON.stringify(await ar.next()));
  try { await ar.next(); } catch (e) { out("ar rej", e.message); }
  out("ar after", JSON.stringify(await ar.next()));
  let asum = 0;
  for await (const v of agen(50)) asum += v;
  out("for await", asum);
  await order();
}

main().then(() => console.log(log.join("\n")), (e) => console.log("FAIL", e && e.stack));
