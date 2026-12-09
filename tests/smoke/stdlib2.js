const assert = require("node:assert");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { createLogger } = require("overture/log");
const { Router, HttpError, json, cors } = require("overture/router");
const md = require("overture/markdown");
const kv = require("overture/kv");
const cli = require("overture/cli");

const results = [];
const check = async (name, fn) => {
  try { await fn(); results.push("ok " + name); } catch (e) { results.push("FAIL " + name + ": " + e.message); }
};

(async () => {
  await check("log", () => {
    const lines = [];
    const log = createLogger({ level: "info", json: true, time: false, name: "app", write: (l, lvl) => lines.push(lvl + " " + l) });
    log.debug("hidden");
    log.info("hello %s", "world");
    log.child({ req: 7 }).warn({ user: "a" }, "careful");
    log.error(new Error("boom"));
    assert.strictEqual(lines.length, 3);
    assert.strictEqual(lines[0], 'info {"level":"info","name":"app","msg":"hello world"}');
    assert.deepStrictEqual(JSON.parse(lines[1].slice(5)), { level: "warn", name: "app", req: 7, user: "a", msg: "careful" });
    const err = JSON.parse(lines[2].slice(6));
    assert.strictEqual(err.err.message, "boom");
    assert.strictEqual(err.msg, "boom");
    const pretty = [];
    const p = createLogger({ level: "debug", json: false, color: false, time: false, write: (l) => pretty.push(l) });
    p.debug({ n: 1, s: "x" }, "msg");
    assert.strictEqual(pretty[0], "DEBUG msg n=1 s=x");
    assert.throws(() => createLogger({ level: "loud" }), RangeError);
    assert.strictEqual(p.isEnabled("trace"), false);
  });

  await check("router", async () => {
    const app = new Router();
    const order = [];
    app.use(async (ctx, next) => { order.push("mw"); const r = await next(); r.headers.set("x-mw", "1"); return r; });
    app.get("/", () => "home");
    app.get("/users/:id", (ctx) => json({ id: ctx.params.id, q: ctx.query.get("q") }));
    app.post("/echo", async (ctx) => json(await ctx.request.json(), { status: 201 }));
    app.get("/files/*", (ctx) => ctx.params["*"]);
    app.get("/opt/:a/:b?", (ctx) => JSON.stringify(ctx.params));
    app.get("/boom", () => { throw new HttpError(418, "teapot"); });
    app.get("/crash", () => { throw new Error("x"); });
    app.get("/chain", async (ctx, next) => { ctx.state.v = 1; }, (ctx) => "v" + ctx.state.v);
    const call = (method, url, body) => app.handle(new Request("http://x" + url, { method, body: body === undefined ? undefined : JSON.stringify(body) }));
    let r = await call("GET", "/");
    assert.deepStrictEqual([r.status, await r.text(), r.headers.get("x-mw")], [200, "home", "1"]);
    r = await call("GET", "/users/42?q=z");
    assert.deepStrictEqual(await r.json(), { id: "42", q: "z" });
    r = await call("GET", "/users/a%20b");
    assert.strictEqual((await r.json()).id, "a b");
    r = await call("POST", "/echo", { a: [1] });
    assert.deepStrictEqual([r.status, await r.json()], [201, { a: [1] }]);
    assert.strictEqual(await (await call("GET", "/files/a/b/c.txt")).text(), "a/b/c.txt");
    assert.strictEqual(await (await call("GET", "/opt/1")).text(), '{"a":"1"}');
    assert.strictEqual(await (await call("GET", "/opt/1/2")).text(), '{"a":"1","b":"2"}');
    r = await call("GET", "/missing");
    assert.strictEqual(r.status, 404);
    r = await call("DELETE", "/users/1");
    assert.deepStrictEqual([r.status, r.headers.get("allow")], [405, "GET"]);
    r = await call("GET", "/boom");
    assert.deepStrictEqual([r.status, await r.text()], [418, "teapot"]);
    assert.strictEqual((await call("GET", "/crash")).status, 500);
    assert.strictEqual(await (await call("GET", "/chain")).text(), "v1");
    r = await call("HEAD", "/");
    assert.deepStrictEqual([r.status, await r.text()], [200, ""]);
    const sub = new Router();
    sub.get("/ping", () => "pong");
    const root = new Router().mount("/api", sub).use(cors({ origin: "https://a.test" }));
    r = await root.handle(new Request("http://x/api/ping"));
    assert.deepStrictEqual([await r.text(), r.headers.get("access-control-allow-origin")], ["pong", "https://a.test"]);
    r = await root.handle(new Request("http://x/api/ping", { method: "OPTIONS" }));
    assert.strictEqual(r.status, 204);
  });

  await check("markdown", () => {
    assert.strictEqual(md.render("# Title\n\nHello **bold** and *it* and `code` and ~~gone~~.\n"), "<h1>Title</h1>\n<p>Hello <strong>bold</strong> and <em>it</em> and <code>code</code> and <del>gone</del>.</p>\n");
    assert.strictEqual(md.render("- a\n- b\n  - c\n"), "<ul>\n<li>a</li>\n<li>b\n<ul>\n<li>c</li>\n</ul></li>\n</ul>\n");
    assert.strictEqual(md.render("3. x\n4. y\n"), '<ol start="3">\n<li>x</li>\n<li>y</li>\n</ol>\n');
    assert.strictEqual(md.render("```js\nlet a = 1 < 2;\n```\n"), '<pre><code class="language-js">let a = 1 &lt; 2;\n</code></pre>\n');
    assert.strictEqual(md.render("> quote\n> more\n"), "<blockquote>\n<p>quote\nmore</p>\n</blockquote>\n");
    assert.strictEqual(md.render("[x](http://a.b \"t\") ![i](p.png)"), '<p><a href="http://a.b" title="t">x</a> <img src="p.png" alt="i"></p>\n');
    assert.strictEqual(md.render("[bad](javascript:alert(1))"), '<p><a href="#">bad</a></p>\n');
    assert.strictEqual(md.render("<script>x</script>"), "<p>&lt;script&gt;x&lt;/script&gt;</p>\n");
    assert.strictEqual(md.render("Setext\n===\n\n---\n"), "<h1>Setext</h1>\n<hr>\n");
    assert.strictEqual(md.render("| a | b |\n|:-|-:|\n| 1 | 2 |\n"), '<table>\n<thead>\n<tr><th style="text-align:left">a</th><th style="text-align:right">b</th></tr>\n</thead>\n<tbody>\n<tr><td style="text-align:left">1</td><td style="text-align:right">2</td></tr>\n</tbody>\n</table>\n');
    assert.strictEqual(md.render("- [x] done\n- [ ] todo\n"), '<ul>\n<li><input type="checkbox" disabled checked> done</li>\n<li><input type="checkbox" disabled> todo</li>\n</ul>\n');
    assert.strictEqual(md.render("see [ref][r]\n\n[r]: http://r.test\n"), '<p>see <a href="http://r.test">ref</a></p>\n');
    assert.strictEqual(md.render("snake_case_word and 2*3*4"), "<p>snake_case_word and 2<em>3</em>4</p>\n");
    assert.deepStrictEqual(md.toc("# A\n```\n# no\n```\n## B c\n"), [{ level: 1, text: "A", slug: "a" }, { level: 2, text: "B c", slug: "b-c" }]);
  });

  await check("kv", async () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "ov-kv-"));
    const file = path.join(dir, "sub", "db.json");
    const db = kv.open(file, { flushMs: -1 });
    db.set("a", { n: 1 }).set("b:1", [1, 2]).set("b:2", "x");
    assert.deepStrictEqual(db.get("a"), { n: 1 });
    const copy = db.get("a");
    copy.n = 5;
    assert.strictEqual(db.get("a").n, 1);
    assert.deepStrictEqual([...db.keys("b:")], ["b:1", "b:2"]);
    assert.strictEqual(db.incr("count"), 1);
    assert.strictEqual(db.incr("count", 4), 5);
    assert.strictEqual(db.delete("b:2"), true);
    assert.strictEqual(db.delete("nope"), false);
    db.set("short", 1, { ttl: 300 });
    db.flush();
    const again = kv.open(file, { flushMs: -1 });
    assert.deepStrictEqual([...again.keys()], ["a", "b:1", "count", "short"]);
    await new Promise((r) => setTimeout(r, 450));
    assert.strictEqual(again.get("short", "gone"), "gone");
    assert.strictEqual(again.size, 3);
    assert.throws(() => db.set(1, 1), TypeError);
    assert.deepStrictEqual(fs.readdirSync(path.dirname(file)), ["db.json"]);
    fs.rmSync(dir, { recursive: true, force: true });
  });

  await check("cli", () => {
    const t = cli.table([{ name: "alpha", n: 1 }, { name: "b", n: 22 }], { align: { n: "right" } });
    assert.strictEqual(t, "name    n\nalpha   1\nb      22");
    const boxed = cli.table([["a", "bb"], ["ccc", "d"]], { border: "box" });
    assert.strictEqual(boxed, "┌─────┬────┐\n│ a   │ bb │\n│ ccc │ d  │\n└─────┴────┘");
    assert.strictEqual(cli.width("日本"), 4);
    const spec = { flags: { port: { alias: "p", type: "number", default: 80 }, verbose: { alias: "v", type: "boolean" }, tag: { type: "string", multiple: true }, name: { required: true } }, positional: [{ name: "file", required: true }] };
    const r = cli.parseArgs(["a.txt", "-p", "8080", "-v", "--tag=x", "--tag", "y", "--name", "n", "--", "-z"], spec);
    assert.deepStrictEqual(r.values, { port: 8080, verbose: true, tag: ["x", "y"], name: "n", file: "a.txt" });
    assert.deepStrictEqual(r._, ["a.txt", "-z"]);
    assert.deepStrictEqual(r.errors, []);
    const bad = cli.parseArgs(["--port", "abc", "--nope", "-q"], spec);
    assert.deepStrictEqual(bad.errors, ["Flag --port expects a number, got 'abc'", "Unknown flag --nope", "Unknown flag -q", "Missing argument <file>", "Missing required flag --name"]);
    assert.deepStrictEqual(cli.parseArgs(["--no-verbose"], { flags: { verbose: { type: "boolean", default: true } } }).values, { verbose: false });
    const h = cli.help({ name: "tool", description: "A tool", flags: spec.flags, positional: spec.positional, commands: { run: "Run it" } });
    assert.ok(h.includes("Usage\n  tool <command> <file> [options]"));
    assert.ok(h.includes("-p, --port <number>"));
    assert.ok(h.includes("(default: 80)"));
    const writes = [];
    const bar = cli.progress(4, { stream: { isTTY: false, write: (s) => writes.push(s) }, width: 4 });
    bar.tick(2); bar.tick(2);
    assert.deepStrictEqual(writes, ["████ 100%\n"]);
  });

  console.log(results.join("\n"));
  if (results.some((r) => r.startsWith("FAIL"))) process.exitCode = 1;
})();
