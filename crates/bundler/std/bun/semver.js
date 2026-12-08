"use strict";
function parse(v) {
  const m = /^\s*v?(\d+)(?:\.(\d+))?(?:\.(\d+))?(?:-([0-9A-Za-z.-]+))?(?:\+[0-9A-Za-z.-]+)?\s*$/.exec(String(v));
  if (!m) return null;
  return { major: +m[1], minor: +(m[2] || 0), patch: +(m[3] || 0), pre: m[4] ? m[4].split(".") : [] };
}
function cmpPre(a, b) {
  if (!a.length && !b.length) return 0;
  if (!a.length) return 1;
  if (!b.length) return -1;
  for (let i = 0; i < Math.max(a.length, b.length); i++) {
    if (a[i] === undefined) return -1;
    if (b[i] === undefined) return 1;
    const an = /^\d+$/.test(a[i]), bn = /^\d+$/.test(b[i]);
    if (an && bn) { if (+a[i] !== +b[i]) return +a[i] < +b[i] ? -1 : 1; }
    else if (an) return -1;
    else if (bn) return 1;
    else if (a[i] !== b[i]) return a[i] < b[i] ? -1 : 1;
  }
  return 0;
}
function order(a, b) {
  const x = parse(a), y = parse(b);
  if (!x || !y) return 0;
  for (const k of ["major", "minor", "patch"]) if (x[k] !== y[k]) return x[k] < y[k] ? -1 : 1;
  return cmpPre(x.pre, y.pre);
}
function comparator(op, v) {
  const t = parse(v);
  return (ver) => {
    const c = order(ver, v);
    switch (op) { case ">": return c > 0; case ">=": return c >= 0; case "<": return c < 0; case "<=": return c <= 0; default: return c === 0; }
  };
}
function expand(token) {
  token = token.trim();
  if (token === "" || token === "*" || token === "x") return [[">=", "0.0.0"]];
  let m = /^\^\s*v?(\d+)(?:\.(\d+|x|\*))?(?:\.(\d+|x|\*))?(.*)$/.exec(token);
  if (m) {
    const M = +m[1], mi = m[2] === undefined || /[x*]/.test(m[2]) ? null : +m[2], p = m[3] === undefined || /[x*]/.test(m[3]) ? null : +m[3];
    const lo = M + "." + (mi || 0) + "." + (p || 0) + (m[4] || "");
    let hi;
    if (M > 0 || mi === null) hi = (M + 1) + ".0.0";
    else if (mi > 0 || p === null) hi = "0." + (mi + 1) + ".0";
    else hi = "0.0." + (p + 1);
    return [[">=", lo], ["<", hi]];
  }
  m = /^~\s*v?(\d+)(?:\.(\d+))?(?:\.(\d+))?(.*)$/.exec(token);
  if (m) {
    const lo = m[1] + "." + (m[2] || 0) + "." + (m[3] || 0) + (m[4] || "");
    const hi = m[2] === undefined ? (+m[1] + 1) + ".0.0" : m[1] + "." + (+m[2] + 1) + ".0";
    return [[">=", lo], ["<", hi]];
  }
  m = /^(>=|<=|>|<|=)?\s*v?(\d+)(?:\.(\d+|x|\*))?(?:\.(\d+|x|\*))?(.*)$/.exec(token);
  if (m) {
    const op = m[1] || "=";
    const wildMinor = m[3] === undefined || /[x*]/.test(m[3]), wildPatch = m[4] === undefined || /[x*]/.test(m[4]);
    if (op === "=" && (wildMinor || wildPatch)) {
      const lo = m[2] + "." + (wildMinor ? 0 : m[3]) + ".0";
      const hi = wildMinor ? (+m[2] + 1) + ".0.0" : m[2] + "." + (+m[3] + 1) + ".0";
      return [[">=", lo], ["<", hi]];
    }
    return [[op, m[2] + "." + (m[3] === undefined || /[x*]/.test(m[3]) ? 0 : m[3]) + "." + (m[4] === undefined || /[x*]/.test(m[4]) ? 0 : m[4]) + (m[5] || "")]];
  }
  return null;
}
function satisfies(version, range) {
  if (!parse(version)) return false;
  const sets = String(range).split("||");
  for (const set of sets) {
    const hy = /^\s*(\S+)\s+-\s+(\S+)\s*$/.exec(set);
    const tokens = hy ? [">=" + hy[1], "<=" + hy[2]] : set.trim().split(/\s+(?![<>=]?\s*\d)|\s+/).filter(Boolean);
    const merged = [];
    for (let i = 0; i < tokens.length; i++) { if (/^(>=|<=|>|<|=)$/.test(tokens[i]) && tokens[i + 1]) { merged.push(tokens[i] + tokens[i + 1]); i++; } else merged.push(tokens[i]); }
    const comps = [];
    let ok = true;
    for (const t of merged.length ? merged : [""]) { const e = expand(t); if (!e) { ok = false; break; } comps.push(...e); }
    if (!ok) continue;
    if (comps.every(([op, v]) => comparator(op, v)(version))) {
      const pv = parse(version);
      if (pv.pre.length && !comps.some(([, v]) => { const c = parse(v); return c.pre.length && c.major === pv.major && c.minor === pv.minor && c.patch === pv.patch; })) continue;
      return true;
    }
  }
  return false;
}
module.exports = { semver: { order, satisfies } };
