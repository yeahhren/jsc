"use strict";
const { run } = require("../_stdh.js");

const path = require("node:path");
let K;

run("path.win32_parse", function (n) {
  for (let i = 0; i < n; i++) {
    K = path.win32.parse('C:\\path\\dir\\file.txt');
  }
  return K;
});
