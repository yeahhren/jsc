const http = require("http");
const net = require("net");

const own = (o, k) => Object.prototype.hasOwnProperty.call(o, k);
const show = (o, ks) => ks.map((k) => k + "=" + JSON.stringify(o[k]) + (own(o, k) ? "" : "(inherited)")).join(" ");
const REQ = ["httpVersion", "httpVersionMajor", "httpVersionMinor", "complete", "url", "method"];
const RES = ["sendDate", "useChunkedEncodingByDefault", "finished", "writable", "statusCode", "statusMessage"];

const server = http.createServer((req, res) => {
  console.log("req", show(req, REQ), "socket=" + own(req, "socket"));
  console.log("res", show(res, RES), "req=" + own(res, "req") + " sameReq=" + (res.req === req));
  if (req.url === "/named") res.writeHead(201, "Made", { "X-A": "1" });
  else if (req.url === "/set") { res.setHeader("X-B", "2"); res.statusCode = 202; }
  res.end("ok");
  console.log("after", show(res, ["statusCode", "statusMessage", "finished", "writable"]), "headersSent=" + res.headersSent, "order=" + Object.keys(res).filter((k) => k.startsWith("status")).join(","));
});

const reqs = [
  "GET /plain HTTP/1.1\r\nHost: x\r\n\r\n",
  "GET /named HTTP/1.1\r\nHost: x\r\n\r\n",
  "GET /set HTTP/1.1\r\nHost: x\r\n\r\n",
  "GET /old HTTP/1.0\r\n\r\n",
];

server.listen(0, "127.0.0.1", () => {
  const c = net.connect(server.address().port, "127.0.0.1");
  let i = 0;
  let got = "";
  const send = () => {
    got = "";
    c.write(reqs[i++]);
  };
  c.on("connect", send);
  c.on("data", (d) => {
    got += d;
    if (/ok(\r\n0\r\n\r\n)?$/.test(got)) {
      console.log("status", got.slice(0, got.indexOf("\r\n")));
      if (i < reqs.length) send();
    }
  });
  c.on("error", (e) => console.log("client error", e.code));
  c.on("close", () => server.close(() => console.log("done")));
});
