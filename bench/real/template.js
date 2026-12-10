let seed = 42;
function rnd() {
  seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff;
  return seed / 0x80000000;
}
function fnv(h, s) {
  for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 16777619);
  return h >>> 0;
}

const ESC_RE = /[&<>"']/;
const ESC_MAP = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" };
function escape(v) {
  const s = v == null ? "" : String(v);
  if (!ESC_RE.test(s)) return s;
  let out = "";
  let last = 0;
  for (let i = 0; i < s.length; i++) {
    const e = ESC_MAP[s[i]];
    if (e !== undefined) {
      out += s.slice(last, i) + e;
      last = i + 1;
    }
  }
  return out + s.slice(last);
}

function lookup(ctx, path) {
  for (let c = ctx; c; c = c.parent) {
    let v = c.data;
    let ok = true;
    for (let i = 0; i < path.length; i++) {
      if (v != null && typeof v === "object" && path[i] in v) v = v[path[i]];
      else { ok = false; break; }
    }
    if (ok) return v;
    if (path[0] === ".") return c.data;
  }
  return undefined;
}

function tokenize(src) {
  const toks = [];
  const re = /\{\{(\{?)\s*([#^\/>!]?)\s*([\w.|\s]+?)\s*\}?\}\}/g;
  let last = 0;
  let m;
  while ((m = re.exec(src)) !== null) {
    if (m.index > last) toks.push({ t: "text", v: src.slice(last, m.index) });
    const kind = m[1] ? "raw" : m[2] || "var";
    toks.push({ t: kind, v: m[3] });
    last = re.lastIndex;
  }
  if (last < src.length) toks.push({ t: "text", v: src.slice(last) });
  return toks;
}

function parse(toks) {
  const root = [];
  const stack = [root];
  const open = [];
  for (const tok of toks) {
    const top = stack[stack.length - 1];
    if (tok.t === "#" || tok.t === "^") {
      const node = { t: tok.t, name: tok.v, kids: [] };
      top.push(node);
      stack.push(node.kids);
      open.push(tok.v);
    } else if (tok.t === "/") {
      if (open.pop() !== tok.v) throw new Error("unbalanced " + tok.v);
      stack.pop();
    } else if (tok.t !== "!") {
      top.push(tok);
    }
  }
  return root;
}

const FILTERS = {
  upper: (s) => String(s).toUpperCase(),
  money: (n) => "$" + (n / 100).toFixed(2),
  date: (ms) => new Date(ms).toISOString().slice(0, 10),
  trunc: (s) => (s.length > 40 ? s.slice(0, 37) + "..." : s),
};

function compileNodes(nodes, partials) {
  const parts = nodes.map((n) => compileNode(n, partials));
  return (ctx, out) => {
    for (let i = 0; i < parts.length; i++) parts[i](ctx, out);
  };
}

function compileNode(n, partials) {
  if (n.t === "text") {
    const s = n.v;
    return (ctx, out) => { out.push(s); };
  }
  if (n.t === "var" || n.t === "raw") {
    const [expr, ...filters] = n.v.split("|").map((x) => x.trim());
    const path = expr === "." ? ["."] : expr.split(".");
    const fns = filters.map((f) => FILTERS[f]);
    const raw = n.t === "raw";
    return (ctx, out) => {
      let v = lookup(ctx, path);
      for (let i = 0; i < fns.length; i++) v = fns[i](v);
      out.push(raw ? String(v ?? "") : escape(v));
    };
  }
  if (n.t === ">") {
    const name = n.v;
    return (ctx, out) => partials[name](ctx, out);
  }
  const path = n.name.split(".");
  const body = compileNodes(n.kids, partials);
  if (n.t === "^") {
    return (ctx, out) => {
      const v = lookup(ctx, path);
      if (!v || (Array.isArray(v) && v.length === 0)) body(ctx, out);
    };
  }
  return (ctx, out) => {
    const v = lookup(ctx, path);
    if (Array.isArray(v)) {
      for (let i = 0; i < v.length; i++) body({ data: v[i], parent: ctx, index: i }, out);
    } else if (v && typeof v === "object") {
      body({ data: v, parent: ctx }, out);
    } else if (v) {
      body(ctx, out);
    }
  };
}

function compile(src, partials) {
  return compileNodes(parse(tokenize(src)), partials);
}

const partials = {};
const PARTIAL_SRC = {
  header: `<header><h1>{{site.title|upper}}</h1><nav>{{#site.nav}}<a href="{{href}}">{{label}}</a>{{/site.nav}}</nav>{{#user}}<span class="u">Hi {{name}}</span>{{/user}}{{^user}}<a href="/login">Sign in</a>{{/user}}</header>`,
  product: `<article class="p{{#featured}} featured{{/featured}}"><h2>{{name|trunc}}</h2><p class="price">{{price|money}}</p>{{#tags}}<span class="tag">{{.}}</span>{{/tags}}<p>{{{description}}}</p><ul>{{#reviews}}<li>{{author}} ({{stars}}/5): {{text}} <time>{{at|date}}</time></li>{{/reviews}}{{^reviews}}<li>No reviews</li>{{/reviews}}</ul></article>`,
  footer: `<footer>{{site.title}} &copy; {{site.year}} {{#site.links}}<a href="{{.}}">{{.}}</a>{{/site.links}}</footer>`,
};
for (const k in PARTIAL_SRC) partials[k] = compile(PARTIAL_SRC[k], partials);
const page = compile(`<!doctype html><html><head><title>{{title}} - {{site.title}}</title></head><body>{{>header}}<main><h1>{{title}}</h1>{{#products}}{{>product}}{{/products}}</main>{{>footer}}</body></html>`, partials);

const NAMES = ["Widget", "Gadget", "Doohickey", "Sprocket", "Gizmo", "Thingamajig", "Contraption", "Apparatus"];
const ADJ = ["Super", "Ultra", "Mega", "Tiny", "Smart", "Quantum", "Rustic", "<Deluxe>", "O'Brien's"];
const site = {
  title: "Overture Store",
  year: 2026,
  nav: [{ href: "/", label: "Home" }, { href: "/shop", label: "Shop" }, { href: "/about", label: "About & Contact" }],
  links: ["/privacy", "/terms", "/careers"],
};
const pages = [];
for (let p = 0; p < 60; p++) {
  const products = [];
  const count = 10 + ((rnd() * 20) | 0);
  for (let i = 0; i < count; i++) {
    const reviews = [];
    const rc = (rnd() * 4) | 0;
    for (let r = 0; r < rc; r++) {
      reviews.push({ author: "user" + ((rnd() * 1000) | 0), stars: 1 + ((rnd() * 5) | 0), text: "Works \"great\" & fast", at: 1700000000000 + ((rnd() * 1e10) | 0) });
    }
    products.push({
      name: ADJ[(rnd() * ADJ.length) | 0] + " " + NAMES[(rnd() * NAMES.length) | 0] + " model " + i + " with extra long descriptive name",
      price: (rnd() * 100000) | 0,
      featured: rnd() < 0.2,
      tags: ["new", "sale", "eco", "hot"].filter(() => rnd() < 0.4),
      description: "<b>Bold</b> description number " + i,
      reviews,
    });
  }
  pages.push({ title: "Page " + p, site, user: p % 3 === 0 ? null : { name: "Ren & co" }, products });
}

const t = Date.now();
let h = 2166136261;
let total = 0;
for (let rep = 0; rep < 40; rep++) {
  for (let p = 0; p < pages.length; p++) {
    const out = [];
    page({ data: pages[p], parent: null }, out);
    const html = out.join("");
    total += html.length;
    if (rep === 0) h = fnv(h, html);
  }
}
console.log("template", h, total, Date.now() - t);
