"use strict";
const EventEmitter = require("events");
const out = [];
function churn(n) {
  let keep = null;
  for (let k = 0; k < n; k++) keep = { k, s: "v" + k, a: [k, k + 1, k + 2] };
  return keep.k;
}
function later(tag, round) {
  const box = { tag, round, data: [round, round * 2, round * 3] };
  return function () { out.push(box.tag + box.round + ":" + box.data.join("-")); };
}
let bad = 0;
for (let round = 0; round < 60; round++) {
  const ee = new EventEmitter();
  ee.on("x", function first() {
    ee.removeAllListeners("x");
    churn(30000);
    out.push("a" + round);
  });
  ee.on("x", later("b", round));
  ee.on("x", later("c", round));
  ee.on("x", later("d", round));
  ee.emit("x");
  const want = ["a" + round, "b" + round + ":" + [round, round * 2, round * 3].join("-"), "c" + round + ":" + [round, round * 2, round * 3].join("-"), "d" + round + ":" + [round, round * 2, round * 3].join("-")];
  const got = out.splice(0, out.length);
  if (got.join("|") !== want.join("|")) { bad++; if (bad < 4) console.log("round " + round + " got " + got.join("|")); }
}
for (let round = 0; round < 60; round++) {
  const ee = new EventEmitter();
  const fns = [later("p", round), later("q", round), later("r", round)];
  ee.on("y", function first() {
    for (const f of fns) ee.removeListener("y", f);
    fns.length = 0;
    churn(30000);
    out.push("o" + round);
  });
  for (const f of fns) ee.on("y", f);
  ee.emit("y");
  const got = out.splice(0, out.length);
  if (got.length !== 4 || got[0] !== "o" + round || !got[3].startsWith("r" + round + ":")) { bad++; if (bad < 8) console.log("rm round " + round + " got " + got.join("|")); }
}
console.log("bad=" + bad);
