const log = [];
function basic(x) {
  try {
    log.push("t" + x);
    if (x === 1) return "r1";
    if (x === 2) throw new Error("e2");
    log.push("n" + x);
  } finally {
    log.push("f" + x);
  }
  return "end" + x;
}
for (let i = 0; i < 4; i++) {
  try { log.push(basic(i)); } catch (e) { log.push("c:" + e.message); }
}
console.log(log.join(","));

function override(x) {
  try {
    return "try" + x;
  } finally {
    if (x > 1) return "fin" + x;
  }
}
console.log(override(1), override(2));

function swallow(x) {
  for (let i = 0; i < 3; i++) {
    try {
      if (i === x) throw new Error("boom" + i);
    } finally {
      if (i === x) break;
    }
  }
  return "swallowed" + x;
}
console.log(swallow(0), swallow(1), swallow(5));

function loops(n) {
  const out = [];
  outer: for (let i = 0; i < n; i++) {
    for (let j = 0; j < n; j++) {
      try {
        if (j === 1) continue;
        if (j === 3) continue outer;
        if (i === 3) break outer;
        out.push(i * 10 + j);
      } finally {
        out.push("f");
      }
    }
  }
  return out.join(" ");
}
console.log(loops(5));

function nested(x) {
  const t = [];
  try {
    try {
      t.push("a");
      if (x) throw new Error("in");
      return t.join("") + "-ret";
    } finally {
      t.push("b");
    }
  } catch (e) {
    t.push("c:" + e.message);
  } finally {
    t.push("d");
  }
  return t.join("|");
}
console.log(nested(false), nested(true));

function finThrows() {
  try {
    try {
      return 1;
    } finally {
      throw new Error("from-finally");
    }
  } catch (e) {
    return e.message;
  }
}
console.log(finThrows());

function retInCatch(x) {
  let s = "";
  try {
    throw x;
  } catch (e) {
    s += "c" + e;
    return s;
  } finally {
    s += "f";
    console.log("in finally", s);
  }
}
console.log(retInCatch(7));

function forOfFinally(arr) {
  let s = 0;
  for (const v of arr) {
    try {
      if (v === 3) return s + 1000;
      s += v;
    } finally {
      s += 0.5;
    }
  }
  return s;
}
console.log(forOfFinally([1, 2]), forOfFinally([1, 2, 3, 4]));

const it = {
  [Symbol.iterator]() {
    let i = 0;
    return { next() { return { value: i++, done: i > 5 }; }, return() { console.log("closed at", i); return {}; } };
  },
};
function earlyReturn() {
  for (const v of it) {
    if (v === 2) return "early" + v;
  }
  return "none";
}
console.log(earlyReturn());

function tryCatchReturn(f) {
  try {
    return f();
  } catch (e) {
    return "caught " + e;
  }
}
console.log(tryCatchReturn(() => 5), tryCatchReturn(() => { throw "x"; }));

function hot(n) {
  let s = 0, c = 0;
  for (let i = 0; i < n; i++) {
    try {
      s += i;
      if (i % 5 === 0) continue;
      if (i % 11 === 0) s -= 3;
    } finally {
      c++;
    }
  }
  return s + c;
}
let hs = 0;
for (let k = 0; k < 2000; k++) hs += hot(100);
console.log(hs);

function deep(n) {
  try {
    if (n > 0) return deep(n - 1) + 1;
    throw new RangeError("bottom");
  } finally {
    log.length = 0;
  }
}
try { deep(50); } catch (e) { console.log(e.name, e.message); }

function finallyValue() {
  let i = 0;
  while (true) {
    try {
      i++;
      if (i > 3) return i;
    } finally {
      if (i === 2) continue;
    }
  }
}
console.log(finallyValue());

function objFin(o) {
  try {
    return o.a.b;
  } catch (e) {
    return e.constructor.name;
  } finally {
    o.touched = (o.touched || 0) + 1;
  }
}
const oo = { a: { b: 9 } };
console.log(objFin(oo), objFin({}), oo.touched);
