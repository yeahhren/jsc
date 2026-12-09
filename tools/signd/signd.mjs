import http from "node:http";
import { spawn } from "node:child_process";
import { createHash, randomUUID } from "node:crypto";
import { mkdir, writeFile, readFile, rm, appendFile } from "node:fs/promises";
import { existsSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { createVerifier } from "./jwt.mjs";

const env = process.env;
const home = env.SIGND_HOME || join(env.LOCALAPPDATA || tmpdir(), "overture-signd");
const config = existsSync(join(home, "config.json")) ? JSON.parse((await readFile(join(home, "config.json"), "utf8")).replace(/^﻿/, "")) : {};
const cfg = (k, d) => env[`SIGND_${k.toUpperCase()}`] ?? config[k] ?? d;

const port = Number(cfg("port", 8443));
const maxBytes = Number(cfg("max_mb", 400)) * 1024 * 1024;
const timestampUrl = cfg("timestamp_url", "http://ts.ssl.com");
const thumbprint = String(cfg("thumbprint", "")).replace(/\s/g, "").toUpperCase();
const csp = cfg("csp", "");
const container = cfg("container", "");
const dryRun = cfg("mode", "real") === "dry";
const policy = {
  audience: cfg("audience", "overture-signd"),
  repository: cfg("repository", "yeahhren/overture"),
  refs: String(cfg("refs", "refs/heads/production")).split(","),
  events: String(cfg("events", "push,workflow_dispatch")).split(","),
  workflows: String(cfg("workflows", "yeahhren/overture/.github/workflows/release.yml@refs/heads/production")).split(","),
  issuer: cfg("issuer", undefined),
};
const jwksUrl = cfg("jwks_url", "https://token.actions.githubusercontent.com/.well-known/jwks");
const logFile = join(home, "audit.log");

let pin = "";
async function loadPin() {
  const file = join(home, "pin.bin");
  if (!existsSync(file)) return "";
  const script = "$s = (Get-Content -Raw $env:SIGND_PIN_FILE).Trim() | ConvertTo-SecureString; [Runtime.InteropServices.Marshal]::PtrToStringBSTR([Runtime.InteropServices.Marshal]::SecureStringToBSTR($s))";
  return await new Promise((resolve) => {
    const p = spawn("powershell", ["-NoProfile", "-NonInteractive", "-Command", script], { env: { ...env, SIGND_PIN_FILE: file }, stdio: ["ignore", "pipe", "ignore"], windowsHide: true });
    let out = "";
    p.stdout.on("data", (d) => (out += d));
    p.on("close", () => resolve(out.replace(/\r?\n$/, "")));
  });
}

async function findSigntool() {
  if (cfg("signtool", "")) return cfg("signtool", "");
  const roots = ["C:\\Program Files (x86)\\Windows Kits\\10\\bin", "C:\\Program Files\\Windows Kits\\10\\bin"];
  for (const r of roots) {
    if (!existsSync(r)) continue;
    const versions = readdirSync(r).filter((v) => existsSync(join(r, v, "x64", "signtool.exe"))).sort().reverse();
    if (versions.length) return join(r, versions[0], "x64", "signtool.exe");
  }
  throw new Error("signtool.exe not found");
}

function run(cmd, args, redact = []) {
  return new Promise((resolve, reject) => {
    const p = spawn(cmd, args, { stdio: ["ignore", "pipe", "pipe"], windowsHide: true });
    let out = "";
    p.stdout.on("data", (d) => (out += d));
    p.stderr.on("data", (d) => (out += d));
    p.on("close", (code) => {
      let text = out;
      for (const r of redact) if (r) text = text.split(r).join("***");
      code === 0 ? resolve(text) : reject(new Error(text.trim().split("\n").slice(-6).join("\n")));
    });
    p.on("error", reject);
  });
}

let chain = Promise.resolve();
function exclusive(fn) {
  const next = chain.then(fn, fn);
  chain = next.catch(() => {});
  return next;
}

async function signFile(path) {
  if (dryRun) {
    await appendFile(path, Buffer.from("SIGNED"));
    return;
  }
  const tool = await findSigntool();
  const args = ["sign", "/fd", "SHA256", "/td", "SHA256", "/tr", timestampUrl, "/d", "Overture"];
  if (thumbprint) args.push("/sha1", thumbprint);
  if (csp) args.push("/csp", csp);
  if (container) args.push("/kc", pin ? `[{{${pin}}}]=${container}` : container);
  args.push(path);
  await run(tool, args, [pin]);
  await run(tool, ["verify", "/pa", path]);
}

async function audit(entry) {
  try {
    await mkdir(home, { recursive: true });
    await appendFile(logFile, JSON.stringify({ at: new Date().toISOString(), ...entry }) + "\n");
  } catch {}
}

const verifier = createVerifier({
  jwks: async () => (await fetch(jwksUrl)).json(),
  policy,
});

async function body(req) {
  const chunks = [];
  let size = 0;
  for await (const c of req) {
    size += c.length;
    if (size > maxBytes) throw Object.assign(new Error("payload too large"), { status: 413 });
    chunks.push(c);
  }
  return Buffer.concat(chunks);
}

function fail(res, status, message) {
  res.writeHead(status, { "content-type": "text/plain" });
  res.end(message + "\n");
}

const server = http.createServer(async (req, res) => {
  const url = new URL(req.url, "http://x");
  if (req.method === "GET" && url.pathname === "/healthz") {
    res.writeHead(200, { "content-type": "text/plain" });
    return res.end("ok\n");
  }
  if (req.method !== "POST" || url.pathname !== "/sign") return fail(res, 404, "not found");
  let claims;
  try {
    const auth = req.headers.authorization || "";
    if (!auth.startsWith("Bearer ")) throw new Error("missing token");
    claims = await verifier(auth.slice(7));
  } catch (e) {
    await audit({ result: "denied", reason: e.message, ip: req.socket.remoteAddress });
    return fail(res, 401, "unauthorized");
  }
  const name = url.searchParams.get("name") || "";
  if (!/^[A-Za-z0-9._-]{1,80}\.(exe|dll|msi|sys)$/.test(name)) return fail(res, 400, "bad file name");
  try {
    const data = await body(req);
    if (data.length < 1024 || data[0] !== 0x4d || data[1] !== 0x5a) return fail(res, 400, "not a PE file");
    const input = createHash("sha256").update(data).digest("hex");
    const signed = await exclusive(async () => {
      const dir = join(tmpdir(), `signd-${randomUUID()}`);
      await mkdir(dir, { recursive: true });
      const file = join(dir, name);
      try {
        await writeFile(file, data);
        await signFile(file);
        return await readFile(file);
      } finally {
        await rm(dir, { recursive: true, force: true });
      }
    });
    await audit({ result: "signed", name, input, output: createHash("sha256").update(signed).digest("hex"), repo: claims.repository, ref: claims.ref, run: claims.run_id, sha: claims.sha });
    res.writeHead(200, { "content-type": "application/octet-stream", "content-length": signed.length });
    res.end(signed);
  } catch (e) {
    await audit({ result: "error", name, reason: e.message, run: claims.run_id });
    fail(res, e.status || 500, e.status ? e.message : "signing failed");
  }
});

pin = await loadPin();
server.listen(port, "127.0.0.1", () => console.log(`signd listening on 127.0.0.1:${port} (${dryRun ? "dry run" : "real signing"}${pin ? ", pin loaded" : ", no pin"})`));
