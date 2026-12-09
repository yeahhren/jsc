"use strict";
const { run } = require("../_stdh.js");

const path = require("node:path");
let K;

run("path.posix_relative", function (n) {
  for (let i = 0; i < n; i++) {
    K = path.posix.relative('/data/orandea/test/aaa', '/data/orandea/impl/bbb');
  }
  return K;
});
