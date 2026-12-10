import { URL, URLSearchParams } from "node:url";
import querystring from "node:querystring";

let seed = 16180;
function rnd() {
  seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff;
  return seed / 0x80000000;
}

const CRLF = Buffer.from("\r\n\r\n");

function parseRequest(buf) {
  const end = buf.indexOf(CRLF);
  if (end < 0) return null;
  const head = buf.toString("latin1", 0, end);
  const lines = head.split("\r\n");
  const [method, target, version] = lines[0].split(" ");
  const headers = Object.create(null);
  const raw = [];
  for (let i = 1; i < lines.length; i++) {
    const l = lines[i];
    const c = l.indexOf(":");
    const k = l.slice(0, c).trim().toLowerCase();
    const v = l.slice(c + 1).trim();
    raw.push(k, v);
    if (k in headers) headers[k] += k === "cookie" ? "; " + v : ", " + v;
    else headers[k] = v;
  }
  const len = Number(headers["content-length"] ?? 0);
  const body = buf.subarray(end + 4, end + 4 + len);
  return { method, url: target, httpVersion: version, headers, rawHeaders: raw, body, consumed: end + 4 + len };
}

class Reply {
  constructor() {
    this.statusCode = 200;
    this.headers = { "content-type": "application/json; charset=utf-8" };
    this.payload = null;
    this.sent = false;
  }
  code(c) { this.statusCode = c; return this; }
  header(k, v) { this.headers[k.toLowerCase()] = v; return this; }
  send(p) { this.payload = p; this.sent = true; return this; }
  serialize() {
    const body = typeof this.payload === "string" ? this.payload : JSON.stringify(this.payload);
    const b = Buffer.from(body ?? "", "utf8");
    this.headers["content-length"] = String(b.length);
    let head = `HTTP/1.1 ${this.statusCode} ${STATUS[this.statusCode] ?? "Unknown"}\r\n`;
    for (const k in this.headers) head += k + ": " + this.headers[k] + "\r\n";
    return Buffer.concat([Buffer.from(head + "\r\n", "latin1"), b]);
  }
}
const STATUS = { 200: "OK", 201: "Created", 204: "No Content", 400: "Bad Request", 401: "Unauthorized", 404: "Not Found", 500: "Internal Server Error" };

class App {
  constructor() {
    this.routes = new Map();
    this.hooks = { onRequest: [], preHandler: [], onSend: [] };
    this.decorations = {};
  }
  addHook(name, fn) { this.hooks[name].push(fn); }
  decorate(k, v) { this.decorations[k] = v; }
  route(method, path, schema, handler) {
    const parts = path.split("/").filter(Boolean);
    const params = parts.map((p, i) => (p[0] === ":" ? [i, p.slice(1)] : null)).filter(Boolean);
    const key = method + " " + parts.length;
    if (!this.routes.has(key)) this.routes.set(key, []);
    this.routes.get(key).push({ parts, params, schema, handler });
  }
  match(method, pathname) {
    const segs = pathname.split("/").filter(Boolean);
    const list = this.routes.get(method + " " + segs.length);
    if (!list) return null;
    outer: for (const r of list) {
      for (let i = 0; i < segs.length; i++) if (r.parts[i][0] !== ":" && r.parts[i] !== segs[i]) continue outer;
      const params = {};
      for (const [i, k] of r.params) params[k] = decodeURIComponent(segs[i]);
      return { route: r, params };
    }
    return null;
  }
  async inject(buf) {
    const raw = parseRequest(buf);
    const url = new URL(raw.url, "http://" + (raw.headers.host ?? "localhost"));
    const req = { ...raw, query: Object.fromEntries(url.searchParams), pathname: url.pathname, params: {}, user: null, cookies: {} };
    const reply = new Reply();
    try {
      for (const h of this.hooks.onRequest) { await h(req, reply); if (reply.sent) return reply.serialize(); }
      const m = this.match(req.method, req.pathname);
      if (!m) return reply.code(404).send({ error: "Not Found", path: req.pathname }).serialize();
      req.params = m.params;
      const ct = req.headers["content-type"] ?? "";
      if (req.body.length) {
        if (ct.startsWith("application/json")) req.body = JSON.parse(req.body.toString("utf8"));
        else if (ct.startsWith("application/x-www-form-urlencoded")) req.body = querystring.parse(req.body.toString("utf8"));
      }
      const err = m.route.schema && validate(m.route.schema, req);
      if (err) return reply.code(400).send({ error: "Bad Request", message: err }).serialize();
      for (const h of this.hooks.preHandler) { await h(req, reply); if (reply.sent) return reply.serialize(); }
      const out = await m.route.handler.call(this.decorations, req, reply);
      if (!reply.sent) reply.send(out);
      for (const h of this.hooks.onSend) await h(req, reply);
    } catch (e) {
      reply.code(500).send({ error: e.message });
    }
    return reply.serialize();
  }
}

function validate(schema, req) {
  for (const [where, fields] of Object.entries(schema)) {
    const src = req[where];
    for (const [k, type] of Object.entries(fields)) {
      const v = src?.[k];
      if (v === undefined) return `${where}.${k} is required`;
      if (type === "int" && !/^-?\d+$/.test(String(v))) return `${where}.${k} must be integer`;
      if (type === "string" && typeof v !== "string") return `${where}.${k} must be string`;
    }
  }
  return null;
}

const app = new App();
const db = new Map();
for (let i = 0; i < 500; i++) db.set(String(i), { id: i, name: "item " + i, price: (i * 37) % 1000, tags: i % 3 ? ["x"] : ["x", "y"] });
app.decorate("db", db);
app.addHook("onRequest", async (req) => {
  const c = req.headers.cookie;
  if (c) for (const part of c.split(";")) { const [k, v] = part.trim().split("="); req.cookies[k] = decodeURIComponent(v ?? ""); }
});
app.addHook("preHandler", async (req, reply) => {
  const auth = req.headers.authorization;
  if (req.method !== "GET" && !(auth && auth.startsWith("Bearer "))) reply.code(401).send({ error: "Unauthorized" });
  else if (auth) req.user = { token: auth.slice(7), id: Buffer.from(auth.slice(7), "base64").toString().split(":")[0] };
});
app.addHook("onSend", async (req, reply) => { reply.header("X-Request-Id", req.headers["x-request-id"] ?? "none"); reply.header("Vary", "Accept-Encoding"); });
app.route("GET", "/items", { query: { limit: "int" } }, async function (req) {
  const limit = Math.min(Number(req.query.limit), 50);
  const offset = Number(req.query.offset ?? 0);
  const out = [];
  for (let i = offset; i < offset + limit && i < 500; i++) out.push(this.db.get(String(i)));
  return { total: this.db.size, items: out, sort: req.query.sort ?? "id" };
});
app.route("GET", "/items/:id", { params: { id: "int" } }, async function (req, reply) {
  const it = this.db.get(req.params.id);
  if (!it) return reply.code(404).send({ error: "no item" });
  return { ...it, viewer: req.cookies.session ?? null };
});
app.route("POST", "/items", { body: { name: "string" } }, async function (req, reply) {
  const id = String(this.db.size);
  const item = { id: +id, name: req.body.name, price: Number(req.body.price ?? 0), tags: [].concat(req.body.tags ?? []), owner: req.user.id };
  this.db.set(id, item);
  reply.code(201).header("Location", "/items/" + id);
  return item;
});
app.route("PATCH", "/items/:id", { params: { id: "int" } }, async function (req) {
  const it = this.db.get(req.params.id);
  if (!it) throw new Error("missing " + req.params.id);
  Object.assign(it, req.body);
  return it;
});
app.route("GET", "/search", null, async function (req) {
  const sp = new URLSearchParams(req.query);
  const q = (sp.get("q") ?? "").toLowerCase();
  let n = 0;
  for (const v of this.db.values()) if (v.name.includes(q)) n++;
  return { q, n };
});

function build(method, path, headers, body) {
  let s = `${method} ${path} HTTP/1.1\r\nHost: api.local\r\nUser-Agent: bench/1.0\r\nAccept: application/json\r\nAccept-Encoding: gzip, deflate, br\r\n`;
  for (const k in headers) s += `${k}: ${headers[k]}\r\n`;
  const b = body == null ? Buffer.alloc(0) : Buffer.from(body);
  if (b.length) s += `Content-Length: ${b.length}\r\n`;
  return Buffer.concat([Buffer.from(s + "\r\n", "latin1"), b]);
}

const token = Buffer.from("user42:secret").toString("base64");
const reqs = [];
for (let i = 0; i < 3000; i++) {
  const r = rnd();
  const hdr = { "X-Request-Id": "req-" + i, Cookie: rnd() < 0.5 ? `session=s%20${i}; theme=dark` : "theme=light" };
  if (r < 0.35) reqs.push(build("GET", `/items?limit=${(rnd() * 60) | 0}&offset=${(rnd() * 480) | 0}&sort=price`, hdr));
  else if (r < 0.6) reqs.push(build("GET", `/items/${(rnd() * 520) | 0}`, hdr));
  else if (r < 0.7) reqs.push(build("POST", "/items", { ...hdr, Authorization: "Bearer " + token, "Content-Type": "application/json" }, JSON.stringify({ name: "new é " + i, price: i, tags: ["a"] })));
  else if (r < 0.75) reqs.push(build("POST", "/items", { ...hdr, Authorization: "Bearer " + token, "Content-Type": "application/x-www-form-urlencoded" }, `name=form+item+${i}&price=${i}&tags=a&tags=b`));
  else if (r < 0.8) reqs.push(build("POST", "/items", { ...hdr, "Content-Type": "application/json" }, "{}"));
  else if (r < 0.88) reqs.push(build("PATCH", `/items/${(rnd() * 600) | 0}`, { ...hdr, Authorization: "Bearer " + token, "Content-Type": "application/json" }, JSON.stringify({ price: i })));
  else if (r < 0.95) reqs.push(build("GET", `/search?q=item+${(rnd() * 50) | 0}`, hdr));
  else reqs.push(build("GET", `/nope/${i}?x=1`, hdr));
}

const t = Date.now();
let h = 2166136261;
let bytes = 0;
const codes = {};
for (let rep = 0; rep < 12; rep++) {
  db.clear();
  for (let i = 0; i < 500; i++) db.set(String(i), { id: i, name: "item " + i, price: (i * 37) % 1000, tags: i % 3 ? ["x"] : ["x", "y"] });
  for (const r of reqs) {
    const res = await app.inject(r);
    bytes += res.length;
    const code = res.toString("latin1", 9, 12);
    codes[code] = (codes[code] ?? 0) + 1;
    if (rep === 0) for (let i = 0; i < res.length; i++) h = Math.imul(h ^ res[i], 16777619);
  }
}
console.log("http_sim", h >>> 0, JSON.stringify(codes), bytes, Date.now() - t);
