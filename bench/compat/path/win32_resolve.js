"use strict";
const { run } = require("../_stdh.js");

const path = require("node:path");
let K;

run("path.win32_resolve", function (n) {
  for (let i = 0; i < n; i++) {
    K = path.win32.resolve('C:\\foo\\bar', '.\\baz');
  }
  return K;
});
