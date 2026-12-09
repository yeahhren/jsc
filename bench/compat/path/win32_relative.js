"use strict";
const { run } = require("../_stdh.js");

const path = require("node:path");
let K;

run("path.win32_relative", function (n) {
  for (let i = 0; i < n; i++) {
    K = path.win32.relative('C:\\orandea\\test\\aaa', 'C:\\orandea\\impl\\bbb');
  }
  return K;
});
