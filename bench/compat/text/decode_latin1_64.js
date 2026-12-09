"use strict";
const { run } = require("../_stdh.js");

const A64 = "The quick brown fox jumps over the lazy dog. 0123456789 abcdefg";
const A1K = A64.repeat(16);
const U64 = "héllo wörld ünïcode — 日本語テキスト ✓ ".repeat(2);
const enc = new TextEncoder();
const dec = new TextDecoder();
const bytes64 = enc.encode(A64);
const bytes1k = enc.encode(A1K);
const bytesU = enc.encode(U64);
const dst = new Uint8Array(256);
const bin64 = A64;
const b64text = btoa(A64);
const b64long = btoa(A1K);
let K;
const latinDec = new TextDecoder("latin1");
const u16Dec = new TextDecoder("utf-16le");
const u16bytes = new Uint8Array(128).fill(65);

run("text.decode_latin1_64", function (n) {
  for (let i = 0; i < n; i++) {
    K = latinDec.decode(bytes64);
  }
  return K;
});
