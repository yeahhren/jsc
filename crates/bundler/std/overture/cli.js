"use strict";
const { paint, stripAnsi } = require("overture/color");

function width(s) {
  let w = 0;
  for (const ch of stripAnsi(s)) {
    const c = ch.codePointAt(0);
    w += c >= 0x1100 && (c <= 0x115f || (c >= 0x2e80 && c <= 0xa4cf) || (c >= 0xac00 && c <= 0xd7a3) || (c >= 0xf900 && c <= 0xfaff) || (c >= 0xfe30 && c <= 0xfe6f) || (c >= 0xff00 && c <= 0xff60) || (c >= 0x1f300 && c <= 0x1faff)) ? 2 : (c < 32 || (c >= 0x300 && c <= 0x36f) ? 0 : 1);
  }
  return w;
}

const pad = (s, n, align) => {
  const gap = Math.max(0, n - width(s));
  return align === "right" ? " ".repeat(gap) + s : align === "center" ? " ".repeat(gap >> 1) + s + " ".repeat(gap - (gap >> 1)) : s + " ".repeat(gap);
};

function table(rows, { columns, border = "none", align = {}, header = true } = {}) {
  if (!rows.length) return "";
  const objects = !Array.isArray(rows[0]);
  const cols = columns || (objects ? [...new Set(rows.flatMap((r) => Object.keys(r)))] : rows[0].map((_, i) => String(i)));
  const grid = rows.map((r) => (objects ? cols.map((c) => r[c]) : r).map((v) => (v === undefined || v === null ? "" : String(v))));
  const all = header && objects ? [cols, ...grid] : grid;
  const w = cols.map((_, i) => Math.max(...all.map((r) => width(r[i] ?? ""))));
  const fmt = (r) => r.map((c, i) => pad(c, w[i], align[cols[i]] || "left"));
  if (border === "none") return all.map((r, k) => fmt(r).join("  ").trimEnd() + (header && objects && k === 0 ? "" : "")).join("\n");
  const line = (l, m, r) => l + w.map((x) => "─".repeat(x + 2)).join(m) + r;
  const row = (r) => "│ " + fmt(r).join(" │ ") + " │";
  const out = [line("┌", "┬", "┐")];
  all.forEach((r, k) => { out.push(row(r)); if (k === 0 && header && objects) out.push(line("├", "┼", "┤")); });
  out.push(line("└", "┴", "┘"));
  return out.join("\n");
}

function parseArgs(argv, spec = {}) {
  const { flags = {}, positional = [], stopAtFirstPositional = false } = spec;
  const aliases = {};
  for (const [name, def] of Object.entries(flags)) for (const a of [].concat(def.alias || [])) aliases[a] = name;
  const out = { _: [], values: {} };
  const errors = [];
  for (const [name, def] of Object.entries(flags)) if (def.default !== undefined) out.values[name] = def.default;
  const coerce = (name, raw) => {
    const t = flags[name].type || "string";
    if (t === "number") { const n = Number(raw); if (Number.isNaN(n)) { errors.push("Flag --" + name + " expects a number, got '" + raw + "'"); return undefined; } return n; }
    if (t === "boolean") return raw === undefined ? true : !/^(false|0|no)$/i.test(raw);
    return raw;
  };
  const store = (name, value) => {
    if (value === undefined) return;
    if (flags[name].multiple) (out.values[name] ||= []).push(value); else out.values[name] = value;
  };
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--") { out._.push(...argv.slice(i + 1)); break; }
    let name;
    let inline;
    if (arg.startsWith("--") && arg.length > 2) {
      const eq = arg.indexOf("=");
      name = eq < 0 ? arg.slice(2) : arg.slice(2, eq);
      inline = eq < 0 ? undefined : arg.slice(eq + 1);
      if (name.startsWith("no-") && flags[name.slice(3)] && (flags[name.slice(3)].type === "boolean")) { out.values[name.slice(3)] = false; continue; }
    } else if (/^-[A-Za-z]/.test(arg)) {
      const letters = arg.slice(1);
      for (let k = 0; k < letters.length; k++) {
        const n = aliases[letters[k]] || letters[k];
        if (!flags[n]) { errors.push("Unknown flag -" + letters[k]); continue; }
        if ((flags[n].type || "string") === "boolean") store(n, true);
        else {
          const rest = letters.slice(k + 1);
          const raw = rest || argv[++i];
          if (raw === undefined) errors.push("Flag -" + letters[k] + " requires a value"); else store(n, coerce(n, raw));
          break;
        }
      }
      continue;
    } else {
      if (stopAtFirstPositional) { out._.push(...argv.slice(i)); break; }
      out._.push(arg);
      continue;
    }
    name = aliases[name] || name;
    if (!flags[name]) { errors.push("Unknown flag --" + name); continue; }
    if ((flags[name].type || "string") === "boolean") store(name, coerce(name, inline));
    else {
      const raw = inline !== undefined ? inline : argv[++i];
      if (raw === undefined) errors.push("Flag --" + name + " requires a value"); else store(name, coerce(name, raw));
    }
  }
  positional.forEach((p, i) => {
    if (out._[i] === undefined && p.required) errors.push("Missing argument <" + p.name + ">");
    if (out._[i] !== undefined) out.values[p.name] = out._[i];
  });
  for (const [name, def] of Object.entries(flags)) if (def.required && out.values[name] === undefined) errors.push("Missing required flag --" + name);
  out.errors = errors;
  return out;
}

function help({ name, description, usage, flags = {}, positional = [], commands = {} }) {
  const p = paint(!process.env.NO_COLOR && !!process.stdout.isTTY);
  const lines = [];
  if (description) lines.push(description, "");
  lines.push(p.bold("Usage"), "  " + (usage || [name, Object.keys(commands).length ? "<command>" : "", ...positional.map((a) => (a.required ? "<" + a.name + ">" : "[" + a.name + "]")), Object.keys(flags).length ? "[options]" : ""].filter(Boolean).join(" ")));
  if (Object.keys(commands).length) {
    lines.push("", p.bold("Commands"));
    const w = Math.max(...Object.keys(commands).map((c) => c.length));
    for (const [c, d] of Object.entries(commands)) lines.push("  " + p.cyan(c.padEnd(w)) + "  " + d);
  }
  if (Object.keys(flags).length) {
    lines.push("", p.bold("Options"));
    const left = Object.entries(flags).map(([n, d]) => [[].concat(d.alias || []).map((a) => "-" + a + ", ").join("") + "--" + n + ((d.type || "string") === "boolean" ? "" : " <" + (d.type || "string") + ">"), d]);
    const w = Math.max(...left.map(([l]) => l.length));
    for (const [l, d] of left) lines.push("  " + p.cyan(l.padEnd(w)) + "  " + (d.description || "") + (d.default !== undefined ? p.gray(" (default: " + d.default + ")") : ""));
  }
  return lines.join("\n");
}

function progress(total, { width: barWidth = 30, stream = process.stderr, label = "" } = {}) {
  let current = 0;
  const render = () => {
    const ratio = Math.min(1, total ? current / total : 1);
    const filled = Math.round(barWidth * ratio);
    const text = (label ? label + " " : "") + "█".repeat(filled) + "░".repeat(barWidth - filled) + " " + String(Math.round(ratio * 100)).padStart(3) + "%";
    if (stream.isTTY) stream.write("\r" + text); else if (current === total) stream.write(text + "\n");
  };
  return { tick(n = 1) { current += n; render(); }, set(n) { current = n; render(); }, done() { current = total; render(); if (stream.isTTY) stream.write("\n"); }, render };
}

function spinner(text, { stream = process.stderr, frames = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"], interval = 80 } = {}) {
  let i = 0;
  let timer = null;
  const draw = () => stream.write("\r\x1b[2K" + frames[i++ % frames.length] + " " + text);
  return {
    start() { if (stream.isTTY) { draw(); timer = setInterval(draw, interval); } else stream.write(text + "...\n"); return this; },
    text(t) { text = t; },
    stop(final) { if (timer) { clearInterval(timer); timer = null; stream.write("\r\x1b[2K"); } if (final) stream.write(final + "\n"); },
  };
}

async function ask(question, { input = process.stdin, output = process.stdout, fallback = "" } = {}) {
  const readline = require("node:readline");
  const rl = readline.createInterface({ input, output });
  return new Promise((resolve) => {
    rl.question(question, (answer) => { rl.close(); resolve(answer.trim() || fallback); });
    rl.once("close", () => resolve(fallback));
  });
}

async function confirm(question, { fallback = false, ...io } = {}) {
  const answer = (await ask(question + (fallback ? " [Y/n] " : " [y/N] "), { ...io, fallback: "" })).toLowerCase();
  return answer === "" ? fallback : answer === "y" || answer === "yes";
}

module.exports = { table, parseArgs, help, progress, spinner, ask, confirm, width };
