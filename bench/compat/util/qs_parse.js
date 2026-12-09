"use strict";
const { run } = require("../_stdh.js");

const util = require("node:util");
const qsm = require("node:querystring");
const { StringDecoder } = require("node:string_decoder");
const punycode = require("node:punycode");
const obj = { a: 1, b: "two", c: [1, 2, 3], d: { e: null, f: true } };
const obj2 = { a: 1, b: "two", c: [1, 2, 3], d: { e: null, f: true } };
let K;
const sd = new StringDecoder("utf8");
const chunkA = Buffer.from("héllo wörld ✓ ", "utf8");
function sdw() { return sd.write(chunkA.subarray(0, 7)) + sd.write(chunkA.subarray(7)); }

run("util.qs_parse", function (n) {
  for (let i = 0; i < n; i++) {
    K = qsm.parse('a=1&b=2&c=hello%20world&d=%E2%9C%93&e=x+y&f=&g');
  }
  return K;
});
