"use strict";
const channels = new Map();
class Channel {
  constructor(name) { this.name = name; this._subs = []; }
  get hasSubscribers() { return this._subs.length > 0; }
  subscribe(fn) { this._subs.push(fn); }
  unsubscribe(fn) { const i = this._subs.indexOf(fn); if (i < 0) return false; this._subs.splice(i, 1); return true; }
  publish(msg) { for (const f of this._subs.slice()) { try { f(msg, this.name); } catch (e) { process.nextTick(() => { throw e; }); } } }
  bindStore() {} unbindStore() {}
  runStores(data, fn, thisArg, ...args) { return fn.apply(thisArg, args); }
}
function channel(name) { let c = channels.get(name); if (!c) channels.set(name, (c = new Channel(name))); return c; }
module.exports = {
  channel, hasSubscribers: (n) => channels.has(n) && channels.get(n).hasSubscribers,
  subscribe: (n, f) => channel(n).subscribe(f), unsubscribe: (n, f) => channel(n).unsubscribe(f),
  Channel, tracingChannel: (n) => ({ start: channel("tracing:" + n + ":start"), end: channel("tracing:" + n + ":end"), asyncStart: channel("tracing:" + n + ":asyncStart"), asyncEnd: channel("tracing:" + n + ":asyncEnd"), error: channel("tracing:" + n + ":error"), subscribe() {}, unsubscribe() {}, traceSync: (f, c, t, ...a) => f.apply(t, a), tracePromise: (f, c, t, ...a) => f.apply(t, a), traceCallback: (f, p, c, t, ...a) => f.apply(t, a) }),
};
