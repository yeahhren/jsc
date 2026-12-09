"use strict";
const { run } = require("../_stdh.js");

const path = require("node:path");
let K;

run("path.posix_format", function (n) {
  for (let i = 0; i < n; i++) {
    K = path.posix.format({ root: '/', dir: '/home/user/dir', base: 'file.txt' });
  }
  return K;
});
