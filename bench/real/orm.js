let seed = 1234;
function rnd() {
  seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff;
  return seed / 0x80000000;
}

class Expr {
  toSQL(ctx) { throw new Error("abstract"); }
  evaluate(row) { throw new Error("abstract"); }
}
class Col extends Expr {
  constructor(name) { super(); this.name = name; }
  toSQL() { return '"' + this.name + '"'; }
  evaluate(row) { return row[this.name]; }
}
class Param extends Expr {
  constructor(value) { super(); this.value = value; }
  toSQL(ctx) { ctx.params.push(this.value); return "$" + ctx.params.length; }
  evaluate() { return this.value; }
}
class BinOp extends Expr {
  static OPS = {
    "=": (a, b) => a === b,
    "!=": (a, b) => a !== b,
    "<": (a, b) => a < b,
    "<=": (a, b) => a <= b,
    ">": (a, b) => a > b,
    ">=": (a, b) => a >= b,
    AND: (a, b) => a && b,
    OR: (a, b) => a || b,
    LIKE: (a, b) => typeof a === "string" && new RegExp("^" + b.replace(/%/g, ".*").replace(/_/g, ".") + "$").test(a),
  };
  constructor(op, left, right) { super(); this.op = op; this.left = left; this.right = right; this.fn = BinOp.OPS[op]; }
  toSQL(ctx) { return "(" + this.left.toSQL(ctx) + " " + this.op + " " + this.right.toSQL(ctx) + ")"; }
  evaluate(row) { return this.fn(this.left.evaluate(row), this.right.evaluate(row)); }
}
class In extends Expr {
  constructor(col, values) { super(); this.col = col; this.values = new Set(values); this.list = values; }
  toSQL(ctx) { return this.col.toSQL(ctx) + " IN (" + this.list.map((v) => new Param(v).toSQL(ctx)).join(", ") + ")"; }
  evaluate(row) { return this.values.has(this.col.evaluate(row)); }
}
class IsNull extends Expr {
  constructor(col, negate) { super(); this.col = col; this.negate = negate; }
  toSQL(ctx) { return this.col.toSQL(ctx) + (this.negate ? " IS NOT NULL" : " IS NULL"); }
  evaluate(row) { return (this.col.evaluate(row) == null) !== this.negate; }
}

function toExpr(v) { return v instanceof Expr ? v : new Param(v); }

class QueryBuilder {
  #model;
  #wheres = [];
  #orders = [];
  #limit = null;
  #offset = 0;
  #includes = [];
  #select = null;
  constructor(model) { this.#model = model; }
  clone() {
    const q = new QueryBuilder(this.#model);
    q.#wheres = [...this.#wheres];
    q.#orders = [...this.#orders];
    q.#limit = this.#limit;
    q.#offset = this.#offset;
    q.#includes = [...this.#includes];
    q.#select = this.#select;
    return q;
  }
  where(col, op, value) {
    const q = this.clone();
    if (typeof col === "object" && !(col instanceof Expr)) {
      for (const [k, v] of Object.entries(col)) q.#wheres.push(v === null ? new IsNull(new Col(k), false) : Array.isArray(v) ? new In(new Col(k), v) : new BinOp("=", new Col(k), toExpr(v)));
      return q;
    }
    if (value === undefined) { value = op; op = "="; }
    q.#wheres.push(new BinOp(op, new Col(col), toExpr(value)));
    return q;
  }
  orWhere(a, b) {
    const q = this.clone();
    q.#wheres.push(new BinOp("OR", a, b));
    return q;
  }
  whereNotNull(col) { const q = this.clone(); q.#wheres.push(new IsNull(new Col(col), true)); return q; }
  orderBy(col, dir = "asc") { const q = this.clone(); q.#orders.push([col, dir === "desc" ? -1 : 1]); return q; }
  limit(n) { const q = this.clone(); q.#limit = n; return q; }
  offset(n) { const q = this.clone(); q.#offset = n; return q; }
  select(...cols) { const q = this.clone(); q.#select = cols; return q; }
  include(rel) { const q = this.clone(); q.#includes.push(rel); return q; }
  toSQL() {
    const ctx = { params: [] };
    const m = this.#model;
    let sql = "SELECT " + (this.#select ? this.#select.map((c) => '"' + c + '"').join(", ") : "*") + ' FROM "' + m.table + '"';
    if (this.#wheres.length) sql += " WHERE " + this.#wheres.map((w) => w.toSQL(ctx)).join(" AND ");
    if (this.#orders.length) sql += " ORDER BY " + this.#orders.map(([c, d]) => '"' + c + '" ' + (d < 0 ? "DESC" : "ASC")).join(", ");
    if (this.#limit != null) sql += " LIMIT " + this.#limit;
    if (this.#offset) sql += " OFFSET " + this.#offset;
    return { sql, params: ctx.params };
  }
  all() {
    const m = this.#model;
    let rows = m.db.scan(m.table).filter((r) => this.#wheres.every((w) => w.evaluate(r)));
    if (this.#orders.length) {
      const orders = this.#orders;
      rows.sort((a, b) => {
        for (const [c, d] of orders) {
          if (a[c] < b[c]) return -d;
          if (a[c] > b[c]) return d;
        }
        return 0;
      });
    }
    if (this.#offset || this.#limit != null) rows = rows.slice(this.#offset, this.#limit != null ? this.#offset + this.#limit : undefined);
    if (this.#select) rows = rows.map((r) => Object.fromEntries(this.#select.map((c) => [c, r[c]])));
    const models = rows.map((r) => m.hydrate(r));
    for (const rel of this.#includes) m.relations[rel].load(models);
    return models;
  }
  first() { return this.limit(1).all()[0] ?? null; }
  count() { return this.all().length; }
}

class Database {
  constructor() { this.tables = new Map(); this.seq = new Map(); this.log = []; }
  scan(t) { return this.tables.get(t) ?? []; }
  insert(t, row) {
    if (!this.tables.has(t)) { this.tables.set(t, []); this.seq.set(t, 0); }
    const id = this.seq.get(t) + 1;
    this.seq.set(t, id);
    const r = { id, ...row };
    this.tables.get(t).push(r);
    return r;
  }
}

class Model {
  static db = null;
  static table = "";
  static relations = {};
  #dirty = new Set();
  constructor(attrs) {
    this.attributes = { ...attrs };
    this.related = {};
  }
  static query() { return new QueryBuilder(this); }
  static where(...a) { return this.query().where(...a); }
  static find(id) { return this.query().where("id", id).first(); }
  static hydrate(row) { return new this(row); }
  static create(attrs) { return this.hydrate(this.db.insert(this.table, attrs)); }
  get id() { return this.attributes.id; }
  get(k) { return this.attributes[k]; }
  set(k, v) { if (this.attributes[k] !== v) { this.attributes[k] = v; this.#dirty.add(k); } return this; }
  get isDirty() { return this.#dirty.size > 0; }
  save() {
    const rows = this.constructor.db.scan(this.constructor.table);
    const row = rows.find((r) => r.id === this.id);
    for (const k of this.#dirty) row[k] = this.attributes[k];
    const n = this.#dirty.size;
    this.#dirty.clear();
    return n;
  }
  toJSON() {
    const out = { ...this.attributes };
    for (const [k, v] of Object.entries(this.related)) out[k] = Array.isArray(v) ? v.map((x) => x.toJSON()) : v?.toJSON() ?? null;
    return out;
  }
}

class HasMany {
  constructor(name, target, fk) { this.name = name; this.target = target; this.fk = fk; }
  load(models) {
    const ids = models.map((m) => m.id);
    const children = this.target().where({ [this.fk]: ids }).all();
    const by = new Map();
    for (const c of children) {
      const k = c.get(this.fk);
      let arr = by.get(k);
      if (!arr) by.set(k, (arr = []));
      arr.push(c);
    }
    for (const m of models) m.related[this.name] = by.get(m.id) ?? [];
  }
}
class BelongsTo {
  constructor(name, target, fk) { this.name = name; this.target = target; this.fk = fk; }
  load(models) {
    const ids = [...new Set(models.map((m) => m.get(this.fk)).filter((x) => x != null))];
    const parents = new Map(this.target().where({ id: ids }).all().map((p) => [p.id, p]));
    for (const m of models) m.related[this.name] = parents.get(m.get(this.fk)) ?? null;
  }
}

class User extends Model {
  static table = "users";
  static relations = { posts: new HasMany("posts", () => Post, "userId") };
  get name() { return this.get("name"); }
  get isAdmin() { return this.get("role") === "admin"; }
}
class Post extends Model {
  static table = "posts";
  static relations = { author: new BelongsTo("author", () => User, "userId"), comments: new HasMany("comments", () => Comment, "postId") };
  get title() { return this.get("title"); }
  get score() { return this.get("votes") * 2 + (this.related.comments?.length ?? 0); }
}
class Comment extends Model {
  static table = "comments";
  static relations = { post: new BelongsTo("post", () => Post, "postId") };
}

const db = new Database();
Model.db = db;
const ROLES = ["admin", "member", "member", "guest"];
for (let i = 0; i < 300; i++) User.create({ name: "user_" + i, email: `u${i}@x.io`, role: ROLES[i % 4], deletedAt: i % 23 === 0 ? 1 : null, age: 18 + (i % 50) });
for (let i = 0; i < 3000; i++) Post.create({ userId: 1 + ((rnd() * 300) | 0), title: "Post " + i + (i % 5 === 0 ? " about overture" : ""), votes: (rnd() * 100) | 0, published: rnd() < 0.8 });
for (let i = 0; i < 6000; i++) Comment.create({ postId: 1 + ((rnd() * 3000) | 0), body: "c" + i, spam: rnd() < 0.05 });

const t = Date.now();
let h = 2166136261;
function mix(s) { for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 16777619); }
let total = 0;
for (let rep = 0; rep < 160; rep++) {
  const admins = User.where({ role: "admin", deletedAt: null }).orderBy("age", "desc").include("posts").all();
  total += admins.reduce((a, u) => a + u.related.posts.length, 0);
  const q = Post.query().where("published", true).where("votes", ">=", 50 + (rep % 10)).orderBy("votes", "desc").orderBy("id").limit(20).offset(rep % 5).include("author").include("comments");
  const top = q.all();
  if (rep < 2) { const { sql, params } = q.toSQL(); mix(sql + JSON.stringify(params)); }
  for (const p of top) total += p.score + (p.related.author?.isAdmin ? 1 : 0);
  const liked = Post.where("title", "LIKE", "%overture").whereNotNull("userId").select("id", "title").all();
  total += liked.length;
  const u = User.find(1 + (rep * 7) % 300);
  u.set("age", u.get("age") + 1).set("name", u.name);
  total += u.isDirty ? u.save() : 0;
  if (rep === 0) mix(JSON.stringify(top.slice(0, 3)));
  const cnt = Comment.where("spam", false).where("postId", "<", 100 + rep).count();
  total += cnt;
}
console.log("orm", h >>> 0, total, Date.now() - t);
