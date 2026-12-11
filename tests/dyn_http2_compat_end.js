const http2 = require("http2");

const log = [];
const server = http2.createServer((req, res) => {
  const tag = req.url.slice(1);
  const chunks = [];
  res.on("finish", () => log.push(tag + " res finish"));
  res.on("close", () => log.push(tag + " res close"));
  res.stream.on("finish", () => log.push(tag + " stream finish"));
  res.stream.on("close", () => log.push(tag + " stream close"));
  res.on("error", (e) => log.push(tag + " res error " + e.code));
  req.on("data", (c) => chunks.push(c));
  req.on("end", () => {
    log.push(tag + " req end " + Buffer.concat(chunks).toString());
    if (tag === "cb") res.end("x", () => log.push(tag + " end cb"));
    else if (tag === "write") {
      res.write("a", () => log.push(tag + " write cb"));
      res.end("b");
    } else res.end(JSON.stringify({ m: req.method, u: req.url }));
  });
});

function request(client, path, body) {
  return new Promise((resolve, reject) => {
    const req = client.request({ ":path": path, ":method": body === undefined ? "GET" : "POST" });
    const parts = [];
    let status;
    req.on("response", (h) => { status = h[":status"]; });
    req.on("data", (c) => parts.push(c));
    req.on("error", reject);
    req.on("close", () => resolve(status + " " + Buffer.concat(parts).toString()));
    if (body !== undefined) req.end(body);
  });
}

server.listen(0, "127.0.0.1", async () => {
  const client = http2.connect("http://127.0.0.1:" + server.address().port);
  for (const [p, b] of [["/post", "payload"], ["/get", undefined], ["/cb", "z"], ["/write", "w"]]) {
    const r = await request(client, p, b);
    await new Promise((r2) => setTimeout(r2, 20));
    console.log(p, r);
    for (const l of log.splice(0)) console.log("  " + l);
  }
  client.close();
  server.close();
});
