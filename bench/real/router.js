let seed = 99;
function rnd() {
  seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff;
  return seed / 0x80000000;
}

class Node {
  constructor(segment) {
    this.segment = segment;
    this.static = new Map();
    this.param = null;
    this.paramName = null;
    this.wildcard = null;
    this.handlers = null;
  }
}

class RadixRouter {
  constructor() {
    this.root = new Node("");
    this.count = 0;
  }
  on(method, path, handler) {
    let node = this.root;
    const parts = path.split("/").filter(Boolean);
    for (const part of parts) {
      if (part[0] === ":") {
        if (!node.param) { node.param = new Node(part); node.paramName = part.slice(1); }
        node = node.param;
      } else if (part === "*") {
        if (!node.wildcard) node.wildcard = new Node("*");
        node = node.wildcard;
        break;
      } else {
        let next = node.static.get(part);
        if (!next) { next = new Node(part); node.static.set(part, next); }
        node = next;
      }
    }
    if (!node.handlers) node.handlers = Object.create(null);
    node.handlers[method] = handler;
    this.count++;
  }
  find(method, url) {
    const q = url.indexOf("?");
    const path = q < 0 ? url : url.slice(0, q);
    const params = {};
    const parts = path.split("/");
    const node = this.walk(this.root, parts, 1, params);
    if (!node) return null;
    const handler = node.handlers[method];
    if (!handler) return null;
    return { handler, params, query: q < 0 ? null : parseQuery(url.slice(q + 1)) };
  }
  walk(node, parts, i, params) {
    while (i < parts.length && parts[i] === "") i++;
    if (i === parts.length) return node.handlers ? node : null;
    const seg = parts[i];
    const st = node.static.get(seg);
    if (st) {
      const r = this.walk(st, parts, i + 1, params);
      if (r) return r;
    }
    if (node.param) {
      const r = this.walk(node.param, parts, i + 1, params);
      if (r) { params[node.paramName] = decodeURIComponent(seg); return r; }
    }
    if (node.wildcard && node.wildcard.handlers) {
      params["*"] = parts.slice(i).join("/");
      return node.wildcard;
    }
    return null;
  }
}

class RegexRouter {
  constructor() { this.routes = []; }
  on(method, path, handler) {
    const keys = [];
    const src = path.replace(/\/:(\w+)/g, (_, k) => { keys.push(k); return "/([^/]+)"; }).replace(/\/\*$/, () => { keys.push("*"); return "/(.*)"; });
    this.routes.push({ method, re: new RegExp("^" + src + "/?$"), keys, handler });
  }
  find(method, url) {
    const q = url.indexOf("?");
    const path = q < 0 ? url : url.slice(0, q);
    for (const r of this.routes) {
      if (r.method !== method) continue;
      const m = r.re.exec(path);
      if (m) {
        const params = {};
        for (let i = 0; i < r.keys.length; i++) params[r.keys[i]] = decodeURIComponent(m[i + 1]);
        return { handler: r.handler, params, query: q < 0 ? null : parseQuery(url.slice(q + 1)) };
      }
    }
    return null;
  }
}

function parseQuery(s) {
  const out = {};
  for (const pair of s.split("&")) {
    if (!pair) continue;
    const eq = pair.indexOf("=");
    const k = decodeURIComponent(eq < 0 ? pair : pair.slice(0, eq));
    const v = eq < 0 ? "" : decodeURIComponent(pair.slice(eq + 1).replace(/\+/g, " "));
    if (k in out) out[k] = [].concat(out[k], v);
    else out[k] = v;
  }
  return out;
}

const RESOURCES = ["users", "guilds", "channels", "messages", "roles", "emojis", "webhooks", "invites", "stickers", "threads", "members", "bans", "audit-logs", "integrations", "templates", "events", "stages", "voice", "applications", "commands"];
const METHODS = ["GET", "POST", "PATCH", "DELETE", "PUT"];
const patterns = [];
for (let v = 1; v <= 10; v++) {
  for (const a of RESOURCES) {
    patterns.push(["GET", `/api/v${v}/${a}`]);
    patterns.push(["POST", `/api/v${v}/${a}`]);
    patterns.push(["GET", `/api/v${v}/${a}/:${a}Id`]);
    patterns.push(["PATCH", `/api/v${v}/${a}/:${a}Id`]);
    patterns.push(["DELETE", `/api/v${v}/${a}/:${a}Id`]);
    for (let k = 0; k < 3; k++) {
      const b = RESOURCES[(RESOURCES.indexOf(a) + k * 7 + 1) % RESOURCES.length];
      patterns.push(["GET", `/api/v${v}/${a}/:${a}Id/${b}`]);
      patterns.push(["PUT", `/api/v${v}/${a}/:${a}Id/${b}/:${b}Id`]);
    }
  }
  patterns.push(["GET", `/static/v${v}/*`]);
}

const radix = new RadixRouter();
const regex = new RegexRouter();
let hid = 0;
for (const [m, p] of patterns) {
  const id = hid++;
  const handler = (req) => id * 7 + Object.keys(req.params).length;
  radix.on(m, p, handler);
  regex.on(m, p, handler);
}

const urls = [];
for (let i = 0; i < 4000; i++) {
  const [m, p] = patterns[(rnd() * patterns.length) | 0];
  let url = p.replace(/:(\w+)/g, () => String((rnd() * 1e9) | 0)).replace("*", "css/app.min.css");
  if (rnd() < 0.3) url += "?limit=" + ((rnd() * 100) | 0) + "&after=" + ((rnd() * 1e6) | 0) + "&q=hello+world%21&tag=a&tag=b";
  if (rnd() < 0.05) url = url.replace("/api/", "/apx/");
  urls.push([rnd() < 0.9 ? m : METHODS[(rnd() * 5) | 0], url]);
}

const t = Date.now();
let sum = 0;
let miss = 0;
for (let rep = 0; rep < 60; rep++) {
  for (const [m, u] of urls) {
    const r = radix.find(m, u);
    if (!r) { miss++; continue; }
    sum = (sum + r.handler(r) + (r.query ? Object.keys(r.query).length : 0)) | 0;
  }
}
const t1 = Date.now();
let sum2 = 0;
for (let rep = 0; rep < 3; rep++) {
  for (const [m, u] of urls) {
    const r = regex.find(m, u);
    if (r) sum2 = (sum2 + r.handler(r) + (r.query ? Object.keys(r.query).length : 0)) | 0;
  }
}
console.log("router", radix.count, sum, miss, sum2, Date.now() - t);
