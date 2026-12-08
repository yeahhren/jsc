"use strict";

function tomlError(msg, line) { return new SyntaxError("TOML parse error at line " + line + ": " + msg); }

function parseToml(src) {
  src = String(src);
  let i = 0, line = 1;
  const root = {};
  let cur = root;
  const n = src.length;
  const ws = () => { while (i < n && (src[i] === " " || src[i] === "\t")) i++; };
  const skipLineEnd = () => { ws(); if (src[i] === "#") while (i < n && src[i] !== "\n") i++; if (src[i] === "\r") i++; if (src[i] === "\n") { i++; line++; return true; } return i >= n; };
  const parseKey = () => {
    const parts = [];
    for (;;) {
      ws();
      let k = "";
      if (src[i] === '"') k = basicString();
      else if (src[i] === "'") k = literalString();
      else { const m = /^[A-Za-z0-9_-]+/.exec(src.slice(i)); if (!m) throw tomlError("invalid key", line); k = m[0]; i += k.length; }
      parts.push(k);
      ws();
      if (src[i] === ".") { i++; continue; }
      return parts;
    }
  };
  const esc = { b: "\b", t: "\t", n: "\n", f: "\f", r: "\r", '"': '"', "\\": "\\" };
  function basicString() {
    if (src.startsWith('"""', i)) {
      i += 3;
      if (src[i] === "\r") i++;
      if (src[i] === "\n") { i++; line++; }
      let out = "";
      while (i < n && !src.startsWith('"""', i)) {
        if (src[i] === "\\") {
          i++;
          if (src[i] === "\n" || src[i] === "\r" || src[i] === " ") { while (i < n && /\s/.test(src[i])) { if (src[i] === "\n") line++; i++; } continue; }
          if (src[i] === "u") { out += String.fromCodePoint(parseInt(src.slice(i + 1, i + 5), 16)); i += 5; continue; }
          if (src[i] === "U") { out += String.fromCodePoint(parseInt(src.slice(i + 1, i + 9), 16)); i += 9; continue; }
          out += esc[src[i]] === undefined ? src[i] : esc[src[i]]; i++;
        } else { if (src[i] === "\n") line++; out += src[i++]; }
      }
      i += 3;
      while (src[i] === '"') { out += '"'; i++; }
      return out;
    }
    i++;
    let out = "";
    while (i < n && src[i] !== '"') {
      if (src[i] === "\n") throw tomlError("unterminated string", line);
      if (src[i] === "\\") {
        i++;
        if (src[i] === "u") { out += String.fromCodePoint(parseInt(src.slice(i + 1, i + 5), 16)); i += 5; continue; }
        if (src[i] === "U") { out += String.fromCodePoint(parseInt(src.slice(i + 1, i + 9), 16)); i += 9; continue; }
        out += esc[src[i]] === undefined ? src[i] : esc[src[i]]; i++;
      } else out += src[i++];
    }
    i++;
    return out;
  }
  function literalString() {
    if (src.startsWith("'''", i)) {
      i += 3;
      if (src[i] === "\r") i++;
      if (src[i] === "\n") { i++; line++; }
      const e = src.indexOf("'''", i);
      const s = src.slice(i, e);
      line += s.split("\n").length - 1;
      i = e + 3;
      return s;
    }
    i++;
    const e = src.indexOf("'", i);
    const s = src.slice(i, e);
    i = e + 1;
    return s;
  }
  function value() {
    ws();
    const c = src[i];
    if (c === '"') return basicString();
    if (c === "'") return literalString();
    if (c === "[") {
      i++;
      const arr = [];
      for (;;) {
        while (i < n && /[\s]/.test(src[i]) || src[i] === "#") { if (src[i] === "#") { while (i < n && src[i] !== "\n") i++; } else { if (src[i] === "\n") line++; i++; } }
        if (src[i] === "]") { i++; return arr; }
        arr.push(value());
        while (i < n && /[\s]/.test(src[i]) || src[i] === "#") { if (src[i] === "#") { while (i < n && src[i] !== "\n") i++; } else { if (src[i] === "\n") line++; i++; } }
        if (src[i] === ",") i++;
      }
    }
    if (c === "{") {
      i++;
      const obj = {};
      for (;;) {
        ws();
        if (src[i] === "}") { i++; return obj; }
        const keys = parseKey();
        ws(); if (src[i] !== "=") throw tomlError("expected =", line); i++;
        const v = value();
        let t = obj;
        for (let k = 0; k < keys.length - 1; k++) t = t[keys[k]] = t[keys[k]] || {};
        t[keys[keys.length - 1]] = v;
        ws();
        if (src[i] === ",") i++;
      }
    }
    const m = /^[^\s,\]}#]+/.exec(src.slice(i));
    if (!m) throw tomlError("invalid value", line);
    const tok = m[0];
    i += tok.length;
    if (tok === "true") return true;
    if (tok === "false") return false;
    if (tok === "inf" || tok === "+inf") return Infinity;
    if (tok === "-inf") return -Infinity;
    if (tok === "nan" || tok === "+nan" || tok === "-nan") return NaN;
    if (/^[+-]?(0|[1-9][0-9_]*)$/.test(tok)) return Number(tok.replace(/_/g, ""));
    if (/^0x[0-9a-fA-F_]+$/.test(tok)) return parseInt(tok.slice(2).replace(/_/g, ""), 16);
    if (/^0o[0-7_]+$/.test(tok)) return parseInt(tok.slice(2).replace(/_/g, ""), 8);
    if (/^0b[01_]+$/.test(tok)) return parseInt(tok.slice(2).replace(/_/g, ""), 2);
    if (/^[+-]?[0-9][0-9_]*(\.[0-9_]+)?([eE][+-]?[0-9_]+)?$/.test(tok)) return Number(tok.replace(/_/g, ""));
    if (/^\d{4}-\d{2}-\d{2}/.test(tok)) {
      let t = tok;
      if (src[i] === " " && /^\d{2}:/.test(src.slice(i + 1))) { const m2 = /^ [0-9:.]+(Z|[+-]\d{2}:\d{2})?/.exec(src.slice(i)); if (m2) { t += "T" + m2[0].slice(1); i += m2[0].length; } }
      return new Date(/T.*(Z|[+-]\d{2}:\d{2})$/.test(t) || !/T/.test(t) ? (/T/.test(t) ? t : t + "T00:00:00Z") : t + "Z");
    }
    if (/^\d{2}:\d{2}:\d{2}/.test(tok)) return tok;
    throw tomlError("invalid value '" + tok + "'", line);
  }
  const arrayTables = new WeakSet();
  const descend = (keys, create) => {
    let t = root;
    for (const k of keys) {
      if (Array.isArray(t[k])) t = t[k][t[k].length - 1];
      else t = t[k] = t[k] === undefined ? {} : t[k];
    }
    return t;
  };
  while (i < n) {
    ws();
    const c = src[i];
    if (c === "\n") { i++; line++; continue; }
    if (c === "\r") { i++; continue; }
    if (c === "#") { while (i < n && src[i] !== "\n") i++; continue; }
    if (c === "[") {
      const isArr = src[i + 1] === "[";
      i += isArr ? 2 : 1;
      const keys = parseKey();
      ws();
      i += isArr ? 2 : 1;
      if (isArr) {
        const parent = descend(keys.slice(0, -1));
        const last = keys[keys.length - 1];
        if (!Array.isArray(parent[last])) parent[last] = [];
        const t = {};
        parent[last].push(t);
        cur = t;
      } else cur = descend(keys);
      skipLineEnd();
      continue;
    }
    const keys = parseKey();
    ws();
    if (src[i] !== "=") throw tomlError("expected '='", line);
    i++;
    const v = value();
    let t = cur;
    for (let k = 0; k < keys.length - 1; k++) t = t[keys[k]] = t[keys[k]] || {};
    t[keys[keys.length - 1]] = v;
    if (!skipLineEnd()) throw tomlError("expected end of line", line);
  }
  return root;
}

function stripJsonc(s) {
  let out = "", i = 0;
  const n = s.length;
  while (i < n) {
    const c = s[i];
    if (c === '"') { let j = i + 1; while (j < n && s[j] !== '"') { if (s[j] === "\\") j++; j++; } out += s.slice(i, j + 1); i = j + 1; }
    else if (c === "/" && s[i + 1] === "/") { while (i < n && s[i] !== "\n") i++; }
    else if (c === "/" && s[i + 1] === "*") { i += 2; while (i < n && !(s[i] === "*" && s[i + 1] === "/")) i++; i += 2; }
    else out += s[i++];
  }
  return out.replace(/,(\s*[}\]])/g, "$1");
}
const JSONC = { parse: (s) => JSON.parse(stripJsonc(String(s))) };

function parseJson5(src) {
  let i = 0;
  const n = src.length;
  const err = (m) => new SyntaxError("JSON5: " + m + " at position " + i);
  const skip = () => {
    for (;;) {
      while (i < n && /\s/.test(src[i])) i++;
      if (src[i] === "/" && src[i + 1] === "/") { while (i < n && src[i] !== "\n") i++; }
      else if (src[i] === "/" && src[i + 1] === "*") { i += 2; while (i < n && !(src[i] === "*" && src[i + 1] === "/")) i++; i += 2; }
      else return;
    }
  };
  const str = () => {
    const q = src[i++];
    let out = "";
    while (i < n && src[i] !== q) {
      if (src[i] === "\\") {
        i++;
        const e = src[i++];
        if (e === "n") out += "\n"; else if (e === "t") out += "\t"; else if (e === "r") out += "\r"; else if (e === "b") out += "\b"; else if (e === "f") out += "\f"; else if (e === "v") out += "\v"; else if (e === "0") out += "\0";
        else if (e === "x") { out += String.fromCharCode(parseInt(src.slice(i, i + 2), 16)); i += 2; }
        else if (e === "u") { out += String.fromCharCode(parseInt(src.slice(i, i + 4), 16)); i += 4; }
        else if (e === "\n") {} else out += e;
      } else out += src[i++];
    }
    i++;
    return out;
  };
  const val = () => {
    skip();
    const c = src[i];
    if (c === "{") {
      i++; const o = {};
      for (;;) {
        skip();
        if (src[i] === "}") { i++; return o; }
        let k;
        if (src[i] === '"' || src[i] === "'") k = str(); else { const m = /^[A-Za-z_$][\w$]*/.exec(src.slice(i)); if (!m) throw err("invalid key"); k = m[0]; i += k.length; }
        skip(); if (src[i] !== ":") throw err("expected ':'"); i++;
        o[k] = val();
        skip();
        if (src[i] === ",") i++; else if (src[i] !== "}") throw err("expected ',' or '}'");
      }
    }
    if (c === "[") {
      i++; const a = [];
      for (;;) { skip(); if (src[i] === "]") { i++; return a; } a.push(val()); skip(); if (src[i] === ",") i++; else if (src[i] !== "]") throw err("expected ',' or ']'"); }
    }
    if (c === '"' || c === "'") return str();
    const m = /^[+-]?(Infinity|NaN|0[xX][0-9a-fA-F]+|(\d+\.?\d*|\.\d+)([eE][+-]?\d+)?)/.exec(src.slice(i));
    if (m) { i += m[0].length; return Number(m[0].replace(/^\+/, "")); }
    for (const [w, v] of [["true", true], ["false", false], ["null", null]]) if (src.startsWith(w, i)) { i += w.length; return v; }
    throw err("unexpected token");
  };
  const r = val();
  skip();
  if (i < n) throw err("unexpected trailing content");
  return r;
}
const JSON5 = { parse: (s) => parseJson5(String(s)), stringify: (v, r, sp) => JSON.stringify(v, r, sp) };

function yamlScalar(s) {
  s = s.trim();
  if (s === "" || s === "~" || s === "null" || s === "Null" || s === "NULL") return null;
  if (s === "true" || s === "True" || s === "TRUE") return true;
  if (s === "false" || s === "False" || s === "FALSE") return false;
  if (/^[-+]?(0|[1-9][0-9_]*)$/.test(s)) return Number(s.replace(/_/g, ""));
  if (/^0x[0-9a-fA-F]+$/.test(s)) return parseInt(s, 16);
  if (/^0o[0-7]+$/.test(s)) return parseInt(s.slice(2), 8);
  if (/^[-+]?(\d+\.?\d*|\.\d+)([eE][-+]?\d+)?$/.test(s)) return Number(s);
  if (/^[-+]?\.(inf|Inf|INF)$/.test(s)) return s[0] === "-" ? -Infinity : Infinity;
  if (/^\.(nan|NaN|NAN)$/.test(s)) return NaN;
  if (s[0] === '"') { try { return JSON.parse(s); } catch { return s.slice(1, -1); } }
  if (s[0] === "'") return s.slice(1, -1).replace(/''/g, "'");
  return s;
}

function parseYaml(text) {
  const lines = String(text).replace(/\r\n/g, "\n").split("\n");
  let p = 0;
  const stripComment = (l) => { let q = null; for (let k = 0; k < l.length; k++) { const c = l[k]; if (q) { if (c === q) q = null; } else if (c === '"' || c === "'") q = c; else if (c === "#" && (k === 0 || /\s/.test(l[k - 1]))) return l.slice(0, k); } return l; };
  const indentOf = (l) => /^ */.exec(l)[0].length;
  const blank = (l) => stripComment(l).trim() === "";
  function flow(s) {
    let i = 0;
    const val = () => {
      while (s[i] === " ") i++;
      if (s[i] === "[") { i++; const a = []; for (;;) { while (s[i] === " ") i++; if (s[i] === "]") { i++; return a; } a.push(val()); while (s[i] === " ") i++; if (s[i] === ",") i++; } }
      if (s[i] === "{") { i++; const o = {}; for (;;) { while (s[i] === " ") i++; if (s[i] === "}") { i++; return o; } const k = scalarTok(true); while (s[i] === " ") i++; if (s[i] === ":") i++; o[k] = val(); while (s[i] === " ") i++; if (s[i] === ",") i++; } }
      return scalarTok(false);
    };
    const scalarTok = (isKey) => {
      while (s[i] === " ") i++;
      if (s[i] === '"' || s[i] === "'") { const q = s[i]; let j = i + 1; while (j < s.length && s[j] !== q) { if (s[j] === "\\" && q === '"') j++; j++; } const t = s.slice(i, j + 1); i = j + 1; return yamlScalar(t); }
      let j = i;
      while (j < s.length && !(",]}".includes(s[j]) || (isKey && s[j] === ":" ) )) j++;
      const t = s.slice(i, j); i = j; return isKey ? t.trim() : yamlScalar(t);
    };
    return val();
  }
  function blockScalar(style, indent) {
    const out = [];
    let bi = null;
    while (p < lines.length) {
      const l = lines[p];
      if (l.trim() === "") { out.push(""); p++; continue; }
      const ind = indentOf(l);
      if (ind <= indent) break;
      if (bi === null) bi = ind;
      out.push(l.slice(bi)); p++;
    }
    while (out.length && out[out.length - 1] === "") out.pop();
    if (style[0] === "|") return out.join("\n") + (style.includes("-") ? "" : "\n");
    return out.join(" ").replace(/ {2,}/g, " ") + (style.includes("-") ? "" : "\n");
  }
  function node(indent) {
    while (p < lines.length && blank(lines[p])) p++;
    if (p >= lines.length) return null;
    const l = stripComment(lines[p]);
    const ind = indentOf(l);
    if (ind < indent) return null;
    const t = l.trim();
    if (t.startsWith("- ") || t === "-") return seq(ind);
    if (/^("[^"]*"|'[^']*'|[^\s"'{\[][^:]*?):(\s|$)/.test(t)) return map(ind);
    p++;
    return t[0] === "[" || t[0] === "{" ? flow(t) : yamlScalar(t);
  }
  function inlineValue(rest, indent) {
    rest = rest.trim();
    if (rest === "") return node(indent + 1);
    if (rest[0] === "|" || rest[0] === ">") return blockScalar(rest, indent);
    if (rest[0] === "[" || rest[0] === "{") return flow(rest);
    return yamlScalar(rest);
  }
  function seq(indent) {
    const arr = [];
    while (p < lines.length) {
      if (blank(lines[p])) { p++; continue; }
      const l = stripComment(lines[p]);
      if (indentOf(l) !== indent || !(l.trim().startsWith("- ") || l.trim() === "-")) break;
      const rest = l.trim().slice(1);
      if (rest.trim() === "") { p++; arr.push(node(indent + 1)); continue; }
      const restIndent = indent + 1 + (rest.length - rest.trimStart().length);
      if (/^("[^"]*"|'[^']*'|[^\s"'{\[][^:]*?):(\s|$)/.test(rest.trim())) {
        lines[p] = " ".repeat(restIndent) + rest.trim();
        arr.push(map(restIndent));
      } else { p++; arr.push(inlineValue(rest, indent)); }
    }
    return arr;
  }
  function map(indent) {
    const obj = {};
    while (p < lines.length) {
      if (blank(lines[p])) { p++; continue; }
      const l = stripComment(lines[p]);
      if (indentOf(l) !== indent) break;
      const m = /^("[^"]*"|'[^']*'|[^\s"'{\[][^:]*?):(?:\s+(.*))?$/.exec(l.trim());
      if (!m) break;
      const key = m[1][0] === '"' || m[1][0] === "'" ? yamlScalar(m[1]) : m[1];
      p++;
      const rest = m[2] === undefined ? "" : m[2];
      if (rest.trim() === "") {
        while (p < lines.length && blank(lines[p])) p++;
        if (p < lines.length && (indentOf(lines[p]) > indent || (indentOf(lines[p]) === indent && lines[p].trim().startsWith("- ")))) obj[key] = node(indentOf(lines[p]));
        else obj[key] = null;
      } else obj[key] = inlineValue(rest, indent);
    }
    return obj;
  }
  while (p < lines.length && (blank(lines[p]) || lines[p].trim() === "---")) p++;
  return node(0);
}

function yamlStr(s) {
  if (s === "" || /^[\s]|[\s]$|[:#\[\]{},&*!|>'"%@`]|^[-?]\s|^(true|false|null|~|yes|no)$/i.test(s) || /^[-+]?[\d.]+$/.test(s) || s.includes("\n")) return JSON.stringify(s);
  return s;
}
function stringifyYaml(v, indent = 0, inSeq = false) {
  const pad = " ".repeat(indent);
  if (v === null || v === undefined) return "null";
  if (typeof v === "string") return yamlStr(v);
  if (typeof v === "number" || typeof v === "boolean") return String(v);
  if (Array.isArray(v)) {
    if (!v.length) return "[]";
    return v.map((x) => { const s = stringifyYaml(x, indent + 2, true); return pad + "- " + (x && typeof x === "object" && !Array.isArray(x) && Object.keys(x).length ? s.replace(/^\s+/, "") : s.replace(/^\s+/, "")); }).join("\n");
  }
  const keys = Object.keys(v);
  if (!keys.length) return "{}";
  return keys.map((k) => {
    const x = v[k];
    if (x && typeof x === "object" && (Array.isArray(x) ? x.length : Object.keys(x).length)) return pad + yamlStr(k) + ":\n" + stringifyYaml(x, indent + 2);
    return pad + yamlStr(k) + ": " + stringifyYaml(x, indent + 2);
  }).join("\n");
}
const YAML = { parse: (s) => parseYaml(s), stringify: (v) => stringifyYaml(v) + "\n" };

module.exports = { TOML: { parse: parseToml }, YAML, JSONC, JSON5 };
