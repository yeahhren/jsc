let seed = 7;
function rnd() {
  seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff;
  return seed / 0x80000000;
}
function fnv(h, s) {
  for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 16777619);
  return h >>> 0;
}
const STATUSES = ["pending", "paid", "shipped", "delivered", "cancelled", "refunded"];
const COUNTRIES = ["US", "DE", "JP", "GB", "FR", "BR", "IN", "CA"];
const SKUS = [];
for (let i = 0; i < 200; i++) SKUS.push("SKU-" + (100000 + i * 37).toString(36).toUpperCase());

function makeOrder(id) {
  const items = [];
  const n = 1 + ((rnd() * 6) | 0);
  for (let i = 0; i < n; i++) {
    items.push({ sku: SKUS[(rnd() * SKUS.length) | 0], qty: 1 + ((rnd() * 4) | 0), unit_price: Math.round(rnd() * 20000) / 100, discount: rnd() < 0.3 ? Math.round(rnd() * 30) : null });
  }
  return {
    id: "ord_" + id.toString(16).padStart(8, "0"),
    created_at: new Date(1700000000000 + id * 61000).toISOString(),
    status: STATUSES[(rnd() * STATUSES.length) | 0],
    customer: {
      id: (rnd() * 1e6) | 0,
      email: "user" + id + "@example.com",
      name: { first: "First" + (id % 97), last: "Last" + (id % 89) },
      address: { line1: id + " Main St", city: "City" + (id % 50), country: COUNTRIES[id % COUNTRIES.length], zip: String(10000 + (id % 89999)) },
      tags: id % 5 === 0 ? ["vip", "early"] : [],
    },
    items,
    shipping: rnd() < 0.5 ? { method: "express", cost: 12.5 } : { method: "ground", cost: 4.99 },
    metadata: { source: rnd() < 0.5 ? "web" : "app", coupon: rnd() < 0.1 ? "SAVE10" : undefined, notes: id % 7 === 0 ? "Leave at door — \"thanks\"" : "" },
  };
}

const schema = {
  type: "object",
  required: ["id", "created_at", "status", "customer", "items"],
  props: {
    id: { type: "string", pattern: /^ord_[0-9a-f]{8}$/ },
    created_at: { type: "string", pattern: /^\d{4}-\d\d-\d\dT/ },
    status: { type: "string", enum: STATUSES },
    customer: {
      type: "object",
      required: ["id", "email", "name"],
      props: {
        id: { type: "number", min: 0 },
        email: { type: "string", pattern: /^[^@\s]+@[^@\s]+\.[a-z]+$/ },
        name: { type: "object", required: ["first", "last"], props: { first: { type: "string" }, last: { type: "string" } } },
        tags: { type: "array", items: { type: "string" } },
      },
    },
    items: { type: "array", minItems: 1, items: { type: "object", required: ["sku", "qty", "unit_price"], props: { sku: { type: "string" }, qty: { type: "number", min: 1 }, unit_price: { type: "number", min: 0 } } } },
  },
};

function validate(v, s, path, errors) {
  const t = Array.isArray(v) ? "array" : v === null ? "null" : typeof v;
  if (t !== s.type) {
    errors.push(path + ": expected " + s.type + " got " + t);
    return;
  }
  if (s.enum && !s.enum.includes(v)) errors.push(path + ": not in enum");
  if (s.pattern && !s.pattern.test(v)) errors.push(path + ": pattern");
  if (s.min !== undefined && v < s.min) errors.push(path + ": min");
  if (t === "object") {
    if (s.required) for (const k of s.required) if (!(k in v)) errors.push(path + "." + k + ": required");
    if (s.props) for (const [k, sub] of Object.entries(s.props)) if (v[k] !== undefined) validate(v[k], sub, path + "." + k, errors);
  } else if (t === "array") {
    if (s.minItems && v.length < s.minItems) errors.push(path + ": minItems");
    if (s.items) for (let i = 0; i < v.length; i++) validate(v[i], s.items, path + "[" + i + "]", errors);
  }
}

function camel(k) {
  return k.replace(/_([a-z])/g, (_, c) => c.toUpperCase());
}

function reshape(o) {
  const lines = o.items.map(({ sku, qty, unit_price, discount }) => {
    const gross = qty * unit_price;
    const net = discount ? gross * (1 - discount / 100) : gross;
    return { sku, qty, net: Math.round(net * 100) / 100 };
  });
  const subtotal = lines.reduce((a, l) => a + l.net, 0);
  const { first, last } = o.customer.name;
  const out = {
    orderId: o.id,
    placed: Date.parse(o.created_at),
    state: o.status.toUpperCase(),
    customer: { ...o.customer.address, displayName: `${first} ${last}`, email: o.customer.email.toLowerCase(), vip: o.customer.tags?.includes("vip") ?? false },
    lines,
    totals: { subtotal: Math.round(subtotal * 100) / 100, shipping: o.shipping?.cost ?? 0, total: Math.round((subtotal + (o.shipping?.cost ?? 0)) * 100) / 100 },
  };
  const meta = {};
  for (const k of Object.keys(o.metadata)) if (o.metadata[k] !== undefined && o.metadata[k] !== "") meta[camel(k)] = o.metadata[k];
  out.meta = meta;
  return out;
}

const pages = [];
let id = 1;
for (let p = 0; p < 50; p++) {
  const data = [];
  for (let i = 0; i < 100; i++) {
    const o = makeOrder(id++);
    if (i === 13) o.customer.email = "broken email";
    if (i === 29) o.items = [];
    data.push(o);
  }
  pages.push(JSON.stringify({ object: "list", page: p, has_more: p < 49, data }));
}

const t = Date.now();
let h = 2166136261;
let errCount = 0;
let bytes = 0;
const byCountry = new Map();
for (let rep = 0; rep < 5; rep++) {
  for (let p = 0; p < pages.length; p++) {
    const body = JSON.parse(pages[p]);
    const ok = [];
    for (const order of body.data) {
      const errors = [];
      validate(order, schema, "$", errors);
      if (errors.length) {
        errCount += errors.length;
        continue;
      }
      const r = reshape(order);
      ok.push(r);
      const c = r.customer.country;
      byCountry.set(c, (byCountry.get(c) || 0) + r.totals.total);
    }
    const out = JSON.stringify({ page: body.page, count: ok.length, results: ok }, (k, v) => (k === "placed" ? new Date(v).toISOString() : v));
    bytes += out.length;
    if (rep === 0) h = fnv(h, out);
  }
}
const summary = JSON.stringify([...byCountry.entries()].sort().map(([c, v]) => [c, Math.round(v)]), null, 2);
h = fnv(h, summary);
console.log("json_api", h, errCount, bytes, Date.now() - t);
