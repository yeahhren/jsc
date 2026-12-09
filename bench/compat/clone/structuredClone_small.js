"use strict";
const { run } = require("../_stdh.js");

function mk(i) {
  return { id: i, name: "item-" + i, tags: ["alpha", "beta"], score: i * 1.5, active: true, nested: { x: i, y: -i, list: [1, 2.5, null, true] } };
}
const big = []; for (let i = 0; i < 40; i++) big.push(mk(i));
const small = mk(1);
const m = new Map([[1, "a"], [2, "b"]]);
let K;

run("clone.structuredClone_small", function (n) {
  for (let i = 0; i < n; i++) {
    K = structuredClone(small);
  }
  return K;
});
