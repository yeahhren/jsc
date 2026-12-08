"use strict";

let current = null;
let hookIndex = 0;
let trackedBy = null;
const dirtyInstances = new Set();
const pendingEffects = [];
const frameCallbacks = new Set();
let wake = () => {};

const setWake = (fn) => { wake = fn; };
const schedule = () => wake();

const shallowEqual = (a, b) => {
  if (a === b) return true;
  const ka = Object.keys(a), kb = Object.keys(b);
  if (ka.length !== kb.length) return false;
  for (const k of ka) if (a[k] !== b[k]) return false;
  return true;
};

class State {
  constructor(v) { this._v = v; this._subs = new Set(); }
  get value() {
    if (trackedBy) trackedBy.add(this);
    if (current) { this._subs.add(current); current.deps.add(this); }
    return this._v;
  }
  set value(v) {
    if (Object.is(v, this._v)) return;
    this._v = v;
    for (const inst of this._subs) { inst.dirty = true; dirtyInstances.add(inst); }
    if (this._derived) for (const d of this._derived) d._stale = true;
    schedule();
  }
  peek() { return this._v; }
  update(fn) { this.value = fn(this._v); }
  toString() { return String(this._v); }
  valueOf() { return this._v; }
}

const mutableStateOf = (v) => new State(v);

class Derived {
  constructor(fn) { this._fn = fn; this._stale = true; this._v = undefined; this._deps = null; this._subs = new Set(); }
  get value() {
    if (current) { this._subs.add(current); current.deps.add(this); }
    if (this._stale) {
      const prev = trackedBy;
      const seen = new Set();
      trackedBy = seen;
      try { this._v = this._fn(); } finally { trackedBy = prev; }
      if (this._deps) for (const s of this._deps) if (s._derived) s._derived.delete(this);
      this._deps = seen;
      for (const s of seen) (s._derived || (s._derived = new Set())).add(this);
      this._stale = false;
    }
    return this._v;
  }
  set _staleFlag(_) {}
}
Object.defineProperty(Derived.prototype, "_stale", {
  get() { return this._s; },
  set(v) {
    this._s = v;
    if (v) for (const inst of this._subs) { inst.dirty = true; dirtyInstances.add(inst); }
  },
});
const derivedStateOf = (fn) => new Derived(fn);

const slot = (init) => {
  const inst = current;
  if (!inst) throw new Error("hooks can only be called while composing");
  const i = hookIndex++;
  if (i >= inst.hooks.length) inst.hooks.push(init());
  return inst.hooks[i];
};

const depsChanged = (a, b) => {
  if (!a || !b) return true;
  if (a.length !== b.length) return true;
  for (let i = 0; i < a.length; i++) if (!Object.is(a[i], b[i])) return true;
  return false;
};

const remember = (calc, deps) => {
  const h = slot(() => ({ v: undefined, deps: undefined, init: false }));
  if (!h.init || (deps !== undefined && depsChanged(h.deps, deps))) {
    h.v = calc();
    h.deps = deps;
    h.init = true;
  }
  return h.v;
};
const rememberSaveable = remember;
const useState = (initial) => {
  const s = remember(() => mutableStateOf(typeof initial === "function" ? initial() : initial));
  return [s.value, (v) => { s.value = typeof v === "function" ? v(s._v) : v; }];
};

const effectSlot = (key, run, always) => {
  const h = slot(() => ({ key: undefined, cleanup: undefined, init: false }));
  const k = key === undefined ? undefined : Array.isArray(key) ? key : [key];
  if (!h.init || always || depsChanged(h.key, k)) {
    h.init = true;
    h.key = k;
    pendingEffects.push(() => {
      if (typeof h.cleanup === "function") { try { h.cleanup(); } catch (e) { console.error(e); } }
      h.cleanup = undefined;
      const r = run();
      if (r && typeof r.then === "function") { h.cleanup = undefined; } else h.cleanup = r;
    });
    current.effects.add(h);
  }
};
const DisposableEffect = (key, fn) => effectSlot(key, fn, false);
const LaunchedEffect = (key, fn) => {
  effectSlot(key, () => {
    const ctl = new AbortController();
    Promise.resolve().then(() => fn(ctl.signal)).catch((e) => { if (!ctl.signal.aborted) console.error(e); });
    return () => ctl.abort();
  }, false);
};
const SideEffect = (fn) => effectSlot(undefined, fn, true);

class Local {
  constructor(def) {
    this.default = def;
    const local = this;
    const p = (props) => props.children;
    p.provides = (props) => [[local, props.value]];
    this.Provider = p;
  }
  get current() {
    for (let i = current; i; i = i.parent) if (i.provided && i.provided.has(this)) return i.provided.get(this);
    return this.default;
  }
}
const compositionLocalOf = (def) => new Local(def);
const staticCompositionLocalOf = compositionLocalOf;

const Fragment = (props) => props.children;
const CompositionLocalProvider = (props) => props.children;
CompositionLocalProvider.provides = (props) => props.values;
const provides = (local, value) => [local, value];

const flatten = (children, out = []) => {
  if (children === null || children === undefined || children === false || children === true) return out;
  if (Array.isArray(children)) { for (const c of children) flatten(c, out); return out; }
  if (typeof children === "string" || typeof children === "number") {
    out.push({ type: TextLeaf, props: { text: String(children) }, key: null });
    return out;
  }
  if (children.type === Fragment) return flatten(children.props.children, out);
  out.push(children);
  return out;
};
const TextLeaf = (props) => null;
TextLeaf.kind = "textleaf";

const jsx = (type, props, key) => ({ type, props: props || {}, key: key === undefined ? null : key });

const sameSlot = (inst, el) => inst.type === el.type && inst.key === el.key;

const newInstance = (el, parent) => ({
  type: el.type, key: el.key, props: el.props, parent, hooks: [], effects: new Set(), deps: new Set(), children: [],
  dirty: true, node: null, provided: null,
});

const disposeInstance = (inst) => {
  for (const c of inst.children) disposeInstance(c);
  for (const h of inst.effects) {
    if (typeof h.cleanup === "function") { try { h.cleanup(); } catch (e) { console.error(e); } }
    h.cleanup = undefined;
  }
  for (const d of inst.deps) { d._subs.delete(inst); }
  inst.deps.clear();
  dirtyInstances.delete(inst);
  if (inst.node) inst.node.dead = true;
};

let hostFactory = null;
const setHostFactory = (f) => { hostFactory = f; };

const renderInstance = (inst, el) => {
  const type = inst.type;
  if (type.kind) {
    inst.props = el.props;
    if (!inst.node) inst.node = hostFactory(type, inst);
    inst.node.props = el.props;
    inst.node.type = type;
    inst.children = reconcile(inst, inst.children, flatten(el.props.children));
    inst.dirty = false;
    return;
  }
  if (!inst.dirty && !type.always && shallowEqual(inst.props, el.props) && !el.props.children) return;
  inst.props = el.props;
  for (const d of inst.deps) d._subs.delete(inst);
  inst.deps.clear();
  const prevCur = current, prevIdx = hookIndex;
  current = inst;
  hookIndex = 0;
  let out;
  try {
    if (type.provides) {
      inst.provided = new Map(type.provides(el.props));
    }
    out = type(el.props);
  } finally {
    current = prevCur;
    hookIndex = prevIdx;
  }
  inst.dirty = false;
  dirtyInstances.delete(inst);
  inst.children = reconcile(inst, inst.children, flatten(out));
};

function reconcile(parent, prev, elements) {
  const keyed = new Map();
  const unkeyed = [];
  for (const p of prev) { if (p.key !== null) keyed.set(p.key, p); else unkeyed.push(p); }
  const used = new Set();
  const out = [];
  let ui = 0;
  for (const el of elements) {
    let inst = null;
    if (el.key !== null) {
      const k = keyed.get(el.key);
      if (k && k.type === el.type) inst = k;
    } else {
      while (ui < unkeyed.length && used.has(unkeyed[ui])) ui++;
      const u = unkeyed[ui];
      if (u && u.type === el.type) { inst = u; ui++; }
    }
    if (inst) { used.add(inst); } else inst = newInstance(el, parent);
    inst.key = el.key;
    renderInstance(inst, el);
    out.push(inst);
  }
  for (const p of prev) if (!used.has(p)) disposeInstance(p);
  return out;
}

const collect = (inst, out) => {
  if (inst.node) { inst.node.children = []; for (const c of inst.children) collect(c, inst.node.children); out.push(inst.node); return out; }
  for (const c of inst.children) collect(c, out);
  return out;
};

class Root {
  constructor(element) {
    this.element = element;
    this.inst = null;
    this.nodes = [];
  }
  compose() {
    if (!this.inst) {
      const holder = { type: RootHolder, props: { children: this.element }, key: null };
      this.inst = newInstance(holder, null);
    }
    renderInstance(this.inst, { type: RootHolder, props: { children: this.element }, key: null });
    this.finish();
  }
  recompose() {
    let guard = 0;
    while (dirtyInstances.size && guard++ < 16) {
      const list = [...dirtyInstances].filter((i) => !i.node || i.dirty);
      dirtyInstances.clear();
      const roots = list.filter((i) => { for (let p = i.parent; p; p = p.parent) if (list.includes(p)) return false; return true; });
      for (const inst of roots) {
        if (inst.node && inst.node.dead) continue;
        renderInstance(inst, { type: inst.type, props: inst.props, key: inst.key });
      }
    }
    this.finish();
  }
  finish() {
    this.nodes = collect(this.inst, []);
    const run = pendingEffects.splice(0);
    for (const e of run) { try { e(); } catch (err) { console.error(err); } }
  }
  dispose() { if (this.inst) disposeInstance(this.inst); this.inst = null; }
  get dirty() { return dirtyInstances.size > 0; }
}
const RootHolder = (props) => props.children;
RootHolder.always = true;

const onFrame = (fn) => { frameCallbacks.add(fn); schedule(); return () => frameCallbacks.delete(fn); };
const runFrameCallbacks = (now) => {
  let any = false;
  for (const fn of [...frameCallbacks]) { any = true; if (fn(now) === false) frameCallbacks.delete(fn); }
  return frameCallbacks.size > 0 || any;
};
const hasFrameCallbacks = () => frameCallbacks.size > 0;

module.exports = {
  State, mutableStateOf, derivedStateOf, remember, rememberSaveable, useState, DisposableEffect, LaunchedEffect, SideEffect,
  compositionLocalOf, staticCompositionLocalOf, CompositionLocalProvider, provides, Fragment, jsx, Root, flatten,
  setHostFactory, setWake, onFrame, runFrameCallbacks, hasFrameCallbacks, shallowEqual,
};
