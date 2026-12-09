const http = require("node:http");

let connections = 0;
let served = 0;
const server = http.createServer((req, res) => {
  served++;
  const chunks = [];
  req.on("data", (c) => chunks.push(c));
  req.on("end", () => {
    const body = Buffer.concat(chunks).toString();
    if (req.url === "/close") res.setHeader("Connection", "close");
    if (req.url === "/stream") {
      res.write("a");
      setTimeout(() => res.end("b"), 20);
      return;
    }
    res.end(req.method + " " + req.url + " " + body);
  });
});
server.on("connection", () => connections++);

function get(path, opts = {}) {
  return new Promise((resolve, reject) => {
    const r = http.request({ host: "127.0.0.1", port: server.address().port, path, method: opts.method || "GET", agent: opts.agent, headers: opts.headers }, (res) => {
      const parts = [];
      res.on("data", (c) => parts.push(c));
      res.on("end", () => resolve({ body: Buffer.concat(parts).toString(), reused: r.reusedSocket }));
    });
    r.on("error", reject);
    r.end(opts.body);
  });
}

async function main() {
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  const log = (...a) => console.log(...a);

  const ka = new http.Agent({ keepAlive: true });
  let r;
  for (let i = 0; i < 5; i++) r = await get("/a" + i, { agent: ka });
  log("sequential keepalive:", connections, "connection(s),", served, "requests, last reused:", r.reused, r.body);

  connections = 0;
  const noka = new http.Agent({ keepAlive: false });
  for (let i = 0; i < 3; i++) r = await get("/b" + i, { agent: noka });
  log("no keepalive:", connections, "connections, last reused:", r.reused);

  connections = 0;
  const res1 = await get("/p", { agent: ka, method: "POST", body: "payload" });
  const res2 = await get("/p2", { agent: ka, method: "POST", body: "second" });
  log("post reuse:", res1.body, "|", res2.body, "|", res2.reused, "|", connections);

  connections = 0;
  const one = new http.Agent({ keepAlive: true, maxSockets: 1 });
  const all = await Promise.all([get("/m1", { agent: one }), get("/m2", { agent: one }), get("/m3", { agent: one }), get("/m4", { agent: one })]);
  log("maxSockets=1:", all.map((x) => x.body).join(","), "connections:", connections);

  connections = 0;
  const two = new http.Agent({ keepAlive: true, maxSockets: 2 });
  const par = await Promise.all([get("/s", { agent: two }), get("/s", { agent: two }), get("/s", { agent: two })]);
  log("maxSockets=2 connections:", connections, "of", par.length);

  connections = 0;
  const cl = new http.Agent({ keepAlive: true });
  await get("/close", { agent: cl });
  const after = await get("/after", { agent: cl });
  log("server close respected:", connections, after.reused);

  connections = 0;
  const hdr = new http.Agent({ keepAlive: true });
  await get("/h1", { agent: hdr, headers: { Connection: "close" } });
  const h2 = await get("/h2", { agent: hdr });
  log("request close respected:", connections, h2.reused);

  connections = 0;
  const st = new http.Agent({ keepAlive: true });
  const s1 = await get("/stream", { agent: st });
  const s2 = await get("/stream", { agent: st });
  log("chunked reuse:", s1.body, s2.body, connections, s2.reused);

  log("free sockets tracked:", Object.keys(ka.freeSockets).length, "in use:", Object.keys(ka.sockets).length);
  ka.destroy(); noka.destroy(); one.destroy(); two.destroy(); cl.destroy(); hdr.destroy(); st.destroy();
  await new Promise((r) => server.close(r));
  log("closed");
}
main();
