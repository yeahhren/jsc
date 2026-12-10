import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const repo = path.resolve(here, "..", "..");
const isWin = process.platform === "win32";

const opts = { runs: 3, filter: "", runtimes: ["overture", "bun", "node"], overture: "", base: "", out: path.join(os.tmpdir(), "overture-real"), build: true, buildArgs: [] };
for (let i = 2; i < process.argv.length; i++) {
  const a = process.argv[i];
  const next = () => process.argv[++i];
  if (a === "--runs") opts.runs = Number(next());
  else if (a === "--filter") opts.filter = next();
  else if (a === "--runtimes") opts.runtimes = next().split(",");
  else if (a === "--overture") opts.overture = path.resolve(next());
  else if (a === "--base") opts.base = path.resolve(next());
  else if (a === "--out") opts.out = path.resolve(next());
  else if (a === "--no-build") opts.build = false;
  else if (a === "-O") opts.buildArgs.push("-O", next());
  else {
    console.error("usage: node bench/real/run.mjs [--runs N] [--filter s] [--runtimes overture,bun,node] [--overture exe] [--base exe] [--out dir] [--no-build] [-O k=v]");
    process.exit(2);
  }
}
const profile = process.env.OVERTURE_PROFILE || "release";
const overture = opts.overture || path.join(repo, "target", isWin ? "x86_64-pc-windows-msvc" : "", profile, "overture" + (isWin ? ".exe" : ""));
const bun = process.env.BUN || (isWin ? path.join(os.homedir(), ".bun", "bin", "bun.exe") : "bun");
const node = process.execPath;
fs.mkdirSync(opts.out, { recursive: true });

const files = fs.readdirSync(here).filter((f) => /\.(js|ts)$/.test(f) && f !== "run.mjs").filter((f) => (opts.filter ? f.includes(opts.filter) : f !== "churn.js")).sort();

function measure(cmd, args) {
  if (isWin) {
    const r = spawnSync("powershell", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", path.join(here, "measure.ps1"), "-Exe", cmd, "-ArgLine", args.map((a) => (/\s/.test(a) ? `"${a}"` : a)).join(" ")], { cwd: here, encoding: "utf8", timeout: 600000, maxBuffer: 64 << 20 });
    const lines = (r.stdout || "").trim().split(/\r?\n/);
    const meta = lines.pop() || "";
    const m = /exit=(-?\d+) wall_ms=(\d+) peak_kb=(\d+)/.exec(meta);
    return { out: lines.filter((l) => l.trim()).pop() || "", exit: m ? +m[1] : -1, wall: m ? +m[2] : NaN, rss: m ? +m[3] : NaN, err: r.stderr };
  }
  const t = process.hrtime.bigint();
  const r = spawnSync("/usr/bin/time", ["-f", "%M", cmd, ...args], { cwd: here, encoding: "utf8", timeout: 600000 });
  const wall = Number(process.hrtime.bigint() - t) / 1e6;
  const rss = Number((r.stderr || "").trim().split("\n").pop());
  return { out: (r.stdout || "").trim().split("\n").pop() || "", exit: r.status, wall, rss, err: r.stderr };
}

function command(rt, file) {
  const name = file.replace(/\.(js|ts)$/, "");
  if (rt === "overture" || rt === "base") return [path.join(opts.out, name + (rt === "base" ? "_base" : "") + (isWin ? ".exe" : "")), []];
  if (rt === "bun") return [bun, [file]];
  return [node, file.endsWith(".ts") ? ["--experimental-transform-types", "--no-warnings", file] : [file]];
}

const median = (xs) => {
  const s = xs.filter((x) => Number.isFinite(x)).sort((a, b) => a - b);
  return s.length ? s[(s.length - 1) >> 1] : NaN;
};

const results = [];
for (const file of files) {
  const name = file.replace(/\.(js|ts)$/, "");
  const row = { name, build: NaN, size: NaN, rt: {} };
  for (const rt of ["overture", "base"]) {
    if (!opts.runtimes.includes(rt) || !opts.build) continue;
    const exe = command(rt, file)[0];
    fs.rmSync(exe, { force: true });
    const t = Date.now();
    const b = spawnSync(rt === "base" ? opts.base : overture, ["build", file, "-o", exe, ...opts.buildArgs], { cwd: here, encoding: "utf8", timeout: 600000 });
    if (rt === "overture") row.build = Date.now() - t;
    if (!fs.existsSync(exe)) {
      console.error(`build failed (${rt}): ${file}\n${(b.stdout || "") + (b.stderr || "")}`.slice(0, 4000));
    } else if (rt === "overture") row.size = fs.statSync(exe).size;
  }
  const samples = {};
  for (const rt of opts.runtimes) samples[rt] = [];
  for (let r = 0; r < opts.runs; r++) {
    for (const rt of opts.runtimes) {
      const [cmd, args] = command(rt, file);
      if ((rt === "overture" || rt === "base") && !fs.existsSync(cmd)) continue;
      samples[rt].push(measure(cmd, args));
    }
  }
  for (const rt of opts.runtimes) {
    const s = samples[rt];
    if (!s.length) { row.rt[rt] = { out: "BUILD FAIL", time: NaN, wall: NaN, rss: NaN }; continue; }
    const out = s[s.length - 1].out;
    const fields = out.split(" ");
    row.rt[rt] = {
      out,
      check: fields.slice(0, -1).join(" "),
      exit: s[s.length - 1].exit,
      time: median(s.map((x) => Number(x.out.split(" ").pop()))),
      wall: median(s.map((x) => x.wall)),
      rss: median(s.map((x) => x.rss)),
      err: s[s.length - 1].err,
    };
  }
  results.push(row);
  const ref = row.rt.node?.check;
  const parts = opts.runtimes.map((rt) => `${rt}=${row.rt[rt].time}ms/${row.rt[rt].wall}ms/${Math.round(row.rt[rt].rss / 1024)}MB${ref && row.rt[rt].check !== ref ? " MISMATCH" : ""}`);
  console.error(`${name}: ${parts.join(" ")}`);
}

const fmt = (x) => (Number.isFinite(x) ? String(Math.round(x)) : "-");
const ratio = (a, b) => (Number.isFinite(a) && Number.isFinite(b) && b > 0 ? (a / b).toFixed(2) : "-");
const rts = opts.runtimes;
const lines = [];
lines.push("| workload | " + rts.map((r) => r + " ms").join(" | ") + (rts.includes("overture") ? " | ov/bun | ov/node" : "") + " | " + rts.map((r) => r + " wall").join(" | ") + " | " + rts.map((r) => r + " MB").join(" | ") + " | match |");
lines.push("|" + " --- |".repeat(1 + rts.length * 3 + (rts.includes("overture") ? 2 : 0) + 1));
for (const row of results) {
  const ref = row.rt.node?.check;
  const mism = rts.filter((r) => ref && row.rt[r].check !== ref);
  const ov = row.rt.overture;
  lines.push(`| ${row.name} | ` + rts.map((r) => fmt(row.rt[r].time)).join(" | ") + (ov ? ` | ${ratio(ov.time, row.rt.bun?.time)} | ${ratio(ov.time, row.rt.node?.time)}` : "") + " | " + rts.map((r) => fmt(row.rt[r].wall)).join(" | ") + " | " + rts.map((r) => fmt(row.rt[r].rss / 1024)).join(" | ") + ` | ${mism.length ? "MISMATCH " + mism.join(",") : "ok"} |`);
}
console.log(lines.join("\n"));
for (const row of results) {
  const ref = row.rt.node?.check;
  for (const r of rts) if (ref && row.rt[r].check !== ref) console.log(`\n${row.name} ${r}: ${row.rt[r].out}\n${row.name} node: ${row.rt.node.out}\n${(row.rt[r].err || "").slice(0, 2000)}`);
}
const ovBuild = results.filter((r) => Number.isFinite(r.build));
if (ovBuild.length) console.log("\nbuild ms / exe KB: " + ovBuild.map((r) => `${r.name}=${r.build}/${fmt(r.size / 1024)}`).join(" "));
fs.writeFileSync(path.join(opts.out, "results.json"), JSON.stringify(results, null, 2));
