const out = [];

function viaCall(o, n) {
  let c = 0;
  const add = (k) => { o[k] = 1; };
  for (let i = 0; i < n; i++) {
    if ("x" in o) c++;
    if (i === n >> 1) add("x");
  }
  return c;
}

function viaInlineAdd(o, n) {
  let c = 0;
  for (let i = 0; i < n; i++) {
    if ("y" in o) c += 2;
    if (i === 100) o.y = 1;
  }
  return c;
}

function viaAlias(o, alias, n) {
  let c = 0;
  for (let i = 0; i < n; i++) {
    if ("z" in o) c++;
    if (i === 77) alias.z = 0;
  }
  return c;
}

function viaDelete(o, n) {
  let c = 0;
  for (let i = 0; i < n; i++) {
    if ("x" in o) c++;
    if (i === 50) delete o.x;
  }
  return c;
}

function viaProto(o, p, n) {
  let c = 0;
  for (let i = 0; i < n; i++) {
    if ("q" in o) c++;
    if (i === 40) p.q = 1;
    if (i === 80) delete p.q;
    if (i === 120) Object.setPrototypeOf(o, { q: 2 });
  }
  return c;
}

function viaValueOf(o, n) {
  let c = 0;
  const v = { valueOf() { o.w = 1; return 1; } };
  for (let i = 0; i < n; i++) {
    if ("w" in o) c += 10;
    if (i === 30) c += v;
  }
  return c;
}

function viaGetter(o, g, n) {
  let c = 0;
  for (let i = 0; i < n; i++) {
    if ("g2" in o) c++;
    if (i === 60) c += g.trigger;
  }
  return c;
}

function proxyLoop(px, n) {
  let c = 0;
  for (let i = 0; i < n; i++) if ("x" in px) c++;
  return c;
}

function reentry(o, n) {
  let c = 0;
  for (let r = 0; r < 4; r++) {
    for (let i = 0; i < n; i++) if ("k" in o) c++;
    if (r === 1) o.k = 1;
    if (r === 2) delete o.k;
  }
  return c;
}

function* genLoop(o, n) {
  let c = 0;
  for (let i = 0; i < n; i++) {
    if ("x" in o) c++;
    if (i % 100 === 0) yield c;
  }
  return c;
}

function tryLoop(o, n) {
  let c = 0;
  for (let i = 0; i < n; i++) {
    try {
      if ("x" in o) c++;
      if (i === 33) throw new Error("e");
    } catch (e) {
      o.x = 1;
    }
  }
  return c;
}

function nested(o, n) {
  let c = 0;
  for (let i = 0; i < n; i++) {
    for (let j = 0; j < 10; j++) if ("m" in o) c++;
    if (i === 5) o.m = 1;
    if (i === 9) delete o.m;
  }
  return c;
}

function whileLoop(o, n) {
  let c = 0, i = 0;
  while (i < n) {
    if ("x" in o) c++;
    i++;
    if (i === 70) o.x = 1;
  }
  do { if ("x" in o) c += 100; i--; } while (i > n - 5);
  return c;
}

function getLoop(o, n) {
  let c = 0;
  for (let i = 0; i < n; i++) {
    c += o.v;
    if (i === 10) o.v = 5;
    if (i === 20) bump(o);
  }
  return c;
}
function bump(o) { o.v = 100; }

for (let rep = 0; rep < 3; rep++) {
  const r = [];
  r.push(viaCall({ a: 1 }, 3000));
  r.push(viaInlineAdd({ a: 1 }, 3000));
  const o = { a: 1 };
  r.push(viaAlias(o, o, 3000));
  r.push(viaDelete({ x: 1, y: 2 }, 3000));
  const p = {};
  r.push(viaProto(Object.create(p), p, 3000));
  r.push(viaValueOf({ a: 1 }, 3000));
  const target = { a: 1 };
  const g = { get trigger() { target.g2 = 1; return 1; } };
  r.push(viaGetter(target, g, 3000));
  let k = 0;
  r.push(proxyLoop(new Proxy({}, { has() { return (k++ & 1) === 0; } }), 3000));
  r.push(reentry({ a: 1 }, 1000));
  const gen = genLoop({ a: 1 }, 3000);
  const go = { a: 1 };
  const gen2 = genLoop(go, 3000);
  let last = 0, steps = 0;
  for (const v of gen2) { last = v; if (++steps === 10) go.x = 1; }
  r.push([...gen].length + ":" + last);
  r.push(tryLoop({ a: 1 }, 3000));
  r.push(nested({ a: 1 }, 20));
  r.push(whileLoop({ a: 1 }, 3000));
  r.push(getLoop({ v: 1 }, 3000));
  out.push(r.join(" "));
}
console.log(out.join("\n"));
