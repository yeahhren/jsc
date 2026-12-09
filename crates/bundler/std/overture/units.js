"use strict";

const DURATION_UNITS = { ns: 1e-6, us: 1e-3, µs: 1e-3, ms: 1, s: 1000, sec: 1000, m: 60000, min: 60000, h: 3600000, hr: 3600000, d: 86400000, w: 604800000, y: 31557600000 };
const BYTE_UNITS = { b: 1, kb: 1000, mb: 1e6, gb: 1e9, tb: 1e12, pb: 1e15, kib: 1024, mib: 1024 ** 2, gib: 1024 ** 3, tib: 1024 ** 4, pib: 1024 ** 5 };

function parseDuration(input) {
  if (typeof input === "number") return input;
  const text = String(input).trim().toLowerCase();
  const re = /(-?\d+(?:\.\d+)?)\s*([a-zµ]+)?/g;
  let total = 0;
  let matched = 0;
  let consumed = 0;
  let m;
  while ((m = re.exec(text))) {
    if (text.slice(consumed, m.index).trim() !== "") throw new SyntaxError("Invalid duration: " + input);
    const unit = m[2] || "ms";
    const mult = DURATION_UNITS[unit] ?? DURATION_UNITS[unit.replace(/s$/, "")] ?? { hour: 3600000, minute: 60000, second: 1000, day: 86400000, week: 604800000, year: 31557600000, millisecond: 1 }[unit.replace(/s$/, "")];
    if (mult === undefined) throw new SyntaxError("Unknown duration unit: " + unit);
    total += parseFloat(m[1]) * mult;
    matched++;
    consumed = re.lastIndex;
  }
  if (!matched || text.slice(consumed).trim() !== "") throw new SyntaxError("Invalid duration: " + input);
  return total;
}

function formatDuration(ms, { compact = false, max = 3 } = {}) {
  if (!Number.isFinite(ms)) return String(ms);
  const sign = ms < 0 ? "-" : "";
  ms = Math.abs(ms);
  if (ms < 1) return sign + (ms === 0 ? "0ms" : (ms * 1000).toFixed(0) + "µs");
  if (ms < 1000) return sign + (Number.isInteger(ms) ? ms : ms.toFixed(1)) + "ms";
  const parts = [];
  let rest = Math.floor(ms);
  for (const [name, size] of [["d", 86400000], ["h", 3600000], ["m", 60000], ["s", 1000], ["ms", 1]]) {
    const n = Math.floor(rest / size);
    rest -= n * size;
    if (n) parts.push(n + name);
  }
  return sign + parts.slice(0, max).join(compact ? "" : " ");
}

function parseBytes(input) {
  if (typeof input === "number") return input;
  const m = /^\s*(-?\d+(?:\.\d+)?)\s*([a-z]*)\s*$/i.exec(String(input));
  if (!m) throw new SyntaxError("Invalid byte size: " + input);
  const unit = (m[2] || "b").toLowerCase();
  const mult = BYTE_UNITS[unit] ?? BYTE_UNITS[unit.replace(/^([kmgtp])$/, "$1b")];
  if (mult === undefined) throw new SyntaxError("Unknown byte unit: " + m[2]);
  return Math.round(parseFloat(m[1]) * mult);
}

function formatBytes(n, { binary = false, digits = 1 } = {}) {
  const base = binary ? 1024 : 1000;
  const units = binary ? ["B", "KiB", "MiB", "GiB", "TiB", "PiB"] : ["B", "kB", "MB", "GB", "TB", "PB"];
  const sign = n < 0 ? "-" : "";
  n = Math.abs(n);
  let i = 0;
  while (n >= base && i < units.length - 1) { n /= base; i++; }
  return sign + (i === 0 ? String(n) : n.toFixed(digits).replace(/\.0+$/, "")) + " " + units[i];
}

function formatNumber(n, { digits = 0, separator = "," } = {}) {
  const [int, frac] = Math.abs(n).toFixed(digits).split(".");
  return (n < 0 ? "-" : "") + int.replace(/\B(?=(\d{3})+(?!\d))/g, separator) + (frac ? "." + frac : "");
}

function relativeTime(date, now = Date.now()) {
  const diff = new Date(date).getTime() - now;
  const abs = Math.abs(diff);
  const steps = [["second", 1000, 60], ["minute", 60000, 60], ["hour", 3600000, 24], ["day", 86400000, 30], ["month", 2592000000, 12], ["year", 31104000000, Infinity]];
  if (abs < 1000) return "just now";
  let unit = steps[0];
  for (const st of steps) { unit = st; if (abs < st[1] * st[2]) break; }
  const n = Math.round(abs / unit[1]);
  const label = n + " " + unit[0] + (n === 1 ? "" : "s");
  return diff < 0 ? label + " ago" : "in " + label;
}

function pluralize(n, singular, plural = singular + "s") { return n + " " + (n === 1 ? singular : plural); }

module.exports = { parseDuration, formatDuration, parseBytes, formatBytes, formatNumber, relativeTime, pluralize };
