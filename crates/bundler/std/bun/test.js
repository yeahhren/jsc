"use strict";
const util = require("node:util");
const fs = require("node:fs");
const { isDeepEqual } = require("overture:deep");

const useColor = !process.env.NO_COLOR && (process.env.FORCE_COLOR || (process.stdout && process.stdout.isTTY));
const paint = (code, s) => (useColor ? "\x1b[" + code + "m" + s + "\x1b[0m" : s);
const green = (s) => paint(32, s), red = (s) => paint(31, s), dim = (s) => paint(2, s), yellow = (s) => paint(33, s), bold = (s) => paint(1, s), cyan = (s) => paint(36, s);
const fmt = (v) => util.inspect(v, { depth: 6 });

class AssertionError extends Error {
  constructor(message, expected, actual) { super(message); this.name = "error"; this.expected = expected; this.actual = actual; }
}

const stats = { pass: 0, fail: 0, skip: 0, todo: 0, expects: 0 };
let assertionCount = 0, expectedAssertions = null, requireAssertions = false;

const root = { name: "", children: [], before: [], beforeEach: [], after: [], afterEach: [], parent: null, mode: "run", depth: 0 };
let current = root;
let onlyMode = false;

function define(kind, name, fn, opts) {
  const mode = opts && opts.mode ? opts.mode : "run";
  if (kind === "describe") {
    const node = { name: String(name), children: [], before: [], beforeEach: [], after: [], afterEach: [], parent: current, mode, depth: current.depth + 1 };
    current.children.push(node);
    if (mode === "only") onlyMode = true;
    const prev = current;
    current = node;
    try { if (fn) fn(); } finally { current = prev; }
    return;
  }
  const t = { kind: "test", name: String(name), fn, parent: current, mode, timeout: typeof opts === "number" ? opts : opts && opts.timeout, failing: opts && opts.failing, retry: opts && opts.retry };
  if (mode === "only") onlyMode = true;
  current.children.push(t);
}

function sig(kind) {
  const f = (name, fn, opts) => define(kind, name, fn, typeof opts === "number" ? { timeout: opts } : opts);
  f.skip = (name, fn, o) => define(kind, name, fn, { ...(typeof o === "object" ? o : {}), mode: "skip" });
  f.todo = (name, fn, o) => define(kind, name, fn, { ...(typeof o === "object" ? o : {}), mode: "todo" });
  f.only = (name, fn, o) => define(kind, name, fn, { ...(typeof o === "object" ? o : {}), mode: "only" });
  f.if = (cond) => (cond ? f : f.skip);
  f.skipIf = (cond) => (cond ? f.skip : f);
  f.todoIf = (cond) => (cond ? f.todo : f);
  f.failing = (name, fn, o) => define(kind, name, fn, { ...(typeof o === "object" ? o : {}), failing: true });
  f.concurrent = f;
  f.serial = f;
  f.each = (table) => (name, fn, o) => {
    table.forEach((row, i) => {
      const args = Array.isArray(row) ? row : [row];
      let n = String(name);
      let k = 0;
      n = n.replace(/%([sdifjoO#%])/g, (m, c) => { if (c === "%") return "%"; if (c === "#") return String(i); const a = args[k++]; return c === "j" || c === "o" || c === "O" ? JSON.stringify(a) : c === "d" || c === "i" ? String(Number(a)) : String(a); });
      define(kind, n, kind === "describe" ? () => fn(...args) : () => fn(...args), o);
    });
  };
  return f;
}

const describe = sig("describe");
const test = sig("test");
const it = test;
const hook = (k) => (fn) => { current[k].push(fn); };
const beforeAll = hook("before"), afterAll = hook("after"), beforeEach = hook("beforeEach"), afterEach = hook("afterEach");

const asymmetric = Symbol("asymmetric");
class Asym { constructor(kind, arg, test, desc) { this[asymmetric] = true; this.kind = kind; this.arg = arg; this.test = test; this.desc = desc; } asymmetricMatch(v) { return this.test(v); } toString() { return this.desc; } }
const isAsym = (v) => v !== null && typeof v === "object" && v[asymmetric] === true;

function eq(a, b, strict) {
  if (isAsym(b)) return b.asymmetricMatch(a);
  if (isAsym(a)) return a.asymmetricMatch(b);
  if (a !== null && b !== null && typeof a === "object" && typeof b === "object") {
    if (Array.isArray(a) && Array.isArray(b)) { if (a.length !== b.length) return false; return a.every((x, i) => eq(x, b[i], strict)); }
    if (!Array.isArray(a) && !Array.isArray(b) && Object.getPrototypeOf(a) === Object.prototype && Object.getPrototypeOf(b) === Object.prototype) {
      const ka = Object.keys(a).filter((k) => strict || a[k] !== undefined), kb = Object.keys(b).filter((k) => strict || b[k] !== undefined);
      if (ka.length !== kb.length) return false;
      return ka.every((k) => Object.prototype.hasOwnProperty.call(b, k) && eq(a[k], b[k], strict));
    }
  }
  return isDeepEqual(a, b, !!strict);
}

function matchObject(received, expected) {
  if (isAsym(expected)) return expected.asymmetricMatch(received);
  if (expected === null || typeof expected !== "object") return Object.is(received, expected) || received === expected;
  if (received === null || typeof received !== "object") return false;
  if (Array.isArray(expected)) return Array.isArray(received) && received.length === expected.length && expected.every((v, i) => matchObject(received[i], v));
  return Object.keys(expected).every((k) => k in received && matchObject(received[k], expected[k]));
}

const any = (ctor) => new Asym("any", ctor, (v) => (ctor === String ? typeof v === "string" || v instanceof String : ctor === Number ? typeof v === "number" || v instanceof Number : ctor === Boolean ? typeof v === "boolean" : ctor === BigInt ? typeof v === "bigint" : ctor === Symbol ? typeof v === "symbol" : ctor === Function ? typeof v === "function" : ctor === Object ? v !== null && typeof v === "object" : v instanceof ctor), "Any<" + (ctor && ctor.name) + ">");

function getPath(obj, p) {
  const parts = Array.isArray(p) ? p : String(p).replace(/\[(\w+)\]/g, ".$1").split(".").filter((x) => x !== "");
  let cur = obj;
  for (const k of parts) { if (cur === null || cur === undefined || !(k in Object(cur))) return { found: false }; cur = cur[k]; }
  return { found: true, value: cur };
}

function makeExpect() {
  const expect = (actual, msg) => {
    stats.expects++;
    assertionCount++;
    return build(actual, false, null);
  };
  function build(actual, negate, mode) {
    const fail = (message, expected) => { throw new AssertionError(message, expected, actual); };
    const check = (pass, msgPos, msgNeg, expected) => { if (negate ? pass : !pass) fail(negate ? msgNeg : msgPos, expected); };
    const m = {
      toBe: (e) => check(Object.is(actual, e), "expect(received).toBe(expected)\n\nExpected: " + fmt(e) + "\nReceived: " + fmt(actual), "expect(received).not.toBe(expected)\n\nExpected: not " + fmt(e), e),
      toEqual: (e) => check(eq(actual, e, false), "expect(received).toEqual(expected)\n\nExpected: " + fmt(e) + "\nReceived: " + fmt(actual), "expect(received).not.toEqual(expected)\n\nExpected: not " + fmt(e), e),
      toStrictEqual: (e) => check(eq(actual, e, true), "expect(received).toStrictEqual(expected)\n\nExpected: " + fmt(e) + "\nReceived: " + fmt(actual), "expect(received).not.toStrictEqual(expected)\n\nExpected: not " + fmt(e), e),
      toBeNull: () => check(actual === null, "expect(received).toBeNull()\n\nReceived: " + fmt(actual), "expect(received).not.toBeNull()"),
      toBeUndefined: () => check(actual === undefined, "expect(received).toBeUndefined()\n\nReceived: " + fmt(actual), "expect(received).not.toBeUndefined()"),
      toBeDefined: () => check(actual !== undefined, "expect(received).toBeDefined()\n\nReceived: undefined", "expect(received).not.toBeDefined()\n\nReceived: " + fmt(actual)),
      toBeNaN: () => check(Number.isNaN(actual), "expect(received).toBeNaN()\n\nReceived: " + fmt(actual), "expect(received).not.toBeNaN()"),
      toBeTruthy: () => check(!!actual, "expect(received).toBeTruthy()\n\nReceived: " + fmt(actual), "expect(received).not.toBeTruthy()\n\nReceived: " + fmt(actual)),
      toBeFalsy: () => check(!actual, "expect(received).toBeFalsy()\n\nReceived: " + fmt(actual), "expect(received).not.toBeFalsy()\n\nReceived: " + fmt(actual)),
      toBeGreaterThan: (e) => check(actual > e, "expect(received).toBeGreaterThan(expected)\n\nExpected: > " + fmt(e) + "\nReceived: " + fmt(actual), "expect(received).not.toBeGreaterThan(expected)\n\nExpected: <= " + fmt(e) + "\nReceived: " + fmt(actual)),
      toBeGreaterThanOrEqual: (e) => check(actual >= e, "expect(received).toBeGreaterThanOrEqual(expected)\n\nExpected: >= " + fmt(e) + "\nReceived: " + fmt(actual), "expect(received).not.toBeGreaterThanOrEqual(expected)\n\nExpected: < " + fmt(e) + "\nReceived: " + fmt(actual)),
      toBeLessThan: (e) => check(actual < e, "expect(received).toBeLessThan(expected)\n\nExpected: < " + fmt(e) + "\nReceived: " + fmt(actual), "expect(received).not.toBeLessThan(expected)\n\nExpected: >= " + fmt(e) + "\nReceived: " + fmt(actual)),
      toBeLessThanOrEqual: (e) => check(actual <= e, "expect(received).toBeLessThanOrEqual(expected)\n\nExpected: <= " + fmt(e) + "\nReceived: " + fmt(actual), "expect(received).not.toBeLessThanOrEqual(expected)\n\nExpected: > " + fmt(e) + "\nReceived: " + fmt(actual)),
      toBeCloseTo: (e, d = 2) => check(Math.abs(actual - e) < Math.pow(10, -d) / 2, "expect(received).toBeCloseTo(expected)\n\nExpected: " + fmt(e) + "\nReceived: " + fmt(actual), "expect(received).not.toBeCloseTo(expected)\n\nExpected: not " + fmt(e)),
      toContain: (e) => check(typeof actual === "string" ? actual.includes(e) : Array.from(actual).some((x) => x === e || Object.is(x, e)), "expect(received).toContain(expected)\n\nExpected to contain: " + fmt(e) + "\nReceived: " + fmt(actual), "expect(received).not.toContain(expected)\n\nExpected not to contain: " + fmt(e) + "\nReceived: " + fmt(actual)),
      toContainEqual: (e) => check(Array.from(actual).some((x) => eq(x, e, false)), "expect(received).toContainEqual(expected)\n\nExpected to contain: " + fmt(e), "expect(received).not.toContainEqual(expected)"),
      toContainAllKeys: (keys) => check(keys.every((k) => k in actual) && Object.keys(actual).length === keys.length, "expect(received).toContainAllKeys(expected)", "expect(received).not.toContainAllKeys(expected)"),
      toContainKey: (k) => check(k in Object(actual), "expect(received).toContainKey(expected)", "expect(received).not.toContainKey(expected)"),
      toContainKeys: (keys) => check(keys.every((k) => k in Object(actual)), "expect(received).toContainKeys(expected)", "expect(received).not.toContainKeys(expected)"),
      toHaveLength: (n) => check(actual != null && actual.length === n, "expect(received).toHaveLength(expected)\n\nExpected length: " + n + "\nReceived length: " + (actual && actual.length), "expect(received).not.toHaveLength(expected)\n\nExpected length: not " + n),
      toHaveProperty: (p, ...v) => { const r = getPath(actual, p); check(r.found && (v.length === 0 || eq(r.value, v[0], false)), "expect(received).toHaveProperty(path" + (v.length ? ", value" : "") + ")\n\nExpected path: " + fmt(p) + (v.length ? "\nExpected value: " + fmt(v[0]) : "") + "\nReceived value: " + fmt(r.value), "expect(received).not.toHaveProperty(path)\n\nExpected path: " + fmt(p)); },
      toMatch: (e) => check(typeof e === "string" ? String(actual).includes(e) : e.test(String(actual)), "expect(received).toMatch(expected)\n\nExpected substring: " + fmt(e) + "\nReceived: " + fmt(actual), "expect(received).not.toMatch(expected)\n\nExpected: not " + fmt(e) + "\nReceived: " + fmt(actual)),
      toMatchObject: (e) => check(matchObject(actual, e), "expect(received).toMatchObject(expected)\n\nExpected: " + fmt(e) + "\nReceived: " + fmt(actual), "expect(received).not.toMatchObject(expected)\n\nExpected: not " + fmt(e)),
      toBeInstanceOf: (c) => check(actual instanceof c, "expect(received).toBeInstanceOf(expected)\n\nExpected constructor: " + (c && c.name) + "\nReceived value: " + fmt(actual), "expect(received).not.toBeInstanceOf(expected)\n\nExpected constructor: not " + (c && c.name)),
      toBeTypeOf: (t) => check(typeof actual === t, "expect(received).toBeTypeOf(expected)\n\nExpected: " + t + "\nReceived: " + typeof actual, "expect(received).not.toBeTypeOf(expected)"),
      toBeOneOf: (arr) => check(arr.some((x) => eq(actual, x, false)), "expect(received).toBeOneOf(expected)\n\nExpected one of: " + fmt(arr) + "\nReceived: " + fmt(actual), "expect(received).not.toBeOneOf(expected)"),
      toBeEmpty: () => check(actual === "" || actual == null || (Array.isArray(actual) ? actual.length === 0 : actual instanceof Map || actual instanceof Set ? actual.size === 0 : typeof actual === "object" && Object.keys(actual).length === 0), "expect(received).toBeEmpty()\n\nReceived: " + fmt(actual), "expect(received).not.toBeEmpty()"),
      toBeArray: () => check(Array.isArray(actual), "expect(received).toBeArray()", "expect(received).not.toBeArray()"),
      toBeString: () => check(typeof actual === "string", "expect(received).toBeString()", "expect(received).not.toBeString()"),
      toBeNumber: () => check(typeof actual === "number", "expect(received).toBeNumber()", "expect(received).not.toBeNumber()"),
      toBeBoolean: () => check(typeof actual === "boolean", "expect(received).toBeBoolean()", "expect(received).not.toBeBoolean()"),
      toBeFunction: () => check(typeof actual === "function", "expect(received).toBeFunction()", "expect(received).not.toBeFunction()"),
      toBeObject: () => check(actual !== null && typeof actual === "object", "expect(received).toBeObject()", "expect(received).not.toBeObject()"),
      toBeTrue: () => check(actual === true, "expect(received).toBeTrue()\n\nReceived: " + fmt(actual), "expect(received).not.toBeTrue()"),
      toBeFalse: () => check(actual === false, "expect(received).toBeFalse()\n\nReceived: " + fmt(actual), "expect(received).not.toBeFalse()"),
      toBeNil: () => check(actual == null, "expect(received).toBeNil()", "expect(received).not.toBeNil()"),
      toBeInteger: () => check(Number.isInteger(actual), "expect(received).toBeInteger()", "expect(received).not.toBeInteger()"),
      toBeFinite: () => check(Number.isFinite(actual), "expect(received).toBeFinite()", "expect(received).not.toBeFinite()"),
      toBePositive: () => check(typeof actual === "number" && actual > 0, "expect(received).toBePositive()", "expect(received).not.toBePositive()"),
      toBeNegative: () => check(typeof actual === "number" && actual < 0, "expect(received).toBeNegative()", "expect(received).not.toBeNegative()"),
      toBeWithin: (a, b) => check(actual >= a && actual < b, "expect(received).toBeWithin(" + a + ", " + b + ")", "expect(received).not.toBeWithin(" + a + ", " + b + ")"),
      toBeDate: () => check(actual instanceof Date, "expect(received).toBeDate()", "expect(received).not.toBeDate()"),
      toBeValidDate: () => check(actual instanceof Date && !Number.isNaN(actual.getTime()), "expect(received).toBeValidDate()", "expect(received).not.toBeValidDate()"),
      toStartWith: (s) => check(String(actual).startsWith(s), "expect(received).toStartWith(expected)\n\nExpected: " + fmt(s) + "\nReceived: " + fmt(actual), "expect(received).not.toStartWith(expected)"),
      toEndWith: (s) => check(String(actual).endsWith(s), "expect(received).toEndWith(expected)\n\nExpected: " + fmt(s) + "\nReceived: " + fmt(actual), "expect(received).not.toEndWith(expected)"),
      toSatisfy: (f) => check(!!f(actual), "expect(received).toSatisfy(expected)\n\nReceived: " + fmt(actual), "expect(received).not.toSatisfy(expected)"),
      toInclude: (s) => check(String(actual).includes(s), "expect(received).toInclude(expected)", "expect(received).not.toInclude(expected)"),
      toThrow: (e) => {
        let thrown, did = false;
        if (typeof actual === "function") { try { actual(); } catch (x) { did = true; thrown = x; } } else { did = true; thrown = actual; }
        let ok = did;
        if (did && e !== undefined) {
          if (typeof e === "string") ok = String(thrown && thrown.message !== undefined ? thrown.message : thrown).includes(e);
          else if (e instanceof RegExp) ok = e.test(String(thrown && thrown.message !== undefined ? thrown.message : thrown));
          else if (typeof e === "function") ok = thrown instanceof e;
          else if (e && typeof e === "object" && "message" in e) ok = thrown && thrown.message === e.message;
        }
        check(ok, "expect(received).toThrow(expected)\n\nExpected: " + (e === undefined ? "to throw" : fmt(e)) + "\nReceived: " + (did ? fmt(thrown) : "function did not throw"), "expect(received).not.toThrow()\n\nReceived: " + fmt(thrown));
      },
      toHaveBeenCalled: () => { const c = callsOf(actual); check(c.length > 0, "expect(received).toHaveBeenCalled()\n\nExpected number of calls: >= 1\nReceived number of calls: 0", "expect(received).not.toHaveBeenCalled()\n\nExpected number of calls: 0\nReceived number of calls: " + c.length); },
      toHaveBeenCalledTimes: (n) => { const c = callsOf(actual); check(c.length === n, "expect(received).toHaveBeenCalledTimes(expected)\n\nExpected number of calls: " + n + "\nReceived number of calls: " + c.length, "expect(received).not.toHaveBeenCalledTimes(expected)\n\nExpected number of calls: not " + n); },
      toHaveBeenCalledWith: (...a) => { const c = callsOf(actual); check(c.some((x) => eq(x, a, false)), "expect(received).toHaveBeenCalledWith(...expected)\n\nExpected: " + fmt(a) + "\nReceived: " + (c.length ? fmt(c[c.length - 1]) : "(never called)"), "expect(received).not.toHaveBeenCalledWith(...expected)\n\nExpected: not " + fmt(a)); },
      toHaveBeenLastCalledWith: (...a) => { const c = callsOf(actual); check(c.length > 0 && eq(c[c.length - 1], a, false), "expect(received).toHaveBeenLastCalledWith(...expected)\n\nExpected: " + fmt(a) + "\nReceived: " + (c.length ? fmt(c[c.length - 1]) : "(never called)"), "expect(received).not.toHaveBeenLastCalledWith(...expected)"); },
      toHaveBeenNthCalledWith: (n, ...a) => { const c = callsOf(actual); check(c.length >= n && eq(c[n - 1], a, false), "expect(received).toHaveBeenNthCalledWith(n, ...expected)\n\nExpected: " + fmt(a) + "\nReceived: " + (c[n - 1] ? fmt(c[n - 1]) : "(no call)"), "expect(received).not.toHaveBeenNthCalledWith(n, ...expected)"); },
      toHaveReturned: () => check(actual.mock.results.some((r) => r.type === "return"), "expect(received).toHaveReturned()", "expect(received).not.toHaveReturned()"),
      toHaveReturnedWith: (v) => check(actual.mock.results.some((r) => r.type === "return" && eq(r.value, v, false)), "expect(received).toHaveReturnedWith(expected)\n\nExpected: " + fmt(v), "expect(received).not.toHaveReturnedWith(expected)"),
      toMatchSnapshot: (hint) => snapshot(actual, hint, check),
      toMatchInlineSnapshot: (inline) => { const t = fmt(actual); if (inline !== undefined) check(t.trim() === String(inline).trim(), "Snapshot mismatch\n\nExpected: " + inline + "\nReceived: " + t, "Snapshot unexpectedly matched"); },
    };
    m.toBeCalled = m.toHaveBeenCalled; m.toBeCalledTimes = m.toHaveBeenCalledTimes; m.toBeCalledWith = m.toHaveBeenCalledWith; m.lastCalledWith = m.toHaveBeenLastCalledWith; m.nthCalledWith = m.toHaveBeenNthCalledWith;
    m.toReturn = m.toHaveReturned; m.toReturnWith = m.toHaveReturnedWith; m.toThrowError = m.toThrow; m.toBeGreaterThan = m.toBeGreaterThan; m.toHaveLastReturnedWith = (v) => check(actual.mock.results.length && eq(actual.mock.results[actual.mock.results.length - 1].value, v, false), "expect(received).toHaveLastReturnedWith(expected)", "expect(received).not.toHaveLastReturnedWith(expected)");
    for (const [name, fn] of Object.entries(makeExpect._extra || {})) {
      m[name] = (...a) => {
        const r = fn.call({ isNot: negate, equals: (x, y) => eq(x, y, false), utils: { printReceived: fmt, printExpected: fmt } }, actual, ...a);
        check(!!r.pass, typeof r.message === "function" ? r.message() : "custom matcher failed", typeof r.message === "function" ? r.message() : "custom matcher unexpectedly passed");
      };
    }
    if (mode === "resolves" || mode === "rejects") {
      const wrapped = {};
      for (const k of Object.keys(m)) {
        wrapped[k] = async (...a) => {
          let v;
          try { v = await actual; if (mode === "rejects") throw new AssertionError("expect(received).rejects.toX()\n\nReceived promise resolved instead of rejecting\nResolved to value: " + fmt(v)); }
          catch (e) { if (mode === "resolves") throw new AssertionError("expect(received).resolves.toX()\n\nReceived promise rejected instead of resolving\nRejected to value: " + fmt(e)); v = e; if (e instanceof AssertionError && /resolved instead/.test(e.message)) throw e; }
          return build(v, negate, null)[k](...a);
        };
      }
      return wrapped;
    }
    Object.defineProperty(m, "not", { get: () => build(actual, !negate, mode) });
    Object.defineProperty(m, "resolves", { get: () => build(actual, negate, "resolves") });
    Object.defineProperty(m, "rejects", { get: () => build(actual, negate, "rejects") });
    return m;
  }
  expect.any = any;
  expect.anything = () => new Asym("anything", null, (v) => v !== null && v !== undefined, "Anything");
  expect.stringContaining = (s) => new Asym("stringContaining", s, (v) => typeof v === "string" && v.includes(s), "StringContaining");
  expect.stringMatching = (r) => new Asym("stringMatching", r, (v) => typeof v === "string" && (r instanceof RegExp ? r.test(v) : v.includes(r)), "StringMatching");
  expect.arrayContaining = (a) => new Asym("arrayContaining", a, (v) => Array.isArray(v) && a.every((x) => v.some((y) => eq(y, x, false))), "ArrayContaining");
  expect.objectContaining = (o) => new Asym("objectContaining", o, (v) => v !== null && typeof v === "object" && Object.keys(o).every((k) => k in v && eq(v[k], o[k], false)), "ObjectContaining");
  expect.closeTo = (n, d = 2) => new Asym("closeTo", n, (v) => typeof v === "number" && Math.abs(v - n) < Math.pow(10, -d) / 2, "NumberCloseTo");
  expect.not = { stringContaining: (s) => new Asym("n", s, (v) => !(typeof v === "string" && v.includes(s)), "not.StringContaining"), arrayContaining: (a) => new Asym("n", a, (v) => !a.every((x) => v.some((y) => eq(y, x, false))), "not.ArrayContaining"), objectContaining: (o) => new Asym("n", o, (v) => !Object.keys(o).every((k) => k in v && eq(v[k], o[k], false)), "not.ObjectContaining") };
  expect.assertions = (n) => { expectedAssertions = n; };
  expect.hasAssertions = () => { requireAssertions = true; };
  expect.extend = (matchers) => {
    for (const [name, fn] of Object.entries(matchers)) {
      const prev = makeExpect._extra || (makeExpect._extra = {});
      prev[name] = fn;
    }
  };
  return expect;
}

function callsOf(fn) {
  if (!fn || !fn.mock) throw new AssertionError("expect(received).toHaveBeenCalled()\n\nMatcher error: received value must be a mock or spy function\n\nReceived: " + fmt(fn));
  return fn.mock.calls;
}

const snapshotState = { file: null, data: null, dirty: false, counts: new Map() };
function snapshot(actual, hint, check) {
  if (!snapshotState.file) {
    const dir = require("node:path").dirname(currentFile);
    snapshotState.file = require("node:path").join(dir, "__snapshots__", require("node:path").basename(currentFile) + ".snap");
    try { snapshotState.data = JSON.parse(fs.readFileSync(snapshotState.file, "utf8")); } catch { snapshotState.data = {}; }
  }
  const name = currentTestName + (hint ? ": " + hint : "");
  const n = (snapshotState.counts.get(name) || 0) + 1;
  snapshotState.counts.set(name, n);
  const key = name + " " + n;
  const text = fmt(actual);
  if (snapshotState.data[key] === undefined) { snapshotState.data[key] = text; snapshotState.dirty = true; return; }
  check(snapshotState.data[key] === text, "expect(received).toMatchSnapshot()\n\nExpected: " + snapshotState.data[key] + "\nReceived: " + text, "Snapshot unexpectedly matched");
}

const expect = makeExpect();

function mockFn(impl) {
  const state = { calls: [], results: [], instances: [], contexts: [], lastCall: undefined };
  let implementation = impl, onceQueue = [];
  const fn = function (...args) {
    state.calls.push(args); state.instances.push(this); state.contexts.push(this); state.lastCall = args;
    let result;
    try {
      const f = onceQueue.length ? onceQueue.shift() : implementation;
      const value = f ? (new.target ? Reflect.construct(f, args, new.target) : f.apply(this, args)) : undefined;
      result = { type: "return", value };
      state.results.push(result);
      return value;
    } catch (e) { state.results.push({ type: "throw", value: e }); throw e; }
  };
  Object.defineProperty(fn, "mock", { get: () => state });
  fn._isMockFunction = true;
  fn.getMockName = () => fn._name || "jest.fn()";
  fn.mockName = (n) => { fn._name = n; return fn; };
  fn.mockImplementation = (f) => { implementation = f; return fn; };
  fn.mockImplementationOnce = (f) => { onceQueue.push(f); return fn; };
  fn.mockReturnValue = (v) => { implementation = () => v; return fn; };
  fn.mockReturnValueOnce = (v) => { onceQueue.push(() => v); return fn; };
  fn.mockResolvedValue = (v) => { implementation = () => Promise.resolve(v); return fn; };
  fn.mockResolvedValueOnce = (v) => { onceQueue.push(() => Promise.resolve(v)); return fn; };
  fn.mockRejectedValue = (v) => { implementation = () => Promise.reject(v); return fn; };
  fn.mockRejectedValueOnce = (v) => { onceQueue.push(() => Promise.reject(v)); return fn; };
  fn.mockReturnThis = () => { implementation = function () { return this; }; return fn; };
  fn.mockClear = () => { state.calls.length = 0; state.results.length = 0; state.instances.length = 0; state.contexts.length = 0; state.lastCall = undefined; return fn; };
  fn.mockReset = () => { fn.mockClear(); implementation = undefined; onceQueue = []; return fn; };
  fn.mockRestore = () => { fn.mockReset(); if (fn._restore) fn._restore(); return fn; };
  fn.withImplementation = (f, cb) => { const prev = implementation; implementation = f; try { const r = cb(); if (r && r.then) return r.finally(() => { implementation = prev; }); } finally { implementation = prev; } };
  allMocks.add(fn);
  return fn;
}
const allMocks = new Set();
function spyOn(obj, key) {
  const orig = obj[key];
  const m = mockFn(function (...a) { return orig.apply(this, a); });
  m._restore = () => { obj[key] = orig; };
  obj[key] = m;
  return m;
}
const mock = Object.assign((impl) => mockFn(impl), {
  module(spec, factory) {
    if (!globalThis.__ov_mock || !globalThis.__ov_mock(String(spec), factory)) throw new Error("mock.module: cannot find module '" + spec + "' in this program (mock.module only affects modules the program imports)");
  },
  restore() { for (const m of allMocks) m.mockRestore(); },
  clearAllMocks() { for (const m of allMocks) m.mockClear(); },
  resetAllMocks() { for (const m of allMocks) m.mockReset(); },
  restoreAllMocks() { for (const m of allMocks) m.mockRestore(); },
});
const RealDate = Date;
const RealTimers = { setTimeout, setInterval, setImmediate, clearTimeout, clearInterval, clearImmediate };
const fake = { on: false, now: 0, seq: 1, timers: new Map() };
class FakeTimeout {
  constructor(id) { this._id = id; }
  ref() { return this; } unref() { return this; } hasRef() { return true; }
  refresh() { const t = fake.timers.get(this._id); if (t) t.at = fake.now + t.delay; return this; }
  [Symbol.toPrimitive]() { return this._id; }
}
function fakeSchedule(fn, delay, args, repeat) {
  const id = fake.seq++;
  delay = Math.max(1, Number(delay) || 1);
  fake.timers.set(id, { fn, args, delay, repeat, at: fake.now + delay, order: id });
  return new FakeTimeout(id);
}
function fakeClear(h) { fake.timers.delete(h && typeof h === "object" ? h._id : h); }
function nextTimer(limit) {
  let best;
  for (const t of fake.timers.entries()) { const [id, v] = t; if (v.at <= limit && (!best || v.at < best[1].at || (v.at === best[1].at && v.order < best[1].order))) best = t; }
  return best;
}
function fireNext(limit) {
  const t = nextTimer(limit);
  if (!t) return false;
  const [id, v] = t;
  fake.now = Math.max(fake.now, v.at);
  if (v.repeat) { v.at = fake.now + v.delay; v.order = fake.seq++; } else fake.timers.delete(id);
  v.fn(...v.args);
  return true;
}
const fakeTimers = {
  advanceTimersByTime(ms) { const end = fake.now + ms; let n = 0; while (fireNext(end)) { if (++n > 100000) throw new Error("Aborting after running 100000 timers, assuming an infinite loop"); } fake.now = end; return jest; },
  runOnlyPendingTimers() { const pending = [...fake.timers.keys()]; const end = Math.max(fake.now, ...pending.map((id) => fake.timers.get(id).at)); for (const id of pending) { const v = fake.timers.get(id); if (!v) continue; fake.now = Math.max(fake.now, v.at); if (v.repeat) { v.at = fake.now + v.delay; } else fake.timers.delete(id); v.fn(...v.args); } return jest; },
  runAllTimers() { let n = 0; while (fake.timers.size && fireNext(Infinity)) { if (++n > 100000) throw new Error("Aborting after running 100000 timers, assuming an infinite loop"); } return jest; },
  advanceTimersToNextTimer(steps = 1) { for (let i = 0; i < steps; i++) { if (!fireNext(Infinity)) break; } return jest; },
  getTimerCount() { return fake.timers.size; },
  clearAllTimers() { fake.timers.clear(); return jest; },
};
const RealNow = Date.now;
function useFakeTimers(opts) {
  if (!fake.on) {
    fake.on = true; fake.timers.clear();
    globalThis.setTimeout = (fn, d, ...a) => fakeSchedule(fn, d, a, false);
    globalThis.setInterval = (fn, d, ...a) => fakeSchedule(fn, d, a, true);
    globalThis.setImmediate = (fn, ...a) => fakeSchedule(fn, 0, a, false);
    globalThis.clearTimeout = globalThis.clearInterval = globalThis.clearImmediate = fakeClear;
  }
  const start = opts && opts.now !== undefined ? new RealDate(opts.now).getTime() : RealNow.call(RealDate);
  fake.now = 0;
  fakeBase(start);
  return jest;
}
function useRealTimers() {
  if (fake.on) {
    fake.on = false; fake.timers.clear();
    Object.assign(globalThis, RealTimers);
    globalThis.Date = RealDate;
  }
  return jest;
}
function fakeBase(start) {
  class FakeDate extends RealDate {
    constructor(...a) { if (a.length === 0) super(start + fake.now); else super(...a); }
    static now() { return start + fake.now; }
  }
  globalThis.Date = FakeDate;
}
const jest = { fn: mockFn, spyOn, mock, clearAllMocks: mock.clearAllMocks, resetAllMocks: mock.resetAllMocks, restoreAllMocks: mock.restoreAllMocks, isMockFunction: (f) => !!(f && f._isMockFunction), setTimeout() {}, useFakeTimers, useRealTimers, isFakeTimers: () => fake.on, setSystemTime: (t) => { if (!fake.on) setSystemTime(t); else { fake.now = 0; fakeBase(t === undefined ? RealNow.call(RealDate) : new RealDate(t).getTime()); } }, ...fakeTimers, now: () => Date.now() };

function setSystemTime(t) {
  if (t === undefined) { globalThis.Date = RealDate; return; }
  const base = new RealDate(t).getTime(), start = RealDate.now();
  class Fake extends RealDate {
    constructor(...a) { if (a.length === 0) super(base + (RealDate.now() - start)); else super(...a); }
    static now() { return base + (RealDate.now() - start); }
  }
  globalThis.Date = Fake;
}

let currentFile = "", currentTestName = "";
function withTimeout(promise, ms, name) {
  return new Promise((resolve, reject) => {
    const t = setTimeout(() => reject(new Error("test \"" + name + "\" timed out after " + ms + "ms")), ms);
    promise.then((v) => { clearTimeout(t); resolve(v); }, (e) => { clearTimeout(t); reject(e); });
  });
}

function fullName(node) {
  const parts = [];
  for (let n = node; n && n.parent; n = n.parent) parts.unshift(n.name);
  return parts.join(" > ");
}
function inheritedMode(node) {
  for (let n = node; n; n = n.parent) { if (n.mode === "skip") return "skip"; if (n.mode === "todo") return "todo"; }
  return "run";
}
function chain(node, key) {
  const out = [];
  for (let n = node; n; n = n.parent) out.unshift(...n[key]);
  return out;
}
function hasOnly(node) {
  if (node.mode === "only") return true;
  return node.children.some((c) => (c.kind === "test" ? c.mode === "only" : hasOnly(c)));
}

const failures = [];
const indentOf = (node) => "  ".repeat(Math.max(0, node.depth || 0));
function fmtErr(e) {
  if (e instanceof AssertionError) return e.message;
  if (e && e.stack) return String(e.stack);
  return "error: " + fmt(e);
}

async function runNode(node, filterOnly, parentSkipped) {
  const mode = parentSkipped ? "skip" : node.mode;
  if (node.kind === "test") {
    const t = node;
    const m = inheritedMode(t);
    const label = fullName(t);
    if (m === "skip" || (filterOnly && t.mode !== "only" && !isWithinOnly(t))) { stats.skip++; console.log(dim("(skip) " + label)); return; }
    if (m === "todo" || t.mode === "todo") { stats.todo++; console.log(dim("(todo) " + label)); return; }
    currentTestName = label;
    assertionCount = 0; expectedAssertions = null; requireAssertions = false;
    const started = performance.now();
    let err = null;
    const attempts = 1 + (t.retry || 0);
    for (let a = 0; a < attempts; a++) {
      err = null;
      try {
        for (const h of chain(t.parent, "beforeEach")) await runHook(h);
        if (t.fn) {
          const takesDone = t.fn.length > 0;
          const timeout = t.timeout !== undefined ? t.timeout : 5000;
          if (takesDone) await withTimeout(new Promise((res, rej) => { try { t.fn((e) => (e ? rej(e instanceof Error ? e : new Error(String(e))) : res())); } catch (x) { rej(x); } }), timeout, t.name);
          else await withTimeout(Promise.resolve().then(() => t.fn()), timeout, t.name);
        }
        if (expectedAssertions !== null && assertionCount !== expectedAssertions) throw new AssertionError("expect.assertions(" + expectedAssertions + ")\n\nExpected " + expectedAssertions + " assertions, but received " + assertionCount);
        if (requireAssertions && assertionCount === 0) throw new AssertionError("expect.hasAssertions()\n\nExpected at least one assertion to be called, but received none");
      } catch (e) { err = e; }
      try { for (const h of chain(t.parent, "afterEach").reverse()) await runHook(h); } catch (e) { err = err || e; }
      if (!err) break;
    }
    const ms = performance.now() - started;
    const time = dim("[" + ms.toFixed(2) + "ms]");
    if (t.failing) { if (err) { stats.pass++; console.log(green("✓") + " " + label + " " + time); } else { stats.fail++; console.log(red("✗") + " " + label + " (expected to fail) " + time); failures.push([label, new Error("test was expected to fail but passed")]); } return; }
    if (err) { stats.fail++; console.log(fmtErr(err)); console.log(red("✗") + " " + label + " " + time); failures.push([label, err]); }
    else { stats.pass++; console.log(green("✓") + " " + label + " " + time); }
    return;
  }
  const skipped = mode === "skip" || parentSkipped;
  if (node.parent) console.log(bold(node.name === "" ? "" : ""));
  try { for (const h of node.before) await runHook(h); } catch (e) { stats.fail++; console.log(red("✗ beforeAll failed in " + (fullName(node) || "file")) + "\n" + fmtErr(e)); failures.push([fullName(node) + " (beforeAll)", e]); return; }
  for (const c of node.children) await runNode(c, filterOnly, skipped);
  try { for (const h of node.after) await runHook(h); } catch (e) { stats.fail++; failures.push([fullName(node) + " (afterAll)", e]); console.log(red("✗ afterAll failed: ") + fmtErr(e)); }
}
function isWithinOnly(t) { for (let n = t.parent; n; n = n.parent) if (n.mode === "only") return true; return false; }
function runHook(h) {
  if (h.length > 0) return new Promise((res, rej) => h((e) => (e ? rej(e) : res())));
  return Promise.resolve().then(() => h());
}

let scheduled = false;
function schedule() {
  if (scheduled) return;
  scheduled = true;
  currentFile = process.argv[1] || "";
  setTimeout(async () => {
    const t0 = performance.now();
    console.log(dim(require("node:path").relative(process.cwd(), currentFile).replace(/\\/g, "/")) + ":");
    await runNode(root, onlyMode, false);
    if (snapshotState.dirty) { fs.mkdirSync(require("node:path").dirname(snapshotState.file), { recursive: true }); fs.writeFileSync(snapshotState.file, JSON.stringify(snapshotState.data, null, 2)); }
    const total = stats.pass + stats.fail;
    console.log("");
    if (failures.length) { for (const [n, e] of failures) console.log(red("error") + ": " + n + "\n" + fmtErr(e) + "\n"); }
    const report = process.env.OVERTURE_TEST_REPORT;
    if (!report) {
      console.log(" " + green(stats.pass + " pass"));
      if (stats.skip) console.log(" " + yellow(stats.skip + " skip"));
      if (stats.todo) console.log(" " + cyan(stats.todo + " todo"));
      console.log(" " + (stats.fail ? red(stats.fail + " fail") : dim("0 fail")));
      console.log(" " + stats.expects + " expect() calls");
      console.log("Ran " + (total + stats.skip + stats.todo) + " tests across 1 file. " + dim("[" + (performance.now() - t0).toFixed(2) + "ms]"));
    }
    if (report) fs.appendFileSync(report, JSON.stringify({ file: currentFile, ...stats }) + "\n");
    process.exitCode = stats.fail ? 1 : 0;
  }, 0);
}
schedule();

module.exports = { describe, it, test, expect, beforeAll, beforeEach, afterAll, afterEach, mock, spyOn, jest, vi: jest, setSystemTime, AssertionError };
