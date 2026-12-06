(function (lib) {
  'use strict';
  const { install, TypeErrorCtor } = lib;
  const syntax = '^$\\.*+?()[]{}|/';
  const punctuators = ',-=<>#&!%:;@~\'`"';
  const controls = { 9: '\\t', 10: '\\n', 11: '\\v', 12: '\\f', 13: '\\r' };
  const whitespace = /^\s$/;
  const indexOf = String.prototype.indexOf;
  const codePointAt = String.prototype.codePointAt;
  const fromCodePoint = String.fromCodePoint;
  const apply = lib.apply;

  function hex(n, width) {
    let text = n.toString(16);
    while (text.length < width) text = '0' + text;
    return text;
  }

  function encode(cp, text) {
    if (apply(indexOf, syntax, [text]) >= 0) return '\\' + text;
    if (cp in controls) return controls[cp];
    const lone = cp >= 0xd800 && cp <= 0xdfff;
    if (apply(indexOf, punctuators, [text]) >= 0 || lone || whitespace.test(text)) {
      return cp <= 0xff ? '\\x' + hex(cp, 2) : '\\u' + hex(cp, 4);
    }
    return text;
  }

  const methods = {
    escape(string) {
      if (typeof string !== 'string') throw new TypeErrorCtor('RegExp.escape requires a string');
      let out = '';
      let first = true;
      for (let i = 0; i < string.length; ) {
        const cp = apply(codePointAt, string, [i]);
        const text = fromCodePoint(cp);
        i += text.length;
        if (first && ((cp >= 48 && cp <= 57) || (cp >= 65 && cp <= 90) || (cp >= 97 && cp <= 122))) {
          out += '\\x' + hex(cp, 2);
        } else {
          out += encode(cp, text);
        }
        first = false;
      }
      return out;
    },
  };

  install(RegExp, methods, false);
})
