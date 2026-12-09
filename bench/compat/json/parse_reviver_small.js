"use strict";
const { run } = require("../_stdh.js");

function mk(i) {
  return { id: i, name: "item-" + i, tags: ["alpha", "beta", "gamma" + i], score: i * 1.5 + 0.25, active: i % 2 === 0, nested: { x: i, y: -i, label: "n\u00e9sted \"quoted\" " + i, list: [1, 2.5, null, true] }, text: "Lorem ipsum dolor sit amet, consectetur adipiscing elit " + i };
}
const doc = []; for (let i = 0; i < 40; i++) doc.push(mk(i));
const DOC = JSON.stringify(doc);
const SMALL = JSON.stringify(mk(1));
const smallObj = mk(1);
let K;

run("json.parse_reviver_small", function (n) {
  for (let i = 0; i < n; i++) {
    K = JSON.parse(SMALL, (k, v) => v);
  }
  return K;
});
