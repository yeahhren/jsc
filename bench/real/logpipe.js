import { Readable, Transform, Writable, pipeline } from "node:stream";

let seed = 31337;
function rnd() {
  seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff;
  return seed / 0x80000000;
}

const PATHS = ["/", "/api/users", "/api/users/42", "/api/orders", "/static/app.js", "/login", "/api/search?q=a,b", "/health"];
const AGENTS = ["Mozilla/5.0 (Windows NT 10.0)", "curl/8.4.0", "Go-http-client/1.1", "\"quoted, agent\""];
function makeCsv(rows) {
  const lines = ["ts,ip,method,path,status,bytes,latency_ms,agent"];
  for (let i = 0; i < rows; i++) {
    const ip = `10.${(rnd() * 4) | 0}.${(rnd() * 255) | 0}.${(rnd() * 255) | 0}`;
    const st = rnd() < 0.85 ? 200 : rnd() < 0.5 ? 404 : rnd() < 0.7 ? 500 : 301;
    let path = PATHS[(rnd() * PATHS.length) | 0];
    if (path.includes(",")) path = '"' + path + '"';
    let agent = AGENTS[(rnd() * AGENTS.length) | 0];
    if (agent.startsWith('"')) agent = '"' + agent.replace(/"/g, '""') + '"';
    else if (agent.includes(",")) agent = '"' + agent + '"';
    lines.push([new Date(1700000000000 + i * 250).toISOString(), ip, rnd() < 0.7 ? "GET" : "POST", path, st, (rnd() * 50000) | 0, (rnd() * 800).toFixed(2), agent].join(","));
  }
  return lines.join("\r\n") + "\r\n";
}

function parseCsvLine(line) {
  const out = [];
  let i = 0;
  const n = line.length;
  while (i <= n) {
    if (line[i] === '"') {
      let v = "";
      i++;
      for (;;) {
        const j = line.indexOf('"', i);
        if (j < 0) { v += line.slice(i); i = n; break; }
        v += line.slice(i, j);
        if (line[j + 1] === '"') { v += '"'; i = j + 2; } else { i = j + 1; break; }
      }
      out.push(v);
      i++;
    } else {
      let j = line.indexOf(",", i);
      if (j < 0) j = n;
      out.push(line.slice(i, j));
      i = j + 1;
    }
  }
  return out;
}

class LineSplitter extends Transform {
  constructor() {
    super({ readableObjectMode: true });
    this.tail = "";
  }
  _transform(chunk, enc, cb) {
    const s = this.tail + chunk.toString("utf8");
    const parts = s.split(/\r?\n/);
    this.tail = parts.pop();
    for (const p of parts) if (p) this.push(p);
    cb();
  }
  _flush(cb) {
    if (this.tail) this.push(this.tail);
    cb();
  }
}

class CsvParser extends Transform {
  constructor() {
    super({ objectMode: true });
    this.header = null;
  }
  _transform(line, enc, cb) {
    const cells = parseCsvLine(line);
    if (!this.header) { this.header = cells; return cb(); }
    const rec = {};
    for (let i = 0; i < this.header.length; i++) rec[this.header[i]] = cells[i];
    rec.status = +rec.status;
    rec.bytes = parseInt(rec.bytes, 10);
    rec.latency_ms = parseFloat(rec.latency_ms);
    cb(null, rec);
  }
}

class Filter extends Transform {
  constructor(pred) { super({ objectMode: true }); this.pred = pred; }
  _transform(rec, enc, cb) { if (this.pred(rec)) this.push(rec); cb(); }
}

class Aggregator extends Writable {
  constructor() {
    super({ objectMode: true });
    this.byPath = new Map();
    this.byIp = new Map();
    this.statuses = {};
    this.n = 0;
  }
  _write(rec, enc, cb) {
    this.n++;
    let p = this.byPath.get(rec.path);
    if (!p) { p = { count: 0, bytes: 0, lat: [] }; this.byPath.set(rec.path, p); }
    p.count++;
    p.bytes += rec.bytes;
    p.lat.push(rec.latency_ms);
    const subnet = rec.ip.slice(0, rec.ip.lastIndexOf("."));
    this.byIp.set(subnet, (this.byIp.get(subnet) ?? 0) + 1);
    this.statuses[rec.status] = (this.statuses[rec.status] || 0) + 1;
    cb();
  }
  report() {
    const rows = [];
    for (const [path, p] of [...this.byPath].sort((a, b) => (a[0] < b[0] ? -1 : 1))) {
      p.lat.sort((a, b) => a - b);
      const p50 = p.lat[(p.lat.length * 0.5) | 0];
      const p99 = p.lat[(p.lat.length * 0.99) | 0];
      rows.push(`${path}|${p.count}|${p.bytes}|${p50.toFixed(2)}|${p99.toFixed(2)}`);
    }
    const topIps = [...this.byIp].sort((a, b) => b[1] - a[1] || (a[0] < b[0] ? -1 : 1)).slice(0, 3).map((e) => e.join("=")).join(";");
    return rows.join("\n") + "\n" + topIps + "\n" + JSON.stringify(this.statuses);
  }
}

function chunked(buf, size) {
  const out = [];
  for (let i = 0; i < buf.length; i += size) out.push(buf.subarray(i, i + size));
  return out;
}

function run(chunks) {
  return new Promise((resolve, reject) => {
    const agg = new Aggregator();
    pipeline(Readable.from(chunks), new LineSplitter(), new CsvParser(), new Filter((r) => r.method === "GET" || r.status >= 400), agg, (err) => (err ? reject(err) : resolve(agg)));
  });
}

async function runAsyncIter(chunks) {
  let tail = "";
  let errors = 0;
  let bytes = 0;
  for await (const chunk of Readable.from(chunks)) {
    const lines = (tail + chunk.toString()).split("\r\n");
    tail = lines.pop();
    for (const l of lines) {
      const c = parseCsvLine(l);
      if (c[4] >= "500") errors++;
      bytes += c[5] | 0;
    }
  }
  return errors + ":" + bytes;
}

const csv = Buffer.from(makeCsv(60000));
const chunks = chunked(csv, 16 * 1024 + 7);
let h = 2166136261;
function fnv(s) { for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 16777619); }

const t = Date.now();
let last = "";
for (let rep = 0; rep < 4; rep++) {
  const agg = await run(chunks);
  last = agg.report();
  fnv(last);
  fnv(String(agg.n));
}
const ai = await runAsyncIter(chunks);
fnv(ai);
console.log("logpipe", h >>> 0, ai, csv.length, Date.now() - t);
