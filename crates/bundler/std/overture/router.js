"use strict";

function compile(pattern) {
  const keys = [];
  const src = pattern.split("/").map((seg) => {
    if (seg === "*") { keys.push("*"); return "(.*)"; }
    if (seg.startsWith(":")) {
      const optional = seg.endsWith("?");
      keys.push(seg.slice(1, optional ? -1 : undefined));
      return optional ? "(?:([^/]+))?" : "([^/]+)";
    }
    return seg.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  }).join("/");
  return { re: new RegExp("^" + src.replace(/\/\(\?:/g, "(?:/").replace(/\/$/, "/?") + "/?$"), keys };
}

class HttpError extends Error {
  constructor(status, message, headers) { super(message || String(status)); this.status = status; this.headers = headers; this.name = "HttpError"; }
}

class Router {
  constructor({ base = "" } = {}) {
    this.base = base.replace(/\/$/, "");
    this.routes = [];
    this.middleware = [];
    this.notFound = () => new Response("Not Found", { status: 404 });
    this.onError = (err) => {
      if (err instanceof HttpError) return new Response(err.message, { status: err.status, headers: err.headers });
      return new Response("Internal Server Error", { status: 500 });
    };
  }

  use(fn) { this.middleware.push(fn); return this; }

  add(method, pattern, ...handlers) {
    const { re, keys } = compile(this.base + pattern);
    this.routes.push({ method, re, keys, handlers, source: pattern });
    return this;
  }

  mount(prefix, router) {
    for (const r of router.routes) {
      const { re, keys } = compile(this.base + prefix + r.source);
      this.routes.push({ ...r, re, keys });
    }
    return this;
  }

  async handle(request) {
    const url = new URL(request.url);
    const method = request.method.toUpperCase();
    const ctx = { request, url, params: {}, query: url.searchParams, state: {}, method };
    const match = () => {
      let pathMatched = false;
      for (const r of this.routes) {
        const m = r.re.exec(url.pathname);
        if (!m) continue;
        pathMatched = true;
        if (r.method !== "ALL" && r.method !== method && !(method === "HEAD" && r.method === "GET")) continue;
        const params = {};
        r.keys.forEach((k, i) => { if (m[i + 1] !== undefined) params[k] = decodeURIComponent(m[i + 1]); });
        return { route: r, params };
      }
      return { pathMatched };
    };
    const found = match();
    const chain = [...this.middleware, ...(found.route ? found.route.handlers : [])];
    if (found.route) ctx.params = found.params;
    const memo = [];
    const dispatch = (n) => (memo[n] ||= step(n));
    const step = async (n) => {
      if (n === chain.length) {
        if (found.route) return undefined;
        if (found.pathMatched) return new Response("Method Not Allowed", { status: 405, headers: { allow: [...new Set(this.routes.filter((r) => r.re.test(url.pathname)).map((r) => r.method))].join(", ") } });
        return this.notFound(ctx);
      }
      const out = await chain[n](ctx, async () => toResponse(await dispatch(n + 1), method));
      return out === undefined ? dispatch(n + 1) : toResponse(out, method);
    };
    try {
      return toResponse(await dispatch(0), method);
    } catch (e) {
      return toResponse(await this.onError(e, ctx), method);
    }
  }

  fetch = (request) => this.handle(request);
}

function toResponse(value, method) {
  let res;
  if (value instanceof Response) res = value;
  else if (value === undefined || value === null) res = new Response(null, { status: 204 });
  else if (typeof value === "string") res = new Response(value, { headers: { "content-type": "text/plain;charset=utf-8" } });
  else if (value instanceof Uint8Array || value instanceof ArrayBuffer) res = new Response(value);
  else res = new Response(JSON.stringify(value), { headers: { "content-type": "application/json" } });
  return method === "HEAD" ? new Response(null, { status: res.status, headers: res.headers }) : res;
}

for (const m of ["get", "post", "put", "patch", "delete", "options", "head", "all"]) {
  Router.prototype[m] = function (pattern, ...handlers) { return this.add(m.toUpperCase(), pattern, ...handlers); };
}

const json = (data, init = {}) => new Response(JSON.stringify(data), { ...init, headers: { "content-type": "application/json", ...(init.headers || {}) } });
const redirect = (location, status = 302) => new Response(null, { status, headers: { location } });
const html = (body, init = {}) => new Response(body, { ...init, headers: { "content-type": "text/html;charset=utf-8", ...(init.headers || {}) } });

function cors({ origin = "*", methods = "GET,POST,PUT,PATCH,DELETE,OPTIONS", headers = "content-type,authorization", maxAge = 600 } = {}) {
  return async (ctx, next) => {
    const base = { "access-control-allow-origin": origin, "access-control-allow-methods": methods, "access-control-allow-headers": headers, "access-control-max-age": String(maxAge) };
    if (ctx.method === "OPTIONS") return new Response(null, { status: 204, headers: base });
    const res = await next();
    const out = toResponse(res, ctx.method);
    for (const [k, v] of Object.entries(base)) out.headers.set(k, v);
    return out;
  };
}

function logger(log = console.log) {
  return async (ctx, next) => {
    const start = Date.now();
    const res = await next();
    log(ctx.method + " " + ctx.url.pathname + " " + (res && res.status || 200) + " " + (Date.now() - start) + "ms");
    return res;
  };
}

function serve(router, options = {}) {
  if (typeof Bun === "undefined") throw new Error("serve() requires the Bun runtime API");
  return Bun.serve({ ...options, fetch: router.fetch });
}

module.exports = { Router, HttpError, json, redirect, html, cors, logger, serve };
