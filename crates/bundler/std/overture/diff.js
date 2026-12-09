"use strict";

function lcsTable(a, b) {
  const n = a.length;
  const m = b.length;
  const t = Array.from({ length: n + 1 }, () => new Int32Array(m + 1));
  for (let i = n - 1; i >= 0; i--) for (let j = m - 1; j >= 0; j--) t[i][j] = a[i] === b[j] ? t[i + 1][j + 1] + 1 : Math.max(t[i + 1][j], t[i][j + 1]);
  return t;
}

function diffSequences(a, b) {
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start++;
  let endA = a.length;
  let endB = b.length;
  while (endA > start && endB > start && a[endA - 1] === b[endB - 1]) { endA--; endB--; }
  const midA = a.slice(start, endA);
  const midB = b.slice(start, endB);
  const t = lcsTable(midA, midB);
  const ops = [];
  for (let i = 0; i < start; i++) ops.push({ type: "equal", value: a[i] });
  let i = 0;
  let j = 0;
  while (i < midA.length && j < midB.length) {
    if (midA[i] === midB[j]) { ops.push({ type: "equal", value: midA[i] }); i++; j++; }
    else if (t[i + 1][j] >= t[i][j + 1]) { ops.push({ type: "delete", value: midA[i] }); i++; }
    else { ops.push({ type: "insert", value: midB[j] }); j++; }
  }
  while (i < midA.length) ops.push({ type: "delete", value: midA[i++] });
  while (j < midB.length) ops.push({ type: "insert", value: midB[j++] });
  for (let k = endA; k < a.length; k++) ops.push({ type: "equal", value: a[k] });
  return ops;
}

function splitLines(text) {
  if (text === "") return [];
  const lines = text.split("\n");
  if (lines[lines.length - 1] === "") lines.pop();
  return lines;
}

function diffLines(a, b) { return diffSequences(splitLines(a), splitLines(b)); }

function diffWords(a, b) {
  const tok = (s) => s.match(/\s+|[^\s]+/g) || [];
  return diffSequences(tok(a), tok(b));
}

function diffChars(a, b) { return diffSequences(Array.from(a), Array.from(b)); }

function unifiedPatch(a, b, { oldName = "a", newName = "b", context = 3 } = {}) {
  const ops = diffLines(a, b);
  if (!ops.some((o) => o.type !== "equal")) return "";
  const hunks = [];
  let cur = null;
  let oldLine = 1;
  let newLine = 1;
  let quiet = 0;
  for (let k = 0; k < ops.length; k++) {
    const o = ops[k];
    const changed = o.type !== "equal";
    if (changed) {
      if (!cur) {
        const lead = [];
        for (let back = k - 1; back >= 0 && lead.length < context && ops[back].type === "equal"; back--) lead.unshift(ops[back]);
        cur = { oldStart: oldLine - lead.length, newStart: newLine - lead.length, lines: lead.map((l) => " " + l.value), oldCount: lead.length, newCount: lead.length };
      }
      quiet = 0;
      if (o.type === "delete") { cur.lines.push("-" + o.value); cur.oldCount++; }
      else { cur.lines.push("+" + o.value); cur.newCount++; }
    } else if (cur) {
      quiet++;
      cur.lines.push(" " + o.value);
      cur.oldCount++;
      cur.newCount++;
      if (quiet > context * 2) {
        const trim = quiet - context;
        cur.lines.splice(cur.lines.length - trim, trim);
        cur.oldCount -= trim;
        cur.newCount -= trim;
        hunks.push(cur);
        cur = null;
        quiet = 0;
      }
    }
    if (o.type !== "insert") oldLine++;
    if (o.type !== "delete") newLine++;
  }
  if (cur) {
    const trim = Math.max(0, quiet - context);
    if (trim) { cur.lines.splice(cur.lines.length - trim, trim); cur.oldCount -= trim; cur.newCount -= trim; }
    hunks.push(cur);
  }
  let out = "--- " + oldName + "\n+++ " + newName + "\n";
  for (const h of hunks) {
    out += "@@ -" + (h.oldCount === 0 ? h.oldStart - 1 : h.oldStart) + "," + h.oldCount + " +" + (h.newCount === 0 ? h.newStart - 1 : h.newStart) + "," + h.newCount + " @@\n" + h.lines.join("\n") + "\n";
  }
  return out;
}

function applyPatch(text, patch) {
  const src = splitLines(text);
  const out = [];
  let pos = 0;
  const lines = patch.split("\n");
  for (let i = 0; i < lines.length; i++) {
    const m = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/.exec(lines[i]);
    if (!m) continue;
    const oldCount = m[2] === undefined ? 1 : Number(m[2]);
    const start = oldCount === 0 ? Number(m[1]) : Number(m[1]) - 1;
    while (pos < start) out.push(src[pos++]);
    for (i++; i < lines.length && !lines[i].startsWith("@@"); i++) {
      const l = lines[i];
      if (l.startsWith(" ")) {
        if (src[pos] !== l.slice(1)) throw new Error("Patch does not apply at line " + (pos + 1));
        out.push(src[pos++]);
      } else if (l.startsWith("-")) {
        if (src[pos] !== l.slice(1)) throw new Error("Patch does not apply at line " + (pos + 1));
        pos++;
      } else if (l.startsWith("+")) out.push(l.slice(1));
    }
    i--;
  }
  while (pos < src.length) out.push(src[pos++]);
  return out.length ? out.join("\n") + "\n" : "";
}

module.exports = { diffLines, diffWords, diffChars, diffSequences, unifiedPatch, applyPatch };
