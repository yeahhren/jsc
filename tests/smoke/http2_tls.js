const http2 = require("node:http2");
const https = require("node:https");
const fs = require("node:fs");
const dir = __dirname + "/lib/h2_cert";
const key = fs.readFileSync(dir + "/key.pem");
const cert = fs.readFileSync(dir + "/cert.pem");
const ca = fs.readFileSync(dir + "/ca.pem");

const server = http2.createSecureServer({ key, cert, allowHTTP1: true });
server.on("session", (s) => s.origin("https://a.example", "https://b.example:444"));
server.on("request", (req, res) => {
  res.setHeader("content-type", "text/plain");
  res.end("v" + req.httpVersion + " " + req.url);
});
server.listen(0, "127.0.0.1", () => {
  const port = server.address().port;
  const client = http2.connect("https://127.0.0.1:" + port, { ca });
  client.on("origin", (list) => console.log("origin", JSON.stringify(list)));
  client.on("error", (e) => console.log("client error", e.message));
  client.on("connect", () => console.log("encrypted", client.encrypted, "alpn", client.alpnProtocol));
  const req = client.request({ ":path": "/two" });
  let body = "";
  req.setEncoding("utf8");
  req.on("data", (d) => (body += d));
  req.on("close", () => {
    console.log("h2", body, client.originSet.slice(1).join(","));
    client.close();
    https.get({ host: "127.0.0.1", port, path: "/one", ca, agent: false }, (res) => {
      let b = "";
      res.setEncoding("utf8");
      res.on("data", (d) => (b += d));
      res.on("end", () => {
        console.log("h1", res.statusCode, b);
        const bad = http2.connect("https://127.0.0.1:" + port);
        bad.on("error", (e) => {
          console.log("untrusted rejected", !!e.code);
          server.close();
        });
      });
    }).on("error", (e) => { console.log("h1 error", e.message); server.close(); });
  });
});
