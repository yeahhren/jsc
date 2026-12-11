function parse(toks) {
  const root = []; const stack = [root]; const open = [];
  for (const tok of toks) {
    const top = stack[stack.length - 1];
    if (tok.t === "#" || tok.t === "^") { const node = { t: tok.t, name: tok.v, kids: [] }; top.push(node); stack.push(node.kids); open.push(tok.v); }
    else if (tok.t === "/") { if (open.pop() !== tok.v) throw new Error("unbalanced " + tok.v); stack.pop(); }
    else if (tok.t !== "!") { top.push(tok); }
  }
  return root;
}
const T = (t, v) => ({ t, v });
console.log(JSON.stringify(parse([T("#", "a"), T("/", "a"), T("#", "a"), T("/", "a")])));
console.log(JSON.stringify(parse([T("#", "a"), T("x", "1"), T("#", "b"), T("y", "2"), T("/", "b"), T("/", "a"), T("^", "c"), T("!", "z"), T("/", "c")])));

function walk(items) {
  const out = [];
  for (const it of items) {
    if (it.k === 1) { const w = { k: it.k, n: it.n * 2 }; out.push(w); out.push(it.n); }
    else if (it.k === 2) { out.push(-it.n); }
    else { out.push(it.k); }
  }
  return out.join(",");
}
const I = (k, n) => ({ k, n });
console.log(walk([I(1, 1), I(2, 2), I(1, 3), I(2, 4), I(3, 5), I(1, 6), I(2, 7)]));

function last(list) {
  let s = "";
  for (let i = 0; i < list.length; i++) {
    const o = list[i];
    if (o.a === "p") { const c = { a: o.a, b: [] }; c.b.push(o.b); s += c.b.length; }
    else if (o.a === "q") { s += "q" + o.b; }
    else { s += "?" + o.a; }
  }
  return s;
}
const L = (a, b) => ({ a, b });
console.log(last([L("p", 1), L("q", 2), L("p", 3), L("q", 4), L("r", 5), L("q", 6)]));
