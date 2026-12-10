const log = [];

async function ret(v) {
  return v;
}

async function phase1() {
  const a = await ret({ x: 1 });
  const b = await ret([1, 2]);
  log.push("p1", a.x, b.length);
}

async function phase2() {
  Object.prototype.then = function (res) {
    log.push("obj-then");
    delete Object.prototype.then;
    res(42);
  };
  const v = await ret({ y: 2 });
  log.push("p2", v);
}

async function phase3() {
  Array.prototype.then = function (res) {
    log.push("arr-then", this.length);
    delete Array.prototype.then;
    res("arr");
  };
  const v = await ret([1, 2, 3]);
  log.push("p3", v);
  const all = await Promise.all([{ z: 1 }, [4]]);
  log.push("p3b", all[0].z, all[1][0]);
}

async function phase4() {
  const proto = { then(res) { log.push("proto-then"); res("swapped"); } };
  const saved = Object.getPrototypeOf(Array.prototype);
  Object.setPrototypeOf(Array.prototype, proto);
  const v = await ret([9]);
  Object.setPrototypeOf(Array.prototype, saved);
  log.push("p4", v);
  const w = await ret([8]);
  log.push("p4b", Array.isArray(w));
}

async function phase5() {
  const o = { get then() { log.push("getter"); return undefined; } };
  const v = await ret(o);
  log.push("p5", v === o);
  const t = { then: 5 };
  log.push("p5b", (await ret(t)).then);
  const thrower = { get then() { throw new Error("boom"); } };
  try {
    await ret(thrower);
  } catch (e) {
    log.push("p5c", e.message);
  }
  const r = await Promise.race([{ get then() { log.push("race-get"); return undefined; } }]);
  log.push("p5d", typeof r);
}

async function phase6() {
  const order = [];
  const p = Promise.resolve();
  ret({ a: 1 }).then(() => order.push("obj"));
  p.then(() => order.push("t1")).then(() => order.push("t2")).then(() => order.push("t3"));
  ret({ then(r) { r(1); } }).then(() => order.push("thenable"));
  await new Promise((r) => setTimeout(r, 0));
  log.push("p6", order.join(","));
}

(async () => {
  await phase1();
  await phase2();
  await phase3();
  await phase4();
  await phase5();
  await phase6();
  console.log(log.join(" "));
})();
