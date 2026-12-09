"use strict";

const NAMED = { black: [0, 0, 0], white: [255, 255, 255], red: [255, 0, 0], green: [0, 128, 0], lime: [0, 255, 0], blue: [0, 0, 255], yellow: [255, 255, 0], cyan: [0, 255, 255], aqua: [0, 255, 255], magenta: [255, 0, 255], fuchsia: [255, 0, 255], gray: [128, 128, 128], grey: [128, 128, 128], silver: [192, 192, 192], maroon: [128, 0, 0], olive: [128, 128, 0], navy: [0, 0, 128], teal: [0, 128, 128], purple: [128, 0, 128], orange: [255, 165, 0], pink: [255, 192, 203], brown: [165, 42, 42], gold: [255, 215, 0], indigo: [75, 0, 130], violet: [238, 130, 238], coral: [255, 127, 80], salmon: [250, 128, 114], tomato: [255, 99, 71], crimson: [220, 20, 60], turquoise: [64, 224, 208], khaki: [240, 230, 140], transparent: [0, 0, 0, 0] };

const clamp = (n, lo, hi) => Math.min(hi, Math.max(lo, n));

function hslToRgb(h, s, l) {
  h = ((h % 360) + 360) % 360 / 360;
  if (s === 0) { const v = Math.round(l * 255); return [v, v, v]; }
  const q = l < 0.5 ? l * (1 + s) : l + s - l * s;
  const p = 2 * l - q;
  const f = (t) => {
    if (t < 0) t += 1;
    if (t > 1) t -= 1;
    if (t < 1 / 6) return p + (q - p) * 6 * t;
    if (t < 1 / 2) return q;
    if (t < 2 / 3) return p + (q - p) * (2 / 3 - t) * 6;
    return p;
  };
  return [Math.round(f(h + 1 / 3) * 255), Math.round(f(h) * 255), Math.round(f(h - 1 / 3) * 255)];
}

function rgbToHsl(r, g, b) {
  r /= 255; g /= 255; b /= 255;
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const l = (max + min) / 2;
  if (max === min) return [0, 0, l];
  const d = max - min;
  const s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
  let h;
  if (max === r) h = (g - b) / d + (g < b ? 6 : 0);
  else if (max === g) h = (b - r) / d + 2;
  else h = (r - g) / d + 4;
  return [h * 60, s, l];
}

class Color {
  constructor(r, g, b, a = 1) { this.r = clamp(Math.round(r), 0, 255); this.g = clamp(Math.round(g), 0, 255); this.b = clamp(Math.round(b), 0, 255); this.a = clamp(a, 0, 1); }

  static parse(input) {
    if (input instanceof Color) return input;
    if (Array.isArray(input)) return new Color(...input);
    if (typeof input === "number") return new Color((input >> 16) & 255, (input >> 8) & 255, input & 255);
    if (input && typeof input === "object") return new Color(input.r, input.g, input.b, input.a ?? 1);
    const text = String(input).trim().toLowerCase();
    if (NAMED[text]) return new Color(...NAMED[text]);
    let m = /^#([0-9a-f]{3,8})$/.exec(text);
    if (m) {
      let h = m[1];
      if (h.length === 3 || h.length === 4) h = h.split("").map((c) => c + c).join("");
      if (h.length !== 6 && h.length !== 8) throw new SyntaxError("Invalid color: " + input);
      return new Color(parseInt(h.slice(0, 2), 16), parseInt(h.slice(2, 4), 16), parseInt(h.slice(4, 6), 16), h.length === 8 ? parseInt(h.slice(6, 8), 16) / 255 : 1);
    }
    m = /^rgba?\(\s*([\d.]+)(%?)[\s,]+([\d.]+)(%?)[\s,]+([\d.]+)(%?)(?:[\s,/]+([\d.]+)(%?))?\s*\)$/.exec(text);
    if (m) {
      const ch = (v, pct) => (pct ? (parseFloat(v) / 100) * 255 : parseFloat(v));
      const a = m[7] === undefined ? 1 : m[8] ? parseFloat(m[7]) / 100 : parseFloat(m[7]);
      return new Color(ch(m[1], m[2]), ch(m[3], m[4]), ch(m[5], m[6]), a);
    }
    m = /^hsla?\(\s*([\d.]+)(?:deg)?[\s,]+([\d.]+)%[\s,]+([\d.]+)%(?:[\s,/]+([\d.]+)(%?))?\s*\)$/.exec(text);
    if (m) {
      const a = m[4] === undefined ? 1 : m[5] ? parseFloat(m[4]) / 100 : parseFloat(m[4]);
      return new Color(...hslToRgb(parseFloat(m[1]), parseFloat(m[2]) / 100, parseFloat(m[3]) / 100), a);
    }
    throw new SyntaxError("Invalid color: " + input);
  }

  static hsl(h, s, l, a = 1) { return new Color(...hslToRgb(h, s, l), a); }

  hex() {
    const h = (n) => n.toString(16).padStart(2, "0");
    return "#" + h(this.r) + h(this.g) + h(this.b) + (this.a < 1 ? h(Math.round(this.a * 255)) : "");
  }
  rgb() { return this.a < 1 ? "rgba(" + this.r + ", " + this.g + ", " + this.b + ", " + +this.a.toFixed(3) + ")" : "rgb(" + this.r + ", " + this.g + ", " + this.b + ")"; }
  hsl() {
    const [h, s, l] = rgbToHsl(this.r, this.g, this.b);
    const body = Math.round(h) + ", " + Math.round(s * 100) + "%, " + Math.round(l * 100) + "%";
    return this.a < 1 ? "hsla(" + body + ", " + +this.a.toFixed(3) + ")" : "hsl(" + body + ")";
  }
  toHsl() { const [h, s, l] = rgbToHsl(this.r, this.g, this.b); return { h, s, l, a: this.a }; }
  ansi() { return "\x1b[38;2;" + this.r + ";" + this.g + ";" + this.b + "m"; }
  ansiBg() { return "\x1b[48;2;" + this.r + ";" + this.g + ";" + this.b + "m"; }
  with(patch) { return new Color(patch.r ?? this.r, patch.g ?? this.g, patch.b ?? this.b, patch.a ?? this.a); }
  alpha(a) { return this.with({ a }); }
  lighten(amount) { const { h, s, l, a } = this.toHsl(); return Color.hsl(h, s, clamp(l + amount, 0, 1), a); }
  darken(amount) { return this.lighten(-amount); }
  saturate(amount) { const { h, s, l, a } = this.toHsl(); return Color.hsl(h, clamp(s + amount, 0, 1), l, a); }
  rotate(deg) { const { h, s, l, a } = this.toHsl(); return Color.hsl(h + deg, s, l, a); }
  invert() { return new Color(255 - this.r, 255 - this.g, 255 - this.b, this.a); }
  mix(other, weight = 0.5) {
    const o = Color.parse(other);
    return new Color(this.r + (o.r - this.r) * weight, this.g + (o.g - this.g) * weight, this.b + (o.b - this.b) * weight, this.a + (o.a - this.a) * weight);
  }
  luminance() {
    const f = (v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4); };
    return 0.2126 * f(this.r) + 0.7152 * f(this.g) + 0.0722 * f(this.b);
  }
  contrast(other) {
    const a = this.luminance();
    const b = Color.parse(other).luminance();
    return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
  }
  readableOn(bg) { return Color.parse(bg).luminance() > 0.179 ? new Color(0, 0, 0) : new Color(255, 255, 255); }
  toString() { return this.hex(); }
  toJSON() { return this.hex(); }
}

const parse = (v) => Color.parse(v);

const CODES = { reset: [0, 0], bold: [1, 22], dim: [2, 22], italic: [3, 23], underline: [4, 24], inverse: [7, 27], strikethrough: [9, 29], black: [30, 39], red: [31, 39], green: [32, 39], yellow: [33, 39], blue: [34, 39], magenta: [35, 39], cyan: [36, 39], white: [37, 39], gray: [90, 39], bgRed: [41, 49], bgGreen: [42, 49], bgYellow: [43, 49], bgBlue: [44, 49], bgMagenta: [45, 49], bgCyan: [46, 49], bgWhite: [47, 49] };

function paint(enabled) {
  const make = (stack) => {
    const f = (...parts) => {
      const text = parts.join(" ");
      if (!enabled) return text;
      let open = "";
      let close = "";
      for (const [o, c] of stack) { open += "\x1b[" + o + "m"; close = "\x1b[" + c + "m" + close; }
      return open + text.split(close).join(close + open) + close;
    };
    for (const name of Object.keys(CODES)) Object.defineProperty(f, name, { get: () => make([...stack, CODES[name]]) });
    f.rgb = (r, g, b) => make([...stack, ["38;2;" + r + ";" + g + ";" + b, 39]]);
    f.bgRgb = (r, g, b) => make([...stack, ["48;2;" + r + ";" + g + ";" + b, 49]]);
    f.hex = (hex) => { const c = Color.parse(hex); return f.rgb(c.r, c.g, c.b); };
    return f;
  };
  return make([]);
}

const supports = () => !process.env.NO_COLOR && (!!process.env.FORCE_COLOR || !!(process.stdout && process.stdout.isTTY));
const style = paint(supports());

const ANSI_RE = /\x1b\[[0-9;]*[A-Za-z]/g;
const stripAnsi = (s) => String(s).replace(ANSI_RE, "");

module.exports = { Color, parse, style, paint, stripAnsi, hslToRgb, rgbToHsl };
