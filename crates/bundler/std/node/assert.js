"use strict";
const { isDeepEqual } = require("overture:deep");
const inspect = (v) => __host.inspect(v);

class AssertionError extends Error {
  constructor(options) {
    if (options === null || typeof options !== "object") throw Object.assign(new TypeError('The "options" argument must be of type object.'), { code: "ERR_INVALID_ARG_TYPE" });
    const { message, actual, expected, operator } = options;
    super(message !== undefined ? String(message) : defaultMessage(actual, expected, operator));
    this.generatedMessage = message === undefined;
    this.code = "ERR_ASSERTION";
    this.actual = actual;
    this.expected = expected;
    this.operator = operator;
    Object.defineProperty(this, "name", { value: "AssertionError", enumerable: false, writable: true, configurable: true });
  }
  toString() { return this.name + " [" + this.code + "]: " + this.message; }
}

function diff(actual, expected) {
  const a = inspect(actual).split("\n");
  const e = inspect(expected).split("\n");
  let out = "+ actual - expected\n\n";
  const n = Math.max(a.length, e.length);
  for (let i = 0; i < n; i++) {
    if (a[i] === e[i]) out += "  " + a[i] + "\n";
    else {
      if (a[i] !== undefined) out += "+ " + a[i] + "\n";
      if (e[i] !== undefined) out += "- " + e[i] + "\n";
    }
  }
  return out;
}

function defaultMessage(actual, expected, operator) {
  switch (operator) {
    case "strictEqual": {
      const a = inspect(actual), e = inspect(expected);
      if (a.includes("\n") || e.includes("\n") || typeof actual === "object" && actual !== null) return "Expected values to be strictly equal:\n" + diff(actual, expected).replace("+ actual - expected\n\n", "+ actual - expected\n\n");
      return "Expected values to be strictly equal:\n\n" + a + " !== " + e + "\n";
    }
    case "deepStrictEqual": return "Expected values to be strictly deep-equal:\n" + diff(actual, expected);
    case "deepEqual": return "Expected values to be loosely deep-equal:\n\n" + inspect(actual) + "\n\nshould loosely deep-equal\n\n" + inspect(expected);
    case "notStrictEqual": return 'Expected "actual" to be strictly unequal to: ' + inspect(expected);
    case "notDeepStrictEqual": return 'Expected "actual" not to be strictly deep-equal to: ' + inspect(expected);
    case "notDeepEqual": return '"actual" deepEqual "expected"';
    case "==": return inspect(actual) + " == " + inspect(expected);
    case "!=": return inspect(actual) + " != " + inspect(expected);
    case "fail": return "Failed";
    default: return inspect(actual) + " " + operator + " " + inspect(expected);
  }
}

function fail(actual, expected, message, operator, stackStartFn) {
  if (message instanceof Error) throw message;
  throw new AssertionError({ message, actual, expected, operator });
}

function ok(value, message) {
  if (!value) {
    if (message instanceof Error) throw message;
    const e = new AssertionError({ message: message !== undefined ? message : arguments.length === 0 ? "No value argument passed to `assert.ok()`" : "The expression evaluated to a falsy value:\n\n  assert.ok(" + inspect(value) + ")\n", actual: value, expected: true, operator: "==" });
    e.generatedMessage = message === undefined;
    throw e;
  }
}

const assert = function assert(value, message) { if (!value) ok.apply(null, arguments.length === 0 ? [] : [value, message]); };
assert.ok = ok;
assert.AssertionError = AssertionError;
assert.fail = function (message) {
  if (message instanceof Error) throw message;
  throw new AssertionError({ message: message === undefined ? "Failed" : message, operator: "fail" });
};
assert.equal = (a, b, m) => { if (!(a == b || (a !== a && b !== b))) fail(a, b, m, "=="); };
assert.notEqual = (a, b, m) => { if (a == b || (a !== a && b !== b)) fail(a, b, m, "!="); };
assert.strictEqual = (a, b, m) => { if (!Object.is(a, b)) fail(a, b, m, "strictEqual"); };
assert.notStrictEqual = (a, b, m) => { if (Object.is(a, b)) fail(a, b, m, "notStrictEqual"); };
assert.deepEqual = (a, b, m) => { if (!isDeepEqual(a, b, false)) fail(a, b, m, "deepEqual"); };
assert.notDeepEqual = (a, b, m) => { if (isDeepEqual(a, b, false)) fail(a, b, m, "notDeepEqual"); };
assert.deepStrictEqual = (a, b, m) => { if (!isDeepEqual(a, b, true)) fail(a, b, m, "deepStrictEqual"); };
assert.notDeepStrictEqual = (a, b, m) => { if (isDeepEqual(a, b, true)) fail(a, b, m, "notDeepStrictEqual"); };

function matches(err, expected, message) {
  if (expected === undefined) return true;
  if (typeof expected === "function") {
    if (expected.prototype !== undefined && err instanceof expected) return true;
    if (Error.isPrototypeOf(expected)) return false;
    return expected.call({}, err) === true;
  }
  if (expected instanceof RegExp) return expected.test(String(err));
  if (typeof expected === "object" && expected !== null) {
    for (const k of Object.keys(expected)) {
      if (expected[k] instanceof RegExp && typeof err[k] === "string") { if (!expected[k].test(err[k])) return false; }
      else if (!isDeepEqual(err[k], expected[k], true)) return false;
    }
    return true;
  }
  return true;
}

function throwsImpl(fn, expected, message) {
  if (typeof fn !== "function") throw Object.assign(new TypeError('The "fn" argument must be of type function.'), { code: "ERR_INVALID_ARG_TYPE" });
  if (typeof expected === "string") { message = expected; expected = undefined; }
  try { fn(); } catch (e) {
    if (!matches(e, expected, message)) {
      if (typeof expected === "function" && !Error.isPrototypeOf(expected) && expected.prototype === undefined) throw e;
      throw e instanceof Error && typeof expected === "function" && expected.prototype !== undefined ? e : new AssertionError({ message: message || "The error is expected to match", actual: e, expected, operator: "throws" });
    }
    return;
  }
  throw new AssertionError({ message: message || "Missing expected exception" + (expected && expected.name ? " (" + expected.name + ")." : "."), actual: undefined, expected, operator: "throws" });
}
assert.throws = throwsImpl;
assert.doesNotThrow = (fn, expected, message) => { try { fn(); } catch (e) { throw new AssertionError({ message: "Got unwanted exception.\nActual message: \"" + (e && e.message) + "\"", actual: e, expected, operator: "doesNotThrow" }); } };
assert.rejects = async (p, expected, message) => {
  if (typeof p === "function") p = p();
  try { await p; } catch (e) {
    if (typeof expected === "string") { message = expected; expected = undefined; }
    if (!matches(e, expected, message)) throw e;
    return;
  }
  throw new AssertionError({ message: message || "Missing expected rejection" + (expected && expected.name ? " (" + expected.name + ")." : "."), operator: "rejects" });
};
assert.doesNotReject = async (p, expected, message) => {
  if (typeof p === "function") p = p();
  try { await p; } catch (e) { throw new AssertionError({ message: "Got unwanted rejection.\nActual message: \"" + (e && e.message) + "\"", actual: e, operator: "doesNotReject" }); }
};
assert.ifError = (v) => { if (v !== null && v !== undefined) { if (v instanceof Error) throw v; throw new AssertionError({ message: "ifError got unwanted exception: " + inspect(v), actual: v, expected: null, operator: "ifError" }); } };
assert.match = (s, re, m) => { if (typeof s !== "string" || !re.test(s)) fail(s, re, m || "The input did not match the regular expression " + inspect(re) + ". Input:\n\n" + inspect(s) + "\n", "match"); };
assert.doesNotMatch = (s, re, m) => { if (typeof s === "string" && re.test(s)) fail(s, re, m || "The input was expected to not match the regular expression " + inspect(re) + ". Input:\n\n" + inspect(s) + "\n", "doesNotMatch"); };
assert.partialDeepStrictEqual = (a, b, m) => { for (const k of Object.keys(b)) if (!isDeepEqual(a[k], b[k], true)) fail(a, b, m, "partialDeepStrictEqual"); };
assert.strict = assert;
module.exports = assert;
module.exports.strict = Object.assign(function strict(v, m) { return ok(v, m); }, assert, {
  equal: assert.strictEqual, notEqual: assert.notStrictEqual, deepEqual: assert.deepStrictEqual, notDeepEqual: assert.notDeepStrictEqual,
});
