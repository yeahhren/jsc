"use strict";

const OP = { SAVE: 1, RESTORE: 2, TRANSLATE: 3, CLIP: 4, FILL: 5, STROKE: 6, TEXT: 7, LINE: 8, CIRCLE: 9, CLEAR: 10, SHADOW: 11, LAYER: 12, RING: 13, GRADIENT: 14 };
const enc = new TextEncoder();
const dec = new TextDecoder();

class DisplayList {
  constructor() {
    this.buf = new ArrayBuffer(4096);
    this.dv = new DataView(this.buf);
    this.u8 = new Uint8Array(this.buf);
    this.len = 0;
  }
  reset() { this.len = 0; return this; }
  _need(n) {
    if (this.len + n <= this.buf.byteLength) return;
    let cap = this.buf.byteLength * 2;
    while (cap < this.len + n) cap *= 2;
    const nb = new ArrayBuffer(cap);
    new Uint8Array(nb).set(this.u8.subarray(0, this.len));
    this.buf = nb; this.dv = new DataView(nb); this.u8 = new Uint8Array(nb);
  }
  _u(v) { this.dv.setUint32(this.len, v >>> 0, true); this.len += 4; }
  _f(v) { this.dv.setFloat32(this.len, v, true); this.len += 4; }
  op(code, floats, color, color2) {
    this._need(8 + floats.length * 4 + 8);
    this._u(code);
    for (let i = 0; i < floats.length; i++) this._f(floats[i]);
    if (color !== undefined) this._u(color);
    if (color2 !== undefined) this._u(color2);
    return this;
  }
  save() { this._need(4); this._u(OP.SAVE); return this; }
  restore() { this._need(4); this._u(OP.RESTORE); return this; }
  translate(x, y) { return this.op(OP.TRANSLATE, [x, y]); }
  clip(x, y, w, h, r = 0) { return this.op(OP.CLIP, [x, y, w, h, r]); }
  fill(x, y, w, h, r, color) { return this.op(OP.FILL, [x, y, w, h, r], color); }
  stroke(x, y, w, h, r, sw, color) { return this.op(OP.STROKE, [x, y, w, h, r, sw], color); }
  line(x1, y1, x2, y2, w, color) { return this.op(OP.LINE, [x1, y1, x2, y2, w], color); }
  circle(cx, cy, r, color) { return this.op(OP.CIRCLE, [cx, cy, r], color); }
  ring(cx, cy, r, sw, color) { return this.op(OP.RING, [cx, cy, r, sw], color); }
  clear(color) { return this.op(OP.CLEAR, [], color); }
  shadow(x, y, w, h, r, blur, dx, dy, color) { return this.op(OP.SHADOW, [x, y, w, h, r, blur, dx, dy], color); }
  layer(alpha) { return this.op(OP.LAYER, [alpha]); }
  gradient(x, y, w, h, r, angle, c0, c1) { return this.op(OP.GRADIENT, [x, y, w, h, r, angle], c0, c1); }
  text(x, y, size, weight, color, str) {
    const b = enc.encode(str);
    this._need(32 + b.length + 4);
    this._u(OP.TEXT); this._f(x); this._f(y); this._f(size); this._u(weight); this._u(color); this._u(b.length);
    this.u8.set(b, this.len);
    this.len += (b.length + 3) & ~3;
    return this;
  }
  bytes() { return new Uint8Array(this.buf, 0, this.len); }
}

const hex = (c) => "#" + (c >>> 0).toString(16).padStart(8, "0");
const r2 = (n) => Math.round(n * 100) / 100;

const decode = (bytes) => {
  const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const out = [];
  let p = 0;
  const u = () => { const v = dv.getUint32(p, true); p += 4; return v; };
  const f = () => { const v = dv.getFloat32(p, true); p += 4; return r2(v); };
  const nf = (n) => { const a = []; for (let i = 0; i < n; i++) a.push(f()); return a; };
  while (p < bytes.byteLength) {
    const code = u();
    switch (code) {
      case OP.SAVE: out.push("save"); break;
      case OP.RESTORE: out.push("restore"); break;
      case OP.TRANSLATE: out.push(`translate ${nf(2).join(" ")}`); break;
      case OP.CLIP: out.push(`clip ${nf(5).join(" ")}`); break;
      case OP.FILL: { const a = nf(5); out.push(`fill ${a.join(" ")} ${hex(u())}`); break; }
      case OP.STROKE: { const a = nf(6); out.push(`stroke ${a.join(" ")} ${hex(u())}`); break; }
      case OP.TEXT: {
        const a = nf(3); const w = u(); const c = u(); const n = u();
        const s = dec.decode(bytes.subarray(p, p + n)); p += (n + 3) & ~3;
        out.push(`text ${a.join(" ")} w${w} ${hex(c)} ${JSON.stringify(s)}`);
        break;
      }
      case OP.LINE: { const a = nf(5); out.push(`line ${a.join(" ")} ${hex(u())}`); break; }
      case OP.CIRCLE: { const a = nf(3); out.push(`circle ${a.join(" ")} ${hex(u())}`); break; }
      case OP.CLEAR: out.push(`clear ${hex(u())}`); break;
      case OP.SHADOW: { const a = nf(8); out.push(`shadow ${a.join(" ")} ${hex(u())}`); break; }
      case OP.LAYER: out.push(`layer ${nf(1)[0]}`); break;
      case OP.RING: { const a = nf(4); out.push(`ring ${a.join(" ")} ${hex(u())}`); break; }
      case OP.GRADIENT: { const a = nf(6); out.push(`gradient ${a.join(" ")} ${hex(u())} ${hex(u())}`); break; }
      default: out.push(`?${code}`); p = bytes.byteLength;
    }
  }
  return out;
};

class DrawScope {
  constructor(dl, w, h) { this.dl = dl; this.width = w; this.height = h; this.size = { width: w, height: h }; }
  drawRect(color, o = {}) { this.dl.fill(o.x ?? 0, o.y ?? 0, o.width ?? this.width, o.height ?? this.height, 0, color); }
  drawRoundRect(color, o = {}) { this.dl.fill(o.x ?? 0, o.y ?? 0, o.width ?? this.width, o.height ?? this.height, o.radius ?? 0, color); }
  drawCircle(color, o = {}) { this.dl.circle(o.cx ?? this.width / 2, o.cy ?? this.height / 2, o.radius ?? Math.min(this.width, this.height) / 2, color); }
  drawLine(color, from, to, width = 1) { this.dl.line(from.x, from.y, to.x, to.y, width, color); }
  drawArcRing(color, o = {}) { this.dl.ring(o.cx ?? this.width / 2, o.cy ?? this.height / 2, o.radius ?? Math.min(this.width, this.height) / 2, o.strokeWidth ?? 2, color); }
  drawText(text, color, o = {}) { this.dl.text(o.x ?? 0, o.y ?? (o.fontSize ?? 14), o.fontSize ?? 14, o.fontWeight ?? 400, color, String(text)); }
  withTransform(tx, ty, fn) { this.dl.save().translate(tx, ty); fn(this); this.dl.restore(); }
}

module.exports = { DisplayList, DrawScope, decode, OP };
