const http = require("http");
const net = require("net");
const EventEmitter = require("events");

const bus = new EventEmitter();
const up = "Upgrade: foo\r\nConnection: upgrade\r\n";
const cases = [
  ["no body, pipelined", [["w", "GET /a HTTP/1.1\r\nHost: x\r\n" + up + "\r\nGET /b HTTP/1.1\r\nHost: x\r\n\r\n"], ["r", "r/a"], ["w", "GET /c HTTP/1.1\r\nHost: x\r\n\r\n"], ["r", "r/c"]]],
  ["no body, next request later", [["w", "GET /a HTTP/1.1\r\nHost: x\r\n" + up + "\r\n"], ["r", "r/a"], ["w", "GET /b HTTP/1.1\r\nHost: x\r\n\r\n"], ["r", "r/b"]]],
  ["length body, pipelined", [["w", "POST /a HTTP/1.1\r\nHost: x\r\n" + up + "Content-Length: 5\r\n\r\nhelloGET /b HTTP/1.1\r\nHost: x\r\n\r\n"], ["r", "r/a"], ["w", "GET /c HTTP/1.1\r\nHost: x\r\n\r\n"], ["r", "r/c"]]],
  ["length body, split", [["w", "POST /a HTTP/1.1\r\nHost: x\r\n" + up + "Content-Length: 5\r\n\r\nhe"], ["d"], ["w", "llo"], ["r", "r/a"], ["w", "GET /b HTTP/1.1\r\nHost: x\r\n\r\n"], ["r", "r/b"]]],
  ["chunked body, pipelined", [["w", "POST /a HTTP/1.1\r\nHost: x\r\n" + up + "Transfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n0\r\n\r\nGET /b HTTP/1.1\r\nHost: x\r\n\r\n"], ["r", "r/a"], ["w", "GET /c HTTP/1.1\r\nHost: x\r\n\r\n"], ["r", "r/c"]]],
  ["chunked body, split", [["w", "POST /a HTTP/1.1\r\nHost: x\r\n" + up + "Transfer-Encoding: chunked\r\n\r\n2\r\nab\r\n"], ["d"], ["w", "1\r\nc\r\n0\r\n\r\n"], ["r", "r/a"], ["w", "GET /b HTTP/1.1\r\nHost: x\r\n\r\n"], ["r", "r/b"]]],
  ["body with close", [["w", "POST /a HTTP/1.1\r\nHost: x\r\nUpgrade: foo\r\nConnection: upgrade, close\r\nContent-Length: 2\r\n\r\nhi"], ["c"]]],
  ["connect", [["w", "CONNECT example:443 HTTP/1.1\r\nHost: example:443\r\n\r\n"], ["c"]]],
];

const server = http.createServer((req, res) => {
  let body = "";
  console.log("  request", req.method, req.url, "upgrade=" + req.upgrade);
  req.on("data", (d) => {
    body += d;
    console.log("  data", JSON.stringify(String(d)));
    bus.emit("data");
  });
  req.on("end", () => {
    console.log("  end", req.url, JSON.stringify(body), "complete=" + req.complete);
    res.end("r" + req.url);
  });
});

function runCase(port, steps) {
  return new Promise((done) => {
    const c = net.connect(port, "127.0.0.1");
    let got = "";
    let wait = null;
    let i = 0;
    let closed = false;
    const check = () => {
      if (wait !== null && wait()) {
        wait = null;
        next();
      }
    };
    const next = () => {
      if (i === steps.length) {
        console.log("  client", JSON.stringify(got.replace(/Date: [^\r]*\r\n/g, "")));
        c.destroy();
        return;
      }
      const [k, v] = steps[i++];
      if (k === "w") { c.write(v); next(); }
      else if (k === "r") { wait = () => got.includes(v); check(); }
      else if (k === "d") bus.once("data", next);
      else if (k === "c") { wait = () => closed; check(); }
    };
    c.on("data", (d) => { got += d; check(); });
    c.on("error", () => {});
    c.on("close", () => { closed = true; check(); done(); });
    c.on("connect", next);
  });
}

server.listen(0, "127.0.0.1", async () => {
  const port = server.address().port;
  for (const [name, steps] of cases) {
    console.log(name);
    await runCase(port, steps);
  }
  server.close(() => console.log("done"));
});
