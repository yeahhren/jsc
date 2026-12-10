let seed = 99991;
function rnd() {
  seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff;
  return seed / 0x80000000;
}

class NotFound extends Error {
  constructor(what) { super(what + " not found"); this.name = "NotFound"; this.status = 404; }
}

class FakeDb {
  constructor() {
    this.users = new Map();
    this.posts = new Map();
    this.queries = 0;
    for (let i = 0; i < 2000; i++) this.users.set(i, { id: i, name: "user" + i, followers: (i * 7919) % 500, banned: i % 97 === 0 });
    for (let i = 0; i < 20000; i++) this.posts.set(i, { id: i, author: (i * 31) % 2000, likes: (i * 13) % 1000, text: "post body " + i });
  }
  async getUser(id) {
    this.queries++;
    await null;
    const u = this.users.get(id);
    if (!u) throw new NotFound("user " + id);
    return u;
  }
  async getPosts(author, limit) {
    this.queries++;
    await Promise.resolve();
    const out = [];
    for (let i = author; i < 20000 && out.length < limit; i += 2000) out.push(this.posts.get(i));
    return out;
  }
  async countLikes(ids) {
    this.queries++;
    let s = 0;
    for (const id of ids) s += (await this.posts.get(id)).likes;
    return s;
  }
}

class DataLoader {
  constructor(batchFn) {
    this.batchFn = batchFn;
    this.cache = new Map();
    this.queue = [];
    this.batches = 0;
  }
  load(key) {
    let p = this.cache.get(key);
    if (p) return p;
    p = new Promise((resolve, reject) => {
      this.queue.push({ key, resolve, reject });
      if (this.queue.length === 1) queueMicrotask(() => this.dispatch());
    });
    this.cache.set(key, p);
    return p;
  }
  async dispatch() {
    const q = this.queue;
    this.queue = [];
    this.batches++;
    try {
      const values = await this.batchFn(q.map((e) => e.key));
      q.forEach((e, i) => (values[i] instanceof Error ? e.reject(values[i]) : e.resolve(values[i])));
    } catch (err) {
      for (const e of q) e.reject(err);
    }
  }
}

async function withRetry(fn, attempts) {
  let lastErr;
  for (let i = 0; i < attempts; i++) {
    try {
      return await fn(i);
    } catch (e) {
      lastErr = e;
      if (e instanceof NotFound) break;
    }
  }
  throw lastErr;
}

async function limitConcurrency(items, limit, fn) {
  const results = new Array(items.length);
  let next = 0;
  async function worker() {
    while (next < items.length) {
      const i = next++;
      results[i] = await fn(items[i], i);
    }
  }
  await Promise.all(Array.from({ length: limit }, worker));
  return results;
}

const compose = (...mws) => (ctx) => {
  let idx = -1;
  const dispatch = async (i) => {
    if (i <= idx) throw new Error("next() called twice");
    idx = i;
    const fn = mws[i];
    if (!fn) return;
    await fn(ctx, () => dispatch(i + 1));
  };
  return dispatch(0);
};

async function* paginate(db, ids, pageSize) {
  for (let i = 0; i < ids.length; i += pageSize) {
    const page = await Promise.all(ids.slice(i, i + pageSize).map((id) => db.getUser(id).catch(() => null)));
    yield page.filter(Boolean);
  }
}

async function main() {
  const db = new FakeDb();
  const loader = new DataLoader(async (ids) => {
    await null;
    return ids.map((id) => db.users.get(id) ?? new NotFound("user " + id));
  });
  const app = compose(
    async (ctx, next) => {
      const start = ctx.seq;
      try { await next(); } catch (e) { ctx.status = e.status ?? 500; ctx.body = { error: e.message }; }
      ctx.timing = ctx.seq - start;
    },
    async (ctx, next) => {
      ctx.user = await loader.load(ctx.req.userId);
      if (ctx.user.banned) { ctx.status = 403; return; }
      await next();
    },
    async (ctx, next) => {
      const posts = await db.getPosts(ctx.user.id, 5);
      const authors = await Promise.all(posts.map((p) => loader.load(p.author)));
      const likes = await withRetry((attempt) => (attempt === 0 && ctx.req.flaky ? Promise.reject(new Error("transient")) : db.countLikes(posts.map((p) => p.id))), 3);
      ctx.body = { user: ctx.user.name, posts: posts.length, authors: authors.map((a) => a.followers).reduce((a, b) => a + b, 0), likes };
      ctx.status = 200;
      await next();
    },
  );

  let checksum = 0;
  let statuses = {};
  const reqs = [];
  for (let i = 0; i < 12000; i++) reqs.push({ userId: (rnd() * 2100) | 0, flaky: rnd() < 0.1 });
  const results = await limitConcurrency(reqs, 64, async (req, i) => {
    const ctx = { req, seq: i, status: 0, body: null };
    await app(ctx);
    return ctx;
  });
  for (const ctx of results) {
    statuses[ctx.status] = (statuses[ctx.status] ?? 0) + 1;
    if (ctx.status === 200) checksum = (checksum + ctx.body.likes + ctx.body.authors + ctx.body.posts) | 0;
  }

  let paged = 0;
  const ids = Array.from({ length: 3000 }, (_, i) => (i * 17) % 2200);
  for await (const page of paginate(db, ids, 50)) paged += page.length;

  const settled = await Promise.allSettled(ids.slice(0, 500).map((id) => withRetry(() => db.getUser(id), 2)));
  const rejected = settled.filter((s) => s.status === "rejected").length;
  const raced = await Promise.race([new Promise((r) => setTimeout(() => r("timeout"), 50)), db.getUser(5).then((u) => u.name)]);
  const any = await Promise.any([db.getUser(99999), db.getUser(7)]).then((u) => u.id);

  let chain = Promise.resolve(0);
  for (let i = 0; i < 20000; i++) chain = chain.then((v) => v + (i & 3));
  const chained = await chain;

  return [checksum, JSON.stringify(statuses), paged, rejected, raced, any, chained, db.queries, loader.batches].join(",");
}

const t = Date.now();
let out;
for (let rep = 0; rep < 3; rep++) out = await main();
console.log("async_pipe", out, Date.now() - t);
