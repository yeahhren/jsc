"use strict";

const esc = (s) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

function safeUrl(u) {
  const t = u.trim();
  return /^(javascript|data|vbscript):/i.test(t.replace(/[\s\u0000-\u001f]/g, "")) ? "#" : t;
}

function inline(text, ctx) {
  const stash = [];
  const hold = (html) => { stash.push(html); return "\u0000" + (stash.length - 1) + "\u0000"; };
  text = text.replace(/(`+)([\s\S]*?[^`])\1(?!`)/g, (_, __, code) => hold("<code>" + esc(code.trim()) + "</code>"));
  text = text.replace(/<((?:https?:\/\/|mailto:)[^>\s]+)>/g, (_, u) => hold('<a href="' + esc(safeUrl(u)) + '">' + esc(u) + "</a>"));
  text = text.replace(/\\([\\`*_{}\[\]()#+\-.!|>~])/g, (_, c) => hold(esc(c)));
  text = esc(text);
  text = text.replace(/!\[([^\]]*)\]\(((?:[^()\s]|\([^()\s]*\))+)(?:\s+&quot;([^&]*)&quot;)?\)/g, (_, alt, src, title) => hold('<img src="' + esc(safeUrl(src.replace(/&amp;/g, "&"))) + '" alt="' + alt + '"' + (title ? ' title="' + title + '"' : "") + ">"));
  text = text.replace(/\[([^\]]+)\]\(((?:[^()\s]|\([^()\s]*\))+)(?:\s+&quot;([^&]*)&quot;)?\)/g, (_, label, href, title) => hold('<a href="' + esc(safeUrl(href.replace(/&amp;/g, "&"))) + '"' + (title ? ' title="' + title + '"' : "") + ">" + inline(label, ctx) + "</a>"));
  text = text.replace(/\[([^\]]+)\]\[([^\]]*)\]/g, (m, label, ref) => {
    const def = ctx.refs[(ref || label).toLowerCase()];
    return def ? hold('<a href="' + esc(safeUrl(def)) + '">' + inline(label, ctx) + "</a>") : m;
  });
  text = text.replace(/(^|[^\w])\*\*\*(?=\S)([\s\S]*?\S)\*\*\*/g, "$1<strong><em>$2</em></strong>");
  text = text.replace(/\*\*(?=\S)([\s\S]*?\S)\*\*/g, "<strong>$1</strong>");
  text = text.replace(/(^|[^\w])__(?=\S)([\s\S]*?\S)__(?!\w)/g, "$1<strong>$2</strong>");
  text = text.replace(/\*(?=\S)([^*]*?\S)\*/g, "<em>$1</em>");
  text = text.replace(/(^|[^\w])_(?=\S)([^_]*?\S)_(?!\w)/g, "$1<em>$2</em>");
  text = text.replace(/~~(?=\S)([\s\S]*?\S)~~/g, "<del>$1</del>");
  text = text.replace(/ {2,}\n/g, "<br>\n");
  text = text.replace(/(^|[\s(])(https?:\/\/[^\s<)]+[^\s<).,;:!?])/g, (m, pre, u) => pre + '<a href="' + u + '">' + u + "</a>");
  return text.replace(/\u0000(\d+)\u0000/g, (_, i) => stash[Number(i)]);
}

const isBlank = (l) => /^\s*$/.test(l);
const HR = /^ {0,3}([-*_])(?:\s*\1){2,}\s*$/;
const FENCE = /^ {0,3}(`{3,}|~{3,})\s*([\w+-]*)[^`]*$/;
const HEADING = /^ {0,3}(#{1,6})\s+(.*?)(?:\s+#+)?\s*$/;
const ITEM = /^( *)([-*+]|\d+[.)])\s+(.*)$/;

function parseBlocks(lines, ctx) {
  const out = [];
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    if (isBlank(line)) { i++; continue; }
    let m = FENCE.exec(line);
    if (m) {
      const fence = m[1];
      const body = [];
      i++;
      while (i < lines.length && !lines[i].trim().startsWith(fence)) body.push(lines[i++]);
      i++;
      out.push('<pre><code' + (m[2] ? ' class="language-' + esc(m[2]) + '"' : "") + ">" + esc(body.join("\n")) + (body.length ? "\n" : "") + "</code></pre>");
      continue;
    }
    if ((m = HEADING.exec(line))) { out.push("<h" + m[1].length + ">" + inline(m[2], ctx) + "</h" + m[1].length + ">"); i++; continue; }
    if (HR.test(line)) { out.push("<hr>"); i++; continue; }
    if (i + 1 < lines.length && /^\s*(=+|-+)\s*$/.test(lines[i + 1]) && !ITEM.test(line) && !isBlank(line) && !/^\s*>/.test(line)) {
      const level = lines[i + 1].trim()[0] === "=" ? 1 : 2;
      out.push("<h" + level + ">" + inline(line.trim(), ctx) + "</h" + level + ">");
      i += 2;
      continue;
    }
    if (/^\s*>/.test(line)) {
      const quote = [];
      while (i < lines.length && /^\s*>/.test(lines[i])) quote.push(lines[i++].replace(/^\s*> ?/, ""));
      out.push("<blockquote>\n" + parseBlocks(quote, ctx).join("\n") + "\n</blockquote>");
      continue;
    }
    if (line.includes("|") && i + 1 < lines.length && /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$/.test(lines[i + 1])) {
      const cells = (l) => l.trim().replace(/^\|/, "").replace(/\|$/, "").split("|").map((c) => c.trim());
      const aligns = cells(lines[i + 1]).map((c) => (c.startsWith(":") && c.endsWith(":") ? "center" : c.endsWith(":") ? "right" : c.startsWith(":") ? "left" : ""));
      const cell = (tag, c, k) => "<" + tag + (aligns[k] ? ' style="text-align:' + aligns[k] + '"' : "") + ">" + inline(c, ctx) + "</" + tag + ">";
      let html = "<table>\n<thead>\n<tr>" + cells(line).map((c, k) => cell("th", c, k)).join("") + "</tr>\n</thead>\n<tbody>\n";
      i += 2;
      while (i < lines.length && !isBlank(lines[i]) && lines[i].includes("|")) { html += "<tr>" + cells(lines[i]).map((c, k) => cell("td", c, k)).join("") + "</tr>\n"; i++; }
      out.push(html + "</tbody>\n</table>");
      continue;
    }
    if (ITEM.test(line)) {
      const first = ITEM.exec(line);
      const ordered = /\d/.test(first[2]);
      const baseIndent = first[1].length;
      const items = [];
      while (i < lines.length) {
        const mm = ITEM.exec(lines[i]);
        if (mm && mm[1].length === baseIndent && /\d/.test(mm[2]) === ordered) {
          items.push([mm[3]]);
          i++;
          while (i < lines.length && !isBlank(lines[i]) && !(ITEM.exec(lines[i]) && ITEM.exec(lines[i])[1].length <= baseIndent)) items[items.length - 1].push(lines[i++].replace(new RegExp("^ {0," + (baseIndent + 2) + "}"), ""));
          if (i < lines.length && isBlank(lines[i]) && i + 1 < lines.length && ITEM.exec(lines[i + 1]) && ITEM.exec(lines[i + 1])[1].length >= baseIndent) i++;
        } else break;
      }
      const start = ordered && parseInt(first[2], 10) !== 1 ? ' start="' + parseInt(first[2], 10) + '"' : "";
      const tag = ordered ? "ol" : "ul";
      out.push("<" + tag + start + ">\n" + items.map((it) => {
        const task = /^\[([ xX])\]\s+/.exec(it[0]);
        if (task) it[0] = it[0].slice(task[0].length);
        const blocks = parseBlocks(it, ctx);
        const loose = it.some(isBlank);
        const body = blocks.map((b) => (!loose && b.startsWith("<p>") && b.endsWith("</p>") ? b.slice(3, -4) : b)).join("\n");
        return "<li>" + (task ? '<input type="checkbox" disabled' + (task[1] !== " " ? " checked" : "") + "> " : "") + body + "</li>";
      }).join("\n") + "\n</" + tag + ">");
      continue;
    }
    if (/^( {4}|\t)/.test(line)) {
      const body = [];
      while (i < lines.length && (/^( {4}|\t)/.test(lines[i]) || isBlank(lines[i]))) body.push(lines[i++].replace(/^( {4}|\t)/, ""));
      while (body.length && isBlank(body[body.length - 1])) body.pop();
      out.push("<pre><code>" + esc(body.join("\n")) + "\n</code></pre>");
      continue;
    }
    const para = [];
    while (i < lines.length && !isBlank(lines[i]) && !HEADING.test(lines[i]) && !FENCE.test(lines[i]) && !HR.test(lines[i]) && !/^\s*>/.test(lines[i]) && !(para.length && ITEM.test(lines[i]))) para.push(lines[i++]);
    if (!para.length) { para.push(lines[i++]); }
    out.push("<p>" + inline(para.join("\n").trim(), ctx) + "</p>");
  }
  return out;
}

function render(source) {
  const refs = {};
  const body = String(source).replace(/\r\n?/g, "\n").replace(/^ {0,3}\[([^\]]+)\]:\s*(\S+).*$/gm, (_, k, v) => { refs[k.toLowerCase()] = v; return ""; });
  return parseBlocks(body.split("\n"), { refs }).join("\n") + "\n";
}

function toc(source) {
  const out = [];
  let inFence = false;
  for (const line of String(source).split(/\r?\n/)) {
    if (FENCE.test(line)) inFence = !inFence;
    const m = !inFence && HEADING.exec(line);
    if (m) out.push({ level: m[1].length, text: m[2].replace(/[`*_]/g, ""), slug: m[2].replace(/[`*_]/g, "").toLowerCase().replace(/[^\w\s-]/g, "").trim().replace(/\s+/g, "-") });
  }
  return out;
}

module.exports = { render, toc, escapeHtml: esc };
