"use strict";

const ESCAPES = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" };
const escapeHtml = (s) => String(s).replace(/[&<>"']/g, (c) => ESCAPES[c]);

function lookup(stack, path) {
  if (path === ".") return stack[stack.length - 1];
  const parts = path.split(".");
  for (let i = stack.length - 1; i >= 0; i--) {
    let cur = stack[i];
    if (cur === null || cur === undefined || !(typeof cur === "object" || typeof cur === "function") || !(parts[0] in Object(cur))) continue;
    for (const p of parts) {
      if (cur === null || cur === undefined) return undefined;
      cur = cur[p];
      if (typeof cur === "function") cur = cur.call(stack[i]);
    }
    return cur;
  }
  return undefined;
}

function tokenize(source, open, close) {
  const tokens = [];
  let i = 0;
  while (i < source.length) {
    const start = source.indexOf(open, i);
    if (start < 0) { tokens.push({ type: "text", value: source.slice(i) }); break; }
    if (start > i) tokens.push({ type: "text", value: source.slice(i, start) });
    const triple = source.startsWith(open + "{", start);
    const endMark = triple ? "}" + close : close;
    const end = source.indexOf(endMark, start + open.length);
    if (end < 0) throw new SyntaxError("Unclosed tag at " + start);
    const inner = source.slice(start + open.length + (triple ? 1 : 0), end).trim();
    i = end + endMark.length;
    if (triple) { tokens.push({ type: "raw", value: inner }); continue; }
    const sigil = inner[0];
    if (sigil === "#" || sigil === "^") tokens.push({ type: sigil === "#" ? "section" : "inverted", value: inner.slice(1).trim() });
    else if (sigil === "/") tokens.push({ type: "end", value: inner.slice(1).trim() });
    else if (sigil === "!") continue;
    else if (sigil === ">") tokens.push({ type: "partial", value: inner.slice(1).trim() });
    else if (sigil === "&") tokens.push({ type: "raw", value: inner.slice(1).trim() });
    else tokens.push({ type: "var", value: inner });
  }
  return tokens;
}

function parseTree(tokens) {
  const root = { children: [] };
  const stack = [root];
  for (const t of tokens) {
    const top = stack[stack.length - 1];
    if (t.type === "section" || t.type === "inverted") {
      const node = { type: t.type, value: t.value, children: [] };
      top.children.push(node);
      stack.push(node);
    } else if (t.type === "end") {
      const node = stack.pop();
      if (stack.length === 0 || node.value !== t.value) throw new SyntaxError("Unexpected closing tag: " + t.value);
    } else top.children.push(t);
  }
  if (stack.length !== 1) throw new SyntaxError("Unclosed section: " + stack[stack.length - 1].value);
  return root.children;
}

function render(nodes, stack, partials, escape) {
  let out = "";
  for (const n of nodes) {
    if (n.type === "text") out += n.value;
    else if (n.type === "var") { const v = lookup(stack, n.value); out += v === undefined || v === null ? "" : escape(v); }
    else if (n.type === "raw") { const v = lookup(stack, n.value); out += v === undefined || v === null ? "" : String(v); }
    else if (n.type === "partial") { const p = partials[n.value]; if (p !== undefined) out += render(parseTree(tokenize(p, "{{", "}}")), stack, partials, escape); }
    else if (n.type === "section") {
      const v = lookup(stack, n.value);
      if (Array.isArray(v)) for (const item of v) out += render(n.children, [...stack, item], partials, escape);
      else if (v) out += render(n.children, typeof v === "object" ? [...stack, v] : stack, partials, escape);
    } else if (n.type === "inverted") {
      const v = lookup(stack, n.value);
      if (!v || (Array.isArray(v) && v.length === 0)) out += render(n.children, stack, partials, escape);
    }
  }
  return out;
}

function compile(source, { partials = {}, escape = escapeHtml, delimiters = ["{{", "}}"] } = {}) {
  const tree = parseTree(tokenize(source, delimiters[0], delimiters[1]));
  return (data) => render(tree, [data], partials, escape);
}

function renderTemplate(source, data, options) { return compile(source, options)(data); }

module.exports = { compile, render: renderTemplate, escapeHtml };
