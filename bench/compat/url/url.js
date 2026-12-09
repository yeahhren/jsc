'use strict';
const { add, run } = require('../lib');
const legacy = require('url');

const full = 'https://user:pass@example.com:8080/a/b/c/index.html?x=1&y=two&z=%20three#frag';
const simple = 'http://example.com/';
const base = 'https://example.com/a/b/c/d.html?q=1';
const parsed = new URL(full);

add('url.parse_full', () => new URL(full));
add('url.parse_simple', () => new URL(simple));
add('url.parse_relative', () => new URL('../x/y.html?k=v', base));
add('url.canParse', () => URL.canParse(full));
add('url.href_get', () => parsed.href);
add('url.toString', () => parsed.toString());
add('url.components', () => parsed.protocol + parsed.host + parsed.pathname + parsed.search + parsed.hash);
add('url.set_pathname', (i) => {
  parsed.pathname = '/p/' + (i & 15);
  return parsed.href;
});
add('url.set_search', (i) => {
  parsed.search = '?n=' + (i & 15);
  return parsed.href;
});
add('url.legacy_parse', () => legacy.parse(full));
add('url.fileURLToPath', () => legacy.fileURLToPath('file:///C:/Users/test/some%20file.txt'));
add('url.pathToFileURL', () => legacy.pathToFileURL('C:\\Users\\test\\some file.txt'));

run();
