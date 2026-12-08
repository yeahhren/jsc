"use strict";

const rgba = (r, g, b, a = 255) => ((r & 255) * 0x1000000 + ((g & 255) << 16) + ((b & 255) << 8) + (a & 255)) >>> 0;
const parseColor = (c) => {
  if (typeof c === "number") return c >>> 0;
  if (typeof c !== "string") return 0;
  let s = c.trim().replace(/^#/, "");
  if (s.length === 3) s = s.replace(/./g, (x) => x + x);
  if (s.length === 4) s = s.replace(/./g, (x) => x + x);
  if (s.length === 6) s += "ff";
  return parseInt(s, 16) >>> 0;
};
const Color = (c) => parseColor(c);
Object.assign(Color, {
  rgb: (r, g, b) => rgba(r, g, b, 255),
  rgba,
  hex: parseColor,
  alpha: (c, a) => ((c & 0xffffff00) | Math.round(Math.max(0, Math.min(1, a)) * 255)) >>> 0,
  mix(a, b, t) {
    const ch = (c, s) => (c >>> s) & 255;
    const m = (s) => Math.round(ch(a, s) + (ch(b, s) - ch(a, s)) * t);
    return rgba(m(24), m(16), m(8), m(0));
  },
  Transparent: 0, Black: 0x000000ff, White: 0xffffffff, Red: 0xf44336ff, Green: 0x4caf50ff, Blue: 0x2196f3ff,
  Yellow: 0xffeb3bff, Cyan: 0x00bcd4ff, Magenta: 0xe91e63ff, Gray: 0x9e9e9eff, LightGray: 0xe0e0e0ff, DarkGray: 0x424242ff,
  Orange: 0xff9800ff, Purple: 0x9c27b0ff,
});

const RoundedCornerShape = (r) => ({ radius: r, circle: false });
const CircleShape = { radius: 0, circle: true };
const RectangleShape = { radius: 0, circle: false };
const shapeRadius = (shape, w, h) => (!shape ? 0 : shape.circle ? Math.min(w, h) / 2 : Math.min(shape.radius, Math.min(w, h) / 2));

const Alignment = {
  TopStart: { h: 0, v: 0 }, TopCenter: { h: 0.5, v: 0 }, TopEnd: { h: 1, v: 0 },
  CenterStart: { h: 0, v: 0.5 }, Center: { h: 0.5, v: 0.5 }, CenterEnd: { h: 1, v: 0.5 },
  BottomStart: { h: 0, v: 1 }, BottomCenter: { h: 0.5, v: 1 }, BottomEnd: { h: 1, v: 1 },
  Start: { h: 0 }, CenterHorizontally: { h: 0.5 }, End: { h: 1 },
  Top: { v: 0 }, CenterVertically: { v: 0.5 }, Bottom: { v: 1 },
};

const Arrangement = {
  Start: { kind: "start" }, Top: { kind: "start" }, End: { kind: "end" }, Bottom: { kind: "end" }, Center: { kind: "center" },
  SpaceBetween: { kind: "between" }, SpaceAround: { kind: "around" }, SpaceEvenly: { kind: "evenly" },
  spacedBy: (gap, alignment) => ({ kind: alignment ? alignment.kind : "start", gap }),
};

const edges = (a, b, c, d) => {
  if (a !== null && typeof a === "object") {
    const o = a;
    if (o.tp !== undefined) return o;
    const h = o.horizontal || 0, v = o.vertical || 0;
    return { l: o.start ?? o.left ?? h, tp: o.top ?? v, r: o.end ?? o.right ?? h, bt: o.bottom ?? v };
  }
  if (b === undefined) return { l: a, tp: a, r: a, bt: a };
  if (c === undefined) return { l: a, tp: b, r: a, bt: b };
  return { l: a, tp: b, r: c, bt: d };
};
const PaddingValues = (a, b, c, d) => edges(a, b, c, d);

class Modifier {
  constructor(items) { this.items = items; }
  then(m) { return m && m.items && m.items.length ? new Modifier(this.items.concat(m.items)) : this; }
  add(item) { return new Modifier(this.items.concat([item])); }
  padding(a, b, c, d) { return this.add({ t: "padding", ...edges(a, b, c, d) }); }
  size(w, h = w) { return this.add({ t: "size", w, h }); }
  width(w) { return this.add({ t: "size", w }); }
  height(h) { return this.add({ t: "size", h }); }
  widthIn(min, max) { return this.add({ t: "sizeIn", minW: min, maxW: max }); }
  heightIn(min, max) { return this.add({ t: "sizeIn", minH: min, maxH: max }); }
  sizeIn(o) { return this.add({ t: "sizeIn", ...o }); }
  defaultMinSize(w, h) { return this.add({ t: "sizeIn", minW: w, minH: h }); }
  fillMaxSize(f = 1) { return this.add({ t: "fill", w: f, h: f }); }
  fillMaxWidth(f = 1) { return this.add({ t: "fill", w: f }); }
  fillMaxHeight(f = 1) { return this.add({ t: "fill", h: f }); }
  weight(w, fill = true) { return this.add({ t: "weight", weight: w, fill }); }
  align(a) { return this.add({ t: "align", a }); }
  offset(x = 0, y = 0) { return this.add({ t: "offset", x, y }); }
  aspectRatio(r) { return this.add({ t: "aspect", r }); }
  background(color, shape) { return this.add({ t: "background", color: typeof color === "object" && color && color.colors ? color : parseColor(color), shape }); }
  border(width, color, shape) { return this.add({ t: "border", width, color: parseColor(color), shape }); }
  clip(shape) { return this.add({ t: "clip", shape }); }
  clipToBounds() { return this.add({ t: "clip", shape: RectangleShape }); }
  shadow(elevation, shape, color = 0x00000066) { return this.add({ t: "shadow", elevation, shape, color }); }
  alpha(a) { return this.add({ t: "alpha", a }); }
  clickable(onClick, o) { return this.add({ t: "pointer", onClick, ...(o || {}) }); }
  combinedClickable(o) { return this.add({ t: "pointer", ...o }); }
  hoverable(onHover) { return this.add({ t: "pointer", onHover }); }
  pointerInput(handlers) { return this.add({ t: "pointer", ...handlers }); }
  draggable(onDrag, o) { return this.add({ t: "pointer", onDrag, ...(o || {}) }); }
  verticalScroll(state) { return this.add({ t: "scroll", axis: "v", state }); }
  horizontalScroll(state) { return this.add({ t: "scroll", axis: "h", state }); }
  focusable(o) { return this.add({ t: "focus", ...(o || {}) }); }
  onKeyEvent(fn) { return this.add({ t: "key", fn }); }
  onSizeChanged(fn) { return this.add({ t: "onSize", fn }); }
  drawBehind(fn) { return this.add({ t: "draw", fn, front: false }); }
  drawWithContent(fn) { return this.add({ t: "draw", fn, front: true }); }
  cursor(kind) { return this.add({ t: "cursor", kind }); }
  testTag(tag) { return this.add({ t: "tag", tag }); }
  zIndex(z) { return this.add({ t: "z", z }); }
  semantics(o) { return this.add({ t: "semantics", ...o }); }
}
const Mod = new Modifier([]);

const Brush = {
  linearGradient: (colors, angle = 90) => ({ colors: colors.map(parseColor), angle }),
  horizontalGradient: (colors) => ({ colors: colors.map(parseColor), angle: 0 }),
  verticalGradient: (colors) => ({ colors: colors.map(parseColor), angle: 90 }),
  solid: parseColor,
};

const Easing = {
  Linear: (t) => t,
  EaseIn: (t) => t * t * t,
  EaseOut: (t) => 1 - Math.pow(1 - t, 3),
  EaseInOut: (t) => (t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2),
  FastOutSlowIn: (t) => { const u = 1 - t; return 3 * u * t * t + t * t * t + 3 * u * u * t * 0.0; },
};
Easing.FastOutSlowIn = (t) => 1 - Math.pow(1 - t, 2.5);
const tween = (o = {}) => ({ kind: "tween", duration: o.durationMillis ?? o.duration ?? 300, delay: o.delayMillis ?? 0, easing: o.easing || Easing.EaseInOut });
const spring = (o = {}) => ({ kind: "spring", stiffness: o.stiffness ?? 400, damping: o.dampingRatio ?? 0.75 });
const snap = () => ({ kind: "tween", duration: 0, delay: 0, easing: Easing.Linear });

module.exports = {
  Color, parseColor, rgba, Modifier: Mod, ModifierClass: Modifier, RoundedCornerShape, CircleShape, RectangleShape, shapeRadius,
  Alignment, Arrangement, PaddingValues, Brush, Easing, tween, spring, snap, edges,
};
