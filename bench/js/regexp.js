function makeText(words) {
  const vocab = ["alpha", "beta", "gamma", "delta", "lorem", "ipsum", "dolor", "sit", "amet", "consectetur", "adipiscing", "elit", "sed", "do", "eiusmod", "tempor"];
  let seed = 12345;
  const out = [];
  for (let i = 0; i < words; i++) {
    seed = (Math.imul(seed, 1664525) + 1013904223) | 0;
    const r = seed >>> 20;
    out.push(vocab[r % vocab.length]);
    if (r % 13 === 0) out.push("\n");
  }
  return out.join(" ");
}

const big = makeText(200000);
const bigWithNeedle = big + " NEEDLE_xyz " + big.slice(0, 1000);

function literalSearch() {
  let h = 0;
  for (let i = 0; i < 40; i++) {
    h += bigWithNeedle.search(/NEEDLE_xyz/);
    h += /zzzz_missing/.test(big) ? 1 : 0;
    h += bigWithNeedle.search(/NEEDLE_\w+/);
  }
  return h;
}

function emailUrl() {
  const parts = [];
  for (let i = 0; i < 4000; i++) {
    parts.push("user" + i + "@host" + (i % 17) + ".example.com");
    parts.push("see https://site" + (i % 31) + ".org/path/" + i + "?q=" + (i * 7) + " for details");
    parts.push("plain words here and there " + i);
  }
  const text = parts.join(" ");
  let h = 0;
  for (let k = 0; k < 6; k++) {
    const emails = text.match(/[\w.+-]+@[\w-]+\.[\w.]+/g);
    const urls = text.match(/https?:\/\/[^\s]+/g);
    h += emails.length + urls.length + emails[emails.length - 1].length + urls[7].length;
  }
  return h;
}

function splitWs() {
  const lines = [];
  for (let i = 0; i < 2000; i++) lines.push("  the quick\tbrown  fox " + i + " jumps over   the lazy dog  ");
  let h = 0;
  for (let k = 0; k < 40; k++) {
    for (let i = 0; i < lines.length; i++) {
      const p = lines[i].split(/\s+/);
      h += p.length + p[3].length;
    }
  }
  return h;
}

function replaceCallback() {
  const s = "foo-bar-baz qux-quux some-thing-else ".repeat(2000);
  let h = 0;
  for (let k = 0; k < 20; k++) {
    const r = s.replace(/-(\w)/g, (_, c) => c.toUpperCase());
    const e = s.replace(/[&<>"' ]/g, (c) => (c === " " ? "&nbsp;" : "&#" + c.charCodeAt(0) + ";"));
    h += r.length + e.length + r.charCodeAt(k);
  }
  return h;
}

function routes() {
  const paths = [];
  for (let i = 0; i < 1000; i++) {
    paths.push("/users/" + i);
    paths.push("/users/" + i + "/posts");
    paths.push("/posts/" + i + "/comments/" + (i * 3));
    paths.push("/static/css/app" + i + ".css");
  }
  const table = [
    /^\/users\/(\d+)$/,
    /^\/users\/(\d+)\/posts$/,
    /^\/posts\/(\d+)\/comments\/(\d+)$/,
    /^\/static\/(.+)$/,
  ];
  let h = 0;
  for (let k = 0; k < 60; k++) {
    for (let i = 0; i < paths.length; i++) {
      const p = paths[i];
      for (let r = 0; r < table.length; r++) {
        if (table[r].test(p)) {
          const m = table[r].exec(p);
          h += r + m[1].length;
          break;
        }
      }
    }
  }
  return h;
}

function tokenizer() {
  const src = "let x1 = foo(42, 'bar') + 3.25 * y; // done\n".repeat(400);
  const rules = [
    [0, /\s+/y],
    [1, /\/\/[^\n]*/y],
    [2, /\d+(?:\.\d+)?/y],
    [3, /[A-Za-z_$][\w$]*/y],
    [4, /'(?:[^'\\]|\\.)*'/y],
    [5, /[=+\-*\/(),;]/y],
  ];
  let h = 0;
  for (let k = 0; k < 15; k++) {
    let pos = 0;
    let count = 0;
    outer: while (pos < src.length) {
      for (let r = 0; r < rules.length; r++) {
        const re = rules[r][1];
        re.lastIndex = pos;
        const m = re.exec(src);
        if (m !== null) {
          count += rules[r][0];
          pos = re.lastIndex;
          continue outer;
        }
      }
      pos++;
    }
    h += count;
  }
  return h;
}

function caseInsensitive() {
  let h = 0;
  for (let k = 0; k < 10; k++) {
    h += (big.match(/LOREM\s+IPSUM/gi) || []).length;
    h += big.search(/Tempor\s+Elit/i);
  }
  return h;
}

const benches = [
  ["literal", literalSearch],
  ["email_url", emailUrl],
  ["split_ws", splitWs],
  ["replace_fn", replaceCallback],
  ["routes", routes],
  ["tokenizer", tokenizer],
  ["icase", caseInsensitive],
];
let total = 0;
let sum = 0;
for (const [name, fn] of benches) {
  const t = Date.now();
  const r = fn();
  const dt = Date.now() - t;
  total += dt;
  sum = (sum * 31 + r) % 1000000007;
  console.log("regexp_" + name, r, dt);
}
console.log("regexp", sum, total);
