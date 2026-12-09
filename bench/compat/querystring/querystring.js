'use strict';
const { add, run } = require('../lib');
const qs = require('querystring');

const input = 'a=1&b=hello%20world&c=%E4%BD%A0%E5%A5%BD&d=x&d=y&e=&f=1+2+3&g=long-value-here&h=9';
const obj = { a: '1', b: 'hello world', c: ['x', 'y', 'z'], d: 'café', e: '', f: 'a&b=c' };
const parsed = qs.parse(input);

add('querystring.parse', () => qs.parse(input));
add('querystring.stringify', () => qs.stringify(obj));
add('querystring.parse_stringify', () => qs.stringify(qs.parse(input)));
add('querystring.escape', () => qs.escape('hello world & café/你好?x=1'));
add('querystring.unescape', () => qs.unescape('hello%20world%20%26%20caf%C3%A9%2F%E4%BD%A0%E5%A5%BD'));
add('querystring.stringify_parsed', () => qs.stringify(parsed));

run();
