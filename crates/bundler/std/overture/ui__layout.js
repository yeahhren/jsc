"use strict";
const { shapeRadius } = require("overture:ui/modifier");
const { DisplayList, DrawScope } = require("overture:ui/draw");

const INF = Infinity;
const clamp = (v, lo, hi) => (v < lo ? lo : v > hi ? hi : v);
const cons = (minW, maxW, minH, maxH) => ({ minW, maxW, minH, maxH });

const FAST = { " ": 0.28, i: 0.24, l: 0.24, j: 0.24, t: 0.32, f: 0.3, r: 0.34, I: 0.28, ".": 0.26, ",": 0.26, ":": 0.26, "'": 0.2, "|": 0.24, "!": 0.28 };
const WIDE = { m: 0.86, w: 0.78, M: 0.9, W: 1.0, "@": 0.95 };
const fallbackMeasure = (text, size, weight) => {
  let w = 0;
  for (const ch of text) {
    let f = FAST[ch] ?? WIDE[ch];
    if (f === undefined) f = ch >= "A" && ch <= "Z" ? 0.66 : ch.charCodeAt(0) > 0x2e80 ? 1.0 : 0.54;
    w += f;
  }
  w *= size * (weight >= 600 ? 1.06 : 1);
  return { w, h: size * 1.25, ascent: size * 0.98 };
};
let measurer = fallbackMeasure;
const textCache = new Map();
const setTextMeasurer = (fn) => { measurer = fn || fallbackMeasure; textCache.clear(); };
const measureText = (text, size = 14, weight = 400) => {
  const key = size + "|" + weight + "|" + text;
  let r = textCache.get(key);
  if (!r) {
    r = measurer(text, size, weight);
    if (textCache.size > 5000) textCache.clear();
    textCache.set(key, r);
  }
  return r;
};

class LayoutNode {
  constructor(type) {
    this.type = type; this.kind = type.kind; this.props = {}; this.children = []; this.parent = null; this.dead = false;
    this.mods = []; this.layers = []; this.w = 0; this.h = 0; this.x = 0; this.y = 0;
    this.rect = { x: 0, y: 0, w: 0, h: 0 }; this.vis = null; this.scrollOffset = 0; this.scrollMax = 0;
    this.lines = null; this.hover = false;
  }
}

const hostFactory = (type) => new LayoutNode(type);

const collectMods = (node) => {
  const m = node.props.modifier;
  node.mods = m && m.items ? m.items : [];
};

const parentData = (child, t) => { for (const m of child.mods) if (m.t === t) return m; return null; };

function measureLayer(node, i, c) {
  const mods = node.mods;
  if (i >= mods.length) {
    const s = measureContent(node, c);
    node.layers[i] = { ox: 0, oy: 0, w: s.w, h: s.h };
    return s;
  }
  const m = mods[i];
  const layer = (node.layers[i] = { ox: 0, oy: 0, w: 0, h: 0 });
  let s;
  switch (m.t) {
    case "padding": {
      const dw = m.l + m.r, dh = m.tp + m.bt;
      const inner = measureLayer(node, i + 1, cons(Math.max(0, c.minW - dw), Math.max(0, c.maxW - dw), Math.max(0, c.minH - dh), Math.max(0, c.maxH - dh)));
      layer.ox = m.l; layer.oy = m.tp;
      s = { w: clamp(inner.w + dw, c.minW, c.maxW), h: clamp(inner.h + dh, c.minH, c.maxH) };
      break;
    }
    case "size": {
      let { minW, maxW, minH, maxH } = c;
      if (m.w !== undefined) { const v = clamp(m.w, c.minW, c.maxW); minW = maxW = v; }
      if (m.h !== undefined) { const v = clamp(m.h, c.minH, c.maxH); minH = maxH = v; }
      const inner = measureLayer(node, i + 1, cons(minW, maxW, minH, maxH));
      s = { w: m.w !== undefined ? minW : inner.w, h: m.h !== undefined ? minH : inner.h };
      break;
    }
    case "sizeIn": {
      const minW = m.minW !== undefined ? clamp(m.minW, c.minW, c.maxW) : c.minW;
      const maxW = m.maxW !== undefined ? clamp(m.maxW, minW, c.maxW) : c.maxW;
      const minH = m.minH !== undefined ? clamp(m.minH, c.minH, c.maxH) : c.minH;
      const maxH = m.maxH !== undefined ? clamp(m.maxH, minH, c.maxH) : c.maxH;
      const inner = measureLayer(node, i + 1, cons(minW, maxW, minH, maxH));
      s = { w: clamp(inner.w, minW, maxW), h: clamp(inner.h, minH, maxH) };
      break;
    }
    case "fill": {
      let { minW, maxW, minH, maxH } = c;
      if (m.w !== undefined && maxW !== INF) { const v = Math.round(maxW * m.w); minW = Math.max(minW, v); maxW = Math.max(v, minW); }
      if (m.h !== undefined && maxH !== INF) { const v = Math.round(maxH * m.h); minH = Math.max(minH, v); maxH = Math.max(v, minH); }
      const inner = measureLayer(node, i + 1, cons(minW, maxW, minH, maxH));
      s = { w: clamp(inner.w, minW, maxW), h: clamp(inner.h, minH, maxH) };
      break;
    }
    case "aspect": {
      let w, h;
      if (c.maxW !== INF) { w = c.maxW; h = w / m.r; if (h > c.maxH) { h = c.maxH; w = h * m.r; } }
      else if (c.maxH !== INF) { h = c.maxH; w = h * m.r; }
      else { const inner0 = measureLayer(node, i + 1, c); w = inner0.w; h = w / m.r; }
      w = Math.round(w); h = Math.round(h);
      measureLayer(node, i + 1, cons(w, w, h, h));
      s = { w, h };
      break;
    }
    case "offset": {
      const inner = measureLayer(node, i + 1, c);
      layer.ox = m.x; layer.oy = m.y;
      s = inner;
      break;
    }
    case "scroll": {
      const v = m.axis === "v";
      const nc = v ? cons(c.minW, c.maxW, 0, INF) : cons(0, INF, c.minH, c.maxH);
      const inner = measureLayer(node, i + 1, nc);
      const vw = v ? inner.w : clamp(inner.w, c.minW, c.maxW);
      const vh = v ? clamp(inner.h, c.minH, c.maxH) : inner.h;
      const max = Math.max(0, v ? inner.h - vh : inner.w - vw);
      node.scrollMax = max;
      node.scrollAxis = m.axis;
      const st = m.state;
      let off = st ? st._v : node.scrollOffset;
      off = clamp(off || 0, 0, max);
      if (st) { st._v = off; st.max = max; } else node.scrollOffset = off;
      node.scrollLayer = i;
      if (v) layer.oy = -off; else layer.ox = -off;
      s = { w: vw, h: vh };
      break;
    }
    default: {
      s = measureLayer(node, i + 1, c);
    }
  }
  layer.w = s.w; layer.h = s.h;
  return s;
}

const alignH = (child, def) => { const a = parentData(child, "align"); return a && a.a.h !== undefined ? a.a.h : def; };
const alignV = (child, def) => { const a = parentData(child, "align"); return a && a.a.v !== undefined ? a.a.v : def; };

function measureContent(node, c) {
  switch (node.kind) {
    case "box": return measureBox(node, c);
    case "row": return measureRow(node, c, true);
    case "column": return measureRow(node, c, false);
    case "text": return measureTextNode(node, c);
    case "textleaf": return measureTextNode(node, c);
    default: {
      for (const ch of node.children) layoutChild(node, ch, cons(0, c.maxW, 0, c.maxH), 0, 0);
      return { w: clamp(0, c.minW, c.maxW), h: clamp(0, c.minH, c.maxH) };
    }
  }
}

function layoutChild(node, ch, c, x, y) {
  ch.parent = node;
  collectMods(ch);
  ch.layers.length = 0;
  const s = measureLayer(ch, 0, c);
  ch.w = s.w; ch.h = s.h; ch.x = x; ch.y = y;
  const ob = parentData(ch, "onSize");
  return s;
}

function measureBox(node, c) {
  const loose = cons(0, c.maxW, 0, c.maxH);
  let w = 0, h = 0;
  for (const ch of node.children) {
    collectMods(ch);
    const fillsW = ch.mods.some((m) => m.t === "fill" && m.w !== undefined);
    const fillsH = ch.mods.some((m) => m.t === "fill" && m.h !== undefined);
    const s = layoutChild(node, ch, loose, 0, 0);
    w = Math.max(w, s.w); h = Math.max(h, s.h);
  }
  w = clamp(w, c.minW, c.maxW); h = clamp(h, c.minH, c.maxH);
  const ca = node.props.contentAlignment || { h: 0, v: 0 };
  for (const ch of node.children) {
    ch.x = (w - ch.w) * alignH(ch, ca.h ?? 0);
    ch.y = (h - ch.h) * alignV(ch, ca.v ?? 0);
  }
  return { w, h };
}

function measureRow(node, c, horizontal) {
  const kids = node.children;
  const arr = (horizontal ? node.props.horizontalArrangement : node.props.verticalArrangement) || { kind: "start" };
  const gap = arr.gap || 0;
  const crossDef = horizontal ? (node.props.verticalAlignment?.v ?? 0) : (node.props.horizontalAlignment?.h ?? 0);
  const maxMain = horizontal ? c.maxW : c.maxH;
  const maxCross = horizontal ? c.maxH : c.maxW;
  const minMain = horizontal ? c.minW : c.minH;
  const minCross = horizontal ? c.minH : c.minW;
  let totalWeight = 0, fixed = 0, crossMax = 0;
  const n = kids.length;
  const gaps = Math.max(0, n - 1) * gap;
  const sizes = new Array(n);
  const weights = new Array(n).fill(0);
  for (let i = 0; i < n; i++) { collectMods(kids[i]); const w = parentData(kids[i], "weight"); if (w && w.weight > 0) { weights[i] = w; totalWeight += w.weight; } }
  const mk = (mainMin, mainMax, crossMin, crossMax2) => (horizontal ? cons(mainMin, mainMax, crossMin, crossMax2) : cons(crossMin, crossMax2, mainMin, mainMax));
  let used = gaps;
  for (let i = 0; i < n; i++) {
    if (weights[i]) continue;
    const remaining = maxMain === INF ? INF : Math.max(0, maxMain - used);
    const s = layoutChild(node, kids[i], mk(0, remaining, 0, maxCross), 0, 0);
    sizes[i] = horizontal ? s.w : s.h;
    used += sizes[i];
    crossMax = Math.max(crossMax, horizontal ? s.h : s.w);
  }
  if (totalWeight > 0) {
    const free = maxMain === INF ? 0 : Math.max(0, maxMain - used);
    for (let i = 0; i < n; i++) {
      if (!weights[i]) continue;
      const share = maxMain === INF ? INF : Math.floor((free * weights[i].weight) / totalWeight);
      const cm = weights[i].fill && maxMain !== INF ? share : 0;
      const s = layoutChild(node, kids[i], mk(cm, share, 0, maxCross), 0, 0);
      sizes[i] = horizontal ? s.w : s.h;
      used += sizes[i];
      crossMax = Math.max(crossMax, horizontal ? s.h : s.w);
    }
  }
  const main = clamp(used, minMain, maxMain);
  const cross = clamp(crossMax, minCross, maxCross);
  const freeSpace = Math.max(0, main - used);
  let pos = 0, between = gap;
  switch (arr.kind) {
    case "end": pos = freeSpace; break;
    case "center": pos = freeSpace / 2; break;
    case "between": if (n > 1) between = gap + freeSpace / (n - 1); break;
    case "around": { const s = freeSpace / Math.max(1, n); pos = s / 2; between = gap + s; break; }
    case "evenly": { const s = freeSpace / (n + 1); pos = s; between = gap + s; break; }
  }
  for (let i = 0; i < n; i++) {
    const k = kids[i];
    const cs = horizontal ? k.h : k.w;
    const ca = (horizontal ? alignV(k, crossDef) : alignH(k, crossDef)) * (cross - cs);
    if (horizontal) { k.x = pos; k.y = ca; } else { k.y = pos; k.x = ca; }
    pos += sizes[i] + between;
  }
  return horizontal ? { w: main, h: cross } : { w: cross, h: main };
}

function breakLines(text, size, weight, maxW, softWrap) {
  const lines = [];
  for (const para of text.split("\n")) {
    if (!softWrap || maxW === INF) { lines.push(para); continue; }
    const words = para.split(" ");
    let cur = "";
    words.forEach((word, wi) => {
      const trial = wi === 0 ? word : cur + " " + word;
      if (wi === 0 || measureText(trial, size, weight).w <= maxW) {
        if (wi === 0 && measureText(word, size, weight).w > maxW) {
          let piece = "";
          for (const ch of word) {
            if (piece && measureText(piece + ch, size, weight).w > maxW) { lines.push(piece); piece = ch; } else piece += ch;
          }
          cur = piece;
        } else cur = trial;
      } else if (measureText(word, size, weight).w > maxW) {
        lines.push(cur);
        let piece = "";
        for (const ch of word) {
          if (piece && measureText(piece + ch, size, weight).w > maxW) { lines.push(piece); piece = ch; } else piece += ch;
        }
        cur = piece;
      } else { lines.push(cur); cur = word; }
    });
    lines.push(cur);
  }
  return lines;
}

function measureTextNode(node, c) {
  const p = node.props;
  const size = p.fontSize ?? 14, weight = p.fontWeight ?? 400;
  const text = p.text !== undefined ? String(p.text) : "";
  const softWrap = p.softWrap !== false;
  let lines = breakLines(text, size, weight, c.maxW, softWrap);
  const met = measureText("Ag", size, weight);
  const lh = p.lineHeight ?? Math.round(met.h);
  const maxLines = p.maxLines ?? INF;
  if (lines.length > maxLines) {
    lines = lines.slice(0, maxLines);
    if (p.overflow === "ellipsis") {
      let last = lines[maxLines - 1];
      while (last.length && measureText(last + "…", size, weight).w > c.maxW) last = last.slice(0, -1);
      lines[maxLines - 1] = last + "…";
    }
  }
  let w = 0;
  node.lines = lines.map((t) => { const lw = measureText(t, size, weight).w; w = Math.max(w, lw); return { t, w: lw }; });
  node.lineH = lh; node.ascent = met.ascent + (lh - met.h) / 2;
  return { w: clamp(Math.ceil(w), c.minW, c.maxW), h: clamp(node.lines.length * lh, c.minH, c.maxH) };
}

function layoutRoot(nodes, width, height) {
  const root = { kind: "root", children: nodes, mods: [], layers: [], props: {}, w: width, h: height, x: 0, y: 0, parent: null, rect: { x: 0, y: 0, w: width, h: height } };
  for (const n of nodes) layoutChild(root, n, cons(0, width, 0, height), 0, 0);
  return root;
}

const intersect = (a, b) => {
  if (!a) return b;
  const x = Math.max(a.x, b.x), y = Math.max(a.y, b.y);
  return { x, y, w: Math.max(0, Math.min(a.x + a.w, b.x + b.w) - x), h: Math.max(0, Math.min(a.y + a.h, b.y + b.h) - y) };
};

function paintNode(node, dl, x, y, clip) {
  node.rect = { x, y, w: node.w, h: node.h };
  node.vis = intersect(clip, node.rect);
  const mods = node.mods;
  let ox = x, oy = y;
  let restores = 0;
  const fronts = [];
  let c = clip;
  for (let i = 0; i < mods.length; i++) {
    const m = mods[i];
    const L = node.layers[i];
    switch (m.t) {
      case "background":
        if (m.color && m.color.colors) dl.gradient(ox, oy, L.w, L.h, shapeRadius(m.shape, L.w, L.h), m.color.angle, m.color.colors[0], m.color.colors[m.color.colors.length - 1]);
        else if ((m.color & 255) !== 0) dl.fill(ox, oy, L.w, L.h, shapeRadius(m.shape, L.w, L.h), m.color);
        break;
      case "border":
        dl.stroke(ox, oy, L.w, L.h, shapeRadius(m.shape, L.w, L.h), m.width, m.color);
        break;
      case "shadow":
        if (m.elevation > 0) dl.shadow(ox, oy, L.w, L.h, shapeRadius(m.shape, L.w, L.h), m.elevation * 2, 0, m.elevation * 0.6, m.color);
        break;
      case "clip":
        dl.save(); dl.clip(ox, oy, L.w, L.h, shapeRadius(m.shape, L.w, L.h)); restores++;
        c = intersect(c, { x: ox, y: oy, w: L.w, h: L.h });
        break;
      case "scroll":
        dl.save(); dl.clip(ox, oy, L.w, L.h, 0); restores++;
        c = intersect(c, { x: ox, y: oy, w: L.w, h: L.h });
        break;
      case "alpha":
        dl.layer(m.a); restores++;
        break;
      case "draw":
        if (m.front) fronts.push([m, ox, oy, L.w, L.h]);
        else { dl.save().translate(ox, oy); m.fn(new DrawScope(dl, L.w, L.h)); dl.restore(); }
        break;
    }
    ox += L.ox; oy += L.oy;
  }
  node.cx = ox; node.cy = oy;
  paintContent(node, dl, ox, oy, c);
  for (const [m, fx, fy, fw, fh] of fronts) { dl.save().translate(fx, fy); m.fn(new DrawScope(dl, fw, fh)); dl.restore(); }
  while (restores--) dl.restore();
}

function paintContent(node, dl, x, y, clip) {
  if (node.kind === "text" || node.kind === "textleaf") {
    const p = node.props;
    const size = p.fontSize ?? 14, weight = p.fontWeight ?? 400, color = p.color ?? 0x000000ff;
    const cw = node.layers[node.layers.length - 1].w;
    node.lines.forEach((ln, i) => {
      const dx = p.textAlign === "center" ? (cw - ln.w) / 2 : p.textAlign === "end" ? cw - ln.w : 0;
      if (ln.t) dl.text(x + dx, y + i * node.lineH + node.ascent, size, weight, color, ln.t);
    });
    return;
  }
  const kids = node.children;
  const ordered = kids.some((k) => k.mods && k.mods.some((m) => m.t === "z")) ? [...kids].sort((a, b) => zOf(a) - zOf(b)) : kids;
  for (const k of ordered) paintNode(k, dl, x + k.x, y + k.y, clip);
}
const zOf = (n) => { for (const m of n.mods) if (m.t === "z") return m.z; return 0; };

function hitTest(node, px, py) {
  if (!node.vis) return null;
  const v = node.vis;
  if (px < v.x || py < v.y || px >= v.x + v.w || py >= v.y + v.h) return null;
  const kids = node.children;
  for (let i = kids.length - 1; i >= 0; i--) {
    const r = hitTest(kids[i], px, py);
    if (r) return r;
  }
  return node;
}

const chainOf = (leaf) => { const out = []; for (let n = leaf; n && n.kind !== "root"; n = n.parent) out.push(n); return out; };
const modsOf = (node, t) => node.mods.filter((m) => m.t === t);

function dump(node, indent = "") {
  const lines = [];
  const name = node.kind;
  let extra = "";
  if (node.kind === "text" || node.kind === "textleaf") extra = " " + JSON.stringify(node.props.text ?? "");
  lines.push(`${indent}${name}${extra} @${Math.round(node.rect.x)},${Math.round(node.rect.y)} ${Math.round(node.w)}x${Math.round(node.h)}`);
  for (const k of node.children) lines.push(dump(k, indent + "  "));
  return lines.join("\n");
}

module.exports = { LayoutNode, hostFactory, layoutRoot, paintNode, hitTest, chainOf, modsOf, dump, measureText, setTextMeasurer, DisplayList, collectMods, INF, cons };
