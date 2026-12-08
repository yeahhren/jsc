"use strict";
const R = require("overture:ui/runtime");
const M = require("overture:ui/modifier");
const L = require("overture:ui/layout");
const { jsx, remember, mutableStateOf, compositionLocalOf, CompositionLocalProvider, DisposableEffect, LaunchedEffect, onFrame, State } = R;
const { Modifier, Color, RoundedCornerShape, CircleShape, RectangleShape, Alignment, Arrangement, tween, spring, Easing } = M;

const host = (kind) => { const f = () => null; f.kind = kind; return f; };
const Box = host("box"), Row = host("row"), Column = host("column"), Spacer = host("spacer"), Canvas = host("canvas"), BasicText = host("text");

const lightColorScheme = (o = {}) => ({
  primary: 0x6750a4ff, onPrimary: 0xffffffff, primaryContainer: 0xeaddffff, onPrimaryContainer: 0x21005dff,
  secondary: 0x625b71ff, onSecondary: 0xffffffff, secondaryContainer: 0xe8def8ff, onSecondaryContainer: 0x1d192bff,
  tertiary: 0x7d5260ff, onTertiary: 0xffffffff, background: 0xfffbfeff, onBackground: 0x1c1b1fff,
  surface: 0xfffbfeff, onSurface: 0x1c1b1fff, surfaceVariant: 0xe7e0ecff, onSurfaceVariant: 0x49454fff,
  outline: 0x79747eff, outlineVariant: 0xcac4d0ff, error: 0xb3261eff, onError: 0xffffffff, scrim: 0x000000ff, ...o,
});
const darkColorScheme = (o = {}) => ({
  primary: 0xd0bcffff, onPrimary: 0x381e72ff, primaryContainer: 0x4f378bff, onPrimaryContainer: 0xeaddffff,
  secondary: 0xccc2dcff, onSecondary: 0x332d41ff, secondaryContainer: 0x4a4458ff, onSecondaryContainer: 0xe8def8ff,
  tertiary: 0xefb8c8ff, onTertiary: 0x492532ff, background: 0x1c1b1fff, onBackground: 0xe6e1e5ff,
  surface: 0x1c1b1fff, onSurface: 0xe6e1e5ff, surfaceVariant: 0x49454fff, onSurfaceVariant: 0xcac4d0ff,
  outline: 0x938f99ff, outlineVariant: 0x49454fff, error: 0xf2b8b5ff, onError: 0x601410ff, scrim: 0x000000ff, ...o,
});
const typography = () => ({
  displayLarge: { fontSize: 57, fontWeight: 400 }, headlineLarge: { fontSize: 32, fontWeight: 400 }, headlineMedium: { fontSize: 28, fontWeight: 400 },
  titleLarge: { fontSize: 22, fontWeight: 500 }, titleMedium: { fontSize: 16, fontWeight: 600 }, titleSmall: { fontSize: 14, fontWeight: 600 },
  bodyLarge: { fontSize: 16, fontWeight: 400 }, bodyMedium: { fontSize: 14, fontWeight: 400 }, bodySmall: { fontSize: 12, fontWeight: 400 },
  labelLarge: { fontSize: 14, fontWeight: 600 }, labelMedium: { fontSize: 12, fontWeight: 600 }, labelSmall: { fontSize: 11, fontWeight: 600 },
});
const shapes = () => ({ small: RoundedCornerShape(8), medium: RoundedCornerShape(12), large: RoundedCornerShape(16), full: CircleShape });

const LocalColors = compositionLocalOf(lightColorScheme());
const LocalTypography = compositionLocalOf(typography());
const LocalShapes = compositionLocalOf(shapes());
const LocalContentColor = compositionLocalOf(0x1c1b1fff);

const MaterialTheme = (props) => {
  const colors = props.colorScheme || lightColorScheme();
  return jsx(CompositionLocalProvider, {
    values: [[LocalColors, colors], [LocalTypography, props.typography || typography()], [LocalShapes, props.shapes || shapes()], [LocalContentColor, colors.onBackground]],
    children: props.children,
  });
};
Object.defineProperties(MaterialTheme, {
  colorScheme: { get: () => LocalColors.current },
  typography: { get: () => LocalTypography.current },
  shapes: { get: () => LocalShapes.current },
});

const textOf = (children) => (Array.isArray(children) ? children.flat(Infinity).filter((c) => c !== null && c !== undefined && c !== false && c !== true).map((c) => (c instanceof State ? c.value : String(c))).join("") : children === null || children === undefined ? "" : String(children));

const Text = (props) => {
  const style = props.style || (props.variant ? LocalTypography.current[props.variant] : null) || LocalTypography.current.bodyMedium;
  const text = props.text !== undefined ? String(props.text) : textOf(props.children);
  return jsx(BasicText, {
    text, modifier: props.modifier, fontSize: props.fontSize ?? style.fontSize, fontWeight: props.fontWeight ?? style.fontWeight,
    color: props.color !== undefined ? M.parseColor(props.color) : LocalContentColor.current, maxLines: props.maxLines, overflow: props.overflow,
    textAlign: props.textAlign, lineHeight: props.lineHeight ?? style.lineHeight, softWrap: props.softWrap,
  });
};

const Surface = (props) => {
  const colors = LocalColors.current;
  const color = props.color !== undefined ? M.parseColor(props.color) : colors.surface;
  const shape = props.shape || RectangleShape;
  let m = Modifier;
  if (props.shadowElevation) m = m.shadow(props.shadowElevation, shape);
  m = m.clip(shape).background(color, shape).then(props.modifier);
  return jsx(CompositionLocalProvider, {
    values: [[LocalContentColor, props.contentColor !== undefined ? M.parseColor(props.contentColor) : colors.onSurface]],
    children: jsx(Box, { modifier: m, contentAlignment: props.contentAlignment, children: props.children }),
  });
};

const Card = (props) => {
  const colors = LocalColors.current;
  return jsx(Surface, { color: props.color ?? colors.surfaceVariant, contentColor: colors.onSurfaceVariant, shape: props.shape || LocalShapes.current.medium, shadowElevation: props.elevation ?? 0, modifier: props.modifier, children: jsx(Column, { modifier: Modifier.padding(props.padding ?? 16), children: props.children }) });
};

const interaction = () => {
  const hover = remember(() => mutableStateOf(false));
  const press = remember(() => mutableStateOf(false));
  const bind = (onClick) => ({ onHover: (h) => (hover.value = h), onPress: () => (press.value = true), onRelease: () => (press.value = false), onClick, cursor: 1 });
  return { hover, press, bind };
};

const withState = (base, hover, press) => (press ? Color.mix(base, 0x000000ff, 0.16) : hover ? Color.mix(base, 0x000000ff, 0.08) : base);

const ButtonBase = (props, kind) => {
  const colors = LocalColors.current;
  const it = interaction();
  const enabled = props.enabled !== false;
  const shape = props.shape || LocalShapes.current.full;
  let bg = 0, fg = colors.primary, border = null;
  if (kind === "filled") { bg = colors.primary; fg = colors.onPrimary; }
  else if (kind === "tonal") { bg = colors.secondaryContainer; fg = colors.onSecondaryContainer; }
  else if (kind === "outlined") border = colors.outline;
  if (props.containerColor !== undefined) bg = M.parseColor(props.containerColor);
  if (props.contentColor !== undefined) fg = M.parseColor(props.contentColor);
  if (!enabled) { bg = bg ? Color.alpha(colors.onSurface, 0.12) : 0; fg = Color.alpha(colors.onSurface, 0.38); }
  const shown = bg ? withState(bg, it.hover.value && enabled, it.press.value && enabled) : (it.hover.value && enabled ? Color.alpha(fg, it.press.value ? 0.16 : 0.08) : 0);
  let m = Modifier.defaultMinSize(kind === "text" ? 0 : 64, 40).clip(shape).background(shown, shape);
  if (border !== null) m = m.border(1, enabled ? border : Color.alpha(colors.onSurface, 0.12), shape);
  m = m.then(props.modifier);
  if (enabled) m = m.pointerInput(it.bind(props.onClick));
  return jsx(CompositionLocalProvider, {
    values: [[LocalContentColor, fg]],
    children: jsx(Row, { modifier: m.padding(kind === "text" ? 12 : 24, 10), horizontalArrangement: Arrangement.Center, verticalAlignment: Alignment.CenterVertically, children: isTextual(props.children) ? jsx(Text, { fontWeight: 600, children: props.children }) : props.children }),
  });
};
const isTextual = (c) => typeof c === "string" || typeof c === "number" || (Array.isArray(c) && c.length > 0 && c.every((x) => typeof x === "string" || typeof x === "number" || x instanceof State));
const Button = (p) => ButtonBase(p, "filled");
const FilledTonalButton = (p) => ButtonBase(p, "tonal");
const OutlinedButton = (p) => ButtonBase(p, "outlined");
const TextButton = (p) => ButtonBase(p, "text");
const IconButton = (props) => {
  const it = interaction();
  const fg = LocalContentColor.current;
  return jsx(Box, { modifier: Modifier.size(40).clip(CircleShape).background(it.press.value ? Color.alpha(fg, 0.16) : it.hover.value ? Color.alpha(fg, 0.08) : 0, CircleShape).pointerInput(it.bind(props.onClick)).then(props.modifier), contentAlignment: Alignment.Center, children: props.children });
};

const Divider = (props) => jsx(Box, { modifier: Modifier.fillMaxWidth().height(props.thickness ?? 1).background(props.color ?? LocalColors.current.outlineVariant).then(props.modifier) });

const animateValue = (target, spec, lerp, key) => {
  const st = remember(() => ({ s: mutableStateOf(target), from: target, to: target }));
  DisposableEffect([key ? key(target) : target], () => {
    if (Object.is(st.to, target) && st.s.peek() === target) return undefined;
    st.from = st.s.peek();
    st.to = target;
    const t0 = performance.now();
    const sp = spec || tween();
    let vel = 0, pos = 0;
    const stop = onFrame((now) => {
      const t = ((now ?? performance.now()) - t0 - (sp.delay || 0));
      if (t < 0) return true;
      if (sp.kind === "spring") {
        const k = sp.stiffness, c = 2 * sp.damping * Math.sqrt(k);
        const dt = 1 / 60;
        for (let i = 0; i < 4; i++) { const a = -k * (pos - 1) - c * vel; vel += a * dt / 4; pos += vel * dt / 4; }
        st.s.value = lerp(st.from, st.to, pos);
        if (Math.abs(pos - 1) < 0.001 && Math.abs(vel) < 0.01) { st.s.value = st.to; return false; }
        return true;
      }
      const p = sp.duration <= 0 ? 1 : Math.min(1, t / sp.duration);
      st.s.value = p >= 1 ? st.to : lerp(st.from, st.to, sp.easing(p));
      return p < 1;
    });
    return stop;
  });
  return st.s;
};
const animateFloatAsState = (target, spec) => animateValue(target, spec, (a, b, t) => a + (b - a) * t);
const animateColorAsState = (target, spec) => animateValue(target, spec, (a, b, t) => Color.mix(a, b, t));
const animateDpAsState = animateFloatAsState;

const AnimatedVisibility = (props) => {
  const a = animateFloatAsState(props.visible ? 1 : 0, props.spec || tween({ durationMillis: 200 }));
  if (!props.visible && a.value <= 0.001) return null;
  return jsx(Box, { modifier: Modifier.alpha(a.value).then(props.modifier), children: props.children });
};

class ScrollState extends State {
  constructor(initial = 0) { super(initial); this.max = 0; }
  scrollTo(v) { this.value = Math.max(0, Math.min(v, this.max || v)); }
  scrollBy(d) { this.scrollTo(this._v + d); }
  get maxValue() { return this.max; }
}
const rememberScrollState = (initial = 0) => remember(() => new ScrollState(initial));

const Checkbox = (props) => {
  const colors = LocalColors.current;
  const it = interaction();
  const on = props.checked;
  const bg = on ? colors.primary : 0;
  return jsx(Box, {
    modifier: Modifier.size(20).clip(RoundedCornerShape(3)).background(withState(bg, it.hover.value, false), RoundedCornerShape(3)).border(2, on ? colors.primary : colors.onSurfaceVariant, RoundedCornerShape(3))
      .drawBehind((d) => { if (on) { d.drawLine(colors.onPrimary, { x: 5, y: 10.5 }, { x: 8.5, y: 14 }, 2); d.drawLine(colors.onPrimary, { x: 8.5, y: 14 }, { x: 15, y: 6.5 }, 2); } })
      .pointerInput(it.bind(() => props.onCheckedChange && props.onCheckedChange(!on))).then(props.modifier),
  });
};

const Switch = (props) => {
  const colors = LocalColors.current;
  const it = interaction();
  const on = props.checked;
  const x = animateFloatAsState(on ? 1 : 0, tween({ durationMillis: 150 }));
  return jsx(Box, {
    modifier: Modifier.size(52, 32).clip(CircleShape).background(on ? colors.primary : colors.surfaceVariant, CircleShape).border(2, on ? colors.primary : colors.outline, CircleShape)
      .drawBehind((d) => { const r = 8 + 4 * x.peek(); d.drawCircle(on ? colors.onPrimary : colors.outline, { cx: 16 + 20 * x.peek(), cy: 16, radius: r }); })
      .pointerInput(it.bind(() => props.onCheckedChange && props.onCheckedChange(!on))).then(props.modifier),
    children: jsx(Spacer, { modifier: Modifier.size(x.value * 0 + 52, 32) }),
  });
};

const RadioButton = (props) => {
  const colors = LocalColors.current;
  const it = interaction();
  return jsx(Box, {
    modifier: Modifier.size(20).drawBehind((d) => {
      d.dl.ring(10, 10, 9, 2, props.selected ? colors.primary : colors.onSurfaceVariant);
      if (props.selected) d.drawCircle(colors.primary, { cx: 10, cy: 10, radius: 5 });
    }).pointerInput(it.bind(props.onClick)).then(props.modifier),
  });
};

const Slider = (props) => {
  const colors = LocalColors.current;
  const min = props.min ?? 0, max = props.max ?? 1;
  const frac = (props.value - min) / (max - min || 1);
  const set = (e) => { const f = Math.max(0, Math.min(1, (e.x - e.node.rect.x - 10) / Math.max(1, e.node.rect.w - 20))); props.onValueChange && props.onValueChange(min + f * (max - min)); };
  return jsx(Box, {
    modifier: Modifier.fillMaxWidth().height(32).drawBehind((d) => {
      const w = d.width - 20;
      d.drawRoundRect(colors.surfaceVariant, { x: 10, y: 14, width: w, height: 4, radius: 2 });
      d.drawRoundRect(colors.primary, { x: 10, y: 14, width: Math.max(0, w * frac), height: 4, radius: 2 });
      d.drawCircle(colors.primary, { cx: 10 + w * frac, cy: 16, radius: 10 });
    }).pointerInput({ onPress: set, onDrag: set, cursor: 1 }).then(props.modifier),
  });
};

const LinearProgressIndicator = (props) => {
  const colors = LocalColors.current;
  const frac = props.progress;
  const t = remember(() => mutableStateOf(0));
  DisposableEffect([frac === undefined], () => (frac === undefined ? onFrame((now) => { t.value = ((now ?? performance.now()) % 1500) / 1500; return true; }) : undefined));
  return jsx(Box, { modifier: Modifier.fillMaxWidth().height(4).clip(RoundedCornerShape(2)).background(colors.surfaceVariant, RoundedCornerShape(2)).drawBehind((d) => {
    if (frac !== undefined) d.drawRoundRect(colors.primary, { width: d.width * Math.max(0, Math.min(1, frac)), radius: 2 });
    else { const p = t.peek(); const w = d.width * 0.3; d.drawRoundRect(colors.primary, { x: (d.width + w) * p - w, width: w, radius: 2 }); }
  }).then(props.modifier) });
};

const TextField = (props) => {
  const colors = LocalColors.current;
  const focused = remember(() => mutableStateOf(false));
  const caret = remember(() => mutableStateOf((props.value || "").length));
  const blink = remember(() => mutableStateOf(true));
  const value = props.value ?? "";
  const pos = Math.min(caret.value, value.length);
  const size = props.fontSize ?? 16;
  const multi = props.singleLine === false;
  DisposableEffect([focused.value], () => {
    if (!focused.value) return undefined;
    blink.value = true;
    const id = setInterval(() => (blink.value = !blink.value), 530);
    return () => clearInterval(id);
  });
  const change = (v, c) => { caret.value = c; props.onValueChange && props.onValueChange(v); };
  const handlers = {
    onFocus: (f) => (focused.value = f),
    onText: (s) => change(value.slice(0, pos) + s + value.slice(pos), pos + s.length),
    onKeyDown: (e) => {
      switch (e.key) {
        case "Backspace": if (pos > 0) change(value.slice(0, pos - 1) + value.slice(pos), pos - 1); return true;
        case "Delete": if (pos < value.length) change(value.slice(0, pos) + value.slice(pos + 1), pos); return true;
        case "ArrowLeft": caret.value = Math.max(0, pos - 1); blink.value = true; return true;
        case "ArrowRight": caret.value = Math.min(value.length, pos + 1); blink.value = true; return true;
        case "Home": caret.value = 0; return true;
        case "End": caret.value = value.length; return true;
        case "Enter": if (multi) change(value.slice(0, pos) + "\n" + value.slice(pos), pos + 1); else props.onSubmit && props.onSubmit(value); return true;
      }
      return false;
    },
  };
  const place = (e) => {
    const lx = e.x - e.node.rect.x - 12;
    let i = 0;
    while (i < value.length && L.measureText(value.slice(0, i + 1), size, 400).w < lx + 2) i++;
    caret.value = i; blink.value = true;
  };
  const shape = LocalShapes.current.small;
  const outlined = props.variant !== "filled";
  let m = Modifier.fillMaxWidth().defaultMinSize(0, multi ? 96 : 52).clip(shape);
  m = outlined ? m.border(focused.value ? 2 : 1, focused.value ? colors.primary : colors.outline, shape) : m.background(colors.surfaceVariant, shape);
  m = m.focusable(handlers).pointerInput({ onPress: place, cursor: 2 }).then(props.modifier);
  const fg = colors.onSurface;
  return jsx(Box, {
    modifier: m.padding(12, 14), contentAlignment: multi ? Alignment.TopStart : Alignment.CenterStart,
    children: [
      value.length === 0 && props.placeholder ? jsx(Text, { fontSize: size, color: colors.onSurfaceVariant, children: props.placeholder }) : null,
      jsx(Box, {
        modifier: Modifier.drawBehind((d) => {
          if (focused.peek() && blink.peek()) {
            const before = value.slice(0, pos).split("\n");
            const line = before.length - 1;
            const cx = L.measureText(before[line], size, 400).w;
            d.drawLine(fg, { x: cx, y: line * Math.round(size * 1.25) + 1 }, { x: cx, y: (line + 1) * Math.round(size * 1.25) - 1 }, 1.5);
          }
        }),
        children: jsx(BasicText, { text: props.password ? "•".repeat(value.length) : value, fontSize: size, fontWeight: 400, color: fg }),
      }),
    ],
  });
};
const OutlinedTextField = TextField;

const LazyColumn = (props) => lazy(props, true);
const LazyRow = (props) => lazy(props, false);
function lazy(props, vertical) {
  const items = props.items || [];
  const est = props.estimatedItemSize ?? (vertical ? 48 : 120);
  const gap = props.spacing ?? 0;
  const scroll = rememberScrollState();
  const sizes = remember(() => new Map());
  const viewport = remember(() => mutableStateOf(vertical ? 600 : 800));
  const bump = remember(() => mutableStateOf(0));
  bump.value;
  const off = scroll.value;
  const keyOf = (it, i) => (props.itemKey ? props.itemKey(it, i) : i);
  let top = 0;
  const tops = new Array(items.length);
  for (let i = 0; i < items.length; i++) { tops[i] = top; top += (sizes.get(keyOf(items[i], i)) ?? est) + gap; }
  const total = Math.max(0, top - gap);
  const vp = viewport.value;
  const over = vp * 0.5;
  let first = 0;
  while (first < items.length && tops[first] + (sizes.get(keyOf(items[first], first)) ?? est) < off - over) first++;
  let last = first;
  while (last < items.length && tops[last] < off + vp + over) last++;
  const pre = first > 0 ? tops[first] : 0;
  const post = Math.max(0, total - (last > 0 && last <= items.length ? (last < items.length ? tops[last] : total) : 0));
  const Main = vertical ? Column : Row;
  const sz = (v) => (vertical ? Modifier.height(v) : Modifier.width(v));
  const kids = [];
  if (pre > 0) kids.push(jsx(Spacer, { modifier: sz(pre) }, "__pre"));
  for (let i = first; i < last; i++) {
    const key = keyOf(items[i], i);
    kids.push(jsx(Box, {
      modifier: Modifier.onSizeChanged((s) => {
        const v = vertical ? s.height : s.width;
        if (sizes.get(key) !== v) { sizes.set(key, v); bump.value = bump.peek() + 1; }
      }).then(i < items.length - 1 ? (vertical ? Modifier.padding({ bottom: gap }) : Modifier.padding({ end: gap })) : Modifier),
      children: props.itemContent(items[i], i),
    }, "k" + key));
  }
  if (post > 0) kids.push(jsx(Spacer, { modifier: sz(post) }, "__post"));
  const mod = Modifier.onSizeChanged((s) => { const v = vertical ? s.height : s.width; if (Math.abs(viewport.peek() - v) > 0.5) viewport.value = v; }).then(vertical ? Modifier.verticalScroll(scroll) : Modifier.horizontalScroll(scroll));
  return jsx(Box, { modifier: (props.modifier || Modifier).then(mod), children: jsx(Main, { modifier: vertical ? Modifier.fillMaxWidth() : Modifier.fillMaxHeight(), children: kids }) });
}

const TopAppBar = (props) => {
  const colors = LocalColors.current;
  return jsx(Row, { modifier: Modifier.fillMaxWidth().height(64).background(colors.surface).padding(16, 0), verticalAlignment: Alignment.CenterVertically, children: jsx(Text, { variant: "titleLarge", children: props.title }) });
};
const Scaffold = (props) => jsx(Column, { modifier: Modifier.fillMaxSize().background(LocalColors.current.background).then(props.modifier), children: [props.topBar, jsx(Box, { modifier: Modifier.weight(1), children: props.children }), props.bottomBar] });

const Image = (props) => jsx(Box, { modifier: Modifier.size(props.width ?? 48, props.height ?? 48).background(LocalColors.current.surfaceVariant, props.shape).then(props.modifier) });
const Icon = (props) => jsx(Text, { fontSize: props.size ?? 20, color: props.tint, children: props.glyph });

module.exports = {
  Box, Row, Column, Spacer, Canvas, BasicText, Text, Surface, Card, Button, FilledTonalButton, OutlinedButton, TextButton, IconButton, Divider,
  Checkbox, Switch, RadioButton, Slider, LinearProgressIndicator, TextField, OutlinedTextField, LazyColumn, LazyRow, TopAppBar, Scaffold,
  Image, Icon, AnimatedVisibility, MaterialTheme, lightColorScheme, darkColorScheme, LocalColors, LocalTypography, LocalShapes, LocalContentColor,
  animateFloatAsState, animateColorAsState, animateDpAsState, rememberScrollState, ScrollState,
};
