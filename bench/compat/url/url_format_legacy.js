"use strict";
const { run } = require("../_stdh.js");

const URLS = "https://user:pass@sub.example.com:8080/p/a/t/h/index.html?query=string&foo=bar&baz=%20qux#hash";
const u0 = new URL(URLS);
const qs = "a=1&b=2&c=hello%20world&d=%E2%9C%93&e=x+y&f=&g";
const sp = new URLSearchParams(qs);
const nurl = require("node:url");
let K;

run("url.url_format_legacy", function (n) {
  for (let i = 0; i < n; i++) {
    K = nurl.format({ protocol: 'https', host: 'example.com', pathname: '/a/b', search: '?x=1' });
  }
  return K;
});
