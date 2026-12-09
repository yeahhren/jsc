"use strict";
const { run } = require("../_stdh.js");

const path = require("node:path");
let K;

run("path.posix_isAbsolute", function (n) {
  for (let i = 0; i < n; i++) {
    K = path.posix.isAbsolute('/foo/bar');
  }
  return K;
});
