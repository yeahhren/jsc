"use strict";

function parse(text, { delimiter = ",", header = false, trim = false, skipEmpty = true, quote = '"' } = {}) {
  if (text.charCodeAt(0) === 0xfeff) text = text.slice(1);
  const rows = [];
  let row = [];
  let field = "";
  let inQuotes = false;
  let wasQuoted = false;
  const endField = () => {
    row.push(trim && !wasQuoted ? field.trim() : field);
    field = "";
    wasQuoted = false;
  };
  const endRow = () => {
    endField();
    if (!(skipEmpty && row.length === 1 && row[0] === "")) rows.push(row);
    row = [];
  };
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (inQuotes) {
      if (c === quote) {
        if (text[i + 1] === quote) { field += quote; i++; } else inQuotes = false;
      } else field += c;
    } else if (c === quote && field === "") { inQuotes = true; wasQuoted = true; }
    else if (c === delimiter) endField();
    else if (c === "\n") endRow();
    else if (c === "\r") { if (text[i + 1] === "\n") i++; endRow(); }
    else field += c;
  }
  if (inQuotes) throw new SyntaxError("Unterminated quoted field");
  if (field !== "" || row.length) endRow();
  if (!header) return rows;
  const names = Array.isArray(header) ? header : rows.shift() || [];
  return rows.map((r) => Object.fromEntries(names.map((n, i) => [n, r[i] ?? ""])));
}

function cell(v, delimiter, quote) {
  if (v === null || v === undefined) return "";
  const s = v instanceof Date ? v.toISOString() : String(v);
  return s.includes(delimiter) || s.includes(quote) || s.includes("\n") || s.includes("\r") || /^\s|\s$/.test(s) ? quote + s.split(quote).join(quote + quote) + quote : s;
}

function stringify(rows, { delimiter = ",", header, newline = "\n", quote = '"' } = {}) {
  const out = [];
  if (rows.length && !Array.isArray(rows[0])) {
    const cols = Array.isArray(header) ? header : [...new Set(rows.flatMap((r) => Object.keys(r)))];
    if (header !== false) out.push(cols.map((c) => cell(c, delimiter, quote)).join(delimiter));
    for (const r of rows) out.push(cols.map((c) => cell(r[c], delimiter, quote)).join(delimiter));
  } else {
    if (Array.isArray(header)) out.push(header.map((c) => cell(c, delimiter, quote)).join(delimiter));
    for (const r of rows) out.push(r.map((c) => cell(c, delimiter, quote)).join(delimiter));
  }
  return out.join(newline) + (out.length ? newline : "");
}

module.exports = { parse, stringify };
