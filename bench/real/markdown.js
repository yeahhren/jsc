let seed = 12345;
function rnd() {
  seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff;
  return seed / 0x80000000;
}
function pick(a) { return a[(rnd() * a.length) | 0]; }
function fnv(h, s) {
  for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 16777619);
  return h >>> 0;
}

const WORDS = ["overture", "compiler", "runtime", "fast", "native", "module", "async", "promise", "value", "shape",
  "inline", "cache", "deopt", "tier", "graph", "node", "edge", "router", "server", "client", "render", "stream",
  "buffer", "token", "parser", "lexer", "tree", "walk", "emit", "bytes", "string", "array", "object", "class"];

function sentence() {
  const n = 5 + ((rnd() * 12) | 0);
  const out = [];
  for (let i = 0; i < n; i++) {
    let w = pick(WORDS);
    const r = rnd();
    if (r < 0.06) w = "**" + w + "**";
    else if (r < 0.12) w = "_" + w + "_";
    else if (r < 0.17) w = "`" + w + "()`";
    else if (r < 0.2) w = "[" + w + "](https://example.com/" + w + "?q=" + i + ")";
    else if (r < 0.215) w = w + " & <" + w + ">";
    out.push(w);
  }
  const s = out.join(" ");
  return s.charAt(0).toUpperCase() + s.slice(1) + ".";
}

function makeDoc(sections) {
  const lines = [];
  for (let s = 0; s < sections; s++) {
    lines.push("#".repeat(1 + (s % 3)) + " " + sentence().slice(0, -1));
    lines.push("");
    const paras = 1 + ((rnd() * 3) | 0);
    for (let p = 0; p < paras; p++) {
      const n = 1 + ((rnd() * 4) | 0);
      for (let k = 0; k < n; k++) lines.push(sentence());
      lines.push("");
    }
    const kind = (rnd() * 5) | 0;
    if (kind === 0) {
      for (let k = 0; k < 4; k++) lines.push("- " + sentence());
      lines.push("");
    } else if (kind === 1) {
      for (let k = 0; k < 3; k++) lines.push((k + 1) + ". " + sentence());
      lines.push("");
    } else if (kind === 2) {
      lines.push("```js");
      lines.push("function f(a, b) {");
      lines.push("  return a < b ? a : b;");
      lines.push("}");
      lines.push("```");
      lines.push("");
    } else if (kind === 3) {
      lines.push("> " + sentence());
      lines.push("> " + sentence());
      lines.push("");
    } else {
      lines.push("---");
      lines.push("");
    }
  }
  return lines.join("\n");
}

const ESC = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" };
function escapeHtml(s) {
  return s.replace(/[&<>"']/g, (c) => ESC[c]);
}

function inline(text) {
  let out = "";
  let i = 0;
  const n = text.length;
  while (i < n) {
    const c = text[i];
    if (c === "`") {
      const j = text.indexOf("`", i + 1);
      if (j > 0) {
        out += "<code>" + escapeHtml(text.slice(i + 1, j)) + "</code>";
        i = j + 1;
        continue;
      }
    } else if (c === "*" && text[i + 1] === "*") {
      const j = text.indexOf("**", i + 2);
      if (j > 0) {
        out += "<strong>" + inline(text.slice(i + 2, j)) + "</strong>";
        i = j + 2;
        continue;
      }
    } else if (c === "_") {
      const j = text.indexOf("_", i + 1);
      if (j > 0) {
        out += "<em>" + inline(text.slice(i + 1, j)) + "</em>";
        i = j + 1;
        continue;
      }
    } else if (c === "[") {
      const m = /^\[([^\]]+)\]\(([^)\s]+)\)/.exec(text.slice(i));
      if (m) {
        out += '<a href="' + escapeHtml(m[2]) + '">' + inline(m[1]) + "</a>";
        i += m[0].length;
        continue;
      }
    }
    if (c === "&" || c === "<" || c === ">" || c === '"' || c === "'") out += ESC[c];
    else out += c;
    i++;
  }
  return out;
}

class Renderer {
  constructor() {
    this.out = [];
    this.headings = [];
  }
  slug(text) {
    return text.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");
  }
  heading(level, text) {
    const id = this.slug(text);
    this.headings.push({ level, id });
    this.out.push(`<h${level} id="${id}">${inline(text)}</h${level}>`);
  }
  paragraph(lines) {
    this.out.push("<p>" + inline(lines.join(" ")) + "</p>");
  }
  list(ordered, items) {
    const tag = ordered ? "ol" : "ul";
    this.out.push("<" + tag + ">" + items.map((t) => "<li>" + inline(t) + "</li>").join("") + "</" + tag + ">");
  }
  code(lang, lines) {
    this.out.push('<pre><code class="language-' + lang + '">' + escapeHtml(lines.join("\n")) + "</code></pre>");
  }
  quote(lines) {
    this.out.push("<blockquote>" + inline(lines.join(" ")) + "</blockquote>");
  }
  hr() {
    this.out.push("<hr/>");
  }
  toc() {
    return "<nav>" + this.headings.map((h) => `<a class="l${h.level}" href="#${h.id}">${h.id}</a>`).join("") + "</nav>";
  }
}

function render(src) {
  const lines = src.split("\n");
  const r = new Renderer();
  let i = 0;
  const n = lines.length;
  while (i < n) {
    const line = lines[i];
    if (line.trim() === "") { i++; continue; }
    const h = /^(#{1,6})\s+(.*)$/.exec(line);
    if (h) { r.heading(h[1].length, h[2]); i++; continue; }
    if (line.startsWith("```")) {
      const lang = line.slice(3).trim();
      const body = [];
      i++;
      while (i < n && !lines[i].startsWith("```")) body.push(lines[i++]);
      i++;
      r.code(lang, body);
      continue;
    }
    if (line === "---") { r.hr(); i++; continue; }
    if (line.startsWith("> ")) {
      const body = [];
      while (i < n && lines[i].startsWith("> ")) body.push(lines[i++].slice(2));
      r.quote(body);
      continue;
    }
    if (/^[-*] /.test(line)) {
      const items = [];
      while (i < n && /^[-*] /.test(lines[i])) items.push(lines[i++].slice(2));
      r.list(false, items);
      continue;
    }
    if (/^\d+\. /.test(line)) {
      const items = [];
      while (i < n && /^\d+\. /.test(lines[i])) items.push(lines[i++].replace(/^\d+\. /, ""));
      r.list(true, items);
      continue;
    }
    const para = [];
    while (i < n && lines[i].trim() !== "" && !/^(#|```|> |[-*] |\d+\. |---)/.test(lines[i])) para.push(lines[i++]);
    r.paragraph(para);
  }
  return r.toc() + "\n" + r.out.join("\n");
}

const docs = [];
for (let d = 0; d < 40; d++) docs.push(makeDoc(30 + d));
const t = Date.now();
let h = 2166136261;
let bytes = 0;
for (let rep = 0; rep < 12; rep++) {
  for (let d = 0; d < docs.length; d++) {
    const html = render(docs[d]);
    bytes += html.length;
    if (rep === 0) h = fnv(h, html);
  }
}
console.log("markdown", h, bytes, Date.now() - t);
