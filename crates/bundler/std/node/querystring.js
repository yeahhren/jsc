"use strict";
const unreserved = /[A-Za-z0-9\-_.!~*'()]/;
function escape(s) {
  s = typeof s === "string" ? s : String(s);
  let out = "";
  const bytes = __host.op("text.utf8encode")(s);
  for (let i = 0; i < bytes.length; i++) {
    const b = bytes[i];
    out += b < 128 && unreserved.test(String.fromCharCode(b)) ? String.fromCharCode(b) : "%" + (b < 16 ? "0" : "") + b.toString(16).toUpperCase();
  }
  return out;
}
function unescape(s) { try { return decodeURIComponent(s); } catch { return s.replace(/%([0-9a-fA-F]{2})/g, (m, h) => String.fromCharCode(parseInt(h, 16))); } }
function stringify(obj, sep = "&", eq = "=", opts) {
  const esc = (opts && opts.encodeURIComponent) || escape;
  if (obj === null || typeof obj !== "object") return "";
  const prim = (v) => (typeof v === "string" ? v : typeof v === "number" && isFinite(v) ? "" + v : typeof v === "bigint" ? "" + v : typeof v === "boolean" ? (v ? "true" : "false") : "");
  const out = [];
  for (const k of Object.keys(obj)) {
    const v = obj[k];
    if (Array.isArray(v)) for (const x of v) out.push(esc(prim(k)) + eq + esc(prim(x)));
    else out.push(esc(prim(k)) + eq + esc(prim(v)));
  }
  return out.join(sep);
}
function parse(qs, sep = "&", eq = "=", opts) {
  const out = Object.create(null);
  if (typeof qs !== "string" || qs.length === 0) return out;
  const dec = (opts && opts.decodeURIComponent) || unescape;
  let max = opts && typeof opts.maxKeys === "number" ? opts.maxKeys : 1000;
  let parts = qs.split(sep);
  if (max > 0 && parts.length > max) parts = parts.slice(0, max);
  for (const part of parts) {
    if (part === "") continue;
    const i = part.indexOf(eq);
    const k = dec((i >= 0 ? part.slice(0, i) : part).replace(/\+/g, " "));
    const v = i >= 0 ? dec(part.slice(i + eq.length).replace(/\+/g, " ")) : "";
    if (k in out) { if (Array.isArray(out[k])) out[k].push(v); else out[k] = [out[k], v]; }
    else out[k] = v;
  }
  return out;
}
module.exports = { stringify, parse, escape, unescape, encode: stringify, decode: parse };
