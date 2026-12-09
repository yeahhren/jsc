#!/usr/bin/env node
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync, readdirSync, existsSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..", "..");

export const TYPES = [
  ["feat", "Features"],
  ["fix", "Bug Fixes"],
  ["perf", "Performance"],
  ["refactor", "Refactoring"],
  ["build", "Build System"],
  ["ci", "Continuous Integration"],
  ["docs", "Documentation"],
  ["test", "Tests"],
  ["style", "Style"],
  ["chore", "Chores"],
  ["revert", "Reverts"],
];

const HEADER = /^(?<type>[a-z]+)(?:\((?<scope>[^)\s]+)\))?(?<bang>!)?: (?<subject>\S.*)$/;

export function parseCommit(sha, subject, body = "") {
  const m = HEADER.exec(subject);
  if (!m || !TYPES.some(([t]) => t === m.groups.type)) return { sha, subject, type: null, scope: null, breaking: false, text: subject };
  const breaking = !!m.groups.bang || /^BREAKING[ -]CHANGE:/m.test(body);
  return { sha, subject, type: m.groups.type, scope: m.groups.scope || null, breaking, text: m.groups.subject };
}

export function lintSubject(subject) {
  if (/^(Merge |Revert ")/.test(subject)) return null;
  const m = HEADER.exec(subject);
  if (!m) return "does not match `type(scope): subject`";
  if (!TYPES.some(([t]) => t === m.groups.type)) return `unknown type \`${m.groups.type}\` (allowed: ${TYPES.map(([t]) => t).join(", ")})`;
  if (subject.length > 140) return "subject longer than 140 characters";
  return null;
}

export function parseVersion(text) {
  const m = /^v?(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?(?:\+.*)?$/.exec(text.trim());
  if (!m) return null;
  return { major: +m[1], minor: +m[2], patch: +m[3], pre: m[4] || null };
}

export function bumpLevel(commits, major) {
  if (commits.some((c) => c.breaking)) return major >= 1 ? "major" : "minor";
  if (commits.some((c) => c.type === "feat")) return "minor";
  return "patch";
}

export function bump(base, level) {
  const v = { ...base };
  if (level === "major") return `${v.major + 1}.0.0`;
  if (level === "minor") return `${v.major}.${v.minor + 1}.0`;
  return `${v.major}.${v.minor}.${v.patch + 1}`;
}

export function groupNotes(commits, { repo, from, to, version, date }) {
  const lines = [];
  const releasable = commits.filter((c) => !(c.type === "chore" && c.scope === "release"));
  const breaking = releasable.filter((c) => c.breaking);
  const link = (c) => (repo ? ` ([\`${c.sha.slice(0, 7)}\`](https://github.com/${repo}/commit/${c.sha}))` : ` (\`${c.sha.slice(0, 7)}\`)`);
  const item = (c) => `- ${c.scope ? `**${c.scope}:** ` : ""}${c.text}${link(c)}`;
  if (version) lines.push(`## ${version}${date ? ` (${date})` : ""}`, "");
  if (breaking.length) lines.push("### Breaking Changes", "", ...breaking.map(item), "");
  const seen = new Set();
  for (const [type, title] of TYPES) {
    const group = releasable.filter((c) => c.type === type);
    if (!group.length) continue;
    seen.add(type);
    lines.push(`### ${title}`, "", ...group.map(item), "");
  }
  const other = releasable.filter((c) => !c.type);
  if (other.length) lines.push("### Other", "", ...other.map((c) => `- ${c.text}${link(c)}`), "");
  if (repo && from && to) lines.push(`**Full changelog:** https://github.com/${repo}/compare/${from}...${to}`, "");
  return lines.join("\n");
}

function git(...args) {
  return execFileSync("git", args, { cwd: ROOT, encoding: "utf8", maxBuffer: 64 * 1024 * 1024, stdio: ["ignore", "pipe", "ignore"] }).trim();
}

export function commitsBetween(from, to) {
  const range = from ? `${from}..${to}` : to;
  const raw = git("log", "--no-merges", "--format=%H%x1f%s%x1f%b%x1e", range);
  return raw
    .split("\x1e")
    .map((r) => r.trim())
    .filter(Boolean)
    .map((r) => {
      const [sha, subject, body] = r.split("\x1f");
      return parseCommit(sha, subject, body || "");
    });
}

export function lastStableTag(ref = "HEAD") {
  try {
    const tags = git("tag", "--merged", ref, "--list", "v[0-9]*").split("\n").filter(Boolean);
    const stable = tags.map((t) => ({ t, v: parseVersion(t) })).filter((x) => x.v && !x.v.pre);
    stable.sort((a, b) => a.v.major - b.v.major || a.v.minor - b.v.minor || a.v.patch - b.v.patch);
    return stable.length ? stable[stable.length - 1].t : null;
  } catch {
    return null;
  }
}

export function lastAnyTag(ref = "HEAD") {
  try {
    return git("describe", "--tags", "--abbrev=0", "--match", "v[0-9]*", ref) || null;
  } catch {
    return null;
  }
}

export function workspaceVersion() {
  const text = readFileSync(join(ROOT, "Cargo.toml"), "utf8");
  const m = /\[workspace\.package\][^[]*?\nversion\s*=\s*"([^"]+)"/.exec(text);
  if (!m) throw new Error("workspace version not found in Cargo.toml");
  return m[1];
}

export function computeVersion({ channel, ref = "HEAD", sha }) {
  const last = lastStableTag(ref);
  const commits = commitsBetween(last, ref);
  const baseText = last ? last.replace(/^v/, "") : workspaceVersion();
  const base = parseVersion(baseText);
  let next;
  let level = "none";
  if (!last) next = baseText;
  else if (!commits.length) next = baseText;
  else {
    level = bumpLevel(commits, base.major);
    next = bump(base, level);
  }
  const short = (sha || git("rev-parse", ref)).slice(0, 7);
  const count = commits.length;
  const version = channel === "stable" ? next : `${next}-pre.${count}.g${short}`;
  const prev = channel === "stable" ? last : lastAnyTag(ref);
  return { version, tag: `v${version}`, next, level, last: last ?? "", prev: prev ?? "", count, commit: short };
}

export function bumpFiles(version) {
  const cargoPath = join(ROOT, "Cargo.toml");
  let cargo = readFileSync(cargoPath, "utf8");
  cargo = cargo.replace(/(\[workspace\.package\][^[]*?\nversion\s*=\s*")[^"]+(")/, `$1${version}$2`);
  writeFileSync(cargoPath, cargo);
  const names = new Set();
  for (const dir of readdirSync(join(ROOT, "crates"))) {
    const p = join(ROOT, "crates", dir, "Cargo.toml");
    if (!existsSync(p)) continue;
    const t = readFileSync(p, "utf8");
    if (/^version\.workspace\s*=\s*true/m.test(t)) {
      const n = /^name\s*=\s*"([^"]+)"/m.exec(t);
      if (n) names.add(n[1]);
    }
  }
  const lockPath = join(ROOT, "Cargo.lock");
  let lock = readFileSync(lockPath, "utf8");
  for (const n of names) {
    lock = lock.replace(new RegExp(`(\\[\\[package\\]\\]\\nname = "${n.replace(/[-]/g, "\\-")}"\\nversion = ")[^"]+(")`), `$1${version}$2`);
  }
  writeFileSync(lockPath, lock);
  return [...names];
}

export function prependChangelog(notes) {
  const p = join(ROOT, "CHANGELOG.md");
  const head = "# Changelog\n\n";
  const old = existsSync(p) ? readFileSync(p, "utf8").replace(/^# Changelog\s*/, "") : "";
  writeFileSync(p, head + notes.trimEnd() + "\n\n" + old.trimStart());
}

function flags(argv) {
  const out = { _: [] };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a.startsWith("--")) {
      const next = argv[i + 1];
      if (next === undefined || next.startsWith("--")) out[a.slice(2)] = true;
      else {
        out[a.slice(2)] = next;
        i++;
      }
    } else out._.push(a);
  }
  return out;
}

function main(argv) {
  const [cmd, ...rest] = argv;
  const f = flags(rest);
  switch (cmd) {
    case "lint": {
      const commits = commitsBetween(f.from, f.to || "HEAD");
      const bad = commits.map((c) => [c, lintSubject(c.subject)]).filter(([, e]) => e);
      for (const [c, e] of bad) console.error(`${c.sha.slice(0, 7)} ${c.subject}\n    ${e}`);
      if (bad.length) {
        console.error(`\n${bad.length} commit(s) are not conventional commits`);
        process.exit(1);
      }
      console.log(`${commits.length} commit(s) ok`);
      return;
    }
    case "version": {
      const r = computeVersion({ channel: f.channel === "stable" ? "stable" : "pre", ref: f.ref || "HEAD", sha: f.sha });
      if (f.github && process.env.GITHUB_OUTPUT) {
        const lines = Object.entries(r).map(([k, v]) => `${k}=${v ?? ""}`).join("\n") + "\n";
        writeFileSync(process.env.GITHUB_OUTPUT, lines, { flag: "a" });
      }
      console.log(JSON.stringify(r, null, 2));
      return;
    }
    case "notes": {
      const from = f.from && f.from !== true ? f.from : lastStableTag(f.to || "HEAD");
      let commits = commitsBetween(from, f.to || "HEAD");
      const cap = Number(f.limit || 150);
      const dropped = Math.max(0, commits.length - cap);
      commits = commits.slice(0, cap);
      const out = groupNotes(commits, { repo: f.repo, from: from || null, to: f.tag || f.to || "HEAD", version: f.title, date: f.date });
      process.stdout.write(out + (dropped ? `\n_${dropped} older commits omitted._\n` : ""));
      return;
    }
    case "bump": {
      if (!f.version || f.version === true) throw new Error("--version is required");
      console.log(JSON.stringify(bumpFiles(f.version)));
      return;
    }
    case "changelog": {
      prependChangelog(readFileSync(f.notes, "utf8"));
      return;
    }
    default:
      console.error("usage: release.mjs <lint|version|notes|bump|changelog> [options]");
      process.exit(2);
  }
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) main(process.argv.slice(2));
