"use strict";
const toStr = (v) => Object.prototype.toString.call(v);
const nStrict = __host.fn("deep.strict");
const urlKind = __host.fn("url.kind");

function isDeepEqual(a, b, strict, memo) {
  if (strict && memo === undefined) {
    const r = nStrict(a, b);
    if (r !== undefined) return r;
  }
  return deepSlow(a, b, strict, memo);
}

function deepSlow(a, b, strict, memo) {
  if (strict ? Object.is(a, b) : a == b || (a !== a && b !== b)) return true;
  if (typeof a !== "object" || typeof b !== "object" || a === null || b === null) {
    if (typeof a === "function" || typeof b === "function") return false;
    return !strict && typeof a !== "object" && typeof b !== "object" && (a == b || (a !== a && b !== b));
  }
  if (strict && Object.getPrototypeOf(a) !== Object.getPrototypeOf(b)) return false;
  const ta = toStr(a);
  if (ta !== toStr(b)) return false;
  if (Array.isArray(a) !== Array.isArray(b)) return false;
  memo = memo || { a: [], b: [] };
  const idx = memo.a.indexOf(a);
  if (idx !== -1 && memo.b[idx] === b) return true;
  memo.a.push(a);
  memo.b.push(b);
  try {
    if (a instanceof Date) { if (a.getTime() !== b.getTime()) return false; }
    else if (a instanceof RegExp) { if (a.source !== b.source || a.flags !== b.flags || a.lastIndex !== b.lastIndex) return false; }
    else if (a instanceof Error) { if (a.message !== b.message || a.name !== b.name) return false; }
    else if (typeof a.valueOf === "function" && (a instanceof Number || a instanceof String || a instanceof Boolean || a instanceof BigInt)) { if (!Object.is(a.valueOf(), b.valueOf())) return false; }
    else if (ArrayBuffer.isView(a) && !(a instanceof DataView)) {
      if (a.length !== b.length) return false;
      for (let i = 0; i < a.length; i++) if (!(strict ? Object.is(a[i], b[i]) : a[i] == b[i])) return false;
    } else if (a instanceof ArrayBuffer) {
      if (a.byteLength !== b.byteLength) return false;
      const x = new Uint8Array(a), y = new Uint8Array(b);
      for (let i = 0; i < x.length; i++) if (x[i] !== y[i]) return false;
    } else if (urlKind(a) === 1) {
      if (urlKind(b) !== 1 || a.href !== b.href) return false;
    } else if (a instanceof Map) {
      if (a.size !== b.size) return false;
      outer: for (const [k, v] of a) {
        if (b.has(k)) { if (!isDeepEqual(v, b.get(k), strict, memo)) return false; continue; }
        if (typeof k !== "object" || k === null) return false;
        for (const [k2, v2] of b) if (isDeepEqual(k, k2, strict, memo) && isDeepEqual(v, v2, strict, memo)) continue outer;
        return false;
      }
    } else if (a instanceof Set) {
      if (a.size !== b.size) return false;
      outer2: for (const v of a) {
        if (b.has(v)) continue;
        if (typeof v !== "object" || v === null) return false;
        for (const v2 of b) if (isDeepEqual(v, v2, strict, memo)) continue outer2;
        return false;
      }
    }
    const ka = Object.keys(a);
    const kb = Object.keys(b);
    if (ka.length !== kb.length) return false;
    for (const k of ka) {
      if (!Object.prototype.hasOwnProperty.call(b, k)) return false;
      if (!isDeepEqual(a[k], b[k], strict, memo)) return false;
    }
    if (strict) {
      const sa = Object.getOwnPropertySymbols(a).filter((s) => Object.prototype.propertyIsEnumerable.call(a, s));
      const sb = Object.getOwnPropertySymbols(b).filter((s) => Object.prototype.propertyIsEnumerable.call(b, s));
      if (sa.length !== sb.length) return false;
      for (const s of sa) if (!isDeepEqual(a[s], b[s], strict, memo)) return false;
    }
    return true;
  } finally {
    memo.a.pop();
    memo.b.pop();
  }
}

module.exports = { isDeepEqual };
