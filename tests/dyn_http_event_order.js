const http = require("http");
const net = require("net");
const { EventEmitter } = require("events");

const bus = new EventEmitter();
let L = [];
const log = (s) => L.push(s);
const ticks = (tag, n) => {
  let d = 0;
  const f = () => {
    log(tag + " tick" + ++d);
    if (d < n) process.nextTick(f);
  };
  process.nextTick(f);
};
const micro = (tag, n) => {
  let d = 0;
  const f = () => {
    log(tag + " micro" + ++d);
    if (d < n) queueMicrotask(f);
  };
  queueMicrotask(f);
};
const probe = (tag, req, res) => {
  for (const e of ["prefinish", "finish", "close"]) res.on(e, () => log(tag + " res " + e));
  res.on("close", () => setImmediate(() => setImmediate(() => bus.emit("srv", tag))));
};

const handlers = {
  "/a"(req, res) {
    process.nextTick(() => log("a pre-tick"));
    res.end("a");
    log("a after end");
    ticks("a", 4);
    micro("a", 3);
    queueMicrotask(() => {
      log("a mt-outer");
      process.nextTick(() => log("a tick-in-mt"));
    });
    setImmediate(() => log("a immediate"));
  },
  async "/c"(req, res) {
    await Promise.resolve();
    log("c resumed");
    res.writeHead(200, { "Content-Length": 1 });
    res.end("c");
    ticks("c", 3);
    micro("c", 2);
  },
  "/d1"(req, res) {
    res.end("d1");
    ticks("d1", 4);
  },
  "/d2"(req, res) {
    log("d2 handler");
    res.end("d2");
    ticks("d2", 4);
  },
  "/e"(req, res) {
    const s = req.socket;
    for (const e of ["finish", "close"]) s.on(e, () => {
      log("e sock " + e);
      if (e === "close") setImmediate(() => bus.emit("srv", "esock"));
    });
    res.end("e");
    ticks("e", 4);
  },
  "/f"(req, res) {
    res.end("f");
    ticks("f", 3);
  },
  "/g"(req, res) {
    setImmediate(() => {
      log("g immediate");
      res.end("g");
      ticks("g", 3);
      micro("g", 2);
    });
  },
  "/h"(req, res) {
    res.on("prefinish", () => {
      log("h prefinish listener");
      process.nextTick(() => log("h tick-from-prefinish"));
    });
    res.on("finish", () => {
      process.nextTick(() => log("h tick-from-finish"));
      queueMicrotask(() => log("h micro-from-finish"));
    });
    res.on("close", () => process.nextTick(() => log("h tick-from-close")));
    res.end("h");
    ticks("h", 4);
  },
};

const server = http.createServer((req, res) => {
  const tag = req.url.slice(1);
  log(tag + " handler " + req.method);
  probe(tag, req, res);
  handlers[req.url](req, res);
});

const plans = [
  { name: "plain", send: "GET /a HTTP/1.1\r\nHost: x\r\n\r\n", waits: ["a"], bodies: 1 },
  { name: "async", send: "GET /c HTTP/1.1\r\nHost: x\r\n\r\n", waits: ["c"], bodies: 1 },
  { name: "pipelined", send: "GET /d1 HTTP/1.1\r\nHost: x\r\n\r\nGET /d2 HTTP/1.1\r\nHost: x\r\n\r\n", waits: ["d1", "d2"], bodies: 2 },
  { name: "head", send: "HEAD /f HTTP/1.1\r\nHost: x\r\n\r\n", waits: ["f"], bodies: 1 },
  { name: "immediate", send: "GET /g HTTP/1.1\r\nHost: x\r\n\r\n", waits: ["g"], bodies: 1 },
  { name: "listeners", send: "GET /h HTTP/1.1\r\nHost: x\r\n\r\n", waits: ["h"], bodies: 1 },
  { name: "close", send: "GET /e HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n", waits: ["e", "esock"], bodies: 1 },
];

server.listen(0, "127.0.0.1", () => {
  const c = net.connect(server.address().port, "127.0.0.1");
  let i = 0;
  let pending = null;
  const next = () => {
    if (i >= plans.length) {
      c.end();
      server.close();
      return;
    }
    const p = plans[i++];
    L = [];
    pending = { p, need: new Set(p.waits), heads: 0, got: "" };
    c.write(p.send);
  };
  const check = () => {
    if (pending === null || pending.need.size !== 0 || pending.heads < pending.p.bodies) return;
    const p = pending.p;
    pending = null;
    console.log("== " + p.name);
    for (const l of L) console.log(l);
    next();
  };
  bus.on("srv", (tag) => {
    if (pending === null) return;
    pending.need.delete(tag);
    check();
  });
  c.on("connect", next);
  c.on("data", (d) => {
    if (pending === null) return;
    pending.got += d;
    pending.heads = pending.got.split("HTTP/1.1 200").length - 1;
    check();
  });
  c.on("error", () => {});
});
