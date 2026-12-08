"use strict";
const http = require("node:http");
const { ReadableStream } = require("overture:streams");

function abortError(signal) {
  const r = signal && signal.reason;
  return r !== undefined ? r : Object.assign(new Error("The operation was aborted."), { name: "AbortError", code: 20 });
}

function once(req, url, bodyBytes, Response, Headers, redirects) {
  return new Promise((resolve, reject) => {
    const lib = url.protocol === "https:" ? require("node:https") : http;
    const headers = {};
    for (const [k, v] of req.headers) headers[k] = v;
    if (!("accept" in headers)) headers.accept = "*/*";
    if (!("user-agent" in headers)) headers["user-agent"] = "Overture/" + (process.versions.overture || "0");
    if (!("accept-encoding" in headers)) headers["accept-encoding"] = "gzip, deflate" + (process.versions.brotli ? ", br" : "");
    if (bodyBytes && bodyBytes.length && !("content-length" in headers)) headers["content-length"] = String(bodyBytes.length);
    else if (!bodyBytes && (req.method === "POST" || req.method === "PUT" || req.method === "PATCH") && !("content-length" in headers)) headers["content-length"] = "0";
    const opts = {
      method: req.method, protocol: url.protocol, hostname: url.hostname.replace(/^\[|\]$/g, ""), port: url.port ? Number(url.port) : undefined,
      path: url.pathname + url.search, headers, agent: false,
    };
    if (url.username || url.password) opts.auth = decodeURIComponent(url.username) + ":" + decodeURIComponent(url.password);
    const signal = req.signal;
    let done = false;
    const r = lib.request(opts);
    const onAbort = () => { if (!done) { done = true; r.destroy(); reject(abortError(signal)); } };
    if (signal) signal.addEventListener("abort", onAbort, { once: true });
    r.on("error", (e) => {
      if (done) return;
      done = true;
      const err = new TypeError("fetch failed");
      err.cause = e;
      reject(err);
    });
    r.on("response", (res) => {
      if (done) { res.destroy(); return; }
      done = true;
      if (signal) signal.removeEventListener("abort", onAbort);
      const status = res.statusCode;
      if ([301, 302, 303, 307, 308].includes(status) && res.headers.location && req.redirect !== "manual") {
        res.resume();
        if (req.redirect === "error") { reject(new TypeError("fetch failed: redirect mode is set to error")); return; }
        if (redirects >= 20) { reject(new TypeError("fetch failed: too many redirects")); return; }
        const next = new URL(res.headers.location, url);
        let method = req.method, body = bodyBytes;
        if (status === 303 || ((status === 301 || status === 302) && method === "POST")) { method = "GET"; body = null; }
        const nreq = { method, headers: new Headers(req.headers), signal, redirect: req.redirect };
        if (!body) { nreq.headers.delete("content-length"); nreq.headers.delete("content-type"); }
        if (next.origin !== url.origin) nreq.headers.delete("authorization");
        once(nreq, next, body, Response, Headers, redirects + 1).then((r2) => { r2.redirected = true; resolve(r2); }, reject);
        return;
      }
      let stream = res;
      const enc = String(res.headers["content-encoding"] || "").toLowerCase();
      if (enc && req.method !== "HEAD") {
        const zlib = require("node:zlib");
        if (enc === "gzip" || enc === "x-gzip") stream = res.pipe(zlib.createGunzip());
        else if (enc === "deflate") stream = res.pipe(zlib.createInflate());
        else if (enc === "br") stream = res.pipe(zlib.createBrotliDecompress());
      }
      const hdrs = new Headers();
      for (let i = 0; i < res.rawHeaders.length; i += 2) {
        if (enc && ["content-encoding", "content-length"].includes(res.rawHeaders[i].toLowerCase()) && stream !== res) continue;
        hdrs.append(res.rawHeaders[i], res.rawHeaders[i + 1]);
      }
      let body = null;
      if (req.method !== "HEAD" && status !== 204 && status !== 304) {
        body = new ReadableStream({
          start(c) {
            stream.on("data", (d) => { c.enqueue(new Uint8Array(d.buffer, d.byteOffset, d.length)); if (c.desiredSize !== null && c.desiredSize <= 0) stream.pause(); });
            stream.on("end", () => { try { c.close(); } catch {} });
            stream.on("error", (e) => c.error(e));
            if (signal) signal.addEventListener("abort", () => { stream.destroy(); try { c.error(abortError(signal)); } catch {} }, { once: true });
          },
          pull() { stream.resume(); },
          cancel() { stream.destroy(); },
        }, { highWaterMark: 4 });
      }
      const out = new Response(body, { status: status === 101 ? 200 : status, statusText: res.statusMessage, headers: hdrs });
      Object.defineProperty(out, "url", { value: url.href, writable: true, configurable: true });
      resolve(out);
    });
    if (bodyBytes && bodyBytes.length) r.write(bodyBytes);
    r.end();
  });
}

async function request(req, url, Response, Headers) {
  let bytes = null;
  if (!req._none) bytes = await req._takeBytes();
  return once(req, url, bytes, Response, Headers, 0);
}

module.exports = { request };
