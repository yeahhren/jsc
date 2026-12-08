"use strict";
const fs = require("node:fs");
const fsp = require("node:fs/promises");
const path = require("node:path");
const cp = require("node:child_process");
const { Blob } = require("overture:blob");

class ShellError extends Error {
  constructor(result, cmdText) {
    super("Failed with exit code " + result.exitCode);
    this.name = "ShellError";
    this.exitCode = result.exitCode;
    this.stdout = result.stdout;
    this.stderr = result.stderr;
    this.info = { exitCode: result.exitCode, stderr: result.stderr, stdout: result.stdout, cmd: cmdText };
  }
  text(enc) { return this.stdout.toString(enc); }
  json() { return JSON.parse(this.stdout.toString()); }
  arrayBuffer() { return this.stdout.buffer.slice(this.stdout.byteOffset, this.stdout.byteOffset + this.stdout.length); }
  bytes() { return new Uint8Array(this.stdout); }
  blob() { return new Blob([this.stdout]); }
}

class ShellOutput {
  constructor(stdout, stderr, exitCode) { this.stdout = stdout; this.stderr = stderr; this.exitCode = exitCode; }
  text(enc) { return this.stdout.toString(enc); }
  json() { return JSON.parse(this.stdout.toString()); }
  arrayBuffer() { return this.stdout.buffer.slice(this.stdout.byteOffset, this.stdout.byteOffset + this.stdout.length); }
  bytes() { return new Uint8Array(this.stdout); }
  blob() { return new Blob([this.stdout]); }
}

const RAW = Symbol("raw");

function escapeArg(s) {
  s = String(s);
  if (s === "") return "''";
  if (/^[A-Za-z0-9_\-./:=@%+,]+$/.test(s)) return s;
  return "'" + s.replace(/'/g, "'\\''") + "'";
}

function interpolate(strings, values) {
  let out = strings[0];
  for (let i = 0; i < values.length; i += 1) {
    let v = values[i];
    let text;
    if (v && typeof v === "object" && v[RAW] !== undefined) text = v[RAW];
    else if (v && typeof v === "object" && typeof v.raw === "string" && Object.keys(v).length === 1) text = v.raw;
    else if (Array.isArray(v)) text = v.map((x) => escapeArg(x)).join(" ");
    else if (v === undefined || v === null) text = escapeArg(String(v));
    else if (typeof v === "object" && typeof v.text === "function" && v.constructor && /ShellPromise/.test(v.constructor.name)) text = escapeArg("");
    else text = escapeArg(v);
    out += text + strings[i + 1];
  }
  return out;
}

function tokenize(src, env) {
  const toks = [];
  let i = 0;
  const n = src.length;
  const isSp = (c) => c === " " || c === "\t" || c === "\n" || c === "\r";
  while (i < n) {
    const c = src[i];
    if (isSp(c)) { i++; continue; }
    if (c === "#") { while (i < n && src[i] !== "\n") i++; continue; }
    const two = src.slice(i, i + 2);
    if (two === "&&" || two === "||" || two === ">>" || two === "2>" && src[i + 2] !== ">" || two === "&>") {
      if (two === "2>" && src[i + 2] === "&") { toks.push({ op: "2>&1" }); i += 4; continue; }
      toks.push({ op: two }); i += 2; continue;
    }
    if (c === "|" || c === ";" || c === ">" || c === "<" || c === "&" || c === "(" || c === ")") { toks.push({ op: c }); i++; continue; }
    let word = "", quoted = false, glob = false, any = false;
    while (i < n && !isSp(src[i]) && !"|;<>&()".includes(src[i])) {
      const ch = src[i];
      if (ch === "'") { quoted = true; any = true; i++; while (i < n && src[i] !== "'") word += src[i++]; i++; }
      else if (ch === '"') {
        quoted = true; any = true; i++;
        while (i < n && src[i] !== '"') {
          if (src[i] === "\\" && '"\\$`'.includes(src[i + 1])) { word += src[i + 1]; i += 2; }
          else if (src[i] === "$") { const r = expandVar(src, i, env); word += r.text; i = r.next; }
          else word += src[i++];
        }
        i++;
      }
      else if (ch === "\\") { word += src[i + 1] === undefined ? "" : src[i + 1]; any = true; i += 2; }
      else if (ch === "$") { const r = expandVar(src, i, env); word += r.text; any = true; i = r.next; }
      else if (ch === "~" && word === "" && (i + 1 >= n || src[i + 1] === "/" || isSp(src[i + 1]))) { word += env.HOME || env.USERPROFILE || "~"; any = true; i++; }
      else { if (ch === "*" || ch === "?" || ch === "[") glob = true; word += ch; any = true; i++; }
    }
    if (any) toks.push({ word, quoted, glob: glob && !quoted });
  }
  return toks;
}

function expandVar(src, i, env) {
  if (src[i + 1] === "{") {
    const end = src.indexOf("}", i);
    const name = src.slice(i + 2, end);
    return { text: env[name] === undefined ? "" : env[name], next: end + 1 };
  }
  let j = i + 1;
  if (src[j] === "?") return { text: String(env.__status || 0), next: j + 1 };
  while (j < src.length && /[A-Za-z0-9_]/.test(src[j])) j++;
  if (j === i + 1) return { text: "$", next: i + 1 };
  const name = src.slice(i + 1, j);
  return { text: env[name] === undefined ? "" : env[name], next: j };
}

function parse(toks) {
  let p = 0;
  const peekOp = (o) => toks[p] && toks[p].op === o;
  function list() {
    let left = andor();
    const items = [left];
    while (toks[p] && (toks[p].op === ";" || toks[p].op === "&")) { p++; if (p >= toks.length || toks[p].op === ")") break; items.push(andor()); }
    return items.length === 1 ? left : { type: "seq", items };
  }
  function andor() {
    let left = pipeline();
    while (toks[p] && (toks[p].op === "&&" || toks[p].op === "||")) {
      const op = toks[p++].op;
      left = { type: op === "&&" ? "and" : "or", left, right: pipeline() };
    }
    return left;
  }
  function pipeline() {
    const parts = [command()];
    while (peekOp("|")) { p++; parts.push(command()); }
    return parts.length === 1 ? parts[0] : { type: "pipe", parts };
  }
  function command() {
    if (peekOp("(")) { p++; const inner = list(); if (peekOp(")")) p++; return { type: "sub", inner }; }
    const cmd = { type: "cmd", assigns: [], argv: [], redirs: [] };
    while (p < toks.length) {
      const t = toks[p];
      if (t.op) {
        if ([">", ">>", "<", "2>", "&>", "2>&1"].includes(t.op)) {
          p++;
          if (t.op === "2>&1") { cmd.redirs.push({ op: "2>&1" }); continue; }
          const target = toks[p++];
          cmd.redirs.push({ op: t.op, target: target && target.word });
          continue;
        }
        break;
      }
      if (cmd.argv.length === 0 && /^[A-Za-z_][A-Za-z0-9_]*=/.test(t.word) && !t.quoted) { const eq = t.word.indexOf("="); cmd.assigns.push([t.word.slice(0, eq), t.word.slice(eq + 1)]); p++; continue; }
      cmd.argv.push(t); p++;
    }
    return cmd;
  }
  const tree = list();
  return tree;
}

function globToRe(g) {
  let re = "^";
  for (let i = 0; i < g.length; i++) {
    const c = g[i];
    if (c === "*") re += "[^/\\\\]*";
    else if (c === "?") re += "[^/\\\\]";
    else if (c === "[") { const j = g.indexOf("]", i); if (j < 0) re += "\\["; else { re += g.slice(i, j + 1); i = j; } }
    else re += c.replace(/[.+^${}()|\\]/g, "\\$&");
  }
  return new RegExp(re + "$");
}

function expandGlob(word, cwd) {
  const dir = path.dirname(word), base = path.basename(word);
  const d = path.resolve(cwd, dir === "." && !word.startsWith("./") ? "." : dir);
  let names;
  try { names = fs.readdirSync(d); } catch { return [word]; }
  const re = globToRe(base);
  const hits = names.filter((x) => re.test(x) && (base.startsWith(".") || !x.startsWith("."))).sort();
  if (!hits.length) return [word];
  return hits.map((x) => (dir === "." && !word.startsWith("./") ? x : dir + "/" + x));
}

const builtins = {
  echo(args, ctx) {
    let nl = true; let a = args;
    if (a[0] === "-n") { nl = false; a = a.slice(1); }
    ctx.out(a.join(" ") + (nl ? "\n" : ""));
    return 0;
  },
  pwd(args, ctx) { ctx.out(ctx.cwd + "\n"); return 0; },
  cd(args, ctx) {
    const t = path.resolve(ctx.cwd, args[0] || ctx.env.HOME || ctx.env.USERPROFILE || ".");
    try { if (!fs.statSync(t).isDirectory()) throw 0; } catch { ctx.err("cd: " + (args[0] || t) + ": No such file or directory\n"); return 1; }
    ctx.cwd = t; ctx.shared.cwd = t; return 0;
  },
  export(args, ctx) { for (const a of args) { const i = a.indexOf("="); if (i > 0) { ctx.env[a.slice(0, i)] = a.slice(i + 1); ctx.shared.env[a.slice(0, i)] = a.slice(i + 1); } } return 0; },
  true() { return 0; },
  false() { return 1; },
  exit(args, ctx) { ctx.shared.exit = args[0] === undefined ? 0 : Number(args[0]); return ctx.shared.exit; },
  cat(args, ctx) {
    if (!args.length) { ctx.out(ctx.stdin); return 0; }
    let code = 0;
    for (const a of args) { try { ctx.out(fs.readFileSync(path.resolve(ctx.cwd, a))); } catch { ctx.err("cat: " + a + ": No such file or directory\n"); code = 1; } }
    return code;
  },
  ls(args, ctx) {
    const flags = args.filter((a) => a.startsWith("-")).join("");
    const targets = args.filter((a) => !a.startsWith("-"));
    let code = 0;
    for (const t of targets.length ? targets : ["."]) {
      try {
        const p = path.resolve(ctx.cwd, t);
        const st = fs.statSync(p);
        if (!st.isDirectory()) { ctx.out(t + "\n"); continue; }
        let names = fs.readdirSync(p).sort();
        if (!flags.includes("a")) names = names.filter((x) => !x.startsWith("."));
        ctx.out(names.map((x) => x + "\n").join(""));
      } catch { ctx.err("ls: " + t + ": No such file or directory\n"); code = 1; }
    }
    return code;
  },
  mkdir(args, ctx) {
    const rec = args.includes("-p");
    let code = 0;
    for (const a of args.filter((x) => !x.startsWith("-"))) { try { fs.mkdirSync(path.resolve(ctx.cwd, a), { recursive: rec }); } catch (e) { ctx.err("mkdir: " + a + ": " + (e.code === "EEXIST" ? "File exists" : "No such file or directory") + "\n"); code = 1; } }
    return code;
  },
  rm(args, ctx) {
    const f = args.filter((a) => a.startsWith("-")).join("");
    let code = 0;
    for (const a of args.filter((x) => !x.startsWith("-"))) { try { fs.rmSync(path.resolve(ctx.cwd, a), { recursive: f.includes("r") || f.includes("R"), force: f.includes("f") }); } catch (e) { ctx.err("rm: " + a + ": No such file or directory\n"); code = 1; } }
    return code;
  },
  mv(args, ctx) { try { fs.renameSync(path.resolve(ctx.cwd, args[0]), path.resolve(ctx.cwd, args[1])); return 0; } catch { ctx.err("mv: cannot move\n"); return 1; } },
  cp(args, ctx) { try { fs.cpSync(path.resolve(ctx.cwd, args[args.length - 2]), path.resolve(ctx.cwd, args[args.length - 1]), { recursive: args.includes("-r") || args.includes("-R") }); return 0; } catch { ctx.err("cp: cannot copy\n"); return 1; } },
  touch(args, ctx) { for (const a of args) { const p = path.resolve(ctx.cwd, a); if (fs.existsSync(p)) fs.utimesSync(p, new Date(), new Date()); else fs.writeFileSync(p, ""); } return 0; },
  which(args, ctx) { const w = require("bun:bun").which(args[0], { cwd: ctx.cwd, PATH: ctx.env.PATH || ctx.env.Path }); if (w) { ctx.out(w + "\n"); return 0; } ctx.out(args[0] + " not found\n"); return 1; },
  basename(args, ctx) { ctx.out(path.basename(args[0]) + "\n"); return 0; },
  dirname(args, ctx) { ctx.out(path.dirname(args[0]) + "\n"); return 0; },
  seq(args, ctx) { const [a, b] = args.length === 1 ? [1, Number(args[0])] : [Number(args[0]), Number(args[1])]; let s = ""; for (let i = a; i <= b; i++) s += i + "\n"; ctx.out(s); return 0; },
  sleep(args) { return new Promise((r) => setTimeout(() => r(0), Number(args[0]) * 1000)); },
  yes(args, ctx) { ctx.out(((args[0] || "y") + "\n").repeat(1000)); return 0; },
};

async function runCmd(node, ctx) {
  const env = { ...ctx.env };
  for (const [k, v] of node.assigns) env[k] = v;
  const argv = [];
  for (const t of node.argv) {
    if (t.glob) argv.push(...expandGlob(t.word, ctx.cwd)); else argv.push(t.word);
  }
  let stdout = [], stderr = [];
  let outTo = null, errTo = null;
  let stdin = ctx.stdin;
  let mergeErr = false;
  for (const r of node.redirs) {
    if (r.op === ">" || r.op === ">>") { outTo = { file: path.resolve(ctx.cwd, r.target), append: r.op === ">>" }; if (r.target === "/dev/null") outTo = { null: true }; }
    else if (r.op === "2>") { errTo = { file: path.resolve(ctx.cwd, r.target), append: false }; if (r.target === "/dev/null") errTo = { null: true }; }
    else if (r.op === "&>") { outTo = { file: path.resolve(ctx.cwd, r.target), append: false }; errTo = outTo; }
    else if (r.op === "2>&1") mergeErr = true;
    else if (r.op === "<") stdin = fs.readFileSync(path.resolve(ctx.cwd, r.target));
  }
  const c = {
    cwd: ctx.cwd, env, shared: ctx.shared, stdin,
    out: (d) => stdout.push(Buffer.from(d)),
    err: (d) => (mergeErr ? stdout : stderr).push(Buffer.from(d)),
  };
  let code;
  if (!argv.length) { Object.assign(ctx.env, Object.fromEntries(node.assigns)); Object.assign(ctx.shared.env, Object.fromEntries(node.assigns)); code = 0; }
  else if (Object.prototype.hasOwnProperty.call(builtins, argv[0])) {
    code = await builtins[argv[0]](argv.slice(1), c);
    ctx.cwd = c.cwd;
  } else {
    const file = resolveExe(argv[0], c);
    const r = await new Promise((resolve) => {
      const child = cp.spawn(file, argv.slice(1), { cwd: ctx.cwd, env, stdio: ["pipe", "pipe", "pipe"] });
      const o = [], e = [];
      child.stdout.on("data", (d) => o.push(d));
      child.stderr.on("data", (d) => e.push(d));
      child.on("error", (err) => resolve({ code: 127, out: Buffer.alloc(0), err: Buffer.from("bun: command not found: " + argv[0] + "\n") }));
      child.on("close", (cc) => resolve({ code: cc === null ? 143 : cc, out: Buffer.concat(o), err: Buffer.concat(e) }));
      if (stdin && stdin.length) child.stdin.end(stdin); else child.stdin.end();
    });
    stdout.push(r.out); (mergeErr ? stdout : stderr).push(r.err);
    code = r.code;
  }
  let outBuf = Buffer.concat(stdout), errBuf = Buffer.concat(stderr);
  const sink = (to, buf) => { if (to.null) return; if (to.append) fs.appendFileSync(to.file, buf); else fs.writeFileSync(to.file, buf); };
  if (outTo) { sink(outTo, outBuf); outBuf = Buffer.alloc(0); }
  if (errTo) { if (errTo !== outTo || true) sink(errTo === outTo ? { file: errTo.file, append: true } : errTo, errBuf); errBuf = Buffer.alloc(0); }
  return { code, stdout: outBuf, stderr: errBuf };
}

function resolveExe(name, c) {
  if (name.includes("/") || name.includes("\\")) return path.resolve(c.cwd, name);
  const w = require("bun:bun").which(name, { cwd: c.cwd, PATH: c.env.PATH || c.env.Path });
  return w || name;
}

async function exec(node, ctx) {
  switch (node.type) {
    case "cmd": return runCmd(node, ctx);
    case "sub": return exec(node.inner, { ...ctx, env: { ...ctx.env } });
    case "seq": {
      let out = Buffer.alloc(0), err = Buffer.alloc(0), code = 0;
      for (const it of node.items) {
        const r = await exec(it, ctx);
        out = Buffer.concat([out, r.stdout]); err = Buffer.concat([err, r.stderr]); code = r.code;
        ctx.env.__status = code;
        if (ctx.shared.exit !== undefined) break;
      }
      return { code, stdout: out, stderr: err };
    }
    case "and": { const l = await exec(node.left, ctx); if (l.code !== 0 || ctx.shared.exit !== undefined) return l; ctx.env.__status = 0; const r = await exec(node.right, ctx); return { code: r.code, stdout: Buffer.concat([l.stdout, r.stdout]), stderr: Buffer.concat([l.stderr, r.stderr]) }; }
    case "or": { const l = await exec(node.left, ctx); if (l.code === 0 || ctx.shared.exit !== undefined) return l; ctx.env.__status = l.code; const r = await exec(node.right, ctx); return { code: r.code, stdout: Buffer.concat([l.stdout, r.stdout]), stderr: Buffer.concat([l.stderr, r.stderr]) }; }
    case "pipe": {
      let input = ctx.stdin, errs = [], last;
      for (let i = 0; i < node.parts.length; i++) {
        last = await exec(node.parts[i], { ...ctx, stdin: input });
        errs.push(last.stderr);
        input = last.stdout;
      }
      return { code: last.code, stdout: last.stdout, stderr: Buffer.concat(errs) };
    }
  }
  throw new Error("unsupported shell construct");
}

class ShellPromise {
  constructor(src, defaults) {
    this._src = src;
    this._cwd = defaults.cwd;
    this._env = defaults.env;
    this._quiet = false;
    this._throws = defaults.throws;
    this._p = null;
    this.stdin = { write() {}, end() {} };
  }
  _run() {
    if (this._p) return this._p;
    this._p = new Promise((resolve, reject) => {
      setTimeout(async () => {
        try {
          const env = { ...(this._env || process.env) };
          const shared = { cwd: this._cwd || process.cwd(), env, exit: undefined };
          const tree = parse(tokenize(this._src, env));
          const ctx = { cwd: shared.cwd, env, shared, stdin: Buffer.alloc(0) };
          const r = await exec(tree, ctx);
          const code = shared.exit !== undefined ? shared.exit : r.code;
          if (!this._quiet) { if (r.stdout.length) process.stdout.write(r.stdout); if (r.stderr.length) process.stderr.write(r.stderr); }
          const res = new ShellOutput(r.stdout, r.stderr, code);
          if (code !== 0 && this._throws) reject(new ShellError(res, this._src)); else resolve(res);
        } catch (e) { reject(e); }
      }, 0);
    });
    return this._p;
  }
  quiet() { this._quiet = true; return this; }
  nothrow() { this._throws = false; return this; }
  throws(v) { this._throws = !!v; return this; }
  cwd(p) { this._cwd = path.resolve(String(p)); return this; }
  env(e) { this._env = e ? { ...process.env, ...e } : undefined; return this; }
  async text(enc) { this._quiet = true; return (await this._run()).text(enc); }
  async json() { this._quiet = true; return (await this._run()).json(); }
  async arrayBuffer() { this._quiet = true; return (await this._run()).arrayBuffer(); }
  async blob() { this._quiet = true; return (await this._run()).blob(); }
  async bytes() { this._quiet = true; return (await this._run()).bytes(); }
  async *lines() { this._quiet = true; const t = (await this._run()).text(); for (const l of t.split(/\r?\n/)) if (l !== "") yield l; }
  then(a, b) { return this._run().then(a, b); }
  catch(b) { return this._run().catch(b); }
  finally(f) { return this._run().finally(f); }
}

function makeShell(defaults) {
  const sh = (strings, ...values) => new ShellPromise(typeof strings === "string" ? strings : interpolate(strings, values), defaults);
  sh.escape = (s) => escapeArg(s);
  sh.braces = (s) => { const m = /^(.*?)\{([^{}]*)\}(.*)$/.exec(s); return m ? m[2].split(",").map((x) => m[1] + x + m[3]) : [s]; };
  sh.cwd = (p) => { defaults.cwd = p ? path.resolve(String(p)) : undefined; return sh; };
  sh.env = (e) => { defaults.env = e ? { ...process.env, ...e } : undefined; return sh; };
  sh.nothrow = () => { defaults.throws = false; return sh; };
  sh.throws = (v) => { defaults.throws = !!v; return sh; };
  return sh;
}

class Shell {
  constructor() { return makeShell({ throws: true }); }
}

module.exports = { $: makeShell({ throws: true }), Shell, ShellPromise, ShellError };
