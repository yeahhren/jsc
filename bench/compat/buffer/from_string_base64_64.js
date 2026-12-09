"use strict";
const { run } = require("../_stdh.js");

const A64 = "The quick brown fox jumps over the lazy dog. 0123456789 abcdefg";
const A1K = A64.repeat(16);
const U64 = "héllo wörld ünïcode — 日本語テキスト ✓ ".repeat(2);
const b64 = Buffer.from(A64);
const b1k = Buffer.from(A1K);
const bu = Buffer.from(U64);
const b4k = Buffer.from(A1K.repeat(4));
const b64b = Buffer.from(A64);
const hex64 = b64.toString("hex");
const base64s = b64.toString("base64");
const arr16 = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
const ab = new ArrayBuffer(64);
const wbuf = Buffer.alloc(64);
let K;

run("buffer.from_string_base64_64", function (n) {
  for (let i = 0; i < n; i++) {
    K = Buffer.from(base64s, 'base64');
  }
  return K;
});
