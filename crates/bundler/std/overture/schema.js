"use strict";

class ValidationError extends Error {
  constructor(issues) {
    super(issues.map((i) => (i.path.length ? i.path.join(".") + ": " : "") + i.message).join("\n"));
    this.name = "ValidationError";
    this.issues = issues;
  }
}

const FAIL = Symbol("fail");

function typeName(v) {
  if (v === null) return "null";
  if (Array.isArray(v)) return "array";
  if (v instanceof Date) return "date";
  return typeof v;
}

class Schema {
  constructor(check) { this._check = check; this._optional = false; this._default = undefined; this._hasDefault = false; this._nullable = false; this._doc = undefined; }

  _run(value, path, issues) {
    if (value === undefined) {
      if (this._hasDefault) return typeof this._default === "function" ? this._default() : this._default;
      if (this._optional) return undefined;
    }
    if (value === null && this._nullable) return null;
    return this._check(value, path, issues);
  }

  _clone() {
    const c = Object.create(Object.getPrototypeOf(this));
    Object.assign(c, this);
    return c;
  }

  optional() { const c = this._clone(); c._optional = true; return c; }
  nullable() { const c = this._clone(); c._nullable = true; return c; }
  nullish() { return this.optional().nullable(); }
  default(v) { const c = this._clone(); c._hasDefault = true; c._default = v; return c; }
  describe(text) { const c = this._clone(); c._doc = text; return c; }

  refine(fn, message = "Invalid value") {
    const base = this;
    const s = new Schema((value, path, issues) => {
      const before = issues.length;
      const out = base._run(value, path, issues);
      if (issues.length > before) return out;
      if (!fn(out)) { issues.push({ path, message }); return FAIL; }
      return out;
    });
    return s;
  }

  transform(fn) {
    const base = this;
    return new Schema((value, path, issues) => {
      const before = issues.length;
      const out = base._run(value, path, issues);
      if (issues.length > before) return out;
      try { return fn(out); } catch (e) { issues.push({ path, message: e.message }); return FAIL; }
    });
  }

  or(other) { return union([this, other]); }
  and(other) { return intersection([this, other]); }
  array() { return array(this); }

  safeParse(value) {
    const issues = [];
    const data = this._run(value, [], issues);
    return issues.length ? { success: false, error: new ValidationError(issues) } : { success: true, data };
  }

  parse(value) {
    const r = this.safeParse(value);
    if (!r.success) throw r.error;
    return r.data;
  }

  is(value) { return this.safeParse(value).success; }
}

function prim(type, label = type) {
  return (value, path, issues) => {
    if (typeof value !== type) { issues.push({ path, message: "Expected " + label + ", received " + typeName(value) }); return FAIL; }
    return value;
  };
}

class StringSchema extends Schema {
  constructor() { super(prim("string")); this._rules = []; this._coerce = false; this._trim = false; }
  _run(value, path, issues) {
    if (this._coerce && value !== undefined && value !== null) value = String(value);
    if (this._trim && typeof value === "string") value = value.trim();
    const before = issues.length;
    const out = super._run(value, path, issues);
    if (issues.length > before || typeof out !== "string") return out;
    for (const [test, message] of this._rules) if (!test(out)) issues.push({ path, message });
    return out;
  }
  _with(test, message) { const c = this._clone(); c._rules = [...this._rules, [test, message]]; return c; }
  min(n, m) { return this._with((s) => s.length >= n, m || "Must be at least " + n + " characters"); }
  max(n, m) { return this._with((s) => s.length <= n, m || "Must be at most " + n + " characters"); }
  length(n, m) { return this._with((s) => s.length === n, m || "Must be exactly " + n + " characters"); }
  nonempty(m) { return this.min(1, m || "Must not be empty"); }
  regex(re, m) { return this._with((s) => { re.lastIndex = 0; return re.test(s); }, m || "Does not match " + re); }
  email(m) { return this.regex(/^[^\s@]+@[^\s@]+\.[^\s@]+$/, m || "Invalid email"); }
  url(m) { return this._with((s) => { try { new URL(s); return true; } catch { return false; } }, m || "Invalid URL"); }
  uuid(m) { return this.regex(/^[0-9a-f]{8}-[0-9a-f]{4}-[1-8][0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i, m || "Invalid UUID"); }
  startsWith(p, m) { return this._with((s) => s.startsWith(p), m || "Must start with " + p); }
  endsWith(p, m) { return this._with((s) => s.endsWith(p), m || "Must end with " + p); }
  oneOf(list, m) { return this._with((s) => list.includes(s), m || "Must be one of " + list.join(", ")); }
  trim() { const c = this._clone(); c._trim = true; return c; }
  coerce() { const c = this._clone(); c._coerce = true; return c; }
}

class NumberSchema extends Schema {
  constructor() { super((value, path, issues) => {
    if (typeof value !== "number" || Number.isNaN(value)) { issues.push({ path, message: "Expected number, received " + (Number.isNaN(value) ? "NaN" : typeName(value)) }); return FAIL; }
    return value;
  }); this._rules = []; this._coerce = false; }
  _run(value, path, issues) {
    if (this._coerce && typeof value === "string" && value.trim() !== "") value = Number(value);
    const before = issues.length;
    const out = super._run(value, path, issues);
    if (issues.length > before || typeof out !== "number") return out;
    for (const [test, message] of this._rules) if (!test(out)) issues.push({ path, message });
    return out;
  }
  _with(test, message) { const c = this._clone(); c._rules = [...this._rules, [test, message]]; return c; }
  min(n, m) { return this._with((v) => v >= n, m || "Must be >= " + n); }
  max(n, m) { return this._with((v) => v <= n, m || "Must be <= " + n); }
  gt(n, m) { return this._with((v) => v > n, m || "Must be > " + n); }
  lt(n, m) { return this._with((v) => v < n, m || "Must be < " + n); }
  int(m) { return this._with(Number.isInteger, m || "Must be an integer"); }
  positive(m) { return this.gt(0, m || "Must be positive"); }
  nonnegative(m) { return this.min(0, m || "Must not be negative"); }
  finite(m) { return this._with(Number.isFinite, m || "Must be finite"); }
  multipleOf(n, m) { return this._with((v) => v % n === 0, m || "Must be a multiple of " + n); }
  coerce() { const c = this._clone(); c._coerce = true; return c; }
}

class ArraySchema extends Schema {
  constructor(item) {
    super(function (value, path, issues) {
      if (!Array.isArray(value)) { issues.push({ path, message: "Expected array, received " + typeName(value) }); return FAIL; }
      const out = [];
      for (let i = 0; i < value.length; i++) out.push(this._item._run(value[i], [...path, i], issues));
      for (const [test, message] of this._rules) if (!test(value)) issues.push({ path, message });
      return out;
    });
    this._item = item;
    this._rules = [];
  }
  _with(test, message) { const c = this._clone(); c._rules = [...this._rules, [test, message]]; return c; }
  min(n, m) { return this._with((a) => a.length >= n, m || "Must contain at least " + n + " items"); }
  max(n, m) { return this._with((a) => a.length <= n, m || "Must contain at most " + n + " items"); }
  nonempty(m) { return this.min(1, m || "Must not be empty"); }
}

class ObjectSchema extends Schema {
  constructor(shape) {
    super(function (value, path, issues) {
      if (typeof value !== "object" || value === null || Array.isArray(value)) { issues.push({ path, message: "Expected object, received " + typeName(value) }); return FAIL; }
      const out = {};
      for (const key of Object.keys(this._shape)) {
        const v = this._shape[key]._run(value[key], [...path, key], issues);
        if (v !== undefined || key in value) out[key] = v;
      }
      const extra = Object.keys(value).filter((k) => !(k in this._shape));
      if (this._mode === "strict" && extra.length) issues.push({ path, message: "Unrecognized keys: " + extra.join(", ") });
      if (this._mode === "passthrough") for (const k of extra) out[k] = value[k];
      return out;
    });
    this._shape = shape;
    this._mode = "strip";
  }
  _mode_(mode) { const c = this._clone(); c._mode = mode; return c; }
  strict() { return this._mode_("strict"); }
  passthrough() { return this._mode_("passthrough"); }
  strip() { return this._mode_("strip"); }
  extend(more) { const c = this._clone(); c._shape = { ...this._shape, ...more }; return c; }
  pick(...keys) { const c = this._clone(); c._shape = Object.fromEntries(keys.map((k) => [k, this._shape[k]])); return c; }
  omit(...keys) { const c = this._clone(); c._shape = Object.fromEntries(Object.entries(this._shape).filter(([k]) => !keys.includes(k))); return c; }
  partial() { const c = this._clone(); c._shape = Object.fromEntries(Object.entries(this._shape).map(([k, s]) => [k, s.optional()])); return c; }
  get shape() { return this._shape; }
}

function union(options) {
  return new Schema((value, path, issues) => {
    const all = [];
    for (const opt of options) {
      const local = [];
      const out = opt._run(value, path, local);
      if (local.length === 0) return out;
      all.push(local);
    }
    const best = all.reduce((a, b) => (b.length < a.length ? b : a), all[0] || []);
    issues.push({ path, message: "No union member matched" + (best.length ? " (" + best[0].message + ")" : "") });
    return FAIL;
  });
}

function intersection(parts) {
  return new Schema((value, path, issues) => {
    let merged;
    for (const p of parts) {
      const out = p._run(value, path, issues);
      if (out === FAIL) return FAIL;
      merged = merged && typeof merged === "object" && typeof out === "object" ? { ...merged, ...out } : out;
    }
    return merged;
  });
}

function array(item) { return new ArraySchema(item); }

const s = {
  string: () => new StringSchema(),
  number: () => new NumberSchema(),
  boolean: () => new Schema(prim("boolean")),
  bigint: () => new Schema(prim("bigint")),
  date: () => new Schema((v, path, issues) => {
    const d = typeof v === "string" || typeof v === "number" ? new Date(v) : v;
    if (!(d instanceof Date) || Number.isNaN(d.getTime())) { issues.push({ path, message: "Expected date, received " + typeName(v) }); return FAIL; }
    return d;
  }),
  any: () => new Schema((v) => v),
  null: () => new Schema((v, path, issues) => { if (v !== null) { issues.push({ path, message: "Expected null, received " + typeName(v) }); return FAIL; } return null; }),
  literal: (lit) => new Schema((v, path, issues) => { if (v !== lit) { issues.push({ path, message: "Expected " + JSON.stringify(lit) + ", received " + JSON.stringify(v) }); return FAIL; } return v; }),
  enum: (values) => new Schema((v, path, issues) => { if (!values.includes(v)) { issues.push({ path, message: "Expected one of " + values.map((x) => JSON.stringify(x)).join(" | ") + ", received " + JSON.stringify(v) }); return FAIL; } return v; }),
  object: (shape) => new ObjectSchema(shape),
  array,
  tuple: (items) => new Schema((v, path, issues) => {
    if (!Array.isArray(v) || v.length !== items.length) { issues.push({ path, message: "Expected tuple of length " + items.length }); return FAIL; }
    return items.map((it, i) => it._run(v[i], [...path, i], issues));
  }),
  record: (valueSchema) => new Schema((v, path, issues) => {
    if (typeof v !== "object" || v === null || Array.isArray(v)) { issues.push({ path, message: "Expected object, received " + typeName(v) }); return FAIL; }
    const out = {};
    for (const k of Object.keys(v)) out[k] = valueSchema._run(v[k], [...path, k], issues);
    return out;
  }),
  union,
  intersection,
  instanceof: (cls) => new Schema((v, path, issues) => { if (!(v instanceof cls)) { issues.push({ path, message: "Expected instance of " + cls.name }); return FAIL; } return v; }),
  custom: (fn, message = "Invalid value") => new Schema((v, path, issues) => { if (!fn(v)) { issues.push({ path, message }); return FAIL; } return v; }),
  lazy: (get) => new Schema((v, path, issues) => get()._run(v, path, issues)),
};

module.exports = { s, ValidationError, Schema };
