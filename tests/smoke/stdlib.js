const assert = require("node:assert");
const A = require("overture/async");
const { LRUCache } = require("overture/cache");
const { s } = require("overture/schema");
const id = require("overture/id");
const U = require("overture/units");
const csv = require("overture/csv");
const D = require("overture/diff");
const T = require("overture/template");
const { signal, computed, effect, batch, store } = require("overture/signals");
const C = require("overture/color");

const results = [];
const check = (name, fn) => {
  try { fn(); results.push("ok " + name); } catch (e) { results.push("FAIL " + name + ": " + e.message); }
};
const checkAsync = async (name, fn) => {
  try { await fn(); results.push("ok " + name); } catch (e) { results.push("FAIL " + name + ": " + e.message); }
};

check("units", () => {
  assert.strictEqual(U.parseDuration("1h 30m"), 5400000);
  assert.strictEqual(U.parseDuration("2.5s"), 2500);
  assert.strictEqual(U.parseDuration("3 days"), 259200000);
  assert.strictEqual(U.formatDuration(3723000), "1h 2m 3s");
  assert.strictEqual(U.formatDuration(1500), "1s 500ms");
  assert.strictEqual(U.formatDuration(250), "250ms");
  assert.strictEqual(U.parseBytes("1.5 MB"), 1500000);
  assert.strictEqual(U.parseBytes("2KiB"), 2048);
  assert.strictEqual(U.formatBytes(1536, { binary: true }), "1.5 KiB");
  assert.strictEqual(U.formatBytes(999), "999 B");
  assert.strictEqual(U.formatBytes(1234567), "1.2 MB");
  assert.strictEqual(U.formatNumber(1234567.891, { digits: 2 }), "1,234,567.89");
  assert.strictEqual(U.relativeTime(1000, 61000), "1 minute ago");
  assert.strictEqual(U.relativeTime(7200000, 0), "in 2 hours");
  assert.strictEqual(U.pluralize(1, "file"), "1 file");
  assert.strictEqual(U.pluralize(3, "file"), "3 files");
  assert.throws(() => U.parseDuration("abc"), SyntaxError);
});

check("id", () => {
  const n = id.nanoid();
  assert.strictEqual(n.length, 21);
  assert.ok(/^[\w-]+$/.test(n));
  assert.strictEqual(id.nanoid(8, "ab").length, 8);
  assert.ok(/^[ab]+$/.test(id.nanoid(30, "ab")));
  const a = id.ulid(1700000000000);
  const b = id.ulid(1700000000000);
  assert.strictEqual(a.length, 26);
  assert.ok(a < b);
  assert.strictEqual(id.decodeUlidTime(a), 1700000000000);
  assert.ok(/^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/.test(id.uuidv7()));
  assert.ok(id.uuidv7(1000) < id.uuidv7(2000));
  assert.ok(/^[0-9a-f-]{36}$/.test(id.uuidv4()));
  assert.strictEqual(id.slug("Héllo, Wörld! 2024"), "hello-world-2024");
  assert.strictEqual(id.slug("  --a b--  "), "a-b");
});

check("csv", () => {
  const rows = csv.parse('a,b,c\n1,"x,y",3\n"he said ""hi""",,\n');
  assert.deepStrictEqual(rows, [["a", "b", "c"], ["1", "x,y", "3"], ['he said "hi"', "", ""]]);
  assert.deepStrictEqual(csv.parse("n,v\r\na,1\r\nb,2", { header: true }), [{ n: "a", v: "1" }, { n: "b", v: "2" }]);
  assert.strictEqual(csv.stringify([{ a: 1, b: "x,y" }, { a: 2, b: 'q"r' }]), 'a,b\n1,"x,y"\n2,"q""r"\n');
  assert.deepStrictEqual(csv.parse(csv.stringify([["a\nb", "c"]])), [["a\nb", "c"]]);
  assert.throws(() => csv.parse('"open'), SyntaxError);
  assert.deepStrictEqual(csv.parse("a;b\n1;2", { delimiter: ";" }), [["a", "b"], ["1", "2"]]);
});

check("diff", () => {
  const a = "one\ntwo\nthree\nfour\n";
  const b = "one\n2\nthree\nfour\nfive\n";
  const ops = D.diffLines(a, b).map((o) => (o.type === "equal" ? " " : o.type === "delete" ? "-" : "+") + o.value);
  assert.deepStrictEqual(ops, [" one", "-two", "+2", " three", " four", "+five"]);
  const patch = D.unifiedPatch(a, b, { oldName: "x", newName: "y" });
  assert.ok(patch.startsWith("--- x\n+++ y\n@@ -1,4 +1,5 @@\n"));
  assert.strictEqual(D.applyPatch(a, patch), b);
  assert.strictEqual(D.unifiedPatch(a, a), "");
  assert.deepStrictEqual(D.diffWords("a b c", "a x c").filter((o) => o.type !== "equal").map((o) => o.type[0] + o.value), ["db", "ix"]);
  const long = Array.from({ length: 40 }, (_, i) => "line" + i).join("\n") + "\n";
  const edited = long.replace("line5\n", "five\n").replace("line30\n", "thirty\n");
  const p2 = D.unifiedPatch(long, edited);
  assert.strictEqual((p2.match(/^@@/gm) || []).length, 2);
  assert.strictEqual(D.applyPatch(long, p2), edited);
});

check("template", () => {
  assert.strictEqual(T.render("Hi {{name}}!", { name: "<b>" }), "Hi &lt;b&gt;!");
  assert.strictEqual(T.render("{{{h}}} {{&h}}", { h: "<i>" }), "<i> <i>");
  assert.strictEqual(T.render("{{#items}}[{{.}}]{{/items}}", { items: [1, 2, 3] }), "[1][2][3]");
  assert.strictEqual(T.render("{{#user}}{{name}}:{{age}}{{/user}}", { user: { name: "a", age: 3 } }), "a:3");
  assert.strictEqual(T.render("{{^none}}empty{{/none}}{{#none}}x{{/none}}", { none: [] }), "empty");
  assert.strictEqual(T.render("{{a.b.c}}", { a: { b: { c: 7 } } }), "7");
  assert.strictEqual(T.render("{{> p}}-{{x}}", { x: 1 }, { partials: { p: "P{{x}}" } }), "P1-1");
  assert.strictEqual(T.render("{{! note }}ok", {}), "ok");
  assert.strictEqual(T.render("<%v%>", { v: 5 }, { delimiters: ["<%", "%>"] }), "5");
  assert.throws(() => T.render("{{#a}}x", {}), SyntaxError);
});

check("color", () => {
  assert.strictEqual(C.parse("#f00").hex(), "#ff0000");
  assert.strictEqual(C.parse("rgb(0, 128, 255)").hex(), "#0080ff");
  assert.strictEqual(C.parse("hsl(120, 100%, 50%)").hex(), "#00ff00");
  assert.strictEqual(C.parse("rebeccapurple".replace("rebeccapurple", "purple")).rgb(), "rgb(128, 0, 128)");
  assert.strictEqual(C.parse("#11223380").rgb(), "rgba(17, 34, 51, 0.502)");
  assert.strictEqual(C.parse("#000").contrast("#fff").toFixed(1), "21.0");
  assert.strictEqual(C.parse("#fff").readableOn("#000").hex(), "#ffffff");
  assert.strictEqual(C.parse("red").mix("blue").hex(), "#800080");
  assert.strictEqual(C.parse("#808080").invert().hex(), "#7f7f7f");
  assert.strictEqual(C.parse("red").hsl(), "hsl(0, 100%, 50%)");
  assert.strictEqual(C.parse("#ff0000").lighten(0.25).hex(), "#ff8080");
  assert.throws(() => C.parse("nope"), SyntaxError);
  const p = C.paint(true);
  assert.strictEqual(p.red.bold("x"), "\x1b[31m\x1b[1mx\x1b[22m\x1b[39m");
  assert.strictEqual(C.stripAnsi(p.hex("#00ff00")("go")), "go");
  assert.strictEqual(C.paint(false).red("x"), "x");
});

check("cache", () => {
  const evicted = [];
  const c = new LRUCache({ max: 2, onEvict: (k, v, why) => evicted.push(k + ":" + why) });
  c.set("a", 1).set("b", 2);
  assert.strictEqual(c.get("a"), 1);
  c.set("c", 3);
  assert.deepStrictEqual([...c.keys()], ["c", "a"]);
  assert.strictEqual(c.get("b"), undefined);
  assert.deepStrictEqual(evicted, ["b:evicted"]);
  assert.strictEqual(c.hits, 1);
  assert.strictEqual(c.misses, 1);
  const w = new LRUCache({ maxSize: 10, sizeOf: (v) => v.length });
  w.set("x", "aaaa").set("y", "bbbb").set("z", "cccc");
  assert.strictEqual(w.has("x"), false);
  assert.strictEqual(w.weight, 8);
  w.set("big", "x".repeat(11));
  assert.strictEqual(w.has("big"), false);
});

check("schema", () => {
  const User = s.object({
    name: s.string().min(2).trim(),
    age: s.number().int().min(0).default(18),
    email: s.string().email().optional(),
    tags: s.array(s.string()).max(2).default(() => []),
    role: s.enum(["admin", "user"]),
  });
  assert.deepStrictEqual(User.parse({ name: "  Ann ", role: "user", extra: 1 }), { name: "Ann", age: 18, tags: [], role: "user" });
  const bad = User.safeParse({ name: "A", age: 1.5, email: "x", tags: ["a", 1, "c"], role: "root" });
  assert.strictEqual(bad.success, false);
  const msgs = bad.error.issues.map((i) => i.path.join(".") + "|" + i.message);
  assert.deepStrictEqual(msgs, [
    "name|Must be at least 2 characters",
    "age|Must be an integer",
    "email|Invalid email",
    "tags.1|Expected string, received number",
    "tags|Must contain at most 2 items",
    'role|Expected one of "admin" | "user", received "root"',
  ]);
  assert.strictEqual(s.object({ a: s.string() }).strict().safeParse({ a: "x", b: 1 }).success, false);
  assert.deepStrictEqual(s.object({ a: s.string() }).passthrough().parse({ a: "x", b: 1 }), { a: "x", b: 1 });
  assert.strictEqual(s.union([s.string(), s.number()]).parse(5), 5);
  assert.strictEqual(s.number().coerce().parse("42"), 42);
  assert.strictEqual(s.string().transform((v) => v.length).parse("four"), 4);
  assert.strictEqual(s.number().refine((n) => n % 2 === 0, "even").safeParse(3).error.issues[0].message, "even");
  assert.deepStrictEqual(s.record(s.number()).parse({ a: 1 }), { a: 1 });
  assert.deepStrictEqual(s.tuple([s.string(), s.number()]).parse(["a", 1]), ["a", 1]);
  assert.strictEqual(s.string().nullable().parse(null), null);
  assert.ok(s.date().parse("2024-01-02") instanceof Date);
  assert.deepStrictEqual(User.pick("name", "role").parse({ name: "Bo", role: "admin" }), { name: "Bo", role: "admin" });
  assert.throws(() => User.parse({}), (e) => e.name === "ValidationError" && e.issues.length === 2);
});

check("signals", () => {
  const a = signal(1);
  const b = signal(2);
  const sum = computed(() => a.value + b.value);
  const seen = [];
  const stop = effect(() => { seen.push(sum.value); });
  a.value = 10;
  batch(() => { a.value = 20; b.value = 30; });
  assert.deepStrictEqual(seen, [3, 12, 50]);
  stop();
  a.value = 99;
  assert.strictEqual(seen.length, 3);
  assert.strictEqual(sum.peek(), 129);
  a.value = 99;
  const log = [];
  const cleanup = signal(0);
  const off = effect(() => { const v = cleanup.value; log.push("run" + v); return () => log.push("clean" + v); });
  cleanup.value = 1;
  off();
  assert.deepStrictEqual(log, ["run0", "clean0", "run1", "clean1"]);
  const st = store({ n: 1 });
  const out = [];
  effect(() => out.push(st.n));
  st.n = 2;
  assert.deepStrictEqual(out, [1, 2]);
  assert.throws(() => { sum.value = 1; }, TypeError);
});

(async () => {
  await checkAsync("async", async () => {
    const order = [];
    const lim = A.limit(2);
    let active = 0;
    let peak = 0;
    await Promise.all([1, 2, 3, 4, 5].map((n) => lim(async () => { active++; peak = Math.max(peak, active); await A.sleep(5); active--; order.push(n); })));
    assert.strictEqual(peak, 2);
    assert.strictEqual(order.length, 5);
    assert.deepStrictEqual(await A.map([3, 1, 2], async (n) => { await A.sleep(n); return n * 2; }, { concurrency: 2 }), [6, 2, 4]);
    let tries = 0;
    const r = await A.retry(async (n) => { tries++; if (n < 2) throw new Error("no"); return "yes"; }, { delay: 1, jitter: false });
    assert.deepStrictEqual([r, tries], ["yes", 3]);
    await assert.rejects(A.retry(async () => { throw new Error("always"); }, { retries: 1, delay: 1 }), /always/);
    await assert.rejects(A.timeout(A.sleep(50), 5), (e) => e.name === "TimeoutError");
    assert.strictEqual(await A.timeout(A.sleep(50), 5, "fb"), "fb");
    const m = new A.Mutex();
    const trace = [];
    await Promise.all([1, 2].map((n) => m.run(async () => { trace.push("in" + n); await A.sleep(3); trace.push("out" + n); })));
    assert.deepStrictEqual(trace, ["in1", "out1", "in2", "out2"]);
    const calls = [];
    const d = A.debounce((v) => calls.push(v), 10);
    d(1); d(2); d(3);
    await A.sleep(30);
    assert.deepStrictEqual(calls, [3]);
    let n = 0;
    const memo = A.memoize(async (x) => { n++; return x * 2; });
    assert.deepStrictEqual([await memo(2), await memo(2)], [4, 4]);
    assert.strictEqual(n, 1);
    const ch = new A.Channel(1);
    const got = [];
    const consumer = (async () => { for await (const v of ch) got.push(v); })();
    for (let i = 0; i < 4; i++) await ch.send(i);
    ch.close();
    await consumer;
    assert.deepStrictEqual(got, [0, 1, 2, 3]);
    const q = new A.Queue({ concurrency: 1 });
    const qo = [];
    q.add(async () => { await A.sleep(5); qo.push("a"); });
    q.add(async () => { qo.push("b"); });
    await q.onIdle();
    assert.deepStrictEqual(qo, ["a", "b"]);
    const chunks = [];
    for await (const c of A.batch([1, 2, 3, 4, 5], 2)) chunks.push(c);
    assert.deepStrictEqual(chunks, [[1, 2], [3, 4], [5]]);
    const st = await A.settle([Promise.resolve(1), Promise.reject(new Error("x"))]);
    assert.deepStrictEqual([st.values, st.errors.length], [[1], 1]);
  });
  console.log(results.join("\n"));
  if (results.some((r) => r.startsWith("FAIL"))) process.exitCode = 1;
})();
