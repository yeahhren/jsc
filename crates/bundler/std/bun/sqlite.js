"use strict";
const H = __host;
const op = {
  open: H.op("sqlite.open"), close: H.op("sqlite.close"), exec: H.op("sqlite.exec"), run: H.op("sqlite.run"),
  query: H.op("sqlite.query"), info: H.op("sqlite.info"), serialize: H.op("sqlite.serialize"), version: H.op("sqlite.version"),
};

const constants = {
  SQLITE_OPEN_READONLY: 1, SQLITE_OPEN_READWRITE: 2, SQLITE_OPEN_CREATE: 4, SQLITE_OPEN_FULLMUTEX: 0x10000,
  SQLITE_OPEN_URI: 0x40, SQLITE_OPEN_SHAREDCACHE: 0x20000, SQLITE_OPEN_PRIVATECACHE: 0x40000, SQLITE_OPEN_NOFOLLOW: 0x1000000,
  SQLITE_FCNTL_PERSIST_WAL: 10,
};

class SQLiteError extends Error {
  constructor(message, code, errno) {
    super(message);
    this.name = "SQLiteError";
    this.code = code;
    this.errno = errno;
  }
}

const wrap = (fn) => (...a) => {
  try { return fn(...a); } catch (e) {
    if (e && e.syscall === "sqlite") throw new SQLiteError(e.message, e.code, e.errno);
    throw e;
  }
};

const norm = (v) => {
  if (v === null || v === undefined) return undefined;
  if (typeof v === "boolean") return v ? 1 : 0;
  if (typeof v === "bigint") return Number(v);
  if (v instanceof Date) return v.getTime();
  if (ArrayBuffer.isView(v)) return Buffer.from(v.buffer, v.byteOffset, v.byteLength);
  if (v instanceof ArrayBuffer) return Buffer.from(v);
  return v;
};

const bindArgs = (args) => {
  let values = [], names;
  if (args.length === 1 && args[0] !== null && typeof args[0] === "object" && !ArrayBuffer.isView(args[0]) && !(args[0] instanceof ArrayBuffer) && !(args[0] instanceof Date)) {
    const a = args[0];
    if (Array.isArray(a)) values = a.map(norm);
    else {
      names = Object.keys(a);
      values = names.map((k) => norm(a[k]));
      names = names.map((k) => k.replace(/^[$:@]/, ""));
    }
  } else values = args.map(norm);
  return [values, names];
};

const row = (cols, vals) => {
  const o = {};
  for (let i = 0; i < cols.length; i++) o[cols[i]] = vals[i] === undefined ? null : vals[i];
  return o;
};

class Statement {
  constructor(db, sql) {
    this._db = db;
    this._sql = sql;
    this._cls = null;
    this._finalized = false;
    const [cols, count, ro] = wrap(op.info)(db._h, sql);
    this.columnNames = cols;
    this.paramsCount = count;
    this.native = this;
    this._ro = ro;
  }
  get columnTypes() { return this.columnNames.map(() => "null"); }
  get declaredTypes() { return this.columnNames.map(() => null); }
  as(Class) { this._cls = Class; return this; }
  _shape(cols, vals) {
    const o = row(cols, vals);
    if (!this._cls) return o;
    const inst = Object.create(this._cls.prototype);
    return Object.assign(inst, o);
  }
  _go(args, limit) {
    if (this._finalized) throw new Error("Statement has finalized");
    this._db._check();
    const [vals, names] = bindArgs(args);
    return wrap(op.query)(this._db._h, this._sql, vals, names, limit);
  }
  all(...args) { const [cols, rows] = this._go(args); return rows.map((r) => this._shape(cols, r)); }
  get(...args) { const [cols, rows] = this._go(args, 1); return rows.length ? this._shape(cols, rows[0]) : null; }
  values(...args) { const [, rows] = this._go(args); return rows.map((r) => r.map((v) => (v === undefined ? null : v))); }
  *iterate(...args) { for (const r of this.all(...args)) yield r; }
  [Symbol.iterator]() { return this.iterate(); }
  run(...args) {
    if (this._finalized) throw new Error("Statement has finalized");
    this._db._check();
    const [vals, names] = bindArgs(args);
    const [changes, id] = wrap(op.run)(this._db._h, this._sql, vals, names);
    return { changes, lastInsertRowid: id };
  }
  finalize() { this._finalized = true; }
  toString() { return this._sql; }
  get expandedSQL() { return this._sql; }
  get sql() { return this._sql; }
}

class Database {
  constructor(filename = ":memory:", options) {
    let mode = 6;
    if (typeof options === "number") mode = options;
    else if (options) {
      if (options.readonly) mode = 1;
      else if (options.create === false) mode = 2;
      else if (options.readwrite === false) mode = 6;
    }
    this.filename = String(filename);
    this._h = wrap(op.open)(this.filename, mode);
    this._cache = new Map();
    this._closed = false;
    this._tx = 0;
    this.inTransaction = false;
    this._strict = !!(options && options.strict);
  }
  _check() { if (this._closed) throw new Error("Cannot use a closed database"); }
  get handle() { return this._h; }
  query(sql) {
    this._check();
    let s = this._cache.get(sql);
    if (!s) { s = new Statement(this, sql); this._cache.set(sql, s); }
    return s;
  }
  prepare(sql, ...params) {
    this._check();
    const s = new Statement(this, sql);
    return s;
  }
  exec(sql, ...params) {
    this._check();
    if (params.length) return this.run(sql, ...params);
    wrap(op.exec)(this._h, sql);
  }
  run(sql, ...params) {
    this._check();
    const [vals, names] = bindArgs(params);
    if (!vals.length && /;\s*\S/.test(sql.trim())) { wrap(op.exec)(this._h, sql); return { changes: 0, lastInsertRowid: 0 }; }
    const [changes, id] = wrap(op.run)(this._h, sql, vals, names);
    return { changes, lastInsertRowid: id };
  }
  transaction(fn) {
    const make = (begin) => {
      const t = (...args) => {
        const nested = this._tx > 0;
        const sp = "ov_sp_" + this._tx;
        this._tx++;
        wrap(op.exec)(this._h, nested ? "SAVEPOINT " + sp : begin);
        try {
          const r = fn.apply(this, args);
          wrap(op.exec)(this._h, nested ? "RELEASE " + sp : "COMMIT");
          return r;
        } catch (e) {
          try { wrap(op.exec)(this._h, nested ? "ROLLBACK TO " + sp : "ROLLBACK"); } catch {}
          throw e;
        } finally { this._tx--; }
      };
      return t;
    };
    const t = make("BEGIN");
    t.deferred = make("BEGIN DEFERRED");
    t.immediate = make("BEGIN IMMEDIATE");
    t.exclusive = make("BEGIN EXCLUSIVE");
    return t;
  }
  serialize() { this._check(); return wrap(op.serialize)(this._h); }
  loadExtension() { throw new Error("loadExtension is not supported"); }
  fileControl() {}
  close(throwOnError) {
    if (this._closed) return;
    this._closed = true;
    this._cache.clear();
    op.close(this._h);
  }
  [Symbol.dispose]() { this.close(); }
  static open(filename, options) { return new Database(filename, options); }
  static setCustomSQLite() {}
  static deserialize() { throw new Error("Database.deserialize is not supported"); }
}

module.exports = { Database, Statement, SQLiteError, constants, default: Database, version: () => op.version() };
module.exports.sqlite3_version = () => op.version();
