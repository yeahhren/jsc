const http = require("http");
const net = require("net");

const reqs = [
  "GET /a HTTP/1.1\r\nHost: x\r\n\r\n",
  "POST /b HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\n\r\nhello",
  "GET /c HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n",
];

const server = http.createServer((req, res) => {
  const s = req.socket;
  console.log("head", req.url, s.bytesRead);
  req.on("data", (d) => console.log("data", req.url, d.length, s.bytesRead));
  req.on("end", () => {
    console.log("end", req.url, s.bytesRead);
    res.end("ok");
  });
});

let closes = 0;
let serverSide = "";
const closed = () => {
  if (++closes < 2) return;
  console.log(serverSide);
  server.close(() => console.log("server closed"));
};

server.on("connection", (s) => {
  console.log("connection", s.bytesRead);
  s.on("close", () => {
    serverSide = "server close " + s.bytesRead + " " + (s.bytesWritten > 0);
    closed();
  });
});

server.listen(0, "127.0.0.1", () => {
  const c = net.connect(server.address().port, "127.0.0.1");
  let i = 0;
  let got = "";
  const send = () => {
    if (i < reqs.length) c.write(reqs[i++]);
  };
  c.on("connect", () => {
    console.log("client connect", c.bytesRead, c.bytesWritten);
    send();
  });
  c.on("data", (d) => {
    got += d;
    if (got.endsWith("ok")) {
      console.log("response", i, c.bytesRead === Buffer.byteLength(got));
      send();
    }
  });
  c.on("end", () => console.log("client end", c.bytesRead === Buffer.byteLength(got)));
  c.on("close", () => {
    console.log("client close", c.bytesRead === Buffer.byteLength(got), c.bytesWritten);
    closed();
  });
});
