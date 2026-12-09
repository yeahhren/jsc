const http2 = require("node:http2");
const { HTTP2_HEADER_PATH, HTTP2_HEADER_STATUS, HTTP2_HEADER_CONTENT_TYPE, HTTP_STATUS_OK, HTTP_STATUS_NOT_FOUND } = http2.constants;

const out = (...a) => console.log(...a);

function collect(stream) {
  return new Promise((resolve, reject) => {
    const parts = [];
    stream.on("data", (c) => parts.push(c));
    stream.on("end", () => resolve(Buffer.concat(parts)));
    stream.on("error", reject);
  });
}

function request(client, headers, body, options) {
  return new Promise((resolve, reject) => {
    const req = client.request(headers, options);
    let response;
    let trailers;
    req.on("response", (h) => { response = h; });
    req.on("trailers", (t) => { trailers = t; });
    req.on("error", reject);
    collect(req).then((data) => {
      req.on("close", () => resolve({ headers: response, trailers, body: data, rst: req.rstCode }));
      if (req.closed) resolve({ headers: response, trailers, body: data, rst: req.rstCode });
    });
    if (body !== undefined) req.end(body);
  });
}

const server = http2.createServer();
let sessions = 0;
server.on("session", () => { sessions++; });

server.on("stream", (stream, headers) => {
  const path = headers[HTTP2_HEADER_PATH];
  const method = headers[":method"];
  if (path === "/hello") {
    stream.respond({ [HTTP2_HEADER_STATUS]: HTTP_STATUS_OK, [HTTP2_HEADER_CONTENT_TYPE]: "text/plain", "x-custom": "yes" });
    if (!stream.headRequest) stream.end("hello " + method + " " + headers[":scheme"] + " " + (headers[":authority"] ? "auth" : "noauth"));
  } else if (path === "/echo") {
    stream.respond({ ":status": 200, "content-type": "application/octet-stream" });
    stream.pipe(stream);
  } else if (path === "/size") {
    collect(stream).then((b) => {
      stream.respond({ ":status": 200 });
      stream.end(String(b.length) + ":" + require("node:crypto").createHash("sha256").update(b).digest("hex").slice(0, 16));
    });
  } else if (path === "/big") {
    stream.respond({ ":status": 200 });
    const chunk = Buffer.alloc(65536, 0x61);
    for (let i = 0; i < 10; i++) stream.write(chunk);
    stream.end("done");
  } else if (path === "/trailers") {
    stream.respond({ ":status": 200 }, { waitForTrailers: true });
    stream.on("wantTrailers", () => stream.sendTrailers({ "x-trailer": "tv", "x-checksum": "abc" }));
    stream.end("with trailers");
  } else if (path === "/missing") {
    stream.respond({ ":status": HTTP_STATUS_NOT_FOUND });
    stream.end("nope");
  } else if (path === "/nocontent") {
    stream.respond({ ":status": 204 });
    stream.end();
  } else if (path === "/cookies") {
    stream.respond({ ":status": 200, "set-cookie": ["a=1", "b=2"], "x-multi": ["one", "two"] });
    stream.end(JSON.stringify(headers.cookie || null));
  } else if (path === "/headers") {
    stream.respond({ ":status": 200 });
    stream.end(JSON.stringify({ a: headers["x-a"], long: (headers["x-long"] || "").length, ua: headers["user-agent"], accept: headers.accept }));
  } else if (path === "/reset") {
    stream.close(http2.constants.NGHTTP2_CANCEL);
  } else if (path === "/refuse") {
    stream.on("error", () => {});
    stream.close(http2.constants.NGHTTP2_REFUSED_STREAM);
  } else if (path === "/push") {
    stream.pushStream({ ":path": "/pushed" }, (err, ps) => {
      if (err) throw err;
      ps.respond({ ":status": 200, "x-pushed": "1" });
      ps.end("pushed body");
    });
    stream.respond({ ":status": 200 });
    stream.end("main body");
  } else if (path === "/delay") {
    setTimeout(() => { stream.respond({ ":status": 200 }); stream.end("late " + headers["x-n"]); }, 10 + (Number(headers["x-n"]) % 3) * 5);
  } else {
    stream.respond({ ":status": 500 });
    stream.end();
  }
});

async function main() {
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  const url = "http://127.0.0.1:" + server.address().port;
  const client = http2.connect(url);
  await new Promise((r) => client.once("connect", r));
  out("connected:", client.type, client.encrypted, client.alpnProtocol);

  let r = await request(client, { ":path": "/hello", "x-req": "1" });
  out("hello:", r.headers[":status"], r.headers["content-type"], r.headers["x-custom"], "|", r.body.toString(), "|", r.rst);

  r = await request(client, { ":path": "/echo", ":method": "POST" }, "ping body");
  out("echo:", r.headers[":status"], r.body.toString());

  const big = Buffer.alloc(300000);
  for (let i = 0; i < big.length; i++) big[i] = (i * 31 + 7) & 255;
  r = await request(client, { ":path": "/size", ":method": "POST" }, big);
  out("upload 300000:", r.body.toString(), require("node:crypto").createHash("sha256").update(big).digest("hex").slice(0, 16));

  r = await request(client, { ":path": "/echo", ":method": "POST" }, big);
  out("echo big:", r.body.length, Buffer.compare(r.body, big) === 0);

  r = await request(client, { ":path": "/big" });
  out("download:", r.body.length, r.body.subarray(r.body.length - 4).toString());

  r = await request(client, { ":path": "/trailers" });
  out("trailers:", r.body.toString(), JSON.stringify(r.trailers));

  r = await request(client, { ":path": "/missing" });
  out("404:", r.headers[":status"], r.body.toString());

  r = await request(client, { ":path": "/nocontent" });
  out("204:", r.headers[":status"], r.body.length);

  r = await request(client, { ":path": "/hello", ":method": "HEAD" });
  out("head:", r.headers[":status"], r.body.length);

  r = await request(client, { ":path": "/cookies", cookie: ["x=1", "y=2"] });
  out("cookies:", JSON.stringify(r.headers["set-cookie"]), r.headers["x-multi"], r.body.toString());

  const long = "q".repeat(30000);
  for (let i = 0; i < 3; i++) {
    r = await request(client, { ":path": "/headers", "x-a": "same", "x-long": long, "user-agent": "h2-smoke/1.0", accept: "*/*" });
  }
  out("headers:", r.body.toString());

  const many = await Promise.all(Array.from({ length: 12 }, (_, i) => request(client, { ":path": "/delay", "x-n": String(i) })));
  out("concurrent:", many.map((m) => m.body.toString()).join(","));

  r = await request(client, { ":path": "/reset" });
  out("reset:", r.rst === undefined ? "no" : "code " + r.rst);

  const refused = await new Promise((resolve) => {
    const req = client.request({ ":path": "/refuse" });
    req.on("error", (e) => resolve(e.code + " " + e.message));
    req.on("close", () => resolve("closed " + req.rstCode));
    req.resume();
  });
  out("refuse:", refused);

  const pushed = await new Promise((resolve) => {
    const seen = [];
    client.once("stream", (ps, reqHeaders) => {
      seen.push("promise " + reqHeaders[":path"]);
      ps.on("push", (h) => seen.push("push " + h[":status"] + " " + h["x-pushed"]));
      collect(ps).then((b) => { seen.push("body " + b); });
      ps.on("close", () => resolve(seen.join(" | ")));
    });
    const req = client.request({ ":path": "/push" });
    req.resume();
  });
  out("push:", pushed);

  const local = await new Promise((resolve, reject) => {
    client.settings({ initialWindowSize: 131072, enablePush: false }, (err, settings) => (err ? reject(err) : resolve(settings)));
  });
  out("settings:", local.initialWindowSize, local.enablePush, client.localSettings.initialWindowSize);

  r = await request(client, { ":path": "/size", ":method": "POST" }, big);
  out("upload after settings:", r.body.toString());

  const pong = await new Promise((resolve, reject) => client.ping(Buffer.from("12345678"), (err, d, payload) => (err ? reject(err) : resolve(payload.toString()))));
  out("ping:", pong);

  try { client.request({ ":path": "/x", connection: "close" }); } catch (e) { out("forbidden header:", e.code); }
  try { client.settings({ maxFrameSize: 10 }); } catch (e) { out("bad setting:", e.code); }

  out("packed:", http2.getPackedSettings({ enablePush: false, initialWindowSize: 65536 }).toString("hex"), JSON.stringify(http2.getUnpackedSettings(http2.getPackedSettings({ maxFrameSize: 32768 }))));
  out("defaults:", JSON.stringify(http2.getDefaultSettings()));
  out("constants:", http2.constants.NGHTTP2_PROTOCOL_ERROR, http2.constants.HTTP_STATUS_TEAPOT, http2.constants.HTTP2_HEADER_CONTENT_LENGTH, http2.constants.HTTP2_METHOD_PATCH);

  await new Promise((r2) => client.close(r2));
  out("client closed:", client.closed, client.destroyed);

  const compat = http2.createServer((req, res) => {
    const chunks = [];
    req.on("data", (c) => chunks.push(c));
    req.on("end", () => {
      res.setHeader("x-compat", "1");
      res.setHeader("content-type", "application/json");
      res.statusCode = req.url === "/teapot" ? 418 : 200;
      res.end(JSON.stringify({ method: req.method, url: req.url, version: req.httpVersion, body: Buffer.concat(chunks).toString(), host: req.headers[":authority"] ? "yes" : "no", ua: req.headers["user-agent"], sch: req.scheme }));
    });
  });
  await new Promise((r2) => compat.listen(0, "127.0.0.1", r2));
  const c2 = http2.connect("http://127.0.0.1:" + compat.address().port);
  r = await request(c2, { ":path": "/a?b=1", ":method": "POST", "user-agent": "compat-test" }, "payload");
  out("compat:", r.headers[":status"], r.headers["x-compat"], r.body.toString());
  r = await request(c2, { ":path": "/teapot" });
  out("compat teapot:", r.headers[":status"]);
  c2.close();
  await new Promise((r2) => c2.once("close", r2));
  await new Promise((r2) => compat.close(r2));

  const wh = http2.createServer((req, res) => {
    res.writeHead(201, { "x-a": "b", "content-type": "text/plain" });
    res.write("part1,");
    res.write("part2,");
    res.addTrailers({ "x-end": "yes" });
    res.end("part3");
  });
  await new Promise((r2) => wh.listen(0, "127.0.0.1", r2));
  const c3 = http2.connect("http://127.0.0.1:" + wh.address().port);
  r = await request(c3, { ":path": "/" });
  out("compat writeHead:", r.headers[":status"], r.headers["x-a"], r.body.toString(), JSON.stringify(r.trailers));
  c3.close();
  await new Promise((r2) => c3.once("close", r2));
  await new Promise((r2) => wh.close(r2));

  out("sessions:", sessions);
  await new Promise((r2) => server.close(r2));
  out("done");
}

main().catch((e) => { console.log("FAIL", e); process.exit(1); });
