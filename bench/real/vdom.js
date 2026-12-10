let seed = 777;
function rnd() {
  seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff;
  return seed / 0x80000000;
}

const TEXT = Symbol("text");
const EMPTY = [];

function h(type, props, ...children) {
  const flat = [];
  flatten(children, flat);
  return { type, props: props || {}, key: props?.key ?? null, children: flat, dom: null, comp: null };
}
function flatten(list, out) {
  for (const c of list) {
    if (Array.isArray(c)) flatten(c, out);
    else if (c == null || c === false || c === true) continue;
    else if (typeof c === "object") out.push(c);
    else out.push({ type: TEXT, props: { nodeValue: String(c) }, key: null, children: EMPTY, dom: null, comp: null });
  }
}

let ops = 0;
class FakeNode {
  constructor(tag) {
    this.tag = tag;
    this.attrs = new Map();
    this.listeners = Object.create(null);
    this.childNodes = [];
    this.parent = null;
    this.nodeValue = "";
  }
  setAttribute(k, v) { ops++; this.attrs.set(k, v); }
  removeAttribute(k) { ops++; this.attrs.delete(k); }
  insertBefore(child, ref) {
    ops++;
    if (child.parent) child.parent.removeChild(child);
    const i = ref ? this.childNodes.indexOf(ref) : -1;
    if (i < 0) this.childNodes.push(child); else this.childNodes.splice(i, 0, child);
    child.parent = this;
  }
  appendChild(child) { this.insertBefore(child, null); }
  removeChild(child) {
    ops++;
    const i = this.childNodes.indexOf(child);
    if (i >= 0) this.childNodes.splice(i, 1);
    child.parent = null;
  }
  get textContent() {
    if (this.tag === "#text") return this.nodeValue;
    let s = "";
    for (const c of this.childNodes) s += c.textContent;
    return s;
  }
  serialize() {
    if (this.tag === "#text") return this.nodeValue;
    let a = "";
    for (const [k, v] of this.attrs) a += ` ${k}="${v}"`;
    return `<${this.tag}${a}>${this.childNodes.map((c) => c.serialize()).join("")}</${this.tag}>`;
  }
}

function setProps(dom, oldProps, newProps) {
  for (const k in oldProps) {
    if (k === "key" || k === "children") continue;
    if (!(k in newProps)) {
      if (k.startsWith("on")) delete dom.listeners[k.slice(2).toLowerCase()];
      else dom.removeAttribute(k);
    }
  }
  for (const k in newProps) {
    if (k === "key" || k === "children") continue;
    const v = newProps[k];
    if (oldProps[k] === v) continue;
    if (k.startsWith("on")) dom.listeners[k.slice(2).toLowerCase()] = v;
    else if (k === "style" && typeof v === "object") dom.setAttribute("style", Object.entries(v).map(([p, x]) => `${p.replace(/[A-Z]/g, (m) => "-" + m.toLowerCase())}:${x}`).join(";"));
    else if (k === "className") dom.setAttribute("class", v);
    else dom.setAttribute(k, v);
  }
}

function renderComponent(vnode) {
  const out = vnode.type({ ...vnode.props, children: vnode.children });
  return out;
}

function mount(vnode, parent, ref) {
  if (typeof vnode.type === "function") {
    const child = renderComponent(vnode);
    vnode.comp = child;
    mount(child, parent, ref);
    vnode.dom = child.dom;
    return;
  }
  let dom;
  if (vnode.type === TEXT) {
    dom = new FakeNode("#text");
    dom.nodeValue = vnode.props.nodeValue;
  } else {
    dom = new FakeNode(vnode.type);
    setProps(dom, {}, vnode.props);
    for (const c of vnode.children) mount(c, dom, null);
  }
  vnode.dom = dom;
  parent.insertBefore(dom, ref);
}

function unmount(vnode) {
  if (vnode.dom && vnode.dom.parent) vnode.dom.parent.removeChild(vnode.dom);
}

function sameType(a, b) {
  return a.type === b.type && a.key === b.key;
}

function patch(oldV, newV, parent) {
  if (!sameType(oldV, newV)) {
    mount(newV, parent, oldV.dom);
    unmount(oldV);
    return;
  }
  if (typeof newV.type === "function") {
    if (newV.type.memo && shallowEqual(oldV.props, newV.props) && oldV.children.length === 0 && newV.children.length === 0) {
      newV.comp = oldV.comp;
      newV.dom = oldV.dom;
      return;
    }
    const child = renderComponent(newV);
    patch(oldV.comp, child, parent);
    newV.comp = child;
    newV.dom = child.dom;
    return;
  }
  const dom = (newV.dom = oldV.dom);
  if (newV.type === TEXT) {
    if (oldV.props.nodeValue !== newV.props.nodeValue) { dom.nodeValue = newV.props.nodeValue; ops++; }
    return;
  }
  setProps(dom, oldV.props, newV.props);
  diffChildren(dom, oldV.children, newV.children);
}

function shallowEqual(a, b) {
  const ka = Object.keys(a);
  if (ka.length !== Object.keys(b).length) return false;
  for (const k of ka) if (a[k] !== b[k]) return false;
  return true;
}

function diffChildren(dom, oldCh, newCh) {
  const keyed = oldCh.length > 0 && oldCh[0].key != null;
  if (!keyed) {
    const common = Math.min(oldCh.length, newCh.length);
    for (let i = 0; i < common; i++) patch(oldCh[i], newCh[i], dom);
    for (let i = common; i < newCh.length; i++) mount(newCh[i], dom, null);
    for (let i = common; i < oldCh.length; i++) unmount(oldCh[i]);
    return;
  }
  const oldMap = new Map();
  for (let i = 0; i < oldCh.length; i++) oldMap.set(oldCh[i].key, oldCh[i]);
  const used = new Set();
  let ref = null;
  for (let i = newCh.length - 1; i >= 0; i--) {
    const nv = newCh[i];
    const ov = oldMap.get(nv.key);
    if (ov && sameType(ov, nv)) {
      patch(ov, nv, dom);
      used.add(nv.key);
      const next = ref;
      if (nv.dom.parent !== dom || (next ? dom.childNodes[dom.childNodes.indexOf(nv.dom) + 1] !== next : dom.childNodes[dom.childNodes.length - 1] !== nv.dom)) dom.insertBefore(nv.dom, next);
    } else {
      mount(nv, dom, ref);
    }
    ref = nv.dom;
  }
  for (const ov of oldCh) if (!used.has(ov.key)) unmount(ov);
}

function Row({ item, selected, onSelect }) {
  return h("tr", { key: item.id, className: selected ? "row selected" : "row", "data-id": item.id },
    h("td", { className: "id" }, item.id),
    h("td", { className: "label" }, h("a", { onClick: onSelect, href: "#" + item.id }, item.label)),
    h("td", { style: { textAlign: "right", fontWeight: item.score > 50 ? "bold" : "normal" } }, item.score.toFixed(1)),
    item.tags.length ? h("td", null, item.tags.map((t) => h("span", { key: t, className: "tag" }, t))) : h("td", null, "-"));
}
Row.memo = true;

function Header({ title, count, sort }) {
  return h("thead", null, h("tr", null, h("th", { colSpan: 4 }, title, " (", count, ") sorted by ", sort)));
}

function App({ state }) {
  const rows = state.items.map((item) => h(Row, { key: item.id, item, selected: state.selected === item.id, onSelect: state.handler }));
  return h("div", { id: "app", className: state.dark ? "dark" : "light" },
    h("h1", null, "Dashboard"),
    state.error ? h("p", { className: "error" }, state.error) : null,
    h("table", { className: "grid" }, h(Header, { title: "Items", count: state.items.length, sort: state.sort }), h("tbody", null, rows)),
    h("footer", null, `page ${state.page}`));
}

const ADJ = ["pretty", "large", "big", "small", "tall", "short", "long", "handsome", "plain", "quaint", "clean"];
const NOUN = ["table", "chair", "house", "bbq", "desk", "car", "pony", "cookie", "sandwich", "burger", "pizza"];
let nextId = 1;
function makeItem() {
  return { id: nextId++, label: ADJ[(rnd() * ADJ.length) | 0] + " " + NOUN[(rnd() * NOUN.length) | 0], score: rnd() * 100, tags: ["a", "b", "c", "d"].filter(() => rnd() < 0.3) };
}

const t = Date.now();
const root = new FakeNode("body");
const handler = () => {};
let state = { items: [], selected: -1, sort: "id", page: 1, dark: false, error: null, handler };
for (let i = 0; i < 1000; i++) state.items.push(makeItem());
let prev = h(App, { state });
mount(prev, root, null);
for (let frame = 0; frame < 300; frame++) {
  const kind = frame % 6;
  let items = state.items;
  if (kind === 0) items = items.map((it, i) => (i % 10 === 0 ? { ...it, label: it.label + " !!!" } : it));
  else if (kind === 1) { items = items.slice(); const a = (rnd() * items.length) | 0; const b = (rnd() * items.length) | 0; const tmp = items[a]; items[a] = items[b]; items[b] = tmp; }
  else if (kind === 2) { items = items.slice(); items.splice((rnd() * items.length) | 0, 5); for (let i = 0; i < 5; i++) items.push(makeItem()); }
  else if (kind === 3) items = items.slice().sort((x, y) => (state.sort === "id" ? y.score - x.score : x.id - y.id));
  else if (kind === 4) items = [makeItem(), ...items.slice(0, -1)];
  state = { ...state, items, selected: items[(rnd() * items.length) | 0].id, sort: kind === 3 ? (state.sort === "id" ? "score" : "id") : state.sort, page: state.page + (kind === 5 ? 1 : 0), dark: frame % 50 === 49 ? !state.dark : state.dark, error: frame % 37 === 0 ? "Oops " + frame : null };
  const next = h(App, { state });
  patch(prev, next, root);
  prev = next;
}
const html = root.serialize();
let hsh = 2166136261;
for (let i = 0; i < html.length; i++) hsh = Math.imul(hsh ^ html.charCodeAt(i), 16777619);
console.log("vdom", hsh >>> 0, html.length, ops, Date.now() - t);
