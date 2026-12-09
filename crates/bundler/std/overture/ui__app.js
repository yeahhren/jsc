"use strict";
const R = require("overture:ui/runtime");
const L = require("overture:ui/layout");
const W = require("overture:ui/widgets");
const { DisplayList, decode } = require("overture:ui/draw");
const { jsx } = R;

R.setHostFactory(L.hostFactory);

const modBits = (m) => ({ shift: !!(m & 1), ctrl: !!(m & 2), alt: !!(m & 4), meta: !!(m & 8) });

class App {
  constructor(element, opts = {}) {
    this.opts = opts;
    this.width = opts.width ?? 800;
    this.height = opts.height ?? 600;
    this.scale = 1;
    this.background = opts.background ?? 0xfffbfeff;
    this.root = new R.Root(jsx(W.MaterialTheme, { colorScheme: opts.colorScheme, children: element }));
    this.dl = new DisplayList();
    this.tree = null;
    this.needsFrame = true;
    this.hovered = new Set();
    this.pressed = null;
    this.focus = null;
    this.cursorKind = 0;
    this.onCursor = null;
    this.lastSizes = new WeakMap();
    this.frames = 0;
    this.pointer = { x: -1, y: -1 };
    R.setWake(() => { this.needsFrame = true; if (this.onWake) this.onWake(); });
    this.root.compose();
  }

  invalidate() { this.needsFrame = true; }

  frame(now = performance.now()) {
    R.runFrameCallbacks(now);
    let guard = 0;
    do {
      if (this.root.dirty) this.root.recompose();
      this.tree = L.layoutRoot(this.root.nodes, this.width, this.height);
      this.dl.reset();
      this.dl.clear(this.background);
      for (const n of this.root.nodes) L.paintNode(n, this.dl, n.x, n.y, null);
      this.fireSizes(this.tree);
      this.fixFocus();
    } while ((this.root.dirty) && ++guard < 8);
    this.needsFrame = R.hasFrameCallbacks() || this.root.dirty;
    this.frames++;
    return this.dl;
  }

  fireSizes(node) {
    for (const m of node.mods || []) {
      if (m.t === "onSize") {
        const prev = this.lastSizes.get(m);
        if (!prev || prev.width !== node.w || prev.height !== node.h) {
          const s = { width: node.w, height: node.h };
          this.lastSizes.set(m, s);
          m.fn(s);
        }
      }
    }
    for (const c of node.children || []) this.fireSizes(c);
  }

  fixFocus() { if (this.focus && this.focus.dead) this.setFocus(null); }

  resize(w, h, scale = 1) {
    this.width = w; this.height = h; this.scale = scale; this.needsFrame = true;
  }

  hit(x, y) {
    if (!this.tree) return null;
    for (let i = this.tree.children.length - 1; i >= 0; i--) {
      const r = L.hitTest(this.tree.children[i], x, y);
      if (r) return r;
    }
    return null;
  }

  ev(node, x, y, extra) {
    return { x, y, node, localX: x - node.rect.x, localY: y - node.rect.y, ...extra, consumed: false };
  }

  chain(x, y) { const leaf = this.hit(x, y); return leaf ? L.chainOf(leaf) : []; }

  pointerMove(x, y, mods = 0) {
    this.pointer = { x, y };
    const chain = this.chain(x, y);
    const now = new Set();
    for (const n of chain) if (n.mods.some((m) => m.t === "pointer" && m.onHover)) now.add(n);
    for (const n of this.hovered) if (!now.has(n)) for (const m of L.modsOf(n, "pointer")) m.onHover && m.onHover(false, this.ev(n, x, y, { ...modBits(mods) }));
    for (const n of now) if (!this.hovered.has(n)) for (const m of L.modsOf(n, "pointer")) m.onHover && m.onHover(true, this.ev(n, x, y, { ...modBits(mods) }));
    this.hovered = now;
    let cur = 0;
    for (const n of chain) { const c = n.mods.find((m) => m.t === "pointer" && m.cursor !== undefined) || n.mods.find((m) => m.t === "cursor"); if (c) { cur = c.cursor ?? c.kind; break; } }
    if (cur !== this.cursorKind) { this.cursorKind = cur; if (this.onCursor) this.onCursor(cur); }
    if (this.pressed) {
      const p = this.pressed;
      const dx = x - p.lastX, dy = y - p.lastY;
      p.lastX = x; p.lastY = y;
      if (Math.abs(x - p.x0) + Math.abs(y - p.y0) > 3) p.dragged = true;
      for (const m of L.modsOf(p.node, "pointer")) m.onDrag && m.onDrag(this.ev(p.node, x, y, { dx, dy, ...modBits(mods) }));
    }
    for (const n of chain) { for (const m of L.modsOf(n, "pointer")) m.onMove && m.onMove(this.ev(n, x, y, modBits(mods))); }
    this.needsFrame = true;
  }

  pointerDown(x, y, button = 0, mods = 0) {
    this.pointerMove(x, y, mods);
    const chain = this.chain(x, y);
    let target = null;
    for (const n of chain) if (n.mods.some((m) => m.t === "pointer" && (m.onClick || m.onPress || m.onDrag || m.onLongClick || m.onDoubleClick))) { target = n; break; }
    let focusNode = null;
    for (const n of chain) if (n.mods.some((m) => m.t === "focus")) { focusNode = n; break; }
    this.setFocus(focusNode);
    if (target) {
      this.pressed = { node: target, x0: x, y0: y, lastX: x, lastY: y, button, dragged: false };
      for (const m of L.modsOf(target, "pointer")) m.onPress && m.onPress(this.ev(target, x, y, { button, ...modBits(mods) }));
    }
    this.needsFrame = true;
  }

  pointerUp(x, y, button = 0, mods = 0) {
    const p = this.pressed;
    this.pressed = null;
    if (!p) return;
    const inside = this.chain(x, y).includes(p.node);
    for (const m of L.modsOf(p.node, "pointer")) {
      m.onRelease && m.onRelease(this.ev(p.node, x, y, { button, ...modBits(mods) }));
      if (inside && !p.dragged) {
        const now = performance.now();
        if (m.onDoubleClick && p.node._lastClick && now - p.node._lastClick < 350) m.onDoubleClick(this.ev(p.node, x, y, { button }));
        else if (m.onClick && (button === 0 || m.anyButton)) m.onClick(this.ev(p.node, x, y, { button, ...modBits(mods) }));
        p.node._lastClick = now;
      }
    }
    this.needsFrame = true;
  }

  wheel(x, y, dx, dy) {
    for (const n of this.chain(x, y)) {
      for (const m of L.modsOf(n, "pointer")) if (m.onScroll) { m.onScroll(this.ev(n, x, y, { dx, dy })); this.needsFrame = true; return; }
      const sm = n.mods.find((m) => m.t === "scroll");
      if (sm && n.scrollMax > 0) {
        const d = sm.axis === "v" ? -dy : -dx;
        const next = Math.max(0, Math.min(n.scrollMax, (sm.state ? sm.state._v : n.scrollOffset) + d));
        if (sm.state) sm.state.value = next; else n.scrollOffset = next;
        this.needsFrame = true;
        return;
      }
    }
  }

  setFocus(node) {
    if (node === this.focus) return;
    const prev = this.focus;
    this.focus = node;
    if (prev) for (const m of L.modsOf(prev, "focus")) m.onFocus && m.onFocus(false);
    if (node) for (const m of L.modsOf(node, "focus")) m.onFocus && m.onFocus(true);
    this.needsFrame = true;
  }

  focusables() {
    const out = [];
    const walk = (n) => { if (n.mods && n.mods.some((m) => m.t === "focus")) out.push(n); for (const c of n.children || []) walk(c); };
    walk(this.tree || { children: [] });
    return out;
  }

  keyDown(key, mods = 0, repeat = false) {
    const e = { key, repeat, ...modBits(mods), consumed: false };
    let handled = false;
    for (let n = this.focus; n && !handled; n = n.parent) {
      for (const m of n.mods || []) {
        if ((m.t === "focus" && m.onKeyDown && m.onKeyDown(e)) || (m.t === "key" && m.fn(e))) { handled = true; break; }
      }
    }
    if (!handled && key === "Tab") {
      const list = this.focusables();
      if (list.length) {
        const i = list.indexOf(this.focus);
        this.setFocus(list[(i + (e.shift ? list.length - 1 : 1) + list.length) % list.length]);
      }
    }
    this.needsFrame = true;
  }

  keyUp(key, mods = 0) {
    const e = { key, ...modBits(mods) };
    for (let n = this.focus; n; n = n.parent) for (const m of n.mods || []) if (m.t === "focus" && m.onKeyUp && m.onKeyUp(e)) return;
  }

  text(s) {
    for (let n = this.focus; n; n = n.parent) for (const m of n.mods || []) if (m.t === "focus" && m.onText) { m.onText(s); this.needsFrame = true; return; }
  }

  find(pred) {
    const walk = (n) => { if (pred(n)) return n; for (const c of n.children || []) { const r = walk(c); if (r) return r; } return null; };
    return walk(this.tree || { children: [] });
  }
  findText(t) { return this.find((n) => (n.kind === "text") && n.props.text === t); }
  click(x, y) { this.pointerDown(x, y); this.pointerUp(x, y); this.frame(); }
  clickText(t) {
    const n = this.findText(t);
    if (!n) throw new Error("no text node " + JSON.stringify(t));
    const x = n.rect.x + n.rect.w / 2, y = n.rect.y + n.rect.h / 2;
    this.click(x, y);
  }
  dump() { return this.tree ? this.tree.children.map((c) => L.dump(c)).join("\n") : ""; }
  ops() { return decode(this.dl.bytes()); }
  dispose() { this.root.dispose(); R.setWake(() => {}); }
}

const renderHeadless = (element, opts) => { const app = new App(element, opts); app.frame(); return app; };

let ffiLib = null;
const libName = process.platform === "win32" ? "overture_ui.dll" : process.platform === "darwin" ? "liboverture_ui.dylib" : "liboverture_ui.so";
const BACKEND_SYMBOLS = {
  ov_ui_open: { args: ["f64", "f64", "cstring"], returns: "u32" },
  ov_ui_pump: { args: ["i32"], returns: "i32" },
  ov_ui_poll: { args: ["ptr", "u64"], returns: "u64" },
  ov_ui_event_text: { args: ["ptr", "u64"], returns: "u64" },
  ov_ui_close: { args: ["u32"], returns: "void" },
  ov_ui_submit: { args: ["u32", "ptr", "u64"], returns: "i32" },
  ov_ui_measure: { args: ["f32", "u32", "ptr", "u64", "ptr"], returns: "void" },
  ov_ui_set_cursor: { args: ["u32", "u32"], returns: "void" },
  ov_ui_set_title: { args: ["u32", "cstring"], returns: "void" },
  ov_ui_scale: { args: ["u32"], returns: "f64" },
  ov_ui_gpu: { args: [], returns: "i32" },
  ov_ui_request_redraw: { args: ["u32"], returns: "void" },
};

const loadBackend = () => {
  if (ffiLib) return ffiLib;
  const { dlopen } = require("overture:ffi");
  if (!process.env.OVERTURE_UI_LIB) {
    try {
      ffiLib = dlopen("overture:ui", BACKEND_SYMBOLS).symbols;
      return ffiLib;
    } catch {}
  }
  const fs = require("node:fs"), path = require("node:path");
  const cands = [];
  if (process.env.OVERTURE_UI_LIB) cands.push(process.env.OVERTURE_UI_LIB);
  const exeDir = path.dirname(process.execPath);
  cands.push(path.join(exeDir, libName), path.join(process.cwd(), libName), path.join(exeDir, "lib", libName));
  const found = cands.find((c) => fs.existsSync(c));
  if (!found) throw new Error(`The UI backend is not linked into this build and ${libName} was not found. Searched: ${cands.join(", ")}`);
  ffiLib = dlopen(found, BACKEND_SYMBOLS).symbols;
  return ffiLib;
};

const application = (opts, element) => {
  if (element === undefined) { element = opts; opts = {}; }
  const b = loadBackend();
  const width = opts.width ?? 960, height = opts.height ?? 640;
  const win = b.ov_ui_open(width, height, opts.title ?? "Overture");
  if (!win) throw new Error("failed to open a window");
  const meas = new Float32Array(4);
  const enc = new TextEncoder();
  L.setTextMeasurer((text, size, weight) => {
    const bytes = enc.encode(text);
    b.ov_ui_measure(size, weight, bytes, bytes.length, meas);
    return { w: meas[0], h: meas[1], ascent: meas[2] };
  });
  const app = new App(element, { ...opts, width, height });
  app.scale = b.ov_ui_scale(win);
  app.onCursor = (k) => b.ov_ui_set_cursor(win, k);
  const rec = new Uint8Array(32);
  const rdv = new DataView(rec.buffer);
  const tbuf = new Uint8Array(256);
  const dec = new TextDecoder();
  let closed = false, resolveClosed;
  const done = new Promise((r) => (resolveClosed = r));
  const close = () => { if (closed) return; closed = true; app.dispose(); b.ov_ui_close(win); resolveClosed(); };
  const tick = () => {
    if (closed) return;
    if (!b.ov_ui_pump(0)) { close(); return; }
    while (b.ov_ui_poll(rec, 32)) {
      const kind = rdv.getUint32(0, true), a = rdv.getFloat32(8, true), bb = rdv.getFloat32(12, true), c = rdv.getFloat32(16, true), d = rdv.getFloat32(20, true);
      const tl = b.ov_ui_event_text(tbuf, 256);
      const txt = tl ? dec.decode(tbuf.subarray(0, tl)) : "";
      switch (kind) {
        case 1: app.resize(a, bb, c); break;
        case 2: if (!(opts.onCloseRequest && opts.onCloseRequest() === false)) close(); break;
        case 3: app.pointerMove(a, bb, d); break;
        case 4: app.pointerDown(a, bb, c, d); break;
        case 5: app.pointerUp(a, bb, c, d); break;
        case 6: app.wheel(a, bb, c, d); break;
        case 7: app.keyDown(txt, d, c !== 0); break;
        case 8: app.keyUp(txt, d); break;
        case 9: app.text(txt); break;
      }
    }
    if (closed) return;
    if (app.needsFrame) {
      const dl = app.frame();
      b.ov_ui_submit(win, dl.bytes(), dl.len);
      setTimeout(tick, 0);
    } else setTimeout(tick, 6);
  };
  setTimeout(tick, 0);
  return { app, close, closed: done, gpu: b.ov_ui_gpu() === 1, setTitle: (t) => b.ov_ui_set_title(win, t) };
};

module.exports = { App, renderHeadless, application, loadBackend };
