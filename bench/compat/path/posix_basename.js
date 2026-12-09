"use strict";
const { run } = require("../_stdh.js");

const path = require("node:path");
let K;

run("path.posix_basename", function (n) {
  for (let i = 0; i < n; i++) {
    K = path.posix.basename('/foo/bar/baz/asdf/quux.html', '.html');
  }
  return K;
});
